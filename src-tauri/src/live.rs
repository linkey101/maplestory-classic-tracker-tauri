//! Live mode (Phase 5): tracker-core's LiveEngine drives the
//! session from validated screen reads. Since 1.0.2 the
//! render reader drives from the first poll (the Python
//! model); the old shadow promotion gate no longer gates the
//! session (it is diagnostics only — see tracker-core's
//! live.rs). Shadow mode (shadow.rs) remains available and
//! unchanged.
//!
//! The worker captures with PrintWindow (+ BitBlt fallback),
//! resolves regions from the hand-owned config, and polls the
//! engine at the configured rate. Session numbers come only from
//! the engine; this module never invents a reading.
//!
//! Screen-reading only: no HP/MP, no game input, no process
//! memory.

use serde::Serialize;
use std::collections::HashMap;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tracker_core::autoscan::MapRow;
use tracker_core::autoscan::{auto_scan_checklist_text, run_auto_scan, OcrProvider, ScanInputs};
use tracker_core::live::{clamp_poll_ms, LiveEngine, LiveSettings};
use tracker_core::pickup::KnownItems;
use tracker_core::reader::resolve_regions;
use tracker_core::session::{
    build_session_row, format_saved_at, meso_source, new_session_id, SessionSaveInput,
};
use tracker_core::templates::{templates_from_json, templates_to_json, TemplateMap};
use tracker_core::Frame;

use crate::capture::{capture_window, find_game_window};
use crate::config;
use crate::shadow::find_tesseract;

// ------------------------------------------------------------ OCR provider

/// Generic Tesseract provider for the engine/auto-scan: the crop
/// is upscaled 2x as a plain grayscale PGM and read with the
/// requested page-segmentation mode. One variant per call (the
/// Python provider's preprocessing variants are abstracted away;
/// the parse layer is unchanged). Bounded wait, like shadow.rs.
pub struct TesseractOcr;

fn run_tesseract(pgm: &[u8], psm: u8) -> Option<String> {
    let (exe, tessdata, _bundled) = find_tesseract()?;
    let mut cmd = Command::new(&exe);
    crate::no_window(&mut cmd);
    cmd.args(["stdin", "stdout", "--psm", &psm.to_string()]);
    if let Some(dir) = &tessdata {
        cmd.env("TESSDATA_PREFIX", dir);
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(pgm);
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
            _ => {
                let _ = child.kill();
                return None;
            }
        }
    }
    let out = child.wait_with_output().ok()?;
    Some(String::from_utf8_lossy(&out.stdout).to_string())
}

/// One OCR preprocessing variant as a PGM (nearest upscale).
/// Modes: 0 = mean gray (the original shell variant), 1 =
/// brightest-channel gray (status-bar text is white over a
/// coloured bar; the mean dilutes it), 2 = feed colour mask
/// (Python `_pickup_variants`: keep only bright yellow / cyan
/// / white feed-text pixels, black on white, scenery removed).
fn ocr_variant_pgm(frame: &Frame, scale: u32, mode: u8) -> Vec<u8> {
    let (w, h) = (frame.width * scale, frame.height * scale);
    let mut pgm = format!("P5\n{w} {h}\n255\n").into_bytes();
    pgm.reserve((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let i = (((y / scale) * frame.width + (x / scale)) * 4) as usize;
            let (r, g, b) = (
                frame.rgba[i] as u16,
                frame.rgba[i + 1] as u16,
                frame.rgba[i + 2] as u16,
            );
            let v = match mode {
                0 => ((r + g + b) / 3) as u8,
                1 => r.max(g).max(b) as u8,
                _ => {
                    let feed = (r > 150 && g > 150 && b < 140)
                        || (g > 150 && b > 150 && r < 140)
                        || (r > 170 && g > 170 && b > 170);
                    if feed {
                        0
                    } else {
                        255
                    }
                }
            };
            pgm.push(v);
        }
    }
    pgm
}

impl OcrProvider for TesseractOcr {
    fn texts(&self, frame: &Frame, psm: u8, max_variants: usize) -> Vec<String> {
        // The Python provider returns several preprocessing
        // variants and the parse layer picks the richest; the
        // old shell returned ONE mean-gray variant, which is
        // why Tauri OCR garbled text Python read cleanly
        // (Bruno's debug raw mixed MP digits into the EXP
        // line). Variants, best first, capped like Python's.
        let cap = max_variants.clamp(1, 3);
        let mut variants: Vec<(u32, u8)> = vec![(2, 0), (3, 1)];
        if psm == 6 || psm == 11 {
            variants.push((3, 2)); // pickup feed colour mask
        }
        let mut out: Vec<String> = Vec::new();
        for (scale, mode) in variants {
            if out.len() >= cap {
                break;
            }
            if let Some(text) = run_tesseract(&ocr_variant_pgm(frame, scale, mode), psm) {
                if !text.trim().is_empty() && !out.contains(&text) {
                    out.push(text);
                }
            }
        }
        out
    }
}

// ------------------------------------------------------------ state

#[derive(Default)]
pub struct LiveState {
    pub engine: Option<LiveEngine>,
    pub templates: Option<TemplateMap>,
    pub templates_dirty: bool,
    pub last_snapshot: Option<LiveSnapshot>,
    pub last_error: Option<String>,
    // Phase 6 session bookkeeping (Python save_session state).
    pub session_id: String,
    pub saved_signature: String,
    pub last_autosave_at: f64,
    pub saved_map_snapshot: Vec<MapRow>,
    pub recent_gains: Vec<RecentGain>,
    pub prev_kills: f64,
}

/// One green recent-gain tick (Python `_recent_gain`): bright
/// for ~10 s, then dimmed; the frontend owns the dimming.
#[derive(Debug, Clone, Serialize)]
pub struct RecentGain {
    pub key: String,
    pub text: String,
    pub at: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct RatesView {
    pub exp: f64,
    pub meso: f64,
    pub kills: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct DropsView {
    pub total_items: i64,
    /// Top drops by count (Python sorted_drops(4)). Serialized
    /// under the frontend's names (`items`, `last_drop`): the
    /// 1.0.1 build sent `top`/`last_name` while the UI read
    /// `items`/`last_drop`, so the Drops card dereferenced
    /// undefined and the live view broke (1.0.2 fix).
    #[serde(rename = "items")]
    pub top: Vec<(String, i64)>,
    #[serde(rename = "last_drop")]
    pub last_name: String,
    pub last_qty: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct DetectionView {
    pub state: String,
    pub message: String,
    /// Serialized as `name` (the frontend's field); 1.0.1 sent
    /// `monster_name`, so the detected monster never showed.
    #[serde(rename = "name")]
    pub monster_name: Option<String>,
    pub manual: bool,
    pub effective_exp: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct PromoterView {
    pub looks: u64,
    pub agreements: u64,
    pub disagreements: u64,
    pub agreement_rate: f64,
    pub promoted: bool,
    pub disabled: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct LiveSnapshot {
    pub running: bool,
    pub error: Option<String>,
    pub promoted: bool,
    pub promoter: PromoterView,
    pub level: Option<u32>,
    pub exp: Option<i64>,
    pub percent: Option<f64>,
    pub gained_exp: i64,
    pub kills: f64,
    pub pickup_mesos: i64,
    pub inventory_mesos_gained: i64,
    pub exp_per_hour: f64,
    pub meso_per_hour: f64,
    pub active_seconds: f64,
    pub map: Option<String>,
    pub part_status: String,
    pub bad_exp_warning: bool,
    pub level_up: bool,
    pub last_exp_raw: String,
    // Phase 6 session completeness.
    pub inventory_mesos: Option<i64>,
    pub rates5: RatesView,
    pub rates15: RatesView,
    pub history_samples: Vec<(f64, f64, f64)>,
    pub drops: DropsView,
    pub detection: DetectionView,
    pub recent_gains: Vec<RecentGain>,
    pub session_id: String,
}

impl LiveSnapshot {
    fn idle(error: Option<String>) -> LiveSnapshot {
        LiveSnapshot {
            running: false,
            error,
            // No promotion gate exists since 1.0.2: the reader
            // drives the session from the first poll, so even
            // the idle snapshot reports promoted (the promoter
            // view below stays honest diagnostics).
            promoted: true,
            promoter: PromoterView {
                looks: 0,
                agreements: 0,
                disagreements: 0,
                agreement_rate: 0.0,
                promoted: false,
                disabled: false,
            },
            level: None,
            exp: None,
            percent: None,
            gained_exp: 0,
            kills: 0.0,
            pickup_mesos: 0,
            inventory_mesos_gained: 0,
            exp_per_hour: 0.0,
            meso_per_hour: 0.0,
            active_seconds: 0.0,
            map: None,
            part_status: String::new(),
            bad_exp_warning: false,
            level_up: false,
            last_exp_raw: String::new(),
            inventory_mesos: None,
            rates5: RatesView {
                exp: 0.0,
                meso: 0.0,
                kills: 0.0,
            },
            rates15: RatesView {
                exp: 0.0,
                meso: 0.0,
                kills: 0.0,
            },
            history_samples: Vec::new(),
            drops: DropsView {
                total_items: 0,
                top: Vec::new(),
                last_name: String::new(),
                last_qty: 0,
            },
            detection: DetectionView {
                state: "unknown".into(),
                message: String::new(),
                monster_name: None,
                manual: false,
                effective_exp: 0.0,
            },
            recent_gains: Vec::new(),
            session_id: String::new(),
        }
    }
}

fn now_seconds() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

// ------------------------------------------------------------ config/data

fn regions_map_i32(value: &serde_json::Value) -> HashMap<String, [i32; 4]> {
    let mut out = HashMap::new();
    if let Some(obj) = value.as_object() {
        for (key, v) in obj {
            if let Some(arr) = v.as_array() {
                if arr.len() == 4 {
                    let nums: Vec<i64> = arr.iter().filter_map(|n| n.as_i64()).collect();
                    if nums.len() == 4 {
                        out.insert(
                            key.clone(),
                            [
                                nums[0] as i32,
                                nums[1] as i32,
                                nums[2] as i32,
                                nums[3] as i32,
                            ],
                        );
                    }
                }
            }
        }
    }
    out
}

fn regions_map_f64(value: &serde_json::Value) -> HashMap<String, [f64; 4]> {
    let mut out = HashMap::new();
    if let Some(obj) = value.as_object() {
        for (key, v) in obj {
            if let Some(arr) = v.as_array() {
                if arr.len() == 4 {
                    let nums: Vec<f64> = arr.iter().filter_map(|n| n.as_f64()).collect();
                    if nums.len() == 4 {
                        out.insert(key.clone(), [nums[0], nums[1], nums[2], nums[3]]);
                    }
                }
            }
        }
    }
    out
}

struct LoadedData {
    known_items: KnownItems,
    known_maps: Vec<String>,
    towns: Vec<String>,
    detector_monsters: Vec<tracker_core::detector::DetectorMonster>,
}

fn load_data_files(app: &tauri::AppHandle) -> Result<LoadedData, String> {
    use tauri::Manager;
    let base = app.path().resource_dir().map_err(|e| e.to_string())?;
    let read = |name: &str| {
        std::fs::read_to_string(base.join("frontend/data").join(name))
            .map_err(|e| format!("{name}: {e}"))
    };
    let monsters_text = read("monsters.json")?;
    let guide_text = read("guide-data.json")?;
    let known_items = KnownItems::from_monsters_json(&monsters_text);
    let guide: serde_json::Value = serde_json::from_str(&guide_text).map_err(|e| e.to_string())?;
    let monsters: serde_json::Value =
        serde_json::from_str(&monsters_text).map_err(|e| e.to_string())?;
    let mut maps: Vec<String> = Vec::new();
    if let Some(arr) = monsters.as_array() {
        for monster in arr {
            if let Some(locs) = monster.get("locations").and_then(|l| l.as_array()) {
                for loc in locs {
                    if let Some(name) = loc.get("name").and_then(|n| n.as_str()) {
                        if !maps.iter().any(|m| m == name) {
                            maps.push(name.to_string());
                        }
                    }
                }
            }
        }
    }
    let mut towns: Vec<String> = Vec::new();
    if let Some(arr) = guide
        .get("map")
        .and_then(|m| m.get("towns"))
        .and_then(|t| t.as_array())
    {
        for town in arr {
            if let Some(name) = town.get("name").and_then(|n| n.as_str()) {
                towns.push(name.to_string());
                if !maps.iter().any(|m| m == name) {
                    maps.push(name.to_string());
                }
            }
        }
    }
    let detector_monsters =
        tracker_core::detector::DetectorMonster::list_from_monsters_json(&monsters_text);
    Ok(LoadedData {
        known_items,
        known_maps: maps,
        towns,
        detector_monsters,
    })
}

fn templates_path(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
    use tauri::Manager;
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    Ok(dir.join("digit-templates.json"))
}

/// Learned templates from the app data dir when present, else
/// the bundled seed (identical to the Python app's seed store).
fn load_templates(app: &tauri::AppHandle) -> TemplateMap {
    if let Ok(path) = templates_path(app) {
        if let Ok(text) = std::fs::read_to_string(&path) {
            return templates_from_json(&text);
        }
    }
    use tauri::Manager;
    if let Ok(base) = app.path().resource_dir() {
        if let Ok(text) =
            std::fs::read_to_string(base.join("frontend/data/digit-templates-seed.json"))
        {
            return templates_from_json(&text);
        }
    }
    TemplateMap::new()
}

fn save_templates(app: &tauri::AppHandle, templates: &TemplateMap) {
    if let Ok(path) = templates_path(app) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&path, templates_to_json(templates));
    }
}

fn settings_from_config(cfg: &serde_json::Value) -> LiveSettings {
    let s = cfg
        .get("settings")
        .cloned()
        .unwrap_or(serde_json::Value::Null);
    let f = cfg
        .get("fields")
        .cloned()
        .unwrap_or(serde_json::Value::Null);
    let get_bool = |key: &str, def: bool| s.get(key).and_then(|v| v.as_bool()).unwrap_or(def);
    // Python keeps poll/idle in the string `fields` map (the
    // Phase 5 version read them from settings and never found
    // them); settings values are accepted as a fallback.
    let field_num = |key: &str| -> Option<f64> {
        f.get(key)
            .and_then(|v| v.as_str())
            .and_then(|t| t.replace(',', "").trim().parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .or_else(|| s.get(key).and_then(|v| v.as_f64()))
    };
    LiveSettings {
        poll_ms: clamp_poll_ms(field_num("poll_ms").map(|v| v as i64).unwrap_or(700)),
        idle_timeout: field_num("idle_timeout").unwrap_or(60.0),
        auto_meso: get_bool("auto_meso", false),
        auto_regions: get_bool("auto_regions", true),
        reader_shadow: get_bool("reader_shadow", true),
        shadow_promoted: get_bool("shadow_promoted", false),
        monster_exp: 0.0,
        kill_mode: s
            .get("kill_mode")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        auto_detect: get_bool("auto_detect", true),
    }
}

/// Python `parse_number` for config field strings.
fn field_number(cfg: &serde_json::Value, key: &str) -> f64 {
    cfg.get("fields")
        .and_then(|f| f.get(key))
        .and_then(|v| v.as_str())
        .and_then(|t| t.replace(',', "").trim().parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .unwrap_or(0.0)
}

fn field_text(cfg: &serde_json::Value, key: &str) -> String {
    cfg.get("fields")
        .and_then(|f| f.get(key))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

// ------------------------------------------------------------ snapshot

fn snapshot_from_engine(engine: &mut LiveEngine, now: f64, level_up: bool) -> LiveSnapshot {
    let stats = engine.promoter.stats();
    let (exp_hr, meso_hr, _) = engine.rate_window.rates_per_hour(now, 900.0);
    let (e5, m5, k5) = engine.rate_window.rates_per_hour(now, 300.0);
    let detection = engine.detector.detection.clone();
    LiveSnapshot {
        running: true,
        error: None,
        promoted: engine.promoted,
        promoter: PromoterView {
            looks: stats.looks,
            agreements: stats.agreements,
            disagreements: stats.disagreements,
            agreement_rate: stats.agreement_rate,
            promoted: stats.promoted,
            disabled: stats.disabled,
        },
        level: engine.level_detector.current,
        exp: engine.exp_tracker.last_exp,
        percent: engine.exp_tracker.last_percent,
        gained_exp: engine.exp_tracker.gained,
        kills: engine.kill_count(),
        // The ledger total (inventory deltas reconciled with
        // the feed), not the raw feed series: see
        // tracker_core::pickup::MesoLedger.
        pickup_mesos: engine.meso_picked_up(),
        inventory_mesos_gained: engine.meso_tracker.gained(),
        exp_per_hour: exp_hr,
        meso_per_hour: meso_hr,
        active_seconds: engine.active_seconds,
        map: engine.map_tracker.current_map.clone(),
        part_status: engine.part_status.status_text(),
        bad_exp_warning: false,
        level_up,
        last_exp_raw: engine.last_raw.get("exp").cloned().unwrap_or_default(),
        inventory_mesos: engine.meso_tracker.last,
        rates5: RatesView {
            exp: e5,
            meso: m5,
            kills: k5,
        },
        rates15: RatesView {
            exp: exp_hr,
            meso: meso_hr,
            kills: engine.rate_window.rates_per_hour(now, 900.0).2,
        },
        history_samples: engine.history.samples.clone(),
        drops: DropsView {
            total_items: engine.totals.total_items(),
            top: engine.totals.sorted_drops(4),
            last_name: engine.totals.last_drop_name.clone(),
            last_qty: engine.totals.last_drop_qty,
        },
        detection: DetectionView {
            state: detection.state.clone(),
            message: detection.message.clone(),
            monster_name: engine.detected_name.clone(),
            manual: detection.state == "manual",
            effective_exp: detection.effective_exp,
        },
        recent_gains: Vec::new(),
        session_id: String::new(),
    }
}

// ------------------------------------------------------------ worker

pub fn start(
    app: tauri::AppHandle,
    state: std::sync::Arc<Mutex<LiveState>>,
    running: Arc<AtomicBool>,
) -> Result<String, String> {
    use tauri::Emitter;
    let cfg = config::load(&app);
    let data = load_data_files(&app)?;
    let mut engine = LiveEngine::new(settings_from_config(&cfg), &data.towns);
    engine.set_detector_monsters(data.detector_monsters.clone());
    // Python startup: a saved monster with nonzero EXP is a
    // manual override until detection is toggled off and on.
    let saved_exp = field_number(&cfg, "monster_exp");
    if saved_exp > 0.0 {
        engine.set_manual_monster(&field_text(&cfg, "monster"), saved_exp);
    }
    if let Some(known) = cfg
        .get("settings")
        .and_then(|s| s.get("last_known_level"))
        .and_then(|v| v.as_i64())
    {
        if (1..=200).contains(&known) {
            engine.level_detector.last_known = Some(known as u32);
        }
    }
    let templates = load_templates(&app);
    {
        let mut live = state.lock().unwrap();
        live.engine = Some(engine);
        live.templates = Some(templates);
        live.templates_dirty = false;
        live.last_error = None;
        live.session_id = new_session_id(now_seconds(), std::process::id() as u64);
        live.saved_signature = String::new();
        live.last_autosave_at = 0.0;
        live.saved_map_snapshot = Vec::new();
        live.recent_gains = Vec::new();
        live.prev_kills = 0.0;
    }
    let poll_ms = {
        let live = state.lock().unwrap();
        live.engine
            .as_ref()
            .map(|e| e.settings.poll_ms)
            .unwrap_or(700)
    };
    std::thread::spawn(move || {
        let ocr = TesseractOcr;
        // Diagnostics throttles: log on part-status change, on
        // a 30 s heartbeat, and capture the debug crops once
        // per EXP failure streak.
        let mut last_log_at = 0.0f64;
        let mut last_logged_status = String::new();
        let mut last_read_path = String::new();
        let mut streak_captured = false;
        while running.load(Ordering::SeqCst) {
            let frame_result = find_game_window()
                .ok_or_else(|| "game window not found".to_string())
                .and_then(|win| capture_window(&win).map(|(frame, _)| (frame, win.rect)));
            let now = now_seconds();
            let snapshot = match frame_result {
                Ok((frame, window)) => {
                    let cfg = config::load(&app);
                    let manual = regions_map_i32(&cfg["regions"]);
                    let relative = regions_map_f64(&cfg["regions_relative"]);
                    let discovered = regions_map_f64(&cfg["discovered_regions_relative"]);
                    let override_keys: Vec<String> = manual.keys().cloned().collect();
                    let regions = resolve_regions(
                        &manual,
                        &relative,
                        Some(window),
                        cfg["settings"]["auto_regions"].as_bool().unwrap_or(true),
                        &override_keys,
                        &discovered,
                    );
                    let mut live = state.lock().unwrap();
                    // Recent-gain state rides in locals across
                    // the engine borrow, then lands back on the
                    // state (the guard's field borrows do not
                    // split while the engine is borrowed).
                    let mut gains = live.recent_gains.clone();
                    let mut prev_kills = live.prev_kills;
                    let mut diag: Option<serde_json::Value> = None;
                    let mut path_log: Option<serde_json::Value> = None;
                    let mut discrepancy_logs: Vec<serde_json::Value> = Vec::new();
                    let (mut snap, learned_templates, promotion_changed) = {
                        let LiveState {
                            engine, templates, ..
                        } = &mut *live;
                        let (Some(engine), Some(templates)) = (engine.as_mut(), templates.as_mut())
                        else {
                            break;
                        };
                        let outcome = engine.poll_with_pipeline(
                            &frame,
                            window,
                            &regions,
                            &manual,
                            templates,
                            &ocr,
                            &data.known_items,
                            &data.known_maps,
                            now,
                            true,
                        );
                        // Read-path transitions are logged
                        // unthrottled: the moment the pipeline
                        // and the backup reader swap is exactly
                        // what a silent failure hides.
                        if outcome.read_path != last_read_path {
                            path_log = Some(serde_json::json!({
                                "t": now,
                                "kind": "read_path",
                                "from": last_read_path,
                                "to": outcome.read_path,
                                "anchor_score": outcome.anchor_score,
                                "anchor_miss_streak": outcome.anchor_miss_streak,
                            }));
                            last_read_path = outcome.read_path.clone();
                        }
                        engine.tick(now, true);
                        engine.sample_history(now, true);
                        let learned = if outcome.templates_learned > 0 {
                            Some(templates.clone())
                        } else {
                            None
                        };
                        let promotion_changed = if outcome.promoted_now || outcome.demoted {
                            Some(engine.promoted)
                        } else {
                            None
                        };
                        // Diagnostics: record the read health
                        // transition (or the failing frames,
                        // once per streak) for reader_log.
                        {
                            let status = engine.part_status.status_text();
                            let failing = status.contains("not reading");
                            if failing && !streak_captured {
                                streak_captured = true;
                                let _ = write_debug_dir(&app, engine);
                            }
                            if !failing {
                                streak_captured = false;
                            }
                            if status != last_logged_status || now - last_log_at >= 30.0 {
                                last_logged_status = status.clone();
                                last_log_at = now;
                                diag = Some(serde_json::json!({
                                    "t": now,
                                    "kind": "poll",
                                    // Which reader produced this
                                    // poll (pipeline vs fallback)
                                    // and the anchor's score:
                                    // a silent path switch must
                                    // never hide again (Jan 1,
                                    // 2027 capture-switch lesson).
                                    "path": outcome.read_path,
                                    "anchor_score": outcome.anchor_score,
                                    "part_status": status,
                                    "exp_raw": engine.last_raw.get("exp").cloned().unwrap_or_default(),
                                    "exp": engine.exp_tracker.last_exp,
                                    // PER-READ PERCENT AUTHORITY
                                    // (Jan 1, 2027): `percent` is
                                    // the current reading's own
                                    // bracket percent; the
                                    // engine's latched state
                                    // percent rides separately as
                                    // `state_percent`. (The old
                                    // heartbeat logged the state
                                    // value, which is how a
                                    // latched 5.0 hid behind raw
                                    // text reading 91-97%.)
                                    "percent": outcome.exp_percent,
                                    "state_percent": engine.exp_tracker.last_percent,
                                    "accepted": outcome.exp_accepted,
                                    "part_errors": outcome.part_errors,
                                    // Meso accounting audit trail
                                    // (1.0.8): the displayed total,
                                    // the feed series, and the
                                    // inventory figure side by
                                    // side.
                                    "meso_picked_up": engine.meso_picked_up(),
                                    "feed_mesos": engine.totals.meso_total,
                                    "inventory_mesos": engine.meso_tracker.last,
                                    "inventory_gained": engine.meso_tracker.gained(),
                                }));
                            }
                            // Reconciliation disagreements are
                            // logged unthrottled, one line each:
                            // both values + when, so meso
                            // accuracy is auditable.
                            for d in &outcome.meso_discrepancies {
                                discrepancy_logs.push(serde_json::json!({
                                    "t": now,
                                    "kind": "meso_discrepancy",
                                    "delta": d.delta,
                                    "feed": d.feed,
                                    "spend_window": d.spend_window,
                                    "picked_up": engine.meso_picked_up(),
                                    "feed_total": engine.totals.meso_total,
                                    "inventory": engine.meso_tracker.last,
                                }));
                            }
                            // SELF-HEAL audit (Jan 1, 2027):
                            // a state re-sync is logged
                            // unthrottled and the corrected
                            // level is persisted, repairing a
                            // poisoned stored level from the
                            // next good reads.
                            if let Some((level, exp, percent)) = outcome.state_resync {
                                discrepancy_logs.push(serde_json::json!({
                                    "t": now,
                                    "kind": "state_resync",
                                    "level": level,
                                    "exp": exp,
                                    "percent": percent,
                                }));
                                persist_corrected_level(&app, level);
                            } else if let Some(level) = outcome.level_corrected {
                                // A tracker-driven correction
                                // (wrong-level recovery) repairs
                                // the stored level the same way.
                                persist_corrected_level(&app, level);
                            }
                        }
                        let mut snap = snapshot_from_engine(engine, now, outcome.level_up);
                        snap.bad_exp_warning = outcome.bad_exp_warning;
                        // Recent-gain ticks (Python
                        // _note_recent_gain in handle_reading).
                        if outcome.exp_event && outcome.exp_delta != 0 {
                            note_gain(&mut gains, "exp", format!("+{}", outcome.exp_delta), now);
                        }
                        let kills_now = engine.kill_count();
                        let kill_delta = kills_now - prev_kills;
                        if kill_delta > 0.0 {
                            let text = if kill_delta >= 0.5 {
                                format!("+{kill_delta:.0}")
                            } else {
                                format!("+{kill_delta:.1}")
                            };
                            note_gain(&mut gains, "kills", text, now);
                        }
                        prev_kills = kills_now;
                        for event in &outcome.credited_events {
                            if event.kind == "meso" && event.amount != 0 {
                                note_gain(
                                    &mut gains,
                                    "meso",
                                    format!("+{}", comma_i64(event.amount)),
                                    now,
                                );
                            } else if event.kind == "item" {
                                let short = if event.name.chars().count() <= 18 {
                                    event.name.clone()
                                } else {
                                    format!("{}…", event.name.chars().take(17).collect::<String>())
                                };
                                note_gain(
                                    &mut gains,
                                    "drops",
                                    format!("+{} {}", event.amount, short),
                                    now,
                                );
                            }
                        }
                        (snap, learned, promotion_changed)
                    };
                    if let Some(entry) = path_log {
                        reader_log(&app, entry);
                    }
                    if let Some(diag) = diag {
                        reader_log(&app, diag);
                    }
                    for entry in discrepancy_logs {
                        reader_log(&app, entry);
                    }
                    live.recent_gains = gains;
                    live.prev_kills = prev_kills;
                    snap.recent_gains = live.recent_gains.clone();
                    snap.session_id = live.session_id.clone();
                    let autosave_due =
                        snap.active_seconds >= 60.0 && now - live.last_autosave_at >= 300.0;
                    if autosave_due {
                        live.last_autosave_at = now;
                    }
                    live.last_snapshot = Some(snap.clone());
                    drop(live);
                    if autosave_due {
                        if let Err(error) = save_session(&app, &state, true) {
                            if let Ok(mut live) = state.lock() {
                                live.last_error = Some(format!("session autosave failed: {error}"));
                            }
                        }
                    }
                    if let Some(templates_copy) = learned_templates {
                        save_templates(&app, &templates_copy);
                    }
                    if let Some(promoted) = promotion_changed {
                        persist_promotion(&app, promoted);
                    }
                    snap
                }
                Err(error) => {
                    let mut snap = LiveSnapshot::idle(Some(error.clone()));
                    snap.running = true;
                    let mut live = state.lock().unwrap();
                    live.last_error = Some(error);
                    live.last_snapshot = Some(snap.clone());
                    snap
                }
            };
            let _ = app.emit("live-snapshot", &snapshot);
            std::thread::sleep(Duration::from_millis(poll_ms));
        }
    });
    Ok("live started".into())
}

/// Python `_note_recent_gain`: one entry per key, replaced.
fn note_gain(gains: &mut Vec<RecentGain>, key: &str, text: String, now: f64) {
    gains.retain(|g| g.key != key);
    gains.push(RecentGain {
        key: key.to_string(),
        text,
        at: now,
    });
}

fn comma_i64(value: i64) -> String {
    let digits = value.abs().to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if value < 0 {
        format!("-{out}")
    } else {
        out
    }
}

/// Python `save_session`: build the CSV row from the engine +
/// config fields and append it (autosave skips sessions under
/// a minute and unchanged signatures, like Python).
pub fn save_session(
    app: &tauri::AppHandle,
    state: &Mutex<LiveState>,
    autosave: bool,
) -> Result<(), String> {
    let cfg = config::load(app);
    let (input, signature, map_snapshot) = {
        let mut live = state.lock().unwrap();
        let engine = live
            .engine
            .as_ref()
            .ok_or_else(|| "live reader has not run yet".to_string())?;
        if autosave && engine.active_seconds < 60.0 {
            return Ok(());
        }
        let (meso_amount, _from) =
            meso_source(engine.meso_picked_up(), engine.meso_tracker.gained());
        let map_deltas = engine
            .map_tracker
            .deltas_since(&live.saved_map_snapshot)
            .iter()
            .map(|r| (r.map.clone(), r.seconds, r.exp))
            .collect::<Vec<_>>();
        // Items in most-common order (count desc, then the
        // totals map's name order as the tiebreak).
        let mut items: Vec<(String, i64)> = engine
            .totals
            .items
            .iter()
            .map(|(n, c)| (n.clone(), *c))
            .collect();
        items.sort_by(|a, b| b.1.cmp(&a.1));
        let input = SessionSaveInput {
            saved_at: format_saved_at(now_seconds()),
            character: field_text(&cfg, "character"),
            class_name: field_text(&cfg, "job"),
            map: engine
                .map_tracker
                .current_map
                .clone()
                .unwrap_or_else(|| field_text(&cfg, "map_name")),
            monster: engine
                .detected_name
                .clone()
                .unwrap_or_else(|| field_text(&cfg, "monster")),
            kill_mode: engine.settings.kill_mode.clone(),
            active_seconds: engine.active_seconds,
            kills: engine.kill_count(),
            exp_gained: engine.exp_tracker.gained,
            percent_gained: engine.exp_tracker.percent_gained,
            mesos_picked_up: engine.meso_picked_up(),
            meso_amount,
            loot_value: field_number(&cfg, "loot_value"),
            potion_cost: field_number(&cfg, "potion_cost"),
            inventory_mesos_gained: engine.meso_tracker.gained(),
            level_ups: engine.exp_tracker.level_ups,
            items,
            session_id: live.session_id.clone(),
            autosave,
            deaths: engine.exp_tracker.deaths,
            death_loss: engine.exp_tracker.death_loss,
            map_deltas,
        };
        let row = build_session_row(&input);
        // Python's signature: the full row minus saved_at and
        // the autosave flag.
        let signature = row
            .ordered()
            .iter()
            .filter(|(k, _)| k != "saved_at" && k != "autosave")
            .map(|(_, v)| v.clone())
            .collect::<Vec<_>>()
            .join("\u{1f}");
        if signature == live.saved_signature {
            return Ok(());
        }
        let snapshot = engine.map_tracker.snapshot();
        (input, signature, snapshot)
    };
    let row = build_session_row(&input);
    crate::sessions::append_session_row(app, &row)?;
    let mut live = state.lock().unwrap();
    live.saved_signature = signature;
    live.saved_map_snapshot = map_snapshot;
    Ok(())
}

/// Reset session (hamburger menu): engine state clears and a
/// fresh session id begins; the detector's manual override
/// survives, like Python.
pub fn reset_session(state: &Mutex<LiveState>) -> String {
    let mut live = state.lock().unwrap();
    if let Some(engine) = &mut live.engine {
        engine.reset_session();
    }
    live.session_id = new_session_id(now_seconds(), std::process::id() as u64 ^ 0x5eed);
    live.saved_signature = String::new();
    live.last_autosave_at = 0.0;
    live.saved_map_snapshot = Vec::new();
    live.recent_gains = Vec::new();
    live.prev_kills = 0.0;
    "session reset".into()
}

fn persist_promotion(app: &tauri::AppHandle, promoted: bool) {
    let mut cfg = config::load(app);
    if let Some(settings) = cfg.get_mut("settings") {
        if let Some(obj) = settings.as_object_mut() {
            obj.insert("shadow_promoted".into(), serde_json::json!(promoted));
        }
    }
    let _ = config::save(app, &cfg);
}

/// CONFIG REPAIR (Jan 1, 2027): persist a level the engine
/// corrected from live readings (self-heal / wrong-level
/// recovery), so a poisoned stored level (Lv 80) is fixed on
/// disk from the next good reads without user action.
fn persist_corrected_level(app: &tauri::AppHandle, level: u32) {
    let mut cfg = config::load(app);
    if let Some(settings) = cfg.get_mut("settings") {
        if let Some(obj) = settings.as_object_mut() {
            obj.insert("last_known_level".into(), serde_json::json!(level));
            if obj.contains_key("level") {
                obj.insert("level".into(), serde_json::json!(level));
            }
        }
    }
    let _ = config::save(app, &cfg);
}

pub fn stop(app: &tauri::AppHandle, state: &Mutex<LiveState>, running: &AtomicBool) -> String {
    running.store(false, Ordering::SeqCst);
    // Python close(): save_session(autosave=True) on the way out.
    // The command keeps its String signature, so a save failure
    // is recorded where live_status surfaces it instead of
    // vanishing.
    let save_error = save_session(app, state, true).err();
    if let Ok(mut live) = state.lock() {
        if let Some(error) = save_error {
            live.last_error = Some(format!("session save on stop failed: {error}"));
        }
        if let Some(engine) = &live.engine {
            persist_promotion(app, engine.promoted);
        }
        if live.templates_dirty {
            if let Some(templates) = &live.templates {
                save_templates(app, templates);
            }
        }
    }
    "live stopped".into()
}

pub fn status(state: &Mutex<LiveState>, running: &AtomicBool) -> LiveSnapshot {
    let live = state.lock().unwrap();
    match &live.last_snapshot {
        Some(snap) => {
            let mut snap = snap.clone();
            snap.running = running.load(Ordering::SeqCst);
            snap
        }
        None => LiveSnapshot::idle(live.last_error.clone()),
    }
}

// ------------------------------------------------------------ preview (1.0.6)

/// Preview readings (Bruno, 1.0.6; counting since 1.0.8):
/// after one-click Setup completes, the tracker shows the
/// character's CURRENT EXP and current mesos straight away,
/// before Start is pressed and without recording a session.
/// A throwaway LiveEngine polls with `running = false`: the
/// read path (gate, EXP tracker, level detector, meso
/// tracker, pickup totals, MesoLedger) is the session's own
/// machinery, so preview numbers are computed exactly as a
/// session computes them.
///
/// 1.0.8 (Bruno: "I'm farming and it still doesnt show
/// anything" - he farmed with the Start button up and the
/// cards sat at zero): the preview now COUNTS. EXP gained,
/// mesos picked up, kills and drops accumulate and ride the
/// snapshot, so the idle cards move while he farms. The
/// boundaries: preview activity is never written to
/// sessions-auto.csv (only the live worker saves), the
/// session clock never runs (the preview worker never calls
/// tick), pressing Start drops this engine and starts the
/// formal session from zero, and stopping a session starts
/// a fresh preview engine from zero.
#[derive(Debug, Clone, Serialize)]
pub struct PreviewSnapshot {
    pub running: bool,
    pub level: Option<u32>,
    pub exp: Option<i64>,
    pub percent: Option<f64>,
    pub inventory_mesos: Option<i64>,
    // Counting fields (1.0.8), mirroring LiveSnapshot.
    pub gained_exp: i64,
    pub kills: f64,
    pub pickup_mesos: i64,
    pub inventory_mesos_gained: i64,
    pub exp_per_hour: f64,
    pub meso_per_hour: f64,
    pub rates5: RatesView,
    pub rates15: RatesView,
    pub drops: DropsView,
    pub detection: DetectionView,
    pub recent_gains: Vec<RecentGain>,
    pub level_up: bool,
    pub map: Option<String>,
    /// Plain-language failure for the tracker column when a
    /// poll could not read (no game window, no readable EXP
    /// bar yet). None once values are flowing.
    pub error: Option<String>,
}

impl PreviewSnapshot {
    fn idle(error: Option<String>) -> PreviewSnapshot {
        PreviewSnapshot {
            running: false,
            level: None,
            exp: None,
            percent: None,
            inventory_mesos: None,
            gained_exp: 0,
            kills: 0.0,
            pickup_mesos: 0,
            inventory_mesos_gained: 0,
            exp_per_hour: 0.0,
            meso_per_hour: 0.0,
            rates5: RatesView {
                exp: 0.0,
                meso: 0.0,
                kills: 0.0,
            },
            rates15: RatesView {
                exp: 0.0,
                meso: 0.0,
                kills: 0.0,
            },
            drops: DropsView {
                total_items: 0,
                top: Vec::new(),
                last_name: String::new(),
                last_qty: 0,
            },
            detection: DetectionView {
                state: "unknown".into(),
                message: String::new(),
                monster_name: None,
                manual: false,
                effective_exp: 0.0,
            },
            recent_gains: Vec::new(),
            level_up: false,
            map: None,
            error,
        }
    }
}

/// Shared preview handle: the stop flag + the latest reading,
/// owned by AppState (mirrors the live worker's wiring).
pub struct PreviewShared {
    pub running: Arc<AtomicBool>,
    pub last: Arc<Mutex<Option<PreviewSnapshot>>>,
}

impl Default for PreviewShared {
    fn default() -> Self {
        PreviewShared {
            running: Arc::new(AtomicBool::new(false)),
            last: Arc::new(Mutex::new(None)),
        }
    }
}

impl Clone for PreviewShared {
    fn clone(&self) -> Self {
        PreviewShared {
            running: self.running.clone(),
            last: self.last.clone(),
        }
    }
}

/// Preview cadence floor: the configured poll rate, but never
/// faster than 1.5 s — idle freshness without session-level
/// capture cost.
fn preview_poll_ms(settings_poll_ms: u64) -> u64 {
    settings_poll_ms.max(1500)
}

pub fn preview_start(app: tauri::AppHandle, shared: PreviewShared) -> Result<String, String> {
    use tauri::Emitter;
    if shared.running.swap(true, Ordering::SeqCst) {
        return Ok("preview already running".into());
    }
    let running = shared.running.clone();
    let last = shared.last.clone();
    std::thread::spawn(move || {
        let cfg = config::load(&app);
        let mut settings = settings_from_config(&cfg);
        // The preview's one job is showing current values, so
        // it reads the inventory meso region even when the
        // session's auto-meso reconciliation is off. This is a
        // preview-only engine setting: the saved config and
        // the session engine are untouched.
        settings.auto_meso = true;
        let poll_ms = preview_poll_ms(settings.poll_ms);
        let built = load_data_files(&app).map(|data| {
            let mut engine = LiveEngine::new(settings, &data.towns);
            // Engine setup parity with the session worker
            // (1.0.8): the detector monsters and the saved
            // manual monster override are applied here too, so
            // preview kills/detection follow the same rules a
            // session would use. (1.0.6/1.0.7 preview skipped
            // both, so its detection could never fire.)
            engine.set_detector_monsters(data.detector_monsters.clone());
            let saved_exp = field_number(&cfg, "monster_exp");
            if saved_exp > 0.0 {
                engine.set_manual_monster(&field_text(&cfg, "monster"), saved_exp);
            }
            if let Some(known) = cfg
                .get("settings")
                .and_then(|s| s.get("last_known_level"))
                .and_then(|v| v.as_i64())
            {
                if (1..=200).contains(&known) {
                    engine.level_detector.last_known = Some(known as u32);
                }
            }
            (engine, data, load_templates(&app))
        });
        let (mut engine, data, mut templates) = match built {
            Ok(parts) => parts,
            Err(error) => {
                let snap = PreviewSnapshot::idle(Some(error));
                if let Ok(mut slot) = last.lock() {
                    *slot = Some(snap.clone());
                }
                let _ = app.emit("preview-snapshot", &snap);
                running.store(false, Ordering::SeqCst);
                return;
            }
        };
        let ocr = TesseractOcr;
        // Recent-gain ticks + the last good snapshot ride
        // across polls, exactly as in the session worker; a
        // window-miss poll keeps the accumulated counters and
        // only the current readings go dark.
        let mut gains: Vec<RecentGain> = Vec::new();
        let mut prev_kills = 0.0f64;
        let mut last_good: Option<PreviewSnapshot> = None;
        while running.load(Ordering::SeqCst) {
            let frame_result = find_game_window()
                .ok_or_else(|| {
                    "game window not found (is MapleStory Classic running and visible?)".to_string()
                })
                .and_then(|win| capture_window(&win).map(|(frame, _)| (frame, win.rect)));
            let now = now_seconds();
            let snap = match frame_result {
                Ok((frame, window)) => {
                    let cfg = config::load(&app);
                    let manual = regions_map_i32(&cfg["regions"]);
                    let relative = regions_map_f64(&cfg["regions_relative"]);
                    let discovered = regions_map_f64(&cfg["discovered_regions_relative"]);
                    let override_keys: Vec<String> = manual.keys().cloned().collect();
                    let regions = resolve_regions(
                        &manual,
                        &relative,
                        Some(window),
                        cfg["settings"]["auto_regions"].as_bool().unwrap_or(true),
                        &override_keys,
                        &discovered,
                    );
                    // running = false: the engine accumulates
                    // gains/pickups/drops (preview counting,
                    // 1.0.8) but no session is timed or saved -
                    // tick and save_session belong to the live
                    // worker alone.
                    let outcome = engine.poll_with_pipeline(
                        &frame,
                        window,
                        &regions,
                        &manual,
                        &mut templates,
                        &ocr,
                        &data.known_items,
                        &data.known_maps,
                        now,
                        false,
                    );
                    // CONFIG REPAIR (Jan 1, 2027): even
                    // before Start, a self-heal or a
                    // tracker correction in the preview
                    // engine repairs the stored level on
                    // disk. (Not session activity: no CSV,
                    // no clock — the preview boundaries
                    // above are untouched.)
                    if let Some((level, _, _)) = outcome.state_resync {
                        persist_corrected_level(&app, level);
                    } else if let Some(level) = outcome.level_corrected {
                        persist_corrected_level(&app, level);
                    }
                    let full = snapshot_from_engine(&mut engine, now, outcome.level_up);
                    if outcome.exp_event && outcome.exp_delta != 0 {
                        note_gain(&mut gains, "exp", format!("+{}", outcome.exp_delta), now);
                    }
                    let kills_now = engine.kill_count();
                    let kill_delta = kills_now - prev_kills;
                    if kill_delta > 0.0 {
                        let text = if kill_delta >= 0.5 {
                            format!("+{kill_delta:.0}")
                        } else {
                            format!("+{kill_delta:.1}")
                        };
                        note_gain(&mut gains, "kills", text, now);
                    }
                    prev_kills = kills_now;
                    for event in &outcome.credited_events {
                        if event.kind == "meso" && event.amount != 0 {
                            note_gain(
                                &mut gains,
                                "meso",
                                format!("+{}", comma_i64(event.amount)),
                                now,
                            );
                        } else if event.kind == "item" {
                            let short = if event.name.chars().count() <= 18 {
                                event.name.clone()
                            } else {
                                format!("{}…", event.name.chars().take(17).collect::<String>())
                            };
                            note_gain(
                                &mut gains,
                                "drops",
                                format!("+{} {}", event.amount, short),
                                now,
                            );
                        }
                    }
                    let exp = full.exp;
                    let snap = PreviewSnapshot {
                        running: true,
                        level: full.level,
                        exp,
                        percent: full.percent,
                        inventory_mesos: full.inventory_mesos,
                        gained_exp: full.gained_exp,
                        kills: full.kills,
                        pickup_mesos: full.pickup_mesos,
                        inventory_mesos_gained: full.inventory_mesos_gained,
                        exp_per_hour: full.exp_per_hour,
                        meso_per_hour: full.meso_per_hour,
                        rates5: full.rates5.clone(),
                        rates15: full.rates15.clone(),
                        drops: full.drops.clone(),
                        detection: full.detection.clone(),
                        recent_gains: gains.clone(),
                        level_up: full.level_up,
                        map: full.map.clone(),
                        error: if exp.is_none() {
                            Some(
                                "no EXP reading yet — is the game in a map with the EXP bar visible?"
                                    .to_string(),
                            )
                        } else {
                            None
                        },
                    };
                    last_good = Some(snap.clone());
                    snap
                }
                Err(error) => {
                    let mut snap = last_good
                        .clone()
                        .unwrap_or_else(|| PreviewSnapshot::idle(Some(error.clone())));
                    snap.running = true;
                    snap.level = None;
                    snap.exp = None;
                    snap.percent = None;
                    snap.inventory_mesos = None;
                    snap.error = Some(error);
                    snap
                }
            };
            if let Ok(mut slot) = last.lock() {
                *slot = Some(snap.clone());
            }
            let _ = app.emit("preview-snapshot", &snap);
            std::thread::sleep(Duration::from_millis(poll_ms));
        }
    });
    Ok("preview started".into())
}

pub fn preview_stop(shared: &PreviewShared) -> String {
    shared.running.store(false, Ordering::SeqCst);
    if let Ok(mut slot) = shared.last.lock() {
        *slot = None;
    }
    "preview stopped".into()
}

pub fn preview_status(shared: &PreviewShared) -> PreviewSnapshot {
    let mut snap = shared
        .last
        .lock()
        .ok()
        .and_then(|slot| slot.clone())
        .unwrap_or_else(|| PreviewSnapshot::idle(None));
    snap.running = shared.running.load(Ordering::SeqCst);
    snap
}

// ------------------------------------------------------------ diagnostics

/// Rolling reader diagnostics (Dec 31, 2026 rework): one JSON
/// line per noteworthy read event (scan results, status
/// changes, periodic poll summaries with the last raw EXP text
/// and rejection reasons) in the app data `logs/` folder,
/// rotated at ~512 KB with one backup. Local-only, small, and
/// written on a best-effort basis: a failed write never breaks
/// a poll. This is what the next reader failure gets
/// diagnosed from; before it, the app data folder held no
/// logs at all.
pub fn reader_log(app: &tauri::AppHandle, event: serde_json::Value) {
    use tauri::Manager;
    let Ok(dir) = app.path().app_data_dir().map(|d| d.join("logs")) else {
        return;
    };
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let path = dir.join("reader-diagnostics.jsonl");
    if let Ok(meta) = std::fs::metadata(&path) {
        if meta.len() > 512_000 {
            let _ = std::fs::rename(&path, dir.join("reader-diagnostics.1.jsonl"));
        }
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        use std::io::Write;
        let _ = writeln!(file, "{event}");
    }
}

/// Write the engine's latest crops + a debug.json summary to
/// `logs/live-debug/` (shared by the Debug snapshot command
/// and the worker's automatic capture on a read-failure
/// streak, so the failing frames are on disk even when nobody
/// pressed the button).
fn write_debug_dir(
    app: &tauri::AppHandle,
    engine: &LiveEngine,
) -> Result<std::path::PathBuf, String> {
    use tauri::Manager;
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("logs")
        .join("live-debug");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    for (name, crop) in &engine.last_crops {
        let mut pgm = format!("P5\n{} {}\n255\n", crop.width, crop.height).into_bytes();
        for px in crop.rgba.chunks_exact(4) {
            pgm.push(px[0].max(px[1]).max(px[2]));
        }
        let _ = std::fs::write(dir.join(format!("{name}.pgm")), pgm);
    }
    let stats = engine.promoter.stats();
    let summary = serde_json::json!({
        "saved_at": now_seconds(),
        "promoted": engine.promoted,
        "promoter": {
            "looks": stats.looks,
            "agreements": stats.agreements,
            "agreement_rate": stats.agreement_rate,
            "promoted": stats.promoted,
            "disabled": stats.disabled,
        },
        "level": engine.level_detector.current,
        "exp": engine.exp_tracker.last_exp,
        "percent": engine.exp_tracker.last_percent,
        "part_status": engine.part_status.status_text(),
        "raw": engine.last_raw,
    });
    std::fs::write(
        dir.join("debug.json"),
        serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    Ok(dir)
}

// ------------------------------------------------------------ auto scan

#[derive(Serialize)]
pub struct AutoScanResult {
    pub checklist: String,
    pub items: Vec<serde_json::Value>,
    pub discovered_saved: usize,
    pub cleared_manual: Vec<String>,
    /// Character name the scan applied to the config fields,
    /// when identity detection produced one (1.0.2).
    pub identity_applied: Option<String>,
}

/// One Auto scan (v0.9.19 hardening lives in tracker-core):
/// three captures ~150 ms apart for consensus, discovered
/// regions + cleared manual keys persisted to the config, seed
/// applied to the live engine when it is running.
pub fn run_scan(
    app: &tauri::AppHandle,
    state: &Mutex<LiveState>,
) -> Result<AutoScanResult, String> {
    let win = find_game_window().ok_or_else(|| "game window not found".to_string())?;
    let (first_frame, method) = capture_window(&win)?;
    let cfg = config::load(app);
    let data = load_data_files(app)?;
    let manual = regions_map_i32(&cfg["regions"]);
    let relative = regions_map_f64(&cfg["regions_relative"]);
    let discovered = regions_map_f64(&cfg["discovered_regions_relative"]);
    let override_keys: Vec<String> = manual.keys().cloned().collect();
    let effective = resolve_regions(
        &manual,
        &relative,
        Some(win.rect),
        cfg["settings"]["auto_regions"].as_bool().unwrap_or(true),
        &override_keys,
        &discovered,
    );
    let fields = cfg
        .get("fields")
        .cloned()
        .unwrap_or(serde_json::Value::Null);
    let inputs = ScanInputs {
        window: win.rect,
        capture_method: method.to_string(),
        current_level: None,
        last_known_level: cfg["settings"]["last_known_level"]
            .as_i64()
            .map(|v| v as u32),
        effective_regions: effective,
        manual_regions: manual.clone(),
        discovered_relative: discovered.clone(),
        known_maps: &data.known_maps,
        character: fields["character"].as_str().unwrap_or("").to_string(),
        job: fields["job"].as_str().unwrap_or("").to_string(),
    };
    let ocr = TesseractOcr;
    let window = win;
    let mut fresh = move || -> Option<Frame> {
        std::thread::sleep(Duration::from_millis(150));
        capture_window(&window).ok().map(|(frame, _)| frame)
    };
    let mut live = state.lock().unwrap();
    if live.templates.is_none() {
        live.templates = Some(load_templates(app));
    }
    let LiveState {
        engine: engine_slot,
        templates: templates_slot,
        ..
    } = &mut *live;
    let templates = templates_slot.as_mut().unwrap();
    // The scan feeds the engine's own meso tracker when live;
    // otherwise a throwaway tracker (acceptance is not persisted).
    let outcome = match engine_slot.as_mut() {
        Some(engine) => run_auto_scan(
            &inputs,
            &first_frame,
            &mut fresh,
            &ocr,
            templates,
            &data.known_items,
            &mut engine.meso_tracker,
        ),
        None => {
            let mut tracker = tracker_core::pickup::MesoInventoryTracker::default();
            run_auto_scan(
                &inputs,
                &first_frame,
                &mut fresh,
                &ocr,
                templates,
                &data.known_items,
                &mut tracker,
            )
        }
    };
    let mut outcome = outcome;
    // ANCHOR CHECK (Jan 1, 2027): on the new live path, Setup
    // is first an anchor check. The button-cluster anchor is
    // located on the scan's first frame and EXP / level /
    // mesos are read back through the pipeline; when the
    // anchor is found, those read-backs REPLACE the legacy
    // items (same keys), an "anchor" item leads the checklist,
    // and the pipeline's verified EXP seeds the engine in
    // preference to the legacy seed. The legacy scan still
    // runs for identity / map / pickup and for its region
    // persistence, which the fallback reader uses; the new
    // path itself reads no stored regions.
    let anchor_check = tracker_core::cnn::DigitCnn::embedded()
        .ok()
        .map(|cnn| tracker_core::pipeline::anchor_check(&first_frame, &cnn));
    if let Some(check) = &anchor_check {
        let comma = comma_i64;
        let mut merged: Vec<tracker_core::autoscan::ScanItem> = Vec::new();
        if let Some(anchor) = &check.anchor {
            merged.push(tracker_core::autoscan::ScanItem {
                key: "anchor".into(),
                label: "Buttons anchor".into(),
                found: true,
                verified: true,
                value: format!("scale {:.2}", anchor.scale),
                confidence: anchor.score,
                region: None,
                note: format!("button cluster matched {:.0}%", anchor.score * 100.0),
            });
            let (exp_item, level_item, meso_item) = {
                let exp = match &check.exp {
                    Some(read) => tracker_core::autoscan::ScanItem {
                        key: "exp".into(),
                        label: "EXP".into(),
                        found: true,
                        verified: true,
                        value: format!("{} · {:.2}%", comma(read.exp as i64), read.percent),
                        confidence: read.confidence,
                        region: None,
                        note: "read back just now by the new reader".into(),
                    },
                    None => tracker_core::autoscan::ScanItem {
                        key: "exp".into(),
                        label: "EXP".into(),
                        found: false,
                        verified: false,
                        value: String::new(),
                        confidence: 0.0,
                        region: None,
                        note: "not read - is the EXP bar visible?".into(),
                    },
                };
                let level = match check.level {
                    Some(level) => tracker_core::autoscan::ScanItem {
                        key: "level".into(),
                        label: "LV badge".into(),
                        found: true,
                        verified: true,
                        value: format!("Lv {level}"),
                        confidence: check.exp.as_ref().map(|r| r.confidence).unwrap_or(0.0),
                        region: None,
                        note: "from the EXP read".into(),
                    },
                    None => tracker_core::autoscan::ScanItem {
                        key: "level".into(),
                        label: "LV badge".into(),
                        found: check.badge.is_some(),
                        verified: false,
                        value: check.badge.map(|b| format!("Lv {b}")).unwrap_or_default(),
                        confidence: 0.0,
                        region: None,
                        note: if check.badge.is_some() {
                            "badge seen but not verified - level comes from EXP".into()
                        } else {
                            "not read - level comes from EXP".into()
                        },
                    },
                };
                let (m_value, m_found, m_verified, m_note) = match &check.meso {
                    (Some(v), _, _) => (
                        comma(*v),
                        true,
                        true,
                        "read back just now by the new reader".to_string(),
                    ),
                    (None, reason, excluded) => {
                        let note = if *excluded || reason.contains("shop") {
                            "shop or trade window open".to_string()
                        } else if reason.contains("not found") {
                            "inventory not open - open your inventory and run Setup again"
                                .to_string()
                        } else {
                            reason.clone()
                        };
                        (String::new(), false, false, note)
                    }
                };
                let meso = tracker_core::autoscan::ScanItem {
                    key: "meso".into(),
                    label: "Mesos".into(),
                    found: m_found,
                    verified: m_verified,
                    value: m_value,
                    confidence: if m_verified { 1.0 } else { 0.0 },
                    region: None,
                    note: m_note,
                };
                (exp, level, meso)
            };
            merged.push(exp_item);
            merged.push(level_item);
            for item in outcome.items.iter() {
                if item.key == "exp" || item.key == "level" || item.key == "meso" {
                    continue;
                }
                merged.push(item.clone());
            }
            merged.push(meso_item);
            outcome.items = merged;
            // Prefer the pipeline's verified read-back as the
            // engine seed.
            if let (Some(read), Some(level)) = (&check.exp, check.level) {
                outcome.exp_seed = Some(tracker_core::gate::ExpReading {
                    exp: Some(read.exp as i64),
                    percent: Some(read.percent),
                    level: Some(level),
                    raw: read.raw.clone(),
                    confident: true,
                    source: "pipeline".into(),
                    score: read.confidence,
                });
                outcome.exp_sync_level = Some(level);
            }
        }
    }
    reader_log(
        app,
        serde_json::json!({
            "t": now_seconds(),
            "kind": "scan",
            "anchor": anchor_check.as_ref().map(|c| serde_json::json!({
                "found": c.anchor.is_some(),
                "score": c.anchor.map(|a| a.score),
                "scale": c.anchor.map(|a| a.scale),
            })),
            "items": outcome.items.iter().map(|i| serde_json::json!({
                "key": i.key, "found": i.found, "verified": i.verified,
                "value": i.value, "note": i.note,
            })).collect::<Vec<_>>(),
            "exp_seed": outcome.exp_seed.as_ref().map(|r| (r.exp, r.percent)),
        }),
    );
    if outcome.templates_learned > 0 {
        let templates_copy = templates.clone();
        save_templates(app, &templates_copy);
    }
    // Apply the seed to the live engine, Python-style.
    if let Some(engine) = engine_slot.as_mut() {
        if let Some(seed) = &outcome.exp_seed {
            let now = now_seconds();
            engine.exp_tracker.update(seed, Some(now));
            if let Some(level) = outcome.exp_sync_level {
                engine.level_detector.current = Some(level);
                engine.level_detector.last_known = Some(level);
                engine.exp_tracker.level = Some(level);
            }
        }
        if let Some(name) = &outcome.map_observed {
            engine.map_tracker.observe(Some(name), now_seconds(), 0, 0);
        }
    }
    drop(live);
    // Persist discovered regions + cleared manual keys.
    let mut new_cfg = config::load(app);
    let discovered_json: serde_json::Map<String, serde_json::Value> = outcome
        .discovered_relative
        .iter()
        .map(|(k, v)| (k.clone(), serde_json::json!(v)))
        .collect();
    new_cfg["discovered_regions_relative"] = serde_json::Value::Object(discovered_json);
    if !outcome.clear_manual.is_empty() {
        if let Some(regions) = new_cfg["regions"].as_object_mut() {
            for key in &outcome.clear_manual {
                regions.remove(key);
            }
        }
    }
    // Identity (1.0.2): Python's Auto scan writes the detected
    // character name + class into the fields; the port computed
    // `identity_apply` but never applied it, so a fresh user's
    // scan found their character and silently kept nothing.
    if let Some((name, job)) = &outcome.identity_apply {
        if let Some(fields) = new_cfg["fields"].as_object_mut() {
            if let Some(name) = name {
                fields.insert("character".into(), serde_json::json!(name));
            }
            if !job.is_empty() {
                fields.insert("job".into(), serde_json::json!(job));
            }
        }
    }
    config::save(app, &new_cfg)?;
    let items = outcome
        .items
        .iter()
        .map(|item| {
            serde_json::json!({
                "key": item.key,
                "label": item.label,
                "found": item.found,
                "verified": item.verified,
                "value": item.value,
                "confidence": item.confidence,
                "region": item.region,
                "note": item.note,
            })
        })
        .collect();
    Ok(AutoScanResult {
        checklist: auto_scan_checklist_text(&outcome.items),
        items,
        discovered_saved: outcome.discovered_relative.len(),
        cleared_manual: outcome.clear_manual.clone(),
        identity_applied: outcome
            .identity_apply
            .as_ref()
            .and_then(|(name, _)| name.clone()),
    })
}

// ------------------------------------------------------------ debug snapshot

/// The trimmed replacement for Python's View capture panel
/// (PARITY 1.15/8.2): write the engine's last crops + raw texts +
/// status to the app data `logs/` dir for diagnosis.
pub fn debug_snapshot(app: &tauri::AppHandle, state: &Mutex<LiveState>) -> Result<String, String> {
    let live = state.lock().unwrap();
    let engine = live
        .engine
        .as_ref()
        .ok_or_else(|| "live reader has not run yet".to_string())?;
    let dir = write_debug_dir(app, engine)?;
    Ok(dir.to_string_lossy().into_owned())
}
