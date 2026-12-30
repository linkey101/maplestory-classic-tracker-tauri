//! Session persistence, ported from the Python app:
//! `sessions-auto.csv` (SESSION_FIELDS schema, Python csv
//! module semantics, CRLF rows), `load_session_rows` with the
//! `.bak` fallback, `spot_rankings`, and the `SessionHistory`
//! rate sampler behind the session chart.
//!
//! The CSV schema is a rollback contract: rows written here
//! must stay readable by the Python app (and vice versa), so
//! formatting follows Python's `csv.writer` + `str(float)`
//! exactly (fixture-checked in tests/phase6_parity.rs).

use serde::Serialize;
use std::collections::HashMap;

/// Python `SESSION_FIELDS`, in file order.
pub const SESSION_FIELDS: [&str; 24] = [
    "saved_at", "character", "class", "map", "monster", "kill_mode",
    "active_minutes", "kills", "kills_per_hour", "exp_gained",
    "exp_per_hour", "percent_gained", "mesos_picked_up",
    "mesos_per_hour", "net_per_hour", "inventory_mesos_gained",
    "level_ups", "items", "session_id", "autosave", "party_size",
    "deaths", "death_loss", "map_deltas",
];

/// One CSV row as ordered (field, value) pairs.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SessionRow {
    pub fields: Vec<(String, String)>,
}


impl SessionRow {
    pub fn get(&self, key: &str) -> &str {
        self.fields
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
            .unwrap_or("")
    }

    pub fn set(&mut self, key: &str, value: String) {
        if let Some(slot) = self.fields.iter_mut().find(|(k, _)| k == key) {
            slot.1 = value;
        } else {
            self.fields.push((key.to_string(), value));
        }
    }

    /// In SESSION_FIELDS order (unknown keys appended), the
    /// shape the frontend consumes as Record<string, string>.
    pub fn ordered(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        for field in SESSION_FIELDS {
            out.push((field.to_string(), self.get(field).to_string()));
        }
        for (k, v) in &self.fields {
            if !SESSION_FIELDS.contains(&k.as_str()) {
                out.push((k.clone(), v.clone()));
            }
        }
        out
    }
}

impl Serialize for SessionRow {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(None)?;
        for (k, v) in self.ordered() {
            map.serialize_entry(&k, &v)?;
        }
        map.end()
    }
}

/// Python `csv_safe_cell`: neutralise spreadsheet formula
/// injection in text cells.
pub fn csv_safe_cell(value: &str) -> String {
    if matches!(value.chars().next(), Some('=' | '+' | '-' | '@' | '\t' | '\r')) {
        format!("'{value}")
    } else {
        value.to_string()
    }
}

/// Minimal RFC-4180 reader with Python csv module semantics
/// (quoted fields, "" escapes, CRLF or LF rows, blank lines
/// skipped the way DictReader skips them).
pub fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut field = String::new();
    let mut row: Vec<String> = Vec::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();
    let mut touched = false;
    while let Some(c) = chars.next() {
        touched = true;
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
        } else {
            match c {
                '"' if field.is_empty() => in_quotes = true,
                ',' => {
                    row.push(std::mem::take(&mut field));
                }
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    row.push(std::mem::take(&mut field));
                    rows.push(std::mem::take(&mut row));
                }
                '\n' => {
                    row.push(std::mem::take(&mut field));
                    rows.push(std::mem::take(&mut row));
                }
                _ => field.push(c),
            }
        }
    }
    if touched && (!field.is_empty() || !row.is_empty()) {
        row.push(field);
        rows.push(row);
    }
    rows
}

/// DictReader view: header row maps the columns; rows shorter
/// than the header pad with "", extra cells are dropped (the
/// Python writer path uses extrasaction="ignore" on rewrite).
pub fn parse_session_rows(text: &str) -> Vec<SessionRow> {
    let raw = parse_csv(text);
    let Some((header, body)) = raw.split_first() else {
        return Vec::new();
    };
    body.iter()
        .filter(|cells| !cells.is_empty() && cells.iter().any(|c| !c.is_empty()))
        .map(|cells| {
            let mut row = SessionRow::default();
            for (i, name) in header.iter().enumerate() {
                row.set(name, cells.get(i).cloned().unwrap_or_default());
            }
            row
        })
        .collect()
}

/// Python `csv.writer` cell: quote only when the value carries
/// the delimiter, a quote, or a line break.
fn csv_cell(value: &str) -> String {
    if value.contains(',') || value.contains('"') || value.contains('\n') || value.contains('\r') {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

/// Fields Python's save_session builds as strings: only
/// these go through csv_safe_cell. Numeric cells (including
/// negative inventory gains) pass through untouched, exactly
/// like Python's isinstance(str) check.
const TEXT_FIELDS: [&str; 10] = [
    "saved_at", "character", "class", "map", "monster", "kill_mode",
    "items", "session_id", "party_size", "map_deltas",
];

fn row_cells(row: &SessionRow) -> Vec<String> {
    SESSION_FIELDS
        .iter()
        .map(|f| {
            let value = row.get(f);
            if TEXT_FIELDS.contains(f) {
                csv_cell(&csv_safe_cell(value))
            } else {
                csv_cell(value)
            }
        })
        .collect()
}

/// One full CSV document (header + rows), CRLF-terminated like
/// Python's writer with newline="".
pub fn write_session_csv(rows: &[SessionRow]) -> String {
    let mut out = String::new();
    out.push_str(&SESSION_FIELDS.join(","));
    out.push_str("\r\n");
    for row in rows {
        out.push_str(&row_cells(row).join(","));
        out.push_str("\r\n");
    }
    out
}

/// A single appended row (no header), CRLF-terminated.
pub fn session_row_line(row: &SessionRow) -> String {
    format!("{}\r\n", row_cells(row).join(","))
}

pub fn session_header_line() -> String {
    format!("{}\r\n", SESSION_FIELDS.join(","))
}

/// Python `load_session_rows`: the file, else its `.bak`.
pub fn load_session_rows(path: &std::path::Path) -> Vec<SessionRow> {
    let bak = path.with_extension("csv.bak");
    for candidate in [path.to_path_buf(), bak] {
        if let Ok(text) = std::fs::read_to_string(&candidate) {
            return parse_session_rows(&text);
        }
    }
    Vec::new()
}

/// Python float parsing for row maths: unparseable is 0.
fn finite(value: &str) -> f64 {
    value
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .unwrap_or(0.0)
}

/// Python `per_hour`.
pub fn per_hour(amount: f64, seconds: f64) -> f64 {
    if seconds > 0.0 {
        amount * 3600.0 / seconds
    } else {
        0.0
    }
}

/// Python `round(x, n)` (half-even) for the CSV's 1-2 decimal
/// fields.
fn py_round(value: f64, digits: i32) -> f64 {
    let scale = 10f64.powi(digits);
    (value * scale).round_ties_even() / scale
}

/// Python `str(float)` for the values the CSV carries:
/// integral floats keep one decimal ("7.0"), others use the
/// shortest round-trip form.
pub fn py_float_str(value: f64) -> String {
    if value == value.trunc() && value.abs() < 1e15 {
        format!("{value:.1}")
    } else {
        format!("{value}")
    }
}

fn py_round_str(value: f64, digits: i32) -> String {
    py_float_str(py_round(value, digits))
}

/// Inputs for one saved row (Python `save_session`). Loot and
/// potion-cost come from the config fields exactly as Python
/// reads them; the potion *estimate* is trimmed from Tauri and
/// never enters the net.
#[derive(Debug, Clone, Default)]
pub struct SessionSaveInput {
    pub saved_at: String,
    pub character: String,
    pub class_name: String,
    pub map: String,
    pub monster: String,
    pub kill_mode: String,
    pub active_seconds: f64,
    pub kills: f64,
    pub exp_gained: i64,
    pub percent_gained: f64,
    /// Pickup-feed meso total.
    pub mesos_picked_up: i64,
    /// The meso_source() winner (pickup or inventory).
    pub meso_amount: i64,
    pub loot_value: f64,
    pub potion_cost: f64,
    pub inventory_mesos_gained: i64,
    pub level_ups: u64,
    /// (name, count) in most-common order, Python Counter order.
    pub items: Vec<(String, i64)>,
    pub session_id: String,
    pub autosave: bool,
    pub deaths: u64,
    pub death_loss: i64,
    /// Per-map deltas since the last saved snapshot.
    pub map_deltas: Vec<(String, f64, i64)>, // (map, seconds, exp)
}

/// Build the CSV row exactly as Python's save_session does.
pub fn build_session_row(input: &SessionSaveInput) -> SessionRow {
    let active = input.active_seconds.max(0.0);
    let net = input.meso_amount as f64 + input.loot_value - input.potion_cost;
    let items = input
        .items
        .iter()
        .map(|(name, count)| format!("{name} x{count}"))
        .collect::<Vec<_>>()
        .join("; ");
    let map_deltas = input
        .map_deltas
        .iter()
        .filter(|(_, seconds, exp)| *seconds != 0.0 || *exp != 0)
        .map(|(map, seconds, exp)| format!("{map}:{seconds:.0}s/{exp}exp"))
        .collect::<Vec<_>>()
        .join("; ");
    let values: [(&str, String); 24] = [
        ("saved_at", input.saved_at.clone()),
        ("character", input.character.clone()),
        ("class", input.class_name.clone()),
        ("map", input.map.clone()),
        ("monster", input.monster.clone()),
        ("kill_mode", input.kill_mode.clone()),
        ("active_minutes", py_round_str(active / 60.0, 2)),
        ("kills", py_round_str(input.kills, 1)),
        ("kills_per_hour", py_round_str(per_hour(input.kills, active), 1)),
        ("exp_gained", input.exp_gained.to_string()),
        ("exp_per_hour", py_round_str(per_hour(input.exp_gained as f64, active), 1)),
        ("percent_gained", py_round_str(input.percent_gained, 2)),
        ("mesos_picked_up", input.mesos_picked_up.to_string()),
        ("mesos_per_hour", py_round_str(per_hour(input.meso_amount as f64, active), 1)),
        ("net_per_hour", py_round_str(per_hour(net, active), 1)),
        ("inventory_mesos_gained", input.inventory_mesos_gained.to_string()),
        ("level_ups", input.level_ups.to_string()),
        ("items", items),
        ("session_id", input.session_id.clone()),
        ("autosave", if input.autosave { "1".into() } else { "0".into() }),
        ("party_size", String::new()), // trimmed in Tauri; column kept for schema parity
        ("deaths", input.deaths.to_string()),
        ("death_loss", input.death_loss.to_string()),
        ("map_deltas", map_deltas),
    ];
    let mut row = SessionRow::default();
    for (k, v) in values {
        row.set(k, v);
    }
    row
}

/// Python `meso_source`: which meso total drives mesos/hr.
/// When a known inventory gain diverges from the pickup total
/// by more than 25% the inventory figure wins.
pub fn meso_source(pickup_total: i64, inventory_gained: i64) -> (i64, &'static str) {
    if pickup_total > 0 && inventory_gained > 0 {
        let divergence = (pickup_total - inventory_gained).abs() as f64
            / pickup_total.max(inventory_gained) as f64;
        if divergence > 0.25 {
            return (inventory_gained, "inventory");
        }
        return (pickup_total, "pickup feed");
    }
    if pickup_total > 0 {
        return (pickup_total, "pickup feed");
    }
    if inventory_gained > 0 {
        return (inventory_gained, "inventory");
    }
    (0, "none yet")
}

/// Python `new_session_id`: local timestamp + 8 hex chars.
pub fn new_session_id(epoch_seconds: f64, entropy: u64) -> String {
    let (y, mo, d, h, mi, s) = civil_from_epoch(epoch_seconds);
    // xorshift the entropy into 8 hex chars (uuid4 hex in Python;
    // uniqueness is the only contract).
    let mut x = entropy ^ (epoch_seconds as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mut hex = String::new();
    for _ in 0..8 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        hex.push_str(&format!("{:x}", x & 0xF));
    }
    format!("{y:04}{mo:02}{d:02}{h:02}{mi:02}{s:02}-{hex}")
}

/// Days-from-epoch civil conversion (Howard Hinnant's
/// algorithm), UTC. Python's strftime uses local time; the id
/// only needs to be unique and sortable, and the shell passes
/// local-epoch seconds adjusted by the caller if it cares.
pub fn civil_from_epoch(epoch_seconds: f64) -> (i64, u32, u32, u32, u32, u32) {
    let secs = epoch_seconds.floor() as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (h, mi, s) = ((rem / 3600) as u32, ((rem % 3600) / 60) as u32, (rem % 60) as u32);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d, h, mi, s)
}

/// "%Y-%m-%d %H:%M:%S" from epoch seconds (UTC; see
/// new_session_id's note).
pub fn format_saved_at(epoch_seconds: f64) -> String {
    let (y, mo, d, h, mi, s) = civil_from_epoch(epoch_seconds);
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}")
}

// ------------------------------------------------------------ spot rankings

/// Python `spot_rankings` output row.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SpotRanking {
    pub monster: String,
    pub map: String,
    pub sessions: u64,
    pub minutes: f64,
    pub exp_per_hour: f64,
    pub mesos_per_hour: f64,
}

/// Python `spot_rankings`: rank saved sessions by spot
/// (monster + map), weighted by active minutes. Autosaves
/// share a session_id: only the longest snapshot counts.
pub fn spot_rankings(rows: &[SessionRow], limit: usize) -> Vec<SpotRanking> {
    let mut by_session: Vec<(String, f64, &SessionRow)> = Vec::new();
    let mut plain: Vec<&SessionRow> = Vec::new();
    for row in rows {
        let sid = row.get("session_id").trim().to_string();
        if sid.is_empty() {
            plain.push(row);
            continue;
        }
        let minutes = finite(row.get("active_minutes"));
        if let Some(slot) = by_session.iter_mut().find(|(id, _, _)| *id == sid) {
            if minutes >= slot.1 {
                slot.1 = minutes;
                slot.2 = row;
            }
        } else {
            by_session.push((sid, minutes, row));
        }
    }
    let mut deduped: Vec<&SessionRow> = plain;
    deduped.extend(by_session.iter().map(|(_, _, r)| *r));

    struct Group {
        monster: String,
        map: String,
        minutes: f64,
        exp: f64,
        meso: f64,
        sessions: u64,
    }
    let mut groups: Vec<Group> = Vec::new();
    for row in deduped {
        let minutes = finite(row.get("active_minutes"));
        let exp_hr = finite(row.get("exp_per_hour"));
        let meso_hr = finite(row.get("mesos_per_hour"));
        if minutes < 2.0 {
            continue;
        }
        let monster = {
            let m = row.get("monster").trim();
            if m.is_empty() { "?".to_string() } else { m.to_string() }
        };
        let map_name = row.get("map").trim().to_string();
        if let Some(g) = groups
            .iter_mut()
            .find(|g| g.monster == monster && g.map == map_name)
        {
            g.minutes += minutes;
            g.exp += exp_hr * minutes;
            g.meso += meso_hr * minutes;
            g.sessions += 1;
        } else {
            groups.push(Group {
                monster,
                map: map_name,
                minutes,
                exp: exp_hr * minutes,
                meso: meso_hr * minutes,
                sessions: 1,
            });
        }
    }
    let mut ranked: Vec<SpotRanking> = groups
        .iter()
        .map(|g| SpotRanking {
            monster: g.monster.clone(),
            map: g.map.clone(),
            sessions: g.sessions,
            minutes: g.minutes,
            exp_per_hour: g.exp / g.minutes,
            mesos_per_hour: g.meso / g.minutes,
        })
        .collect();
    ranked.sort_by(|a, b| {
        b.exp_per_hour
            .partial_cmp(&a.exp_per_hour)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    ranked.truncate(limit);
    ranked
}

// ------------------------------------------------------------ session history

/// Python `SessionHistory`: rate samples over active time for
/// the session chart.
#[derive(Debug, Clone)]
pub struct SessionHistory {
    pub samples: Vec<(f64, f64, f64)>, // (active_s, exp_hr, meso_hr)
    pub min_gap: f64,
    pub cap: usize,
}

impl Default for SessionHistory {
    fn default() -> Self {
        SessionHistory { samples: Vec::new(), min_gap: 20.0, cap: 720 }
    }
}

impl SessionHistory {
    pub fn reset(&mut self) {
        self.samples.clear();
    }

    pub fn add(&mut self, active_s: f64, exp_hr: f64, meso_hr: f64, force: bool) -> bool {
        let active_s = if active_s.is_finite() { active_s } else { 0.0 };
        let exp_hr = exp_hr.max(0.0);
        let meso_hr = meso_hr.max(0.0);
        let exp_hr = if exp_hr.is_finite() { exp_hr } else { 0.0 };
        let meso_hr = if meso_hr.is_finite() { meso_hr } else { 0.0 };
        if active_s < 30.0 && !force {
            return false;
        }
        if let Some(last) = self.samples.last() {
            if active_s - last.0 < self.min_gap && !force {
                return false;
            }
        }
        self.samples.push((active_s, exp_hr, meso_hr));
        if self.samples.len() > self.cap {
            let excess = self.samples.len() - self.cap;
            self.samples.drain(..excess);
        }
        true
    }
}

// Keep HashMap referenced for the dedupe table shape used by
// callers that mirror Python dict semantics elsewhere.
#[allow(dead_code)]
type _DictNote = HashMap<String, String>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_round_trip_with_quotes_and_crlf() {
        let mut row = SessionRow::default();
        row.set("saved_at", "2026-12-27 10:15:55".into());
        row.set("items", "Rib x7; Leather x6".into());
        row.set("map", "Somewhere, Comma".into());
        let text = write_session_csv(&[row.clone()]);
        assert!(text.contains("\r\n"));
        let back = parse_session_rows(&text);
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].get("map"), "Somewhere, Comma");
        assert_eq!(back[0].get("items"), "Rib x7; Leather x6");
    }

    #[test]
    fn safe_cell_prefixes_formula() {
        assert_eq!(csv_safe_cell("=SUM(A1)"), "'=SUM(A1)");
        assert_eq!(csv_safe_cell("BadFrog"), "BadFrog");
    }

    #[test]
    fn history_rules_match_python() {
        let mut h = SessionHistory::default();
        assert!(!h.add(10.0, 5000.0, 2000.0, false)); // < 30 s
        assert!(h.add(35.0, 6000.0, 2500.0, false));
        assert!(!h.add(50.0, 6200.0, 2600.0, false)); // gap < 20
        assert!(h.add(80.0, 7000.0, 3000.0, false));
        assert_eq!(h.samples.len(), 2);
    }

    #[test]
    fn py_float_formatting() {
        assert_eq!(py_float_str(7.0), "7.0");
        assert_eq!(py_float_str(19.42), "19.42");
        assert_eq!(py_round_str(1.005, 2), "1.0"); // half-even like Python
        assert_eq!(py_round_str(2856.4, 1), "2856.4");
    }

    #[test]
    fn saved_at_format() {
        // 2026-12-27 10:15:55 UTC
        assert_eq!(format_saved_at(1_798_366_555.0), "2026-12-27 10:15:55");
    }
}
