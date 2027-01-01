//! Pure logic ported from the Python tracker. Screen-reading only by
//! design: this crate never touches the game process, its memory, or
//! input, and never reads HP/MP. Capture/OCR plug in behind
//! [`CaptureSource`] later (see ARCHITECTURE.md).

pub mod anchor;
pub mod autoscan;
pub mod cnn;
pub mod detector;
pub mod digits;
pub mod exp_tracker;
pub mod feedocr;
pub mod fontglyphs;
pub mod gate;
pub mod levelmath;
pub mod live;
pub mod mesopanel;
pub mod migration;
pub mod ocr_parse;
pub mod pickup;
pub mod pipeline;
#[cfg(feature = "ppocr")]
pub mod ppocr;
pub mod reader;
pub mod session;
pub mod templates;

use serde::Serialize;
use std::collections::BTreeMap;

/// EXP to finish a level, MapleStory Classic curve (same closed form as
/// Python `exp_needed_table`). Cross-checked: Lv13 = 4,200, Lv30 = 95,700.
pub fn exp_needed(level: u32) -> Option<u64> {
    // Table built once; validate_reading scans all 99 levels per call.
    static TABLE: std::sync::OnceLock<[u64; 100]> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut t = [0u64; 100];
        for (lv, slot) in t.iter_mut().enumerate().skip(1) {
            *slot = exp_needed_uncached(lv as u32).unwrap_or(0);
        }
        t
    });
    table.get(level as usize).copied().filter(|&v| v > 0)
}

fn exp_needed_uncached(level: u32) -> Option<u64> {
    match level {
        1..=5 => Some(((level as u64 * level as u64 / 2) + 15) * level as u64),
        6..=50 => {
            let q = level as u64 * level as u64 / 3;
            Some((q + 19) * q)
        }
        51..=99 => {
            let mut needed = exp_needed_uncached(50)?;
            for cur in 51..=level {
                needed = (needed as f64 * if cur >= 90 { 2.1 } else { 1.0548 }) as u64;
            }
            Some(needed)
        }
        _ => None,
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Reading {
    pub accepted: bool,
    pub level: Option<u32>,
    pub required: Option<u64>,
    pub reason: String,
}

/// Validate one EXP + percent pair the way the Python gate does: the
/// implied requirement must match a table level within 1.25x and EXP may
/// never exceed that level's requirement (kills decimal-shift misreads).
pub fn validate_reading(exp: u64, percent: f64) -> Reading {
    let reject = |reason: &str| Reading {
        accepted: false,
        level: None,
        required: None,
        reason: reason.into(),
    };
    if exp == 0 || !(percent > 0.0 && percent <= 100.0) {
        return reject("empty reading");
    }
    let implied = exp as f64 * 100.0 / percent;
    let mut best: Option<(u32, u64, f64)> = None;
    for level in 1..=99 {
        let req = exp_needed(level).unwrap();
        let ratio = (implied / req as f64).max(req as f64 / implied);
        if best.map_or(true, |(_, _, r)| ratio < r) {
            best = Some((level, req, ratio));
        }
    }
    let (level, required, ratio) = best.unwrap();
    if ratio > 1.25 {
        return reject("percent/requirement mismatch");
    }
    if exp > required {
        return reject("EXP over level requirement");
    }
    Reading {
        accepted: true,
        level: Some(level),
        required: Some(required),
        reason: "ok".into(),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Pickup {
    Exp { qty: u64 },
    Meso { qty: u64 },
    Item { name: String, qty: u64 },
}

/// Headline pickup shapes. OCR-garble fuzzy matching is a later port;
/// categories never cross and a colon means chat, never a pickup.
pub fn parse_pickup_line(line: &str) -> Option<Pickup> {
    let raw = line.trim();
    if raw.is_empty() || raw.contains(':') {
        return None;
    }
    let lower = raw.to_lowercase();
    if let Some(pos) = lower.rfind(" earned") {
        let head = raw[..pos].trim();
        let tail = &lower[pos..];
        if tail.contains("(etc)") || tail.contains("(use)") || tail.contains("(equip)")
            || tail.contains("(quest)") || tail.contains("(setup)")
        {
            if let Some(x) = head.rfind(['x', '×']) {
                if let Ok(qty) = head[x + 1..].trim().parse::<u64>() {
                    if (1..=99).contains(&qty) {
                        return Some(Pickup::Item {
                            name: head[..x].trim().into(),
                            qty,
                        });
                    }
                }
            }
            if !lower.contains("mesos") && !lower.contains(" exp") {
                return Some(Pickup::Item { name: head.into(), qty: 1 });
            }
        }
    }
    let has_meso = lower.contains("mesos");
    let has_exp = lower.split(|c: char| !c.is_alphabetic()).any(|t| t == "exp" || t == "experience");
    if has_meso && has_exp {
        return None;
    }
    let start = raw.find("(+")? + 2;
    let end = raw[start..].find(')')? + start;
    let amount: u64 = raw[start..end].replace(',', "").parse().ok()?;
    if amount >= 10_000_000 {
        return None;
    }
    if has_meso {
        Some(Pickup::Meso { qty: amount })
    } else if has_exp {
        Some(Pickup::Exp { qty: amount })
    } else {
        None
    }
}

#[derive(Debug, Default, Serialize)]
pub struct SessionStats {
    pub gained: u64,
    pub exp_per_hour: f64,
    pub mesos: u64,
    pub mesos_per_hour: f64,
    pub kills: Option<u64>,
    pub remaining: Option<u64>,
    pub eta_hours: Option<f64>,
}

#[derive(Debug, Default)]
pub struct Session {
    pub start_exp: Option<u64>,
    pub current_exp: Option<u64>,
    pub level: Option<u32>,
    pub mesos: u64,
    pub pickup_exp: u64,
    pub drops: BTreeMap<String, u64>,
}

impl Session {
    pub fn read_exp(&mut self, exp: u64, percent: f64) -> Reading {
        let r = validate_reading(exp, percent);
        // Decimal-shift misreads imply a far-off level; last proven vetoes.
        if let (Some(known), Some(found)) = (self.level, r.level) {
            if known.abs_diff(found) > 1 {
                return Reading {
                    accepted: false,
                    level: None,
                    required: None,
                    reason: format!("level jump {known} -> {found}"),
                };
            }
        }
        if r.accepted {
            if self.start_exp.is_none() {
                self.start_exp = Some(exp);
            }
            self.current_exp = Some(exp);
            self.level = r.level;
        }
        r
    }
    pub fn add_pickup(&mut self, ev: &Pickup) {
        match ev {
            Pickup::Meso { qty } => self.mesos += qty,
            Pickup::Exp { qty } => self.pickup_exp += qty,
            Pickup::Item { name, qty } => *self.drops.entry(name.clone()).or_default() += qty,
        }
    }
    pub fn stats(&self, active_ms: u64, monster_exp: u64) -> SessionStats {
        let hours = active_ms as f64 / 3_600_000.0;
        let gained = match (self.start_exp, self.current_exp) {
            (Some(a), Some(b)) => b.saturating_sub(a),
            _ => 0,
        };
        let per_hour = |v: u64| if hours > 0.0 { v as f64 / hours } else { 0.0 };
        let remaining = match (self.level.and_then(exp_needed), self.current_exp) {
            (Some(req), Some(cur)) => Some(req.saturating_sub(cur)),
            _ => None,
        };
        let exp_per_hour = per_hour(gained);
        SessionStats {
            gained,
            exp_per_hour,
            mesos: self.mesos,
            mesos_per_hour: per_hour(self.mesos),
            kills: (monster_exp > 0).then(|| gained / monster_exp),
            remaining,
            eta_hours: match remaining {
                Some(r) if exp_per_hour > 0.0 => Some(r as f64 / exp_per_hour),
                _ => None,
            },
        }
    }
}

/// Where screen capture will plug in. Implementations may only read
/// pixels from the game window's surface (PrintWindow on Windows, as
/// v0.9.19 does). No HP/MP regions, no input, no process memory.
pub trait CaptureSource {
    fn capture_window(&mut self) -> Result<Frame, String>;
}

#[derive(Debug, Clone)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// RGBA pixels, row-major.
    pub rgba: Vec<u8>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exp_table_matches_python() {
        assert_eq!(exp_needed(13), Some(4_200));
        assert_eq!(exp_needed(14), Some(5_460));
        assert_eq!(exp_needed(15), Some(7_050));
        assert_eq!(exp_needed(16), Some(8_840));
        assert_eq!(exp_needed(30), Some(95_700));
        assert_eq!(exp_needed(0), None);
        assert_eq!(exp_needed(100), None);
    }

    #[test]
    fn reading_gate() {
        // Live values from the Python app's history.
        let r = validate_reading(2_513, 59.83);
        assert!(r.accepted && r.level == Some(13));
        let r = validate_reading(5_807, 52.60);
        assert!(r.accepted && r.level == Some(17));
        // Decimal-shift misread: 9,141 at 0.84% implies a far-off level,
        // so a session with a proven level must never count it.
        let mut s = Session::default();
        assert!(s.read_exp(5_807, 52.60).accepted);
        assert!(!s.read_exp(9_141, 0.84).accepted);
        assert!(!validate_reading(0, 50.0).accepted);
    }

    #[test]
    fn pickup_lines() {
        assert_eq!(parse_pickup_line("You received EXP (+12)"), Some(Pickup::Exp { qty: 12 }));
        assert_eq!(parse_pickup_line("You have gained mesos (+24)"), Some(Pickup::Meso { qty: 24 }));
        assert_eq!(
            parse_pickup_line("Orange Mushroom Cap x26 earned. (Etc)"),
            Some(Pickup::Item { name: "Orange Mushroom Cap".into(), qty: 26 })
        );
        assert_eq!(
            parse_pickup_line("Red Potion earned. (Use)"),
            Some(Pickup::Item { name: "Red Potion".into(), qty: 1 })
        );
        assert_eq!(parse_pickup_line("BadFrog: selling mesos (+24)"), None); // chat
        assert_eq!(parse_pickup_line("You gained mesos and EXP (+24)"), None); // crossed
    }

    #[test]
    fn session_rates() {
        let mut s = Session::default();
        assert!(s.read_exp(5_807, 52.60).accepted);
        assert!(s.read_exp(6_807, 61.66).accepted);
        s.add_pickup(&Pickup::Meso { qty: 500 });
        let st = s.stats(1_800_000, 26); // 30 active minutes, Green Mushroom
        assert_eq!(st.gained, 1_000);
        assert_eq!(st.exp_per_hour, 2_000.0);
        assert_eq!(st.mesos_per_hour, 1_000.0);
        assert_eq!(st.kills, Some(38));
        assert_eq!(st.remaining, Some(exp_needed(17).unwrap() - 6_807));
    }
}
