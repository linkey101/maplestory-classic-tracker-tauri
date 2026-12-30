//! Session CSV storage + Python-data migration commands
//! (Phase 6). The CSV lives in the app data dir in the exact
//! Python schema (tracker-core::session), so the Python app
//! can read Tauri-written rows and vice versa — the rollback
//! path stays open until cutover.

use std::path::PathBuf;
use tauri::Manager;
use tracker_core::migration::{default_python_data_dir, migrate_python_data, MigrationReport};
use tracker_core::session::{load_session_rows, session_header_line, session_row_line, SessionRow};

pub fn sessions_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    Ok(dir.join("sessions-auto.csv"))
}

/// All saved session rows (Python `load_session_rows`, with
/// the `.bak` fallback inside tracker-core).
pub fn sessions_load(app: &tauri::AppHandle) -> Result<Vec<SessionRow>, String> {
    let path = sessions_path(&app)?;
    Ok(load_session_rows(&path))
}

/// Append one row, creating the file with its header when
/// new. A pre-map_deltas schema file is rewritten whole
/// (temp + replace, old file kept as `.bak`), mirroring
/// Python save_session's atomic migration.
pub fn append_session_row(app: &tauri::AppHandle, row: &SessionRow) -> Result<(), String> {
    let path = sessions_path(app)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    if path.exists() {
        let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
        let header = text.lines().next().unwrap_or("");
        if !header.contains("map_deltas") {
            let rows = tracker_core::session::parse_session_rows(&text);
            let mut all = rows;
            all.push(row.clone());
            let tmp = path.with_extension("csv.tmp");
            std::fs::write(&tmp, tracker_core::session::write_session_csv(&all))
                .map_err(|e| e.to_string())?;
            let _ = std::fs::copy(&path, path.with_extension("csv.bak"));
            std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
            return Ok(());
        }
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .map_err(|e| e.to_string())?;
        use std::io::Write;
        file.write_all(session_row_line(row).as_bytes())
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    std::fs::write(&path, format!("{}{}", session_header_line(), session_row_line(row)))
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// First-run migration from the Python install (read-only on
/// the source; see tracker-core::migration). `source` defaults
/// to Bruno's Python data folder.
pub fn migrate_python_data_cmd(
    app: &tauri::AppHandle,
    source: Option<String>,
    force: Option<bool>,
) -> Result<MigrationReport, String> {
    let source_dir = source
        .map(PathBuf::from)
        .unwrap_or_else(default_python_data_dir);
    let target_dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    migrate_python_data(&source_dir, &target_dir, force.unwrap_or(false))
}
