//! First-run migration from the Python install (Phase 6,
//! reworked in 1.0.2).
//!
//! Reads the Python data folder READ-ONLY (config, sessions,
//! quest check-offs live inside the config, digit templates)
//! and merges it into the Tauri app-data folder:
//!
//! - config lands in the file the Tauri app actually loads
//!   (`tracker-config.json`, APP_CONFIG_NAME). The Phase 6
//!   original wrote it under the Python file name
//!   (`auto-tracker-config.json`), which the app never reads —
//!   the Dec 30, 2026 "migration did not import" bug. When the
//!   app config is still fresh (no character fields, no quest
//!   check-offs, no known level) the Python fields, quest
//!   check-offs, known level and region maps are imported into
//!   it; a config the user has already made their own is never
//!   clobbered (unless `force` is set);
//! - sessions merge by (session_id, saved_at) so a re-run
//!   never duplicates a row;
//! - templates merge by exact grid identity, LOSSLESS: the
//!   raw JSON maps are unioned per digit rather than passing
//!   through the template store (whose load caps each digit
//!   at 16 templates and whose save would drop the rest).
//!   The union keeps, per distinct grid, the larger of the
//!   two copy counts, so no source copy is ever dropped and
//!   re-runs add nothing.
//!
//! The report is computed from the TARGET side after the
//! merge, so `verified` means the migrated data itself checks
//! out. The source folder is never written to; the parity
//! test hashes it before and after to prove that.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::session::{parse_session_rows, spot_rankings, write_session_csv, SessionRow, SpotRanking};

/// File name inside the PYTHON data folder.
pub const CONFIG_NAME: &str = "auto-tracker-config.json";
/// File name the TAURI app loads its config from (the shell's
/// config.rs CONFIG_FILE_NAME; the two must stay equal).
pub const APP_CONFIG_NAME: &str = "tracker-config.json";
pub const SESSIONS_NAME: &str = "sessions-auto.csv";
pub const TEMPLATES_NAME: &str = "digit-templates.json";

#[derive(Debug, Clone, Default, Serialize)]
pub struct ConfigSummary {
    pub character: String,
    pub class_name: String,
    pub level: i64,
    pub last_known_level: i64,
    pub quest_done_total: usize,
    /// (character, done-count) pairs from settings.quest_done.
    pub quest_done: Vec<(String, usize)>,
    /// Keys of the manual `regions` map (hand-set regions).
    pub manual_regions: Vec<String>,
    pub region_count: usize,
    pub poll_ms: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct SessionsSummary {
    pub rows: usize,
    pub session_ids: usize,
    pub total_exp_gained: i64,
    pub top_spot: Option<SpotRanking>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct TemplatesSummary {
    pub total: usize,
    /// (digit, template count) pairs, digit order.
    pub digits: Vec<(String, usize)>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct MigrationReport {
    pub source_dir: String,
    pub target_dir: String,
    pub config_found: bool,
    pub sessions_found: bool,
    pub templates_found: bool,
    pub config: ConfigSummary,
    pub sessions: SessionsSummary,
    pub templates: TemplatesSummary,
    pub imported_session_rows: usize,
    pub imported_templates: usize,
    /// True when the Python config's fields/quest data were
    /// imported into the app's own config file (verbatim copy
    /// onto a missing file, or a merge into a still-fresh one).
    pub config_imported: bool,
    /// Parts skipped (with reasons), e.g. a config copy on a
    /// merge-only re-run.
    pub skipped: Vec<String>,
    pub verified: bool,
    pub verify_notes: Vec<String>,
}

fn summarize_config(text: &str) -> ConfigSummary {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return ConfigSummary::default();
    };
    let fields = value.get("fields").cloned().unwrap_or(serde_json::Value::Null);
    let settings = value.get("settings").cloned().unwrap_or(serde_json::Value::Null);
    let text_of = |v: &serde_json::Value, key: &str| {
        v.get(key).and_then(|x| x.as_str()).unwrap_or("").to_string()
    };
    let num_of = |v: &serde_json::Value, key: &str| {
        v.get(key)
            .and_then(|x| x.as_str().and_then(|s| s.parse::<i64>().ok()).or_else(|| x.as_i64()))
            .unwrap_or(0)
    };
    let mut quest_done: Vec<(String, usize)> = settings
        .get("quest_done")
        .and_then(|q| q.as_object())
        .map(|per_char| {
            per_char
                .iter()
                .map(|(name, v)| {
                    (name.clone(), v.as_array().map(|a| a.len()).unwrap_or(0))
                })
                .collect()
        })
        .unwrap_or_default();
    quest_done.sort();
    let quest_done_total = quest_done.iter().map(|(_, n)| n).sum();
    // Python keeps hand-drawn regions as relative entries;
    // `regions` itself holds resolved absolutes for every
    // region including auto-discovered ones.
    let manual_regions: Vec<String> = value
        .get("regions_relative")
        .and_then(|r| r.as_object())
        .map(|o| {
            let mut keys: Vec<String> = o.keys().cloned().collect();
            keys.sort();
            keys
        })
        .unwrap_or_default();
    let region_count = ["regions", "regions_relative", "discovered_regions_relative"]
        .iter()
        .filter_map(|k| value.get(k).and_then(|r| r.as_object()).map(|o| o.len()))
        .sum();
    ConfigSummary {
        character: text_of(&fields, "character"),
        class_name: text_of(&fields, "job"),
        level: num_of(&fields, "level"),
        last_known_level: num_of(&settings, "last_known_level"),
        quest_done_total,
        quest_done,
        manual_regions,
        region_count,
        poll_ms: num_of(&fields, "poll_ms"),
    }
}

fn summarize_sessions(rows: &[SessionRow]) -> SessionsSummary {
    let mut ids = std::collections::BTreeSet::new();
    let mut total: i64 = 0;
    for row in rows {
        let sid = row.get("session_id");
        if !sid.is_empty() {
            ids.insert(sid.to_string());
        }
        total += row.get("exp_gained").parse::<f64>().unwrap_or(0.0) as i64;
    }
    SessionsSummary {
        rows: rows.len(),
        session_ids: ids.len(),
        total_exp_gained: total,
        top_spot: spot_rankings(rows, 1).into_iter().next(),
    }
}

/// The on-disk shape is `{"templates": {digit: [grids]}}`
/// (see tracker-core::templates).
fn templates_map_of(text: &str) -> serde_json::Map<String, serde_json::Value> {
    serde_json::from_str::<serde_json::Value>(text)
        .ok()
        .and_then(|v| v.get("templates").and_then(|t| t.as_object()).cloned())
        .unwrap_or_default()
}

/// Raw per-digit template counts straight from the JSON text
/// (no load caps applied): the file's true contents.
fn summarize_templates_raw(text: &str) -> TemplatesSummary {
    let mut per_digit: BTreeMap<String, usize> = BTreeMap::new();
    {
        let obj = templates_map_of(text);
        {
            let obj = &obj;
            for (digit, grids) in obj {
                if let Some(list) = grids.as_array() {
                    if !list.is_empty() {
                        *per_digit.entry(digit.clone()).or_default() += list.len();
                    }
                }
            }
        }
    }
    TemplatesSummary {
        total: per_digit.values().sum(),
        digits: per_digit.into_iter().collect(),
    }
}

/// Union two raw template files per digit, LOSSLESSLY: for
/// each distinct grid the result keeps the LARGER of the two
/// copy counts (a max-multiplicity union). The Phase 6
/// original kept one copy of each grid, which silently
/// dropped 18 duplicate entries from Bruno's real file on the
/// merge path (the verbatim-copy path masked it in tests);
/// duplicates in the source are preserved, target-only grids
/// are preserved, and a re-run adds nothing (idempotent).
/// Returns the merged text.
fn merge_templates_raw(existing: &str, incoming: &str) -> String {
    let mut merged = templates_map_of(existing);
    let incoming_map = templates_map_of(incoming);
    for (digit, grids) in incoming_map {
        let entry = merged
            .entry(digit)
            .or_insert_with(|| serde_json::Value::Array(Vec::new()));
        if let (serde_json::Value::Array(have), serde_json::Value::Array(add)) =
            (&mut *entry, &grids)
        {
            // Occurrence counts in the target so far, and how
            // many of each grid the incoming side has presented
            // up to now; append only past the target's count.
            let mut counts: Vec<(serde_json::Value, usize)> = Vec::new();
            for grid in have.iter() {
                match counts.iter_mut().find(|(g, _)| g == grid) {
                    Some((_, n)) => *n += 1,
                    None => counts.push((grid.clone(), 1)),
                }
            }
            let mut presented: Vec<(serde_json::Value, usize)> = Vec::new();
            for grid in add {
                let seen = match presented.iter_mut().find(|(g, _)| g == grid) {
                    Some((_, n)) => {
                        *n += 1;
                        *n
                    }
                    None => {
                        presented.push((grid.clone(), 1));
                        1
                    }
                };
                let have_n = counts
                    .iter()
                    .find(|(g, _)| g == grid)
                    .map(|(_, n)| *n)
                    .unwrap_or(0);
                if seen > have_n {
                    have.push(grid.clone());
                }
            }
        }
    }
    serde_json::json!({ "templates": merged }).to_string()
}

fn templates_added(existing: &str, incoming: &str) -> usize {
    let before = summarize_templates_raw(existing).total;
    summarize_templates_raw(&merge_templates_raw(existing, incoming)).total - before
}

fn read_source(source_dir: &Path, name: &str) -> Option<String> {
    std::fs::read_to_string(source_dir.join(name)).ok()
}

/// A Tauri config counts as FRESH when the user has not made
/// it their own yet: no character/class fields, no quest
/// check-offs, no known level. Only a fresh config receives
/// the Python config import; anything else is left alone.
fn config_is_fresh(text: &str) -> bool {
    let summary = summarize_config(text);
    summary.character.is_empty()
        && summary.class_name.is_empty()
        && summary.quest_done_total == 0
        && summary.last_known_level == 0
}

/// Merge the Python config into a still-fresh app config:
/// fields wholesale (character, class, poll, monster, ...),
/// quest check-offs and the known level into settings, and
/// the region/spot maps wherever the app side is still empty.
/// Everything else in the app config (its own defaults and
/// any Tauri-side state) survives. Returns the merged text,
/// or None when either side is not a JSON object.
fn merge_config_into_fresh(source_text: &str, target_text: &str) -> Option<String> {
    let source = serde_json::from_str::<serde_json::Value>(source_text).ok()?;
    let mut target = serde_json::from_str::<serde_json::Value>(target_text).ok()?;
    let source_obj = source.as_object()?;
    let target_obj = target.as_object_mut()?;

    if let Some(fields) = source_obj.get("fields") {
        if fields.as_object().map(|o| !o.is_empty()).unwrap_or(false) {
            target_obj.insert("fields".into(), fields.clone());
        }
    }
    let source_settings = source_obj.get("settings").and_then(|s| s.as_object());
    if let Some(source_settings) = source_settings {
        let target_settings = target_obj
            .entry("settings".to_string())
            .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()))
            .as_object_mut()?;
        if let Some(done) = source_settings.get("quest_done") {
            let non_empty = done
                .as_object()
                .map(|o| o.values().any(|v| v.as_array().map(|a| !a.is_empty()).unwrap_or(false)))
                .unwrap_or(false);
            if non_empty {
                target_settings.insert("quest_done".into(), done.clone());
            }
        }
        if let Some(level) = source_settings.get("last_known_level") {
            let known = level.as_i64().unwrap_or(0);
            if (1..=200).contains(&known) {
                target_settings.insert("last_known_level".into(), level.clone());
            }
        }
    }
    for key in ["regions", "regions_relative", "discovered_regions_relative", "remembered_spots"] {
        let target_empty = target_obj
            .get(key)
            .and_then(|v| v.as_object())
            .map(|o| o.is_empty())
            .unwrap_or(true);
        if target_empty {
            if let Some(value) = source_obj.get(key) {
                if value.as_object().map(|o| !o.is_empty()).unwrap_or(false) {
                    target_obj.insert(key.into(), value.clone());
                }
            }
        }
    }
    serde_json::to_string_pretty(&target).ok()
}

/// Where the Python app kept its data, in search order: the
/// data folder beside the Python exe in the Projects folder
/// (the tracker's home since Dec 27, 2026), the Projects
/// folder itself (files beside the exe), then the same two
/// shapes under the user's Downloads (the pre-move home; the
/// old copy there is a backup, so it is searched last).
pub fn candidate_python_data_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![
        PathBuf::from(r"C:\Projects\MapleStory Classic Tracker\data"),
        PathBuf::from(r"C:\Projects\MapleStory Classic Tracker"),
    ];
    if let Ok(profile) = std::env::var("USERPROFILE") {
        if !profile.trim().is_empty() {
            let base = PathBuf::from(profile)
                .join("Downloads")
                .join("MapleStory Classic Tracker");
            dirs.push(base.join("data"));
            dirs.push(base);
        }
    }
    dirs
}

/// First candidate folder that actually holds Python tracker
/// data (any of the three data files). None when no Python
/// install exists — the fresh-user path, which must simply
/// mean "no migration", never an error.
pub fn find_python_data_dir_in(candidates: &[PathBuf]) -> Option<PathBuf> {
    candidates
        .iter()
        .find(|dir| {
            [CONFIG_NAME, SESSIONS_NAME, TEMPLATES_NAME]
                .iter()
                .any(|name| dir.join(name).is_file())
        })
        .cloned()
}

/// find_python_data_dir_in over candidate_python_data_dirs.
pub fn find_python_data_dir() -> Option<PathBuf> {
    find_python_data_dir_in(&candidate_python_data_dirs())
}

/// Run the migration. The source directory is only ever read.
/// The config import lands in the app's own config file
/// (APP_CONFIG_NAME): verbatim when that file does not exist
/// yet or `force` is set, merged when it exists but is still
/// fresh, and skipped when the user has already made it their
/// own. Sessions/templates always merge, which is idempotent.
pub fn migrate_python_data(
    source_dir: &Path,
    target_dir: &Path,
    force: bool,
) -> Result<MigrationReport, String> {
    let mut report = MigrationReport {
        source_dir: source_dir.display().to_string(),
        target_dir: target_dir.display().to_string(),
        ..Default::default()
    };
    if !source_dir.is_dir() {
        report
            .skipped
            .push(format!("source folder not found: {}", source_dir.display()));
        report.verify_notes.push("nothing migrated".into());
        return Ok(report);
    }
    std::fs::create_dir_all(target_dir).map_err(|e| e.to_string())?;

    // Config: into the file the app actually loads (1.0.2 fix:
    // Phase 6 wrote it under the Python name, which the app
    // never reads, so the import silently did nothing).
    if let Some(text) = read_source(source_dir, CONFIG_NAME) {
        report.config_found = true;
        let target_path = target_dir.join(APP_CONFIG_NAME);
        if !target_path.exists() || force {
            std::fs::write(&target_path, &text).map_err(|e| e.to_string())?;
            report.config_imported = true;
        } else {
            let existing = std::fs::read_to_string(&target_path).unwrap_or_default();
            if config_is_fresh(&existing) {
                match merge_config_into_fresh(&text, &existing) {
                    Some(merged) => {
                        std::fs::write(&target_path, merged).map_err(|e| e.to_string())?;
                        report.config_imported = true;
                    }
                    None => {
                        report.skipped.push(
                            "config import skipped: the app config could not be parsed"
                                .into(),
                        );
                    }
                }
            } else {
                report.skipped.push(
                    "config import skipped: the app config already has character data \
                     (not fresh); sessions and templates still merge"
                        .into(),
                );
            }
        }
    }

    // Sessions: merge by (session_id, saved_at).
    if let Some(text) = read_source(source_dir, SESSIONS_NAME) {
        report.sessions_found = true;
        let incoming = parse_session_rows(&text);
        let target_path = target_dir.join(SESSIONS_NAME);
        let mut merged = if target_path.exists() {
            parse_session_rows(&std::fs::read_to_string(&target_path).unwrap_or_default())
        } else {
            Vec::new()
        };
        let known: std::collections::HashSet<(String, String)> = merged
            .iter()
            .map(|r| (r.get("session_id").to_string(), r.get("saved_at").to_string()))
            .collect();
        let mut added = 0usize;
        for row in incoming {
            let key = (row.get("session_id").to_string(), row.get("saved_at").to_string());
            if !known.contains(&key) {
                merged.push(row);
                added += 1;
            }
        }
        report.imported_session_rows = added;
        if added > 0 || !target_path.exists() {
            std::fs::write(&target_path, write_session_csv(&merged)).map_err(|e| e.to_string())?;
        }
    }

    // Templates: lossless raw union per digit.
    if let Some(text) = read_source(source_dir, TEMPLATES_NAME) {
        report.templates_found = true;
        let target_path = target_dir.join(TEMPLATES_NAME);
        if target_path.exists() {
            let existing = std::fs::read_to_string(&target_path).unwrap_or_default();
            report.imported_templates = templates_added(&existing, &text);
            if report.imported_templates > 0 {
                let merged_text = merge_templates_raw(&existing, &text);
                std::fs::write(&target_path, merged_text).map_err(|e| e.to_string())?;
            }
        } else {
            report.imported_templates = summarize_templates_raw(&text).total;
            std::fs::write(&target_path, &text).map_err(|e| e.to_string())?;
        }
    }

    // Verify from the target side: this is what the app will
    // actually load.
    let source_config = summarize_config(&read_source(source_dir, CONFIG_NAME).unwrap_or_default());
    let source_sessions = read_source(source_dir, SESSIONS_NAME)
        .map(|t| summarize_sessions(&parse_session_rows(&t)))
        .unwrap_or_default();
    let source_templates = read_source(source_dir, TEMPLATES_NAME)
        .map(|t| summarize_templates_raw(&t))
        .unwrap_or_default();
    if let Ok(text) = std::fs::read_to_string(target_dir.join(APP_CONFIG_NAME)) {
        report.config = summarize_config(&text);
    }
    if let Ok(text) = std::fs::read_to_string(target_dir.join(SESSIONS_NAME)) {
        report.sessions = summarize_sessions(&parse_session_rows(&text));
    }
    if let Ok(text) = std::fs::read_to_string(target_dir.join(TEMPLATES_NAME)) {
        report.templates = summarize_templates_raw(&text);
    }
    let checks = [
        (
            report.config.character == source_config.character && !report.config.character.is_empty(),
            format!(
                "character {} == {}",
                report.config.character, source_config.character
            ),
        ),
        (
            report.config.quest_done_total == source_config.quest_done_total,
            format!(
                "quest check-offs {} == {}",
                report.config.quest_done_total, source_config.quest_done_total
            ),
        ),
        (
            report.sessions.rows >= source_sessions.rows
                && report.sessions.total_exp_gained >= source_sessions.total_exp_gained,
            format!(
                "session rows {} >= {}, EXP {} >= {}",
                report.sessions.rows,
                source_sessions.rows,
                report.sessions.total_exp_gained,
                source_sessions.total_exp_gained
            ),
        ),
        (
            report.templates.total >= source_templates.total,
            format!(
                "templates {} >= {}",
                report.templates.total, source_templates.total
            ),
        ),
    ];
    report.verified = checks.iter().all(|(ok, _)| *ok);
    report.verify_notes = checks
        .iter()
        .map(|(ok, note)| format!("{}: {note}", if *ok { "ok" } else { "MISMATCH" }))
        .collect();
    Ok(report)
}

/// Bruno's Python data folder (the migration source default).
pub fn default_python_data_dir() -> PathBuf {
    PathBuf::from(r"C:\Projects\MapleStory Classic Tracker\data")
}
