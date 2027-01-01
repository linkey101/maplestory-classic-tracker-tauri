//! Tauri shell: window + IPC + shadow worker. Tracker logic lives
//! in tracker-core; capture is PrintWindow with screen-grab
//! fallback (capture.rs), reading is render-and-compare + Tesseract
//! pickup OCR (shadow.rs). Shadow mode only observes: it never
//! feeds the session. Screen-reading only: no HP/MP, no game
//! input, no process memory.

mod capture;
mod config;
mod live;
mod recorder;
mod selfcheck;
mod sessions;
mod shadow;
mod wgc;

use serde::Serialize;
use shadow::ShadowReading;

/// Child processes (Tesseract OCR, `reg query`) must never pop a
/// console window. The app binary is GUI-subsystem (see main.rs), so
/// a console child would be given a fresh console of its own;
/// CREATE_NO_WINDOW suppresses that. No-op off Windows.
#[cfg(windows)]
pub(crate) fn no_window(cmd: &mut std::process::Command) -> &mut std::process::Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW)
}

#[cfg(not(windows))]
pub(crate) fn no_window(cmd: &mut std::process::Command) -> &mut std::process::Command {
    cmd
}
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::Emitter;
use tracker_core::reader::ShadowStats;
use tracker_core::{parse_pickup_line, validate_reading, Pickup, Reading, Session};

#[derive(Serialize)]
struct DataPayload {
    guide: String,
    monsters: String,
}

/// Guide/monster JSON ships inside the frontend bundle (synced from the
/// Python app by scripts/sync-data.mjs); serve it through Rust so the
/// IPC path is exercised from day one.
#[tauri::command]
fn load_data(app: tauri::AppHandle) -> Result<DataPayload, String> {
    use tauri::Manager;
    let base = app.path().resource_dir().map_err(|e| e.to_string())?;
    let read = |name: &str| {
        std::fs::read_to_string(base.join("frontend/data").join(name))
            .map_err(|e| format!("{name}: {e}"))
    };
    Ok(DataPayload {
        guide: read("guide-data.json")?,
        monsters: read("monsters.json")?,
    })
}

/// First-run self-check: WebView2 + Tesseract presence, plain-language
/// problems list. The frontend shows it as a prompt when non-empty.
#[tauri::command]
fn runtime_check() -> selfcheck::RuntimeCheck {
    selfcheck::runtime_check()
}

/// Hand-owned config file (config.rs): load returns the normalized
/// config (Python keys/defaults/repair); save normalizes then writes.
#[tauri::command]
fn config_load(app: tauri::AppHandle) -> serde_json::Value {
    config::load(&app)
}

#[tauri::command]
fn config_save(app: tauri::AppHandle, config: serde_json::Value) -> Result<(), String> {
    config::save(&app, &config)
}

#[tauri::command]
fn validate_reading_cmd(exp: u64, percent: f64) -> Reading {
    validate_reading(exp, percent)
}

#[tauri::command]
fn parse_pickup(line: String) -> Option<Pickup> {
    parse_pickup_line(&line)
}

#[derive(Default)]
struct ShadowState {
    stats: ShadowStats,
    last: Option<ShadowReading>,
}

#[derive(Default)]
struct AppState {
    session: Mutex<Session>,
    shadow: Mutex<ShadowState>,
    shadow_running: Arc<AtomicBool>,
    live: Arc<Mutex<live::LiveState>>,
    live_running: Arc<AtomicBool>,
    /// Preview readings (1.0.6): current EXP / inventory
    /// mesos shown after Setup, before Start. A separate
    /// throwaway engine; never a session.
    preview: live::PreviewShared,
    /// Report of the automatic first-run migration, when one
    /// ran at startup (Setup shows it; see sessions.rs).
    migration: Mutex<Option<tracker_core::migration::MigrationReport>>,
    /// Frame recorder (programme stage 1): the latest recording
    /// session's shared state. The worker thread owns the
    /// Recorder itself; this slot is how the commands observe
    /// and stop it. Kept after a session ends so the status
    /// command can report the final frame count and the reason
    /// the recording stopped.
    recorder: Arc<Mutex<Option<Arc<recorder::RecorderShared>>>>,
}

#[tauri::command]
fn session_read_exp(state: tauri::State<'_, AppState>, exp: u64, percent: f64) -> Reading {
    state.session.lock().unwrap().read_exp(exp, percent)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Start the shadow worker: capture + read every 700 ms (the Python
/// poll rate), emit `shadow-reading` events, store the latest read
/// for manual comparison. Never mutates the session.
#[tauri::command]
fn shadow_start(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    if state.shadow_running.swap(true, Ordering::SeqCst) {
        return Ok("already running".into());
    }
    let running = state.shadow_running.clone();
    std::thread::spawn(move || {
        use tauri::Manager;
        let mut last_pickup_hash: Option<u64> = None;
        while running.load(Ordering::SeqCst) {
            let known_level = app
                .state::<AppState>()
                .session
                .lock()
                .ok()
                .and_then(|s| s.level);
            let reading = shadow::shadow_look(now_ms(), known_level, &mut last_pickup_hash);
            if let Ok(mut shadow) = app.state::<AppState>().shadow.lock() {
                shadow.last = Some(reading.clone());
            }
            let _ = app.emit("shadow-reading", &reading);
            std::thread::sleep(Duration::from_millis(700));
        }
    });
    Ok("shadow started".into())
}

#[tauri::command]
fn shadow_stop(state: tauri::State<'_, AppState>) -> String {
    state.shadow_running.store(false, Ordering::SeqCst);
    "shadow stopped".into()
}

#[derive(Serialize)]
struct ShadowStatus {
    running: bool,
    stats: ShadowStats,
    agreement_rate: Option<f64>,
    promotion_ready: bool,
    last: Option<ShadowReading>,
}

#[tauri::command]
fn shadow_status(state: tauri::State<'_, AppState>) -> ShadowStatus {
    let shadow = state.shadow.lock().unwrap();
    ShadowStatus {
        running: state.shadow_running.load(Ordering::SeqCst),
        agreement_rate: shadow.stats.agreement_rate(),
        promotion_ready: shadow.stats.promotion_ready(),
        stats: shadow.stats.clone(),
        last: shadow.last.clone(),
    }
}

/// Score a manual EXP entry against the latest shadow read.
#[tauri::command]
fn shadow_compare_exp(state: tauri::State<'_, AppState>, exp: u64, percent: f64) -> String {
    let mut shadow = state.shadow.lock().unwrap();
    let last_exp = shadow.last.as_ref().and_then(|r| r.exp.clone());
    shadow
        .stats
        .compare_exp(exp, percent, last_exp.as_ref())
        .to_string()
}

/// Score a manual pickup line against the latest shadow pickups.
#[tauri::command]
fn shadow_compare_pickup(state: tauri::State<'_, AppState>, line: String) -> String {
    let Some(manual) = parse_pickup_line(&line) else {
        return "not-a-pickup".into();
    };
    let mut shadow = state.shadow.lock().unwrap();
    let last: Vec<Pickup> = shadow
        .last
        .as_ref()
        .map(|r| r.pickups.clone())
        .unwrap_or_default();
    shadow.stats.compare_pickup(&manual, &last).to_string()
}

// ------------------------------------------------------------ live (Phase 5)

/// Start the live reader: the engine drives the session from
/// validated reads (the render reader drives from the first
/// poll since 1.0.2; no promotion gate). Shadow mode stays
/// available separately.
#[tauri::command]
fn live_start(app: tauri::AppHandle, state: tauri::State<'_, AppState>) -> Result<String, String> {
    // A session and the preview never read at the same time:
    // the session engine takes over the screen (1.0.6).
    live::preview_stop(&state.preview);
    if state.live_running.swap(true, Ordering::SeqCst) {
        return Ok("already running".into());
    }
    let result = live::start(app, state.live.clone(), state.live_running.clone());
    if result.is_err() {
        state.live_running.store(false, Ordering::SeqCst);
    }
    result
}

#[tauri::command]
fn live_stop(app: tauri::AppHandle, state: tauri::State<'_, AppState>) -> String {
    live::stop(&app, &state.live, &state.live_running)
}

#[tauri::command]
fn live_status(state: tauri::State<'_, AppState>) -> live::LiveSnapshot {
    live::status(&state.live, &state.live_running)
}

/// Preview readings (1.0.6): start/stop/status for the
/// post-Setup current-values poller in live.rs.
#[tauri::command]
fn preview_start(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    if state.live_running.load(Ordering::SeqCst) {
        return Ok("live reader running; preview stands down".into());
    }
    live::preview_start(app, state.preview.clone())
}

#[tauri::command]
fn preview_stop(state: tauri::State<'_, AppState>) -> String {
    live::preview_stop(&state.preview)
}

#[tauri::command]
fn preview_status(state: tauri::State<'_, AppState>) -> live::PreviewSnapshot {
    live::preview_status(&state.preview)
}

/// Reset the live session (hamburger menu, Phase 6).
#[tauri::command]
fn live_reset(state: tauri::State<'_, AppState>) -> String {
    live::reset_session(&state.live)
}

/// Saved session rows for Training rankings + history
/// (Phase 6).
#[tauri::command]
fn sessions_load(app: tauri::AppHandle) -> Result<Vec<tracker_core::session::SessionRow>, String> {
    sessions::sessions_load(&app)
}

/// Migration from a Python install (read-only import,
/// Phase 6; source search + fresh-config merge, 1.0.2).
#[tauri::command]
fn migrate_python_data_cmd(
    app: tauri::AppHandle,
    source: Option<String>,
    force: Option<bool>,
) -> Result<tracker_core::migration::MigrationReport, String> {
    sessions::migrate_python_data_cmd(&app, source, force)
}

/// The automatic first-run migration's report, when one ran
/// at startup (None for returning users and fresh installs
/// with no Python data anywhere).
#[tauri::command]
fn migration_report(
    state: tauri::State<'_, AppState>,
) -> Option<tracker_core::migration::MigrationReport> {
    state.migration.lock().unwrap().clone()
}

/// Auto scan runs captures + OCR for a few seconds; keep it off
/// the UI thread.
#[tauri::command]
async fn auto_scan(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<live::AutoScanResult, String> {
    let live_state = state.live.clone();
    tauri::async_runtime::spawn_blocking(move || live::run_scan(&app, &live_state))
        .await
        .map_err(|e| e.to_string())?
}

/// Save the live engine's last crops + raw reads for diagnosis
/// (the trimmed View capture replacement, PARITY 1.15/8.2).
#[tauri::command]
fn live_debug_snapshot(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    live::debug_snapshot(&app, &state.live)
}

/// Programme stage 1: the active capture backend ("legacy" |
/// "wgc"). Switching persists to the config file so the A/B choice
/// survives restarts; the default is legacy until WGC has proven
/// itself on BrunoPC.
#[tauri::command]
fn capture_backend_get() -> String {
    capture::capture_backend_name().to_string()
}

/// The parameter is named `backend` because the frontend sends
/// `{ backend }` and Tauri matches invoke arguments by name —
/// in v1.0.10 this parameter was called `name`, the wrapper
/// rejected every call before the body ran, and the switch
/// silently never applied (the Settings select showed the new
/// backend while the shell stayed on legacy, which is also why
/// a recording made with "WGC" selected landed in a `-legacy`
/// folder).
#[tauri::command]
fn capture_backend_set(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    backend: String,
) -> Result<String, String> {
    let backend = capture::backend_from_name(&backend);
    capture::set_capture_backend(backend);
    let applied = capture::capture_backend_name();
    // A recording pins the backend it started with; note a
    // mid-recording switch in the diagnostics log so the
    // recording's backend and the live backend are never
    // confused for each other after the fact.
    if let Some(shared) = recorder_slot(&state) {
        if shared.is_active() && shared.backend != applied {
            live::reader_log(
                &app,
                serde_json::json!({
                    "kind": "capture_backend_changed",
                    "recording_backend": shared.backend,
                    "live_backend": applied,
                    "note": "recording keeps the backend it started with",
                    "t": now_ms() as f64 / 1000.0,
                }),
            );
        }
    }
    let mut cfg = config::load(&app);
    cfg["settings"]["capture_backend"] = serde_json::json!(applied);
    config::save(&app, &cfg)?;
    Ok(applied.to_string())
}

/// Poison-tolerant access to the recorder slot: a panicked
/// worker must never wedge the status/stop commands.
fn recorder_slot(state: &tauri::State<'_, AppState>) -> Option<Arc<recorder::RecorderShared>> {
    state
        .recorder
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// Start the frame recorder: a worker that captures the game
/// window at ~5 fps with the backend selected at this moment —
/// pinned for the whole session — and writes full frames + a
/// JSONL index into `recordings/` in the app data dir, for
/// corpus collection (programme stages 1-2). Recording is
/// capture-only, exactly like the tracker itself. The session
/// loop lives in recorder::run_session: every way it can end
/// (user stop, frame limit, disk guard, persistent capture or
/// write failure, panic) finalizes the shared status with the
/// real stop reason and writes recorder_start / recorder_stop
/// entries to the reader diagnostics log. All three recorder
/// commands return the one RecorderStatus shape the frontend
/// renders.
#[tauri::command]
fn recorder_start(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<recorder::RecorderStatus, String> {
    use tauri::Manager;
    if let Some(shared) = recorder_slot(&state) {
        if shared.is_active() {
            return Err("recorder already running".into());
        }
    }
    let win = capture::find_game_window().ok_or_else(|| "game window not found".to_string())?;
    let base = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let backend = capture::capture_backend();
    let rec = recorder::Recorder::start(&base, capture::backend_name(backend), &win.title)?;
    let shared = Arc::new(recorder::RecorderShared::new(
        rec.session_id(),
        rec.dir(),
        capture::backend_name(backend),
    ));
    *state.recorder.lock().unwrap_or_else(|e| e.into_inner()) = Some(shared.clone());
    let worker_shared = shared.clone();
    std::thread::spawn(move || {
        let log_app = app.clone();
        recorder::run_session(
            rec,
            worker_shared,
            recorder::RunLimits::default(),
            move || match capture::find_game_window() {
                None => recorder::CaptureStep::NoWindow,
                Some(win) => match capture::capture_window_as(&win, backend) {
                    Ok((frame, source)) => recorder::CaptureStep::Frame(frame, source.to_string()),
                    Err(e) => recorder::CaptureStep::Failed(e),
                },
            },
            move |event| live::reader_log(&log_app, event.clone()),
        );
    });
    Ok(shared.snapshot())
}

#[tauri::command]
fn recorder_stop(state: tauri::State<'_, AppState>) -> recorder::RecorderStatus {
    let Some(shared) = recorder_slot(&state) else {
        let mut status = recorder::RecorderStatus::idle();
        status.stop_reason = Some("recorder was not running".into());
        return status;
    };
    shared.request_stop();
    // The worker finalizes within a frame or two (flush the
    // index, store the final count and stop reason, write the
    // diagnostics entry); wait briefly so the status returned
    // here is the final one the Settings note renders.
    let deadline = std::time::Instant::now() + Duration::from_millis(3000);
    while shared.is_active() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    shared.snapshot()
}

#[tauri::command]
fn recorder_status(state: tauri::State<'_, AppState>) -> recorder::RecorderStatus {
    match recorder_slot(&state) {
        Some(shared) => shared.snapshot(),
        None => recorder::RecorderStatus::idle(),
    }
}

pub fn run() {
    tauri::Builder::default()
        // Process plugin backs the updater's restart-to-finish
        // (plugin:process|restart); the updater itself is built in
        // setup, the documented desktop pattern, so its endpoint +
        // pubkey come from tauri.conf.json `plugins.updater`.
        .plugin(tauri_plugin_process::init())
        .setup(|app| {
            use tauri::Manager;
            #[cfg(desktop)]
            {
                app.handle()
                    .plugin(tauri_plugin_updater::Builder::new().build())?;
            }
            // Automatic first-run migration (1.0.2): a fresh
            // app config + a findable Python data folder means
            // the import runs before the first config load, so
            // the character, quest check-offs, templates and
            // session history are simply there. The report is
            // kept for the Setup panel to show.
            if let Some(report) = sessions::run_first_run_migration(app.handle()) {
                if let Ok(mut slot) = app.state::<AppState>().migration.lock() {
                    *slot = Some(report);
                }
            }
            // Programme stage 1: apply the persisted capture
            // backend (defaults to legacy; WGC is opt-in until it
            // has proven itself on BrunoPC).
            let cfg = config::load(app.handle());
            if let Some(name) = cfg["settings"]["capture_backend"].as_str() {
                capture::set_capture_backend(capture::backend_from_name(name));
            }
            Ok(())
        })
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            load_data,
            validate_reading_cmd,
            session_read_exp,
            parse_pickup,
            shadow_start,
            shadow_stop,
            shadow_status,
            shadow_compare_exp,
            shadow_compare_pickup,
            live_start,
            live_stop,
            live_status,
            preview_start,
            preview_stop,
            preview_status,
            live_reset,
            sessions_load,
            migrate_python_data_cmd,
            migration_report,
            auto_scan,
            live_debug_snapshot,
            capture_backend_get,
            capture_backend_set,
            recorder_start,
            recorder_stop,
            recorder_status,
            runtime_check,
            config_load,
            config_save
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
