//! First-run migration from Bruno's Python install (Phase 6).
//!
//! Reads the Python data folder READ-ONLY (config, sessions,
//! quest check-offs live inside the config, digit templates)
//! and copies it into the Tauri app-data folder:
//!
//! - config is copied verbatim (same JSON schema both sides);
//! - sessions merge by (session_id, saved_at) so a re-run
//!   never duplicates a row;
//! - templates merge by exact grid identity, LOSSLESS: the
//!   raw JSON maps are unioned per digit rather than passing
//!   through the template store (whose load caps each digit
//!   at 16 templates and whose save would drop the rest).
//!   Duplicate grids keep one copy.
//!
//! The report is computed from the TARGET side after the
//! merge, so `verified` means the migrated data itself checks
//! out. The source folder is never written to; the parity
//! test hashes it before and after to prove that.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::session::{parse_session_rows, spot_rankings, write_session_csv, SessionRow, SpotRanking};

pub const CONFIG_NAME: &str = "auto-tracker-config.json";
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

/// Union two raw template files per digit, dropping exact
/// duplicate grids. Returns the merged text.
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
            for grid in add {
                if !have.contains(grid) {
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

/// Run the migration. The source directory is only ever read.
/// When the target already holds a config and `force` is
/// false, the config copy is skipped (never clobber the live
/// app's own config) but sessions/templates still merge,
/// which is idempotent.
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

    // Config: verbatim copy (schema shared with Python).
    if let Some(text) = read_source(source_dir, CONFIG_NAME) {
        report.config_found = true;
        let target_path = target_dir.join(CONFIG_NAME);
        if target_path.exists() && !force {
            report
                .skipped
                .push("config copy skipped: target config already exists".into());
        } else {
            std::fs::write(&target_path, &text).map_err(|e| e.to_string())?;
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
    if let Ok(text) = std::fs::read_to_string(target_dir.join(CONFIG_NAME)) {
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
