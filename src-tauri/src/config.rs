//! Hand-owned config file (RESEARCH.md §4): a JSON file mirroring
//! the Python app's config keys 1:1, with the same defaults and the
//! same field-by-field repair rules as Python's `normalize_config`.
//! Stored as `tracker-config.json` in the app data dir (the Tauri
//! equivalent of Python's `data/` beside the exe), so migration is a
//! file copy + key check (Phase 6). Keys for features trimmed from
//! the Tauri UI (goal, potions, hotkeys, compact) still round-trip:
//! the file stays Python-compatible, the UI just never exposes them.

use serde_json::{json, Map, Value};
use std::path::PathBuf;

pub const CONFIG_FILE_NAME: &str = "tracker-config.json";

const STRING_DEFAULTS: &[(&str, &str)] = &[
    ("kill_mode", "Estimated from monster EXP"),
    ("guide_build", "il-standard"),
    ("goal_type", "Off"),
    ("ui_size_mode", "Default"),
    ("compact_shape", "Square"),
];

const BOOL_DEFAULTS: &[(&str, bool)] = &[
    ("auto_meso", false),
    ("auto_detect", true),
    ("level_sound", false),
    ("potion_in_net", false),
    ("auto_regions", true),
    ("hotkeys", true),
    ("reader_shadow", true),
    ("shadow_promoted", false),
    ("guide_open", false),
    ("compact", false),
    ("always_on_top", false),
    ("update_notifications", true),
];

fn clamp_finite(v: f64, lo: f64, hi: f64, fallback: f64) -> f64 {
    if v.is_finite() {
        v.clamp(lo, hi)
    } else {
        fallback
    }
}

fn clean_pair(v: &Value, lo: f64, hi: f64, fallback: [i64; 2]) -> Option<[i64; 2]> {
    let arr = v.as_array()?;
    if arr.len() != 2 {
        return None;
    }
    let num = |x: &Value, fb: f64| -> i64 {
        clamp_finite(x.as_f64().unwrap_or(f64::NAN), lo, hi, fb) as i64
    };
    Some([
        num(&arr[0], fallback[0] as f64),
        num(&arr[1], fallback[1] as f64),
    ])
}

fn clean_regions(raw: &Value) -> Map<String, Value> {
    let mut out = Map::new();
    if let Some(obj) = raw.as_object() {
        for (key, value) in obj {
            if let Some(arr) = value.as_array() {
                if arr.len() == 4 {
                    let frac: Vec<f64> = arr
                        .iter()
                        .map(|v| clamp_finite(v.as_f64().unwrap_or(f64::NAN), -1.0, 2.0, f64::NAN))
                        .collect();
                    // Python also requires positive extent.
                    if frac.iter().all(|n| n.is_finite()) && frac[2] > frac[0] && frac[3] > frac[1]
                    {
                        out.insert(key.clone(), json!(frac));
                    }
                }
            }
        }
    }
    out
}

/// v0.9.19 repair-on-load (Phase 5): known-bad discovered regions
/// saved by older scans (clipped EXP, status-strip meso) are
/// repaired or dropped instead of trusted, via tracker-core's
/// port of Python `repair_discovered_regions`.
fn repair_discovered(map: Map<String, Value>) -> Map<String, Value> {
    let mut typed = std::collections::HashMap::new();
    for (key, value) in &map {
        if let Some(arr) = value.as_array() {
            if arr.len() == 4 {
                let frac: Vec<f64> = arr.iter().filter_map(|v| v.as_f64()).collect();
                if frac.len() == 4 {
                    typed.insert(key.clone(), [frac[0], frac[1], frac[2], frac[3]]);
                }
            }
        }
    }
    let repaired = tracker_core::autoscan::repair_discovered_regions(&typed);
    let mut out = Map::new();
    for (key, frac) in repaired {
        out.insert(key, json!(frac));
    }
    out
}

/// Python `_valid_rect` for remembered EXP-bar spots: finite
/// numbers clamped to +-100k, truncated to ints, positive extent.
fn clean_spots(raw: &Value) -> Map<String, Value> {
    let mut out = Map::new();
    if let Some(obj) = raw.as_object() {
        for (key, value) in obj {
            if let Some(arr) = value.as_array() {
                if arr.len() == 4 {
                    let nums: Vec<Option<f64>> = arr
                        .iter()
                        .map(|v| v.as_f64().filter(|n| n.is_finite()))
                        .collect();
                    if nums.iter().all(|n| n.is_some()) {
                        let rect: Vec<i64> = nums
                            .iter()
                            .map(|n| clamp_finite(n.unwrap(), -100_000.0, 100_000.0, 0.0) as i64)
                            .collect();
                        if rect[2] > rect[0] && rect[3] > rect[1] {
                            out.insert(key.chars().take(40).collect(), json!(rect));
                        }
                    }
                }
            }
        }
    }
    out
}

/// Python `normalize_config`, ported: fill defaults into a saved
/// config without disturbing what is there; corrupt types are
/// coerced or dropped field by field, never an error.
pub fn normalize_config(raw: &Value) -> Value {
    let mut config = match raw {
        Value::Object(map) => map.clone(),
        _ => Map::new(),
    };

    // fields: string map; finite numbers stringify, the rest drops.
    let mut fields = Map::new();
    if let Some(Value::Object(raw_fields)) = config.get("fields") {
        for (k, v) in raw_fields {
            match v {
                Value::String(s) => {
                    fields.insert(k.clone(), Value::String(s.clone()));
                }
                Value::Number(n) if n.as_f64().map(|f| f.is_finite()).unwrap_or(false) => {
                    fields.insert(k.clone(), Value::String(n.to_string()));
                }
                _ => {}
            }
        }
    }
    config.insert("fields".into(), Value::Object(fields));

    let mut settings = match config.get("settings") {
        Some(Value::Object(map)) => map.clone(),
        _ => Map::new(),
    };
    for (key, def) in STRING_DEFAULTS {
        if matches!(settings.get(*key), Some(v) if !v.is_string()) {
            settings.remove(*key);
        }
        settings
            .entry((*key).to_string())
            .or_insert_with(|| Value::String((*def).to_string()));
    }
    // Capture backend (removed Jan 1, 2027): Windows Graphics
    // Capture is the only capture method now, so the old
    // `capture_backend` choice is dropped on load/save instead
    // of persisted. A saved "legacy" value loads harmlessly —
    // it is simply gone, and capture is WGC either way.
    settings.remove("capture_backend");
    for (key, def) in BOOL_DEFAULTS {
        match settings.get(*key) {
            Some(Value::Bool(b)) => {
                settings.insert((*key).into(), Value::Bool(*b));
            }
            Some(Value::Number(n)) => {
                settings.insert((*key).into(), Value::Bool(n.as_i64().unwrap_or(0) != 0));
            }
            Some(_) => {
                settings.insert((*key).into(), Value::Bool(false));
            }
            None => {
                settings.insert((*key).into(), Value::Bool(*def));
            }
        }
    }
    match settings
        .get("window_size")
        .and_then(|v| clean_pair(v, 200.0, 20_000.0, [360, 860]))
    {
        Some(pair) => {
            settings.insert("window_size".into(), json!(pair));
        }
        None => {
            settings.remove("window_size");
        }
    }
    match settings
        .get("window_pos")
        .and_then(|v| clean_pair(v, -20_000.0, 20_000.0, [40, 40]))
    {
        Some(pair) => {
            settings.insert("window_pos".into(), json!(pair));
        }
        None => {
            settings.remove("window_pos");
        }
    }
    for key in [
        "update_dismissed_version",
        "update_notified_version",
        "update_etag",
    ] {
        let s = settings.get(key).and_then(|v| v.as_str()).unwrap_or("");
        settings.insert(key.into(), Value::String(s.chars().take(200).collect()));
    }
    // quest_done: {character (<=40 chars): sorted unique ids (<=60 chars, <=500)}
    let mut quest_done = Map::new();
    if let Some(Value::Object(raw_done)) = settings.get("quest_done") {
        for (char_name, ids) in raw_done {
            if let Some(arr) = ids.as_array() {
                let mut ids: Vec<String> = arr
                    .iter()
                    .filter_map(|i| i.as_str().map(|s| s.chars().take(60).collect()))
                    .collect();
                ids.sort();
                ids.dedup();
                ids.truncate(500);
                quest_done.insert(char_name.chars().take(40).collect(), json!(ids));
            }
        }
    }
    settings.insert("quest_done".into(), Value::Object(quest_done));
    let known = settings
        .get("last_known_level")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    settings.insert(
        "last_known_level".into(),
        json!(if (1..=200).contains(&known) { known } else { 0 }),
    );
    config.insert("settings".into(), Value::Object(settings));

    if !matches!(config.get("regions"), Some(Value::Object(_))) {
        config.insert("regions".into(), Value::Object(Map::new()));
    }
    let spots = config
        .get("remembered_spots")
        .cloned()
        .unwrap_or(Value::Null);
    config.insert(
        "remembered_spots".into(),
        Value::Object(clean_spots(&spots)),
    );
    let rel = config
        .get("regions_relative")
        .cloned()
        .unwrap_or(Value::Null);
    config.insert(
        "regions_relative".into(),
        Value::Object(clean_regions(&rel)),
    );
    let disc = config
        .get("discovered_regions_relative")
        .cloned()
        .unwrap_or(Value::Null);
    config.insert(
        "discovered_regions_relative".into(),
        Value::Object(repair_discovered(clean_regions(&disc))),
    );

    Value::Object(config)
}

fn config_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    use tauri::Manager;
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    Ok(dir.join(CONFIG_FILE_NAME))
}

/// Load + normalize the config file. A missing or corrupt file (or
/// its `.bak`) yields defaults, exactly like Python's load_config.
pub fn load(app: &tauri::AppHandle) -> Value {
    let Ok(path) = config_path(app) else {
        return normalize_config(&Value::Null);
    };
    for candidate in [path.clone(), path.with_extension("json.bak")] {
        if let Ok(text) = std::fs::read_to_string(&candidate) {
            if let Ok(raw) = serde_json::from_str::<Value>(&text) {
                return normalize_config(&raw);
            }
        }
    }
    normalize_config(&Value::Null)
}

/// Normalize then write atomically-ish: keep the previous file as
/// `.bak` (Python's save does the same recovery dance), then replace.
pub fn save(app: &tauri::AppHandle, config: &Value) -> Result<(), String> {
    let path = config_path(app)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let normalized = normalize_config(config);
    let text = serde_json::to_string_pretty(&normalized).map_err(|e| e.to_string())?;
    if path.exists() {
        let _ = std::fs::copy(&path, path.with_extension("json.bak"));
    }
    std::fs::write(&path, text).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_python() {
        let c = normalize_config(&Value::Null);
        let s = &c["settings"];
        assert_eq!(s["kill_mode"], json!("Estimated from monster EXP"));
        assert_eq!(s["guide_build"], json!("il-standard"));
        assert_eq!(s["auto_detect"], json!(true));
        assert_eq!(s["auto_meso"], json!(false));
        assert_eq!(s["update_notifications"], json!(true));
        assert_eq!(s["quest_done"], json!({}));
        assert_eq!(s["last_known_level"], json!(0));
        assert!(c["fields"].as_object().unwrap().is_empty());
        assert!(c["regions_relative"].as_object().unwrap().is_empty());
    }

    #[test]
    fn repair_drops_corrupt_fields_keeps_good_ones() {
        let raw = json!({
            "settings": {
                "guide_build": 42,
                "auto_detect": "yes",
                "window_size": [5000, 900],
                "window_pos": "nowhere",
                "last_known_level": 17,
                "quest_done": {"BadFrog": ["q2", "q1", "q1", 7]},
                "custom_key": "kept"
            },
            "fields": {"exp": 5807, "bad": true},
            "regions_relative": {"exp": [0.1, 0.2, 0.3, 0.4], "bad": [0.1, 0.2]}
        });
        let c = normalize_config(&raw);
        let s = &c["settings"];
        assert_eq!(s["guide_build"], json!("il-standard")); // wrong type -> default
        assert_eq!(s["auto_detect"], json!(false)); // non-bool/number -> false (Python rule)
        assert_eq!(s["window_size"], json!([5000, 900]));
        assert!(s.get("window_pos").is_none());
        assert_eq!(s["last_known_level"], json!(17));
        assert_eq!(s["quest_done"]["BadFrog"], json!(["q1", "q2"]));
        assert_eq!(s["custom_key"], json!("kept")); // unknown keys survive
        assert_eq!(c["fields"]["exp"], json!("5807"));
        assert!(c["fields"].get("bad").is_none());
        assert_eq!(c["regions_relative"]["exp"], json!([0.1, 0.2, 0.3, 0.4]));
        assert!(c["regions_relative"].get("bad").is_none());
    }

    #[test]
    fn discovered_regions_repaired_on_load() {
        // v0.9.19 vectors: a clipped EXP region is widened and a
        // status-strip meso region is dropped (Phase 5 parity).
        let raw = json!({
            "discovered_regions_relative": {
                "exp": [0.523, 0.95, 0.648, 0.985],
                "meso": [0.025, 0.965, 0.142, 0.985],
                "pickup": [0.1, 0.2, 0.3, 0.4],
                "inverted": [0.5, 0.5, 0.4, 0.9]
            },
            "remembered_spots": {"1922x1232": [4214, 1179, 4424, 1215], "bad": [1, 2, 1, 9]}
        });
        let c = normalize_config(&raw);
        let disc = &c["discovered_regions_relative"];
        let exp = disc["exp"].as_array().unwrap();
        assert!(
            (exp[0].as_f64().unwrap() - 0.463).abs() < 0.01,
            "exp widened: {exp:?}"
        );
        assert!(disc.get("meso").is_none(), "strip meso dropped");
        assert_eq!(disc["pickup"], json!([0.1, 0.2, 0.3, 0.4]));
        assert!(
            disc.get("inverted").is_none(),
            "non-positive extent dropped"
        );
        assert_eq!(
            c["remembered_spots"]["1922x1232"],
            json!([4214, 1179, 4424, 1215])
        );
        assert!(c["remembered_spots"].get("bad").is_none());
    }

    #[test]
    fn capture_backend_key_is_dropped_not_persisted() {
        // Jan 1, 2027 removal: WGC is the only capture method.
        // A config saved by an older build (either value) loads
        // without the key, and the defaults never re-create it.
        for saved in ["legacy", "wgc"] {
            let c = normalize_config(&json!({"settings": {"capture_backend": saved}}));
            assert!(
                c["settings"].get("capture_backend").is_none(),
                "saved {saved:?} must not round-trip"
            );
        }
        let c = normalize_config(&Value::Null);
        assert!(c["settings"].get("capture_backend").is_none());
    }

    #[test]
    fn window_size_clamped_like_python() {
        let c = normalize_config(&json!({"settings": {"window_size": [10, 99999]}}));
        assert_eq!(c["settings"]["window_size"], json!([200, 20000]));
    }
}
