//! Auto scan (Setup discovery), ported from the Python app's
//! `auto_scan` + the v0.9.19 safety block, with ALL of its
//! hardening:
//! - EXP anchor search over offset bottom-strip candidates with
//!   a widened saved region, verified by re-reading the crop;
//! - 3-capture consensus (~150 ms apart, fresh frames) before a
//!   discovery is saved or manual calibration is cleared;
//! - the status-strip meso veto (`meso_region_acceptable`) and
//!   `repair_discovered_regions` on load;
//! - the poison guard: a consensus pair implying a level far
//!   below the last known level seeds nothing.
//!
//! Party detection is TRIMMED from the Tauri build (PARITY 1.10)
//! and has no section here. Capture and OCR are injected: the
//! shell supplies PrintWindow frames and Tesseract texts; tests
//! supply synthetic frames. Nothing here sends input, reads
//! process memory, or touches HP/MP regions.

use crate::gate::ExpReading;
use crate::levelmath::{
    exp_candidate_score, exp_level_sync_candidate, level_from_exp_percent, percent_rescue,
    py_round, sequence_ratio,
};
use crate::ocr_parse::{parse_exp_text, parse_level_text};
use crate::pickup::{parse_meso_feed_text, parse_pickup_text, KnownItems, MesoInventoryTracker, PickupEvent};
use crate::reader::{
    discovery_regions, find_exp_bar, frame_from, meso_scan, read_exp_render, region_to_relative,
};
use crate::Frame;
use crate::templates::{learn_digit_templates, template_exp_reading, template_level_from_strip, TemplateMap};
use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

// ------------------------------------------------------------ checklist

#[derive(Debug, Clone, PartialEq)]
pub struct ScanItem {
    pub key: String,
    pub label: String,
    pub found: bool,
    /// Proven by the read-back itself (Jan 1, 2027 rework):
    /// EXP by an accepted whole-strip read (digits, bracket
    /// percent and bar fill in agreement), the level only by
    /// the EXP derivation (a badge read alone never verifies),
    /// meso by an actual amount read, pickup by feed-like
    /// lines in the fixed region. `found` without `verified`
    /// means read or located but unproven, and the note says
    /// why.
    pub verified: bool,
    pub value: String,
    pub confidence: f64,
    pub region: Option<[i32; 4]>,
    pub note: String,
}

pub fn auto_scan_item(
    key: &str,
    label: &str,
    found: bool,
    value: &str,
    confidence: f64,
    region: Option<[i32; 4]>,
    note: &str,
) -> ScanItem {
    ScanItem {
        key: key.into(),
        label: label.into(),
        found,
        verified: found,
        value: value.into(),
        confidence: confidence.clamp(0.0, 1.0),
        region,
        note: note.into(),
    }
}

/// Plain-language version of a strip read's rejection reason
/// for the Setup read-back (the strip reasons are written for
/// the diagnostics log; the checklist speaks plainly).
fn plain_strip_reason(reason: &str) -> String {
    if reason.starts_with("bar fill") {
        "EXP bar disagrees with the percent".to_string()
    } else if reason == "EXP bar fill not measurable" {
        "EXP bar not measurable".to_string()
    } else if reason == "EXP and percent do not agree on a level" {
        "EXP and percent do not agree".to_string()
    } else if reason == "percent-only line" {
        "only the percent read".to_string()
    } else if reason == "EXP label not located beside the line" {
        "EXP label not found".to_string()
    } else {
        reason.to_string()
    }
}

pub fn auto_scan_checklist_text(items: &[ScanItem]) -> String {
    items
        .iter()
        .map(|item| {
            let mark = if item.verified {
                "✓"
            } else if item.found {
                "located"
            } else {
                "—"
            };
            let mut text = format!("{mark} {}", item.label);
            if !item.value.is_empty() {
                text += &format!(": {}", item.value);
            }
            if item.found {
                text += &format!(" · {}%", py_round(item.confidence * 100.0));
            }
            if !item.note.is_empty() {
                text += &format!(" · {}", item.note);
            }
            text
        })
        .collect::<Vec<_>>()
        .join("\n")
}

// ------------------------------------------------------------ v0.9.19 safety

/// Repair known-bad discovered regions from older scans (Python
/// `repair_discovered_regions`).
pub fn repair_discovered_regions(
    discovered: &HashMap<String, [f64; 4]>,
) -> HashMap<String, [f64; 4]> {
    let mut out = HashMap::new();
    for (key, rel) in discovered {
        let mut frac = *rel;
        if key == "exp" && frac[2] - frac[0] < 0.16 {
            frac[0] = (frac[0] - 0.06).max(0.0);
        }
        if key == "meso" && (frac[1] + frac[3]) / 2.0 > 0.93 {
            continue;
        }
        // The pickup region is FIXED (reader::pickup_fixed_rect,
        // Dec 31, 2026): no stored discovered pickup region may
        // ever override it, so every stored one is dropped on
        // load, wherever it sits. (The 1.0.7 rule dropped only
        // right-side regions and kept a chat-window one; the
        // chat window turned out to be the wrong feed too.)
        if key == "pickup" {
            continue;
        }
        out.insert(key.clone(), frac);
    }
    out
}

/// True only for a plausible inventory meso box (Python
/// `meso_region_acceptable`): never the bottom status strip.
pub fn meso_region_acceptable(region: [i32; 4], window_rect: [i32; 4]) -> bool {
    let (wx, wy, wx2, wy2) = (
        window_rect[0] as f64,
        window_rect[1] as f64,
        window_rect[2] as f64,
        window_rect[3] as f64,
    );
    let (win_w, win_h) = (wx2 - wx, wy2 - wy);
    if win_w <= 0.0 || win_h <= 0.0 {
        return false;
    }
    let w = region[2] as f64 - region[0] as f64;
    let h = region[3] as f64 - region[1] as f64;
    if w < 40.0 || h < 10.0 {
        return false;
    }
    let centre_y = ((region[1] as f64 + region[3] as f64) / 2.0 - wy) / win_h;
    if centre_y > 0.93 {
        return false;
    }
    if h > 0.06 * win_h {
        return false;
    }
    (2.0..=24.0).contains(&(w / h))
}

fn reading_pair(reading: &ExpReading) -> Option<(i64, f64)> {
    match (reading.exp, reading.percent) {
        (Some(e), Some(p)) => Some((e, p)),
        _ => None,
    }
}

/// 3-capture consensus for an EXP discovery (Python
/// `exp_readings_consensus`).
pub fn exp_readings_consensus(readings: &[Option<ExpReading>], min_reads: usize) -> bool {
    let mut pairs = Vec::new();
    for r in readings {
        match r.as_ref().and_then(reading_pair) {
            Some(p) => pairs.push(p),
            None => return false,
        }
    }
    if pairs.len() < min_reads {
        return false;
    }
    let mut levels = Vec::new();
    for (exp, percent) in &pairs {
        match level_from_exp_percent(*exp, *percent) {
            Some(l) => levels.push(l),
            None => return false,
        }
    }
    if levels.iter().collect::<std::collections::HashSet<_>>().len() != 1 {
        return false;
    }
    let exps: Vec<i64> = pairs.iter().map(|p| p.0).collect();
    let percents: Vec<f64> = pairs.iter().map(|p| p.1).collect();
    if exps.windows(2).any(|w| w[1] < w[0]) {
        return false;
    }
    if percents.windows(2).any(|w| w[1] < w[0] - 0.01) {
        return false;
    }
    if exps[exps.len() - 1] - exps[0] > 200.max((0.02 * exps[0].max(1) as f64) as i64) {
        return false;
    }
    if percents[percents.len() - 1] - percents[0] > 1.0 {
        return false;
    }
    true
}

/// Same meso total across 3 fresh captures (Python
/// `meso_values_consensus`).
pub fn meso_values_consensus(values: &[Option<i64>], min_reads: usize) -> bool {
    if values.len() < min_reads || values.iter().any(|v| v.is_none()) {
        return false;
    }
    values.iter().collect::<std::collections::HashSet<_>>().len() == 1
}

/// Bottom status-strip search windows (Python
/// `exp_anchor_candidates`), widest/centred first.
pub fn exp_anchor_candidates(window_rect: [i32; 4]) -> Vec<[i32; 4]> {
    let (wx, wy, wx2, wy2) = (window_rect[0], window_rect[1], window_rect[2], window_rect[3]);
    let (w, h) = (wx2 - wx, wy2 - wy);
    let strip_h = 48.max(py_round(0.10 * h as f64) as i32);
    let (y1, y2) = (wy2 - strip_h, wy2);
    let _ = wy;
    let spans = [
        (0.16, 0.84),
        (0.28, 0.72),
        (0.36, 0.80),
        (0.08, 0.60),
        (0.44, 0.88),
        (0.0, 1.0),
        (0.20, 0.64),
        (0.52, 0.96),
    ];
    let mut out = Vec::new();
    for (fx1, fx2) in spans {
        let rect = [
            py_round(wx as f64 + fx1 * w as f64) as i32,
            y1,
            py_round(wx as f64 + fx2 * w as f64) as i32,
            y2,
        ];
        if rect[2] - rect[0] >= 120 && !out.contains(&rect) {
            out.push(rect);
        }
    }
    out
}

fn exp_reading_passes_maths(reading: &ExpReading) -> bool {
    let Some((exp, percent)) = reading_pair(reading) else { return false };
    if level_from_exp_percent(exp, percent).is_some() {
        return true;
    }
    exp_candidate_score(Some(exp), Some(percent)) <= 1.03
}

// ------------------------------------------------------------ OCR provider

/// OCR texts for a crop. `psm` is the Tesseract page-segmentation
/// mode the Python app would use; implementations may return
/// several variant texts, best first.
pub trait OcrProvider {
    fn texts(&self, frame: &Frame, psm: u8, max_variants: usize) -> Vec<String>;
}

/// No OCR available (render/template only).
pub struct NoOcr;
impl OcrProvider for NoOcr {
    fn texts(&self, _frame: &Frame, _psm: u8, _max_variants: usize) -> Vec<String> {
        Vec::new()
    }
}

/// Render-and-compare reading wrapped as an ExpReading (Python
/// `render_exp_reading`).
pub fn render_reading(frame: &Frame, level: Option<u32>) -> Option<ExpReading> {
    let needed = level.and_then(crate::exp_needed);
    let result = read_exp_render(frame, needed)?;
    let raw = match (result.exp, result.percent) {
        (Some(e), p) => format!(
            "EXP {} [{}%] (render)",
            crate::levelmath::fmt_int(e as i64),
            format!("{p:.2}")
        ),
        (None, p) => format!("[{p}%] (render)"),
    };
    Some(ExpReading {
        exp: result.exp.map(|v| v as i64),
        percent: Some(result.percent),
        level: None,
        raw,
        confident: true,
        source: "render".into(),
        score: result.score,
    })
}

/// THE one EXP read path (Dec 31, 2026 rework): render
/// reader first, then the template/OCR chain with the
/// percent-authoritative rescue. The Auto scan, the live
/// worker, the idle preview and the debug snapshot all read
/// EXP through this function (the live worker through
/// LiveEngine, which calls it for its fallback chain), so a
/// value one path accepts is the value every path accepts.
/// Returns (reading, templates learned).
pub fn read_exp_unified(
    frame: &Frame,
    templates: &mut TemplateMap,
    level: Option<u32>,
    ocr: &dyn OcrProvider,
) -> (ExpReading, usize) {
    let render = render_reading(frame, level);
    if let Some(r) = &render {
        if r.exp.is_some() {
            return (r.clone(), 0);
        }
    }
    let (fallback, learned) = read_exp_image(frame, templates, level, ocr);
    if fallback.exp.is_some() {
        return (fallback, learned);
    }
    match render {
        Some(r) => (r, learned),
        None => (fallback, learned),
    }
}

fn over_requirement(exp: Option<i64>, level: Option<u32>) -> bool {
    match (exp, level.and_then(crate::exp_needed)) {
        (Some(e), Some(needed)) => e > needed as i64,
        _ => false,
    }
}

fn decimal_shift_fit(exp: i64, percent: Option<f64>, level: Option<u32>) -> Option<i64> {
    let needed = level.and_then(crate::exp_needed)? as i64;
    if exp == 0 {
        return None;
    }
    for shift in [exp / 10, exp / 100] {
        if shift > 0 && shift <= needed && percent.map_or(false, |p| p != 0.0)
            && exp_candidate_score(Some(shift), Some(percent.unwrap())) <= 1.03
        {
            return Some(shift);
        }
    }
    None
}

/// Template, then OCR (Python `read_exp_image`). Returns the
/// reading and how many digit templates were auto-learned.
pub fn read_exp_image(
    frame: &Frame,
    templates: &mut TemplateMap,
    level: Option<u32>,
    ocr: &dyn OcrProvider,
) -> (ExpReading, usize) {
    if let Some(mut templated) = template_exp_reading(frame, templates, level) {
        templated.confident = true;
        templated.source = "template".into();
        return (templated, 0);
    }
    let mut learned = 0usize;
    let mut best = ExpReading { confident: false, source: "ocr".into(), ..Default::default() };
    for text in ocr.texts(frame, 7, usize::MAX) {
        // OCR FALLBACK VETO (Jan 1, 2027): an OCR text may
        // only produce an EXP candidate when it contains a
        // well-formed EXP line (label + digits + bracket
        // percent). Free-text garble from elsewhere on screen
        // ("Pie 42B4/ JOH) PAP 14.65 /7| 4S BBS)") otherwise
        // becomes a percentless "largest number" candidate
        // (4284) that the confirmation flow can accept into
        // live state. Glyph readers (render/template/strip)
        // are not OCR text and are not subject to this veto.
        if !crate::ocr_parse::exp_line_well_formed(&text) {
            continue;
        }
        let mut reading = parse_exp_text(&text);
        // Python's ocr_texts accept filter: psm 7 yields only
        // texts that parse to EXP+percent.
        if reading.exp.is_none() || reading.percent.is_none() {
            continue;
        }
        if over_requirement(reading.exp, level) {
            reading.exp = decimal_shift_fit(reading.exp.unwrap(), reading.percent, level);
        }
        // Percent-authoritative rescue: with a known level, a
        // candidate whose own percent pins the true EXP to a
        // one-digit neighbour (8 read as 3) is corrected, not
        // rejected, and the corrected pair is percent-proven,
        // so it is confident like a render read.
        if let (Some(e), Some(p), Some(lv)) = (reading.exp, reading.percent, level) {
            // percent_rescue returns the candidate unchanged
            // when it is already inside the pinned range, a
            // one-digit neighbour when the percent proves a
            // digit error, and None when neither holds. The
            // loose level gate (1.06) cannot tell 5,133 from
            // 5,138; the pinned range can.
            if let Some(rescued) = percent_rescue(e, p, lv) {
                if rescued != e && level_from_exp_percent(rescued, p) == Some(lv) {
                    reading.exp = Some(rescued);
                    reading.confident = true;
                    reading.source = "ocr+rescue".into();
                }
            }
        }
        if reading.exp.is_some() && reading.percent.is_some() {
            if exp_candidate_score(Some(reading.exp.unwrap()), Some(reading.percent.unwrap())) <= 1.03 {
                let expected = format!(
                    "{}{}",
                    reading.exp.unwrap(),
                    format!("{:.2}", reading.percent.unwrap())
                );
                learned += learn_digit_templates(templates, frame, &expected, 10);
            }
            reading.confident = false;
            reading.source = "ocr".into();
            return (reading, learned);
        }
        if reading.exp.is_some() && best.exp.is_none() {
            best = reading;
        } else if reading.percent.is_some() && best.percent.is_none() {
            best = reading;
        } else if best.raw.is_empty() {
            best = reading;
        }
    }
    if best.exp.is_none() {
        for text in ocr.texts(frame, 6, usize::MAX) {
            // Same veto as the psm 7 loop above: no
            // well-formed EXP line, no candidate — in
            // particular no percentless largest-number read.
            if !crate::ocr_parse::exp_line_well_formed(&text) {
                continue;
            }
            let mut reading = parse_exp_text(&text);
            if reading.exp.is_some() || reading.percent.is_some() {
                reading.confident = false;
                reading.source = "ocr".into();
                return (reading, learned);
            }
        }
    }
    (best, learned)
}

// ------------------------------------------------------------ anchor search

#[derive(Debug, Clone)]
pub struct AnchorHit {
    pub reading: ExpReading,
    pub region: [i32; 4],
    pub confidence: f64,
}

fn crop_abs(frame: &Frame, window: [i32; 4], region: [i32; 4]) -> Option<Frame> {
    let x1 = (region[0] - window[0]).max(0);
    let y1 = (region[1] - window[1]).max(0);
    let x2 = (region[2] - window[0]).min(frame.width as i32);
    let y2 = (region[3] - window[1]).min(frame.height as i32);
    if x2 <= x1 || y2 <= y1 {
        return None;
    }
    Some(frame_from(frame, x1 as usize, y1 as usize, (x2 - x1) as usize, (y2 - y1) as usize))
}

/// Anchor-search a full window capture for the EXP line (Python
/// `find_exp_anchor`).
pub fn find_exp_anchor(
    image: &Frame,
    window_rect: [i32; 4],
    level: Option<u32>,
    templates: &mut TemplateMap,
    ocr: &dyn OcrProvider,
) -> Option<AnchorHit> {
    let (wx, wy, wx2, wy2) = (window_rect[0], window_rect[1], window_rect[2], window_rect[3]);
    let win_w = wx2 - wx;
    let read = |crop_image: &Frame, templates: &mut TemplateMap| -> Option<ExpReading> {
        let (reading, _) = read_exp_unified(crop_image, templates, level, ocr);
        if reading.exp.is_some() || reading.percent.is_some() {
            Some(reading)
        } else {
            None
        }
    };
    for region in exp_anchor_candidates(window_rect) {
        let Some(crop_image) = crop_abs(image, window_rect, region) else { continue };
        let Some(reading) = read(&crop_image, templates) else { continue };
        if !exp_reading_passes_maths(&reading) {
            continue;
        }
        let mut expanded: Option<[i32; 4]> = None;
        if let Some(bbox) = find_exp_bar(&crop_image) {
            let bracket_w = (bbox.2 - bbox.0).max(1);
            let left_margin = (py_round(0.10 * win_w as f64) as i32)
                .max(py_round(1.6 * bracket_w as f64) as i32);
            expanded = Some([
                (region[0] + bbox.0 - left_margin).max(wx),
                (region[1] + bbox.1 - 16).max(wy),
                (region[0] + bbox.2 + 28).min(wx2),
                (region[1] + bbox.3 + 16).min(wy2),
            ]);
        }
        let mut expanded = expanded.unwrap_or([
            (region[0] - py_round(0.06 * win_w as f64) as i32).max(wx),
            region[1],
            region[2],
            region[3],
        ]);
        let min_w = py_round(0.16 * win_w as f64) as i32;
        if expanded[2] - expanded[0] < min_w {
            expanded[0] = (expanded[2] - min_w).max(wx);
        }
        let verify = crop_abs(image, window_rect, expanded).and_then(|c| read(&c, templates));
        let (Some(verify), Some(pair)) = (verify, reading_pair(&reading)) else { continue };
        let Some(vpair) = reading_pair(&verify) else { continue };
        if vpair.0 != pair.0 || (vpair.1 - pair.1).abs() > 0.01
            || !exp_reading_passes_maths(&verify)
        {
            continue;
        }
        let confidence = if verify.source == "render" {
            verify.score.max(0.9)
        } else {
            0.85
        };
        return Some(AnchorHit { reading: verify, region: expanded, confidence });
    }
    None
}

// ------------------------------------------------------------ identity

pub const IDENTITY_CLASSES: &[&str] = &[
    "Beginner", "Warrior", "Fighter", "Page", "Spearman",
    "Magician", "Fire/Poison Wizard", "Ice/Lightning Wizard",
    "Cleric", "Bowman", "Hunter", "Crossbowman",
    "Thief", "Assassin", "Bandit",
];

/// (character, class, confidence) from status-bar OCR text
/// (Python `parse_identity_text`). Only the identity block is
/// ever OCR'd for this; HP/MP numbers sit outside it.
pub fn parse_identity_text(text: &str) -> (Option<String>, Option<String>, f64) {
    static LV_NOISE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::RegexBuilder::new(r"\bL\s*V\.?\s*\d{1,3}\b")
            .case_insensitive(true)
            .build()
            .unwrap()
    });
    static NON_WORD: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"[^A-Za-z0-9_ /-]").unwrap());
    static WS: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"\s+").unwrap());
    static TOKEN_OK: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"^[A-Za-z][A-Za-z0-9_]*$").unwrap());

    let mut lines: Vec<String> = text
        .split('\n')
        .map(|ln| {
            let cleaned = NON_WORD.replace_all(ln, " ");
            WS.replace_all(cleaned.trim(), " ").to_string()
        })
        .filter(|ln| !ln.is_empty())
        .collect();
    lines = lines
        .iter()
        .map(|ln| {
            let stripped = LV_NOISE.replace_all(ln, "");
            stripped.trim_matches(|c| c == ' ' || c == '-' || c == '/').to_string()
        })
        .filter(|ln| !ln.is_empty())
        .collect();
    if lines.is_empty() {
        return (None, None, 0.0);
    }
    let mut best: (Option<String>, Option<String>, f64) = (None, None, 0.0);
    for (index, line) in lines.iter().enumerate() {
        for job in IDENTITY_CLASSES {
            let ratio = sequence_ratio(&line.to_lowercase(), &job.to_lowercase());
            if ratio < 0.72 {
                continue;
            }
            let mut name: Option<String> = None;
            let rest = if line.to_lowercase().starts_with(&job.to_lowercase()) {
                line[job.len()..].trim_matches(|c| c == ' ' || c == '-' || c == '/').to_string()
            } else {
                String::new()
            };
            let mut candidates: Vec<String> = vec![rest];
            candidates.extend(lines.iter().skip(index + 1).take(2).cloned());
            for cand in &candidates {
                let token = cand.split_whitespace().next().unwrap_or("");
                let token = token.trim_matches(|c| c == '_' || c == '-' || c == '/');
                if (2..=20).contains(&token.chars().count())
                    && TOKEN_OK.is_match(token)
                    && !["lv", "level", "exp", "hp", "mp"].contains(&token.to_lowercase().as_str())
                {
                    name = Some(token.to_string());
                    break;
                }
            }
            let mut confidence = 0.55 + 0.35 * ratio;
            if name.is_some() {
                confidence += 0.08;
            }
            if confidence > best.2 {
                best = (name, Some(job.to_string()), confidence.min(0.98));
            }
        }
    }
    if best.1.is_none() {
        return (None, None, 0.0);
    }
    best
}

fn strip_level(text: &str) -> Option<u32> {
    parse_level_text(text, false).filter(|l| *l <= 100)
}

// ------------------------------------------------------------ map names

fn repair_roman_token(token: &str) -> Option<&'static str> {
    let squashed: String = token
        .to_lowercase()
        .chars()
        .map(|c| match c {
            '1' | 'l' | '|' | '!' => 'i',
            _ => c,
        })
        .collect();
    match squashed.as_str() {
        "i" => Some("I"),
        "ii" => Some("II"),
        "iii" => Some("III"),
        "iv" => Some("IV"),
        "v" => Some("V"),
        "vi" => Some("VI"),
        "vii" => Some("VII"),
        "viii" => Some("VIII"),
        "ix" => Some("IX"),
        "x" => Some("X"),
        _ => None,
    }
}

/// Accent folding approximating Python's NFKD + combining-mark
/// strip for Latin text (map names are English; full NFKD is
/// not available in the offline crate set).
fn fold_accents(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            'ý' | 'ÿ' => 'y',
            'ñ' => 'n',
            'ç' => 'c',
            'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' => 'A',
            'È' | 'É' | 'Ê' | 'Ë' => 'E',
            'Ì' | 'Í' | 'Î' | 'Ï' => 'I',
            'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' => 'O',
            'Ù' | 'Ú' | 'Û' | 'Ü' => 'U',
            'Ý' => 'Y',
            'Ñ' => 'N',
            'Ç' => 'C',
            _ => c,
        })
        .collect()
}

/// Python v2_logic `_normalize_name`.
pub fn normalize_map_name(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let folded = fold_accents(text);
    let replaced = folded.replace('：', ":").replace(';', ":");
    let cleaned: String = replaced
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == ':' || c == ' ' {
                c
            } else {
                ' '
            }
        })
        .collect();
    let mut tokens = Vec::new();
    for token in cleaned.split_whitespace() {
        if token == ":" {
            tokens.push(token.to_string());
            continue;
        }
        match repair_roman_token(token) {
            Some(roman) => tokens.push(roman.to_string()),
            None => tokens.push(token.to_lowercase()),
        }
    }
    tokens.join(" ")
}

/// Python v2_logic `_map_part`.
pub fn map_part(normalized: &str) -> String {
    match normalized.split_once(':') {
        Some((_, rest)) => rest.trim().to_string(),
        None => normalized.to_string(),
    }
}

fn edit_distance(a: &[char], b: &[char]) -> usize {
    if a == b {
        return 0;
    }
    if a.is_empty() {
        return b.len();
    }
    if b.is_empty() {
        return a.len();
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            cur.push((prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + (*ca != *cb) as usize));
        }
        prev = cur;
    }
    prev[b.len()]
}

fn edit_distance_banded(a: &[char], b: &[char], max_dist: usize) -> usize {
    let inf = max_dist + 1;
    if a == b {
        return 0;
    }
    let (la, lb) = (a.len(), b.len());
    if la.abs_diff(lb) > max_dist {
        return inf;
    }
    if a.is_empty() {
        return lb;
    }
    if b.is_empty() {
        return la;
    }
    let mut prev: Vec<usize> = (0..=lb).map(|j| if j <= max_dist { j } else { inf }).collect();
    for i in 1..=la {
        let mut cur = vec![inf; lb + 1];
        if i <= max_dist {
            cur[0] = i;
        }
        let lo = (i as i64 - max_dist as i64).max(1) as usize;
        let hi = (i + max_dist).min(lb);
        let mut row_min = inf;
        for j in lo..=hi {
            cur[j] = (prev[j] + 1)
                .min(cur[j - 1] + 1)
                .min(prev[j - 1] + (a[i - 1] != b[j - 1]) as usize);
            row_min = row_min.min(cur[j]);
        }
        if row_min > max_dist && i > max_dist {
            return inf;
        }
        prev = cur;
    }
    prev[lb]
}

fn similarity_at_least(a: &str, b: &str, cutoff: f64) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    let longest = ac.len().max(bc.len());
    if (1.0 - (ac.len() as f64 - bc.len() as f64).abs() / longest as f64) < cutoff {
        return 0.0;
    }
    let max_dist = ((1.0 - cutoff) * longest as f64) as usize;
    let dist = edit_distance_banded(&ac, &bc, max_dist);
    if dist > max_dist {
        return 0.0;
    }
    1.0 - dist as f64 / longest as f64
}

fn input_variants(normalized: &str) -> Vec<String> {
    let mut variants = vec![normalized.to_string()];
    let tokens: Vec<&str> = normalized.split(' ').collect();
    if let Some(last) = tokens.last() {
        // ^([a-z]{3,}?)(i{1,3}|iv|v|1{1,3}|l{1,3})$ — the lazy
        // head quantifier means the shortest head (longest
        // numeral suffix) is tried first.
        let chars: Vec<char> = last.chars().collect();
        for split in 3..chars.len() {
            let suffix: String = chars[split..].iter().collect();
            let is_suffix = ["i", "ii", "iii", "iv", "v", "1", "11", "111", "l", "ll", "lll"]
                .contains(&suffix.as_str());
            if !is_suffix {
                continue;
            }
            let head: String = chars[..split].iter().collect();
            if !head.chars().all(|c| c.is_ascii_lowercase()) {
                continue;
            }
            if let Some(roman) = repair_roman_token(&suffix) {
                let mut parts: Vec<String> =
                    tokens[..tokens.len() - 1].iter().map(|s| s.to_string()).collect();
                parts.push(head);
                parts.push(roman.to_string());
                variants.push(parts.join(" "));
            }
            break;
        }
    }
    variants
}

/// Snap OCR text to a known map name (Python v2_logic
/// `snap_map_name`): (name, score rounded to 4 dp).
pub fn snap_map_name(text: &str, known_names: &[String], threshold: f64) -> (Option<String>, f64) {
    let normalized = normalize_map_name(text);
    if normalized.is_empty() || known_names.is_empty() {
        return (None, 0.0);
    }
    let variants = input_variants(&normalized);
    let variant_parts: Vec<(String, String)> =
        variants.iter().map(|v| (v.clone(), map_part(v))).collect();
    let mut prepared: Vec<(String, String, String)> = Vec::new();
    for known in known_names {
        let known_norm = normalize_map_name(known);
        if !known_norm.is_empty() {
            prepared.push((known.clone(), map_part(&known_norm), known_norm));
        }
    }
    // prepared tuples are (known, known_map, known_norm) to match
    // the Python iteration order below.
    let mut best_name: Option<String> = None;
    let mut best_score = 0.0f64;
    'outer: for (known, known_map, known_norm) in &prepared {
        let cutoff = threshold.max(best_score);
        let mut score = 0.0f64;
        for (variant, variant_map) in &variant_parts {
            for (a, b) in [
                (variant, known_norm),
                (variant_map, known_map),
                (variant, known_map),
                (variant_map, known_norm),
            ] {
                if a == b {
                    score = 1.0;
                    break;
                }
                score = score.max(similarity_at_least(a, b, cutoff));
            }
            if score >= 1.0 {
                break;
            }
        }
        if score > best_score {
            best_name = Some(known.clone());
            best_score = score;
            if best_score >= 1.0 {
                break 'outer;
            }
        }
    }
    let rounded = py_round(best_score * 10000.0) as f64 / 10000.0;
    if best_name.is_none() || best_score < threshold {
        return (None, rounded);
    }
    (best_name, rounded)
}

// ------------------------------------------------------------ per-map sessions

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MapStat {
    pub seconds: f64,
    pub exp: i64,
    pub mesos: i64,
    pub visits: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MapRow {
    pub map: String,
    pub seconds: f64,
    pub exp: i64,
    pub mesos: i64,
    pub visits: u64,
}

#[derive(Debug, Clone)]
pub struct MapObserve {
    pub changed: bool,
    pub previous: Option<String>,
    pub current: Option<String>,
    pub is_town: bool,
}

/// Per-map time/EXP/meso totals (Python v2_logic
/// `MapSessionTracker`; party fields do not exist here).
#[derive(Debug, Default)]
pub struct MapSessionTracker {
    towns: Vec<String>,
    town_keys: std::collections::HashSet<String>,
    pub totals: BTreeMap<String, MapStat>,
    pub current_map: Option<String>,
    last_now: Option<f64>,
}

impl MapSessionTracker {
    pub fn new(towns: &[String]) -> MapSessionTracker {
        let mut tracker = MapSessionTracker { towns: towns.to_vec(), ..Default::default() };
        for town in towns {
            let norm = normalize_map_name(town);
            tracker.town_keys.insert(norm.clone());
            tracker.town_keys.insert(map_part(&norm));
        }
        tracker
    }

    pub fn is_town(&self, map_name: Option<&str>) -> bool {
        let Some(name) = map_name else { return false };
        let norm = normalize_map_name(name);
        self.town_keys.contains(&norm) || self.town_keys.contains(&map_part(&norm))
    }

    pub fn observe(
        &mut self,
        map_name: Option<&str>,
        now: f64,
        exp_delta: i64,
        meso_delta: i64,
    ) -> MapObserve {
        let previous = self.current_map.clone();
        let Some(map_name) = map_name else {
            return MapObserve {
                changed: false,
                previous: previous.clone(),
                current: self.current_map.clone(),
                is_town: self.is_town(self.current_map.as_deref()),
            };
        };
        if let (Some(prev), Some(last)) = (&previous, self.last_now) {
            let elapsed = (now - last).max(0.0);
            self.totals.entry(prev.clone()).or_default().seconds += elapsed;
        }
        let changed = Some(map_name) != previous.as_deref();
        let entry = self.totals.entry(map_name.to_string()).or_default();
        if changed {
            entry.visits += 1;
        }
        entry.exp += exp_delta;
        entry.mesos += meso_delta;
        self.current_map = Some(map_name.to_string());
        self.last_now = Some(now);
        MapObserve {
            changed,
            previous,
            current: Some(map_name.to_string()),
            is_town: self.is_town(Some(map_name)),
        }
    }

    pub fn snapshot(&self) -> Vec<MapRow> {
        self.totals
            .iter()
            .map(|(name, e)| MapRow {
                map: name.clone(),
                seconds: e.seconds,
                exp: e.exp,
                mesos: e.mesos,
                visits: e.visits,
            })
            .collect()
    }

    pub fn deltas_since(&self, previous: &[MapRow]) -> Vec<MapRow> {
        let before: HashMap<&str, &MapRow> =
            previous.iter().map(|r| (r.map.as_str(), r)).collect();
        self.snapshot()
            .iter()
            .map(|row| {
                let old = before.get(row.map.as_str());
                MapRow {
                    map: row.map.clone(),
                    seconds: row.seconds - old.map_or(0.0, |o| o.seconds),
                    exp: row.exp - old.map_or(0, |o| o.exp),
                    mesos: row.mesos - old.map_or(0, |o| o.mesos),
                    visits: row.visits - old.map_or(0, |o| o.visits),
                }
            })
            .collect()
    }

    pub fn total_seconds(&self) -> f64 {
        self.totals.values().map(|e| e.seconds).sum()
    }

    pub fn reset(&mut self) {
        let towns = self.towns.clone();
        *self = MapSessionTracker::new(&towns);
    }
}

// ------------------------------------------------------------ pickup reading

/// Richest parse wins (Python `read_pickup_image`, minus its
/// image-variant machinery, which the OCR provider abstracts).
pub fn read_pickup_image(
    ocr: &dyn OcrProvider,
    frame: &Frame,
    known: &KnownItems,
) -> (Vec<PickupEvent>, String) {
    let mut best_events: Vec<PickupEvent> = Vec::new();
    let mut best_raw = String::new();
    let consider = |texts: Vec<String>,
                    best_events: &mut Vec<PickupEvent>,
                    best_raw: &mut String|
     -> bool {
        for text in texts {
            let events = parse_pickup_text(known, &text);
            if events.len() > best_events.len() {
                *best_events = events;
                *best_raw = text.clone();
            } else if best_events.is_empty() && text.len() > best_raw.len() {
                *best_raw = text.clone();
            }
            let clean: Vec<&PickupEvent> = best_events
                .iter()
                .filter(|e| e.confidence >= 0.9 && e.closed)
                .collect();
            if clean.len() >= 2 {
                return true;
            }
            if clean.len() == 1 && best_events.len() == 1
                && text.lines().filter(|ln| !ln.trim().is_empty()).count() <= 2
            {
                return true;
            }
        }
        false
    };
    if consider(ocr.texts(frame, 6, usize::MAX), &mut best_events, &mut best_raw) {
        return (best_events, best_raw);
    }
    if best_events.is_empty() {
        consider(ocr.texts(frame, 11, usize::MAX), &mut best_events, &mut best_raw);
    }
    (best_events, best_raw)
}

/// Meso-only feed read for the live fallback path (Jan 1,
/// 2027 removal): the same OCR sweep and early-exit shape as
/// read_pickup_image, but only meso lines are parsed out of
/// the text (pickup::parse_meso_feed_text). Item and EXP
/// lines are never extracted, so no per-poll work goes into
/// item-name matching the session no longer tracks; the
/// Setup scan keeps the full read_pickup_image above, where
/// proving the feed exists benefits from every line kind.
pub fn read_meso_feed_image(
    ocr: &dyn OcrProvider,
    frame: &Frame,
) -> (Vec<PickupEvent>, String) {
    let mut best_events: Vec<PickupEvent> = Vec::new();
    let mut best_raw = String::new();
    let consider = |texts: Vec<String>,
                    best_events: &mut Vec<PickupEvent>,
                    best_raw: &mut String|
     -> bool {
        for text in texts {
            let events = parse_meso_feed_text(&text);
            if events.len() > best_events.len() {
                *best_events = events;
                *best_raw = text.clone();
            } else if best_events.is_empty() && text.len() > best_raw.len() {
                *best_raw = text.clone();
            }
            let clean: Vec<&PickupEvent> = best_events
                .iter()
                .filter(|e| e.confidence >= 0.9 && e.closed)
                .collect();
            if clean.len() >= 2 {
                return true;
            }
            if clean.len() == 1 && best_events.len() == 1
                && text.lines().filter(|ln| !ln.trim().is_empty()).count() <= 2
            {
                return true;
            }
        }
        false
    };
    if consider(ocr.texts(frame, 6, usize::MAX), &mut best_events, &mut best_raw) {
        return (best_events, best_raw);
    }
    if best_events.is_empty() {
        consider(ocr.texts(frame, 11, usize::MAX), &mut best_events, &mut best_raw);
    }
    (best_events, best_raw)
}

// ------------------------------------------------------------ the scan itself

pub struct ScanInputs<'a> {
    pub window: [i32; 4],
    pub capture_method: String,
    pub current_level: Option<u32>,
    pub last_known_level: Option<u32>,
    /// Resolved effective regions (predicted + discovered +
    /// manual), absolute rects.
    pub effective_regions: BTreeMap<String, [i32; 4]>,
    /// Raw manual calibration (for the level region and the
    /// pickup/meso presence checks Python makes on self.regions).
    pub manual_regions: HashMap<String, [i32; 4]>,
    pub discovered_relative: HashMap<String, [f64; 4]>,
    pub known_maps: &'a [String],
    pub character: String,
    pub job: String,
}

pub struct ScanOutcome {
    pub items: Vec<ScanItem>,
    pub discovered_relative: HashMap<String, [f64; 4]>,
    /// Manual calibration keys proven by discovery; the caller
    /// clears them (Python clears self.regions for these keys).
    pub clear_manual: Vec<String>,
    /// EXP reading to seed the tracker with, when proven.
    pub exp_seed: Option<ExpReading>,
    /// Level the EXP pair proves, when exp_seed is present.
    pub exp_sync_level: Option<u32>,
    pub identity_apply: Option<(Option<String>, String)>,
    pub map_observed: Option<String>,
    pub meso_accepted: bool,
    pub last_crops: HashMap<String, Frame>,
    pub last_raw: HashMap<String, String>,
    pub templates_learned: usize,
}

/// Run one Setup read-back (Python `TrackerApp.auto_scan`,
/// party section trimmed). Since Jan 1, 2027 the scan reads
/// each field ONCE from `first_frame` and reports what it
/// read: no discovery search, no fresh-frame consensus.
/// `_fresh_frame` is kept in the signature for the shell's
/// call shape; it is never called.
#[allow(clippy::too_many_arguments)]
pub fn run_auto_scan(
    inputs: &ScanInputs,
    first_frame: &Frame,
    _fresh_frame: &mut dyn FnMut() -> Option<Frame>,
    ocr: &dyn OcrProvider,
    templates: &mut TemplateMap,
    known_items: &KnownItems,
    meso_tracker: &mut MesoInventoryTracker,
) -> ScanOutcome {
    let rect = inputs.window;
    let labels: Vec<(&str, &str)> = vec![
        ("exp", "EXP"),
        ("level", "LV badge"),
        ("identity", "Character"),
        ("map", "Map"),
        ("pickup", "Pickup feed"),
        ("meso", "Mesos"),
    ];
    let mut outcome = ScanOutcome {
        items: Vec::new(),
        discovered_relative: inputs.discovered_relative.clone(),
        clear_manual: Vec::new(),
        exp_seed: None,
        exp_sync_level: None,
        identity_apply: None,
        map_observed: None,
        meso_accepted: false,
        last_crops: HashMap::new(),
        last_raw: HashMap::new(),
        templates_learned: 0,
    };
    let mut results: HashMap<&str, ScanItem> = HashMap::new();
    let mut discovered = inputs.discovered_relative.clone();
    let remember = |discovered: &mut HashMap<String, [f64; 4]>, key: &str, region: [i32; 4]| {
        discovered.insert(key.to_string(), region_to_relative(region, rect));
    };
    for key in ["exp_search", "meso_search", "minimap", "identity", "status_search"] {
        if let Some(region) = inputs.effective_regions.get(key) {
            remember(&mut discovered, key, *region);
        }
    }

    // Candidate areas: discovery first, effective regions fill gaps.
    let mut candidates = discovery_regions(rect);
    for (key, region) in &inputs.effective_regions {
        candidates.entry(key.clone()).or_insert_with(|| vec![*region]);
    }

    let crop = |region: [i32; 4], image: &Frame| crop_abs(image, rect, region);

    // --- EXP: one whole-strip read-back (Jan 1, 2027) ---
    // The discovery/consensus scan is gone. Setup takes the
    // bottom status-bar strip from the first frame, locates
    // the EXP line by its label, and reports what it read,
    // plainly. The reading seeds the session only when the
    // font-matched strip read accepts it (digits, bracket
    // percent and bar fill in agreement, level derived from
    // EXP + percent); otherwise nothing is seeded and the
    // note says why.
    let win_h = rect[3] - rect[1];
    let strip_h = ((win_h as f64 * 0.10).round() as i32).clamp(48, win_h.max(48));
    let strip_rect = [rect[0], rect[3] - strip_h, rect[2], rect[3]];
    let strip_read = crop(strip_rect, first_frame).and_then(|image| {
        outcome.last_crops.insert("exp".into(), image.clone());
        crate::reader::read_status_strip(&image, inputs.current_level)
    });
    let mut exp = ExpReading { confident: false, ..Default::default() };
    let mut exp_region: Option<[i32; 4]> = None;
    let mut exp_confidence = 0.0f64;
    let mut implied: Option<u32> = None;
    let mut sync_level: Option<u32> = None;
    let mut exp_ok = false;
    let capture_note = format!("capture: {}", inputs.capture_method);
    if let Some(s) = &strip_read {
        exp_confidence = s.score;
        implied = s.level;
        if let (Some(e), Some(p)) = (s.exp, s.percent) {
            exp = ExpReading {
                exp: Some(e as i64),
                percent: Some(p),
                level: None,
                raw: format!(
                    "EXP {} [{}%] (strip)",
                    crate::levelmath::fmt_int(e as i64),
                    format!("{p:.2}")
                ),
                confident: s.accepted,
                source: "status strip".into(),
                score: s.score,
            };
            exp_region = Some([
                strip_rect[0] + s.line_rect[0],
                strip_rect[1] + s.line_rect[1],
                strip_rect[0] + s.line_rect[2],
                strip_rect[1] + s.line_rect[3],
            ]);
            sync_level = exp_level_sync_candidate(
                e as i64,
                p,
                inputs.current_level,
                inputs.last_known_level,
            );
            exp_ok = s.accepted && sync_level.is_some();
        }
    }
    outcome.last_raw.insert("exp".into(), exp.raw.clone());
    if exp_ok {
        outcome.exp_seed = Some(exp.clone());
        outcome.exp_sync_level = sync_level;
        remember(&mut discovered, "exp", exp_region.unwrap());
        let pct = exp.percent.map_or(String::new(), |p| format!(" · {p:.2}%"));
        results.insert(
            "exp",
            auto_scan_item(
                "exp",
                "EXP",
                true,
                &format!("{}{}", crate::levelmath::fmt_int(exp.exp.unwrap()), pct),
                exp_confidence,
                exp_region,
                &format!("read back just now · {capture_note}"),
            ),
        );
    } else {
        let (found, value, note) = match &strip_read {
            Some(s) if s.accepted => (
                true,
                format!(
                    "{} · {:.2}%",
                    crate::levelmath::fmt_int(s.exp.unwrap_or(0) as i64),
                    s.percent.unwrap_or(0.0)
                ),
                format!("level contradicts last known · manual kept · {capture_note}"),
            ),
            Some(s) => (
                true,
                if s.exp.is_some() {
                    format!(
                        "{} · {:.2}%",
                        crate::levelmath::fmt_int(s.exp.unwrap() as i64),
                        s.percent.unwrap_or(0.0)
                    )
                } else {
                    s.text.clone()
                },
                format!(
                    "{} · manual kept · {capture_note}",
                    plain_strip_reason(&s.reason)
                ),
            ),
            None => (
                false,
                String::new(),
                format!("EXP line not read · manual kept · {capture_note}"),
            ),
        };
        let mut item = auto_scan_item("exp", "EXP", found, &value, exp_confidence, exp_region, &note);
        item.verified = false;
        results.insert("exp", item);
    }

    // --- LV badge + character/class identity ---
    let mut level_value: Option<u32> = None;
    let mut level_confidence = 0.0f64;
    let mut level_region: Option<[i32; 4]> = None;
    // Tried flags (1.0.8): the failure notes must not claim a
    // read failed for a region that was never even tried -
    // "not located" and "unreadable" are different outcomes.
    let mut level_tried = false;
    let mut identity_tried = false;
    let mut identity: (Option<String>, Option<String>, f64) = (None, None, 0.0);
    let mut identity_region: Option<[i32; 4]> = None;
    if let Some(regions) = candidates.get("identity") {
        for region in regions.clone() {
            let Some(image) = crop(region, first_frame) else { continue };
            outcome.last_crops.insert("identity".into(), image.clone());
            level_tried = true;
            identity_tried = true;
            if let Some((badge, _)) = template_level_from_strip(&image, templates) {
                if level_confidence < 0.95 {
                    level_value = Some(badge);
                    level_confidence = 0.95;
                    level_region = Some(region);
                }
            }
            for text in ocr.texts(&image, 6, usize::MAX) {
                let parsed = parse_identity_text(&text);
                if parsed.2 > identity.2 {
                    identity = parsed;
                    identity_region = Some(region);
                }
                if let Some(ocr_level) = strip_level(&text) {
                    if level_confidence < 0.8 {
                        level_value = Some(ocr_level);
                        level_confidence = 0.8;
                        level_region = Some(region);
                    }
                }
            }
            if level_confidence >= 0.95 && identity.2 >= 0.9 {
                break;
            }
        }
    }
    if level_value.is_none() {
        // Badge cross-check fallback (the unified read from
        // 1.0.8, demoted Jan 1, 2027): the manual level region
        // first, then the effective level strip, both through
        // live::read_level_image - the exact chain the live
        // path uses (badge template, bare number templates,
        // strict OCR). What it reads is only ever a badge
        // cross-check value now; the level itself comes from
        // the EXP strip read above.
        let fallbacks: Vec<[i32; 4]> = [
            inputs.manual_regions.get("level").copied(),
            inputs.effective_regions.get("level_strip").copied(),
        ]
        .into_iter()
        .flatten()
        .collect();
        for region in fallbacks {
            let Some(image) = crop(region, first_frame) else { continue };
            level_tried = true;
            let (value, raw) = crate::live::read_level_image(&image, templates, ocr);
            if !raw.is_empty() {
                outcome.last_raw.insert("level".into(), raw);
            }
            if let Some(l) = value {
                level_value = Some(l);
                level_confidence = 0.8;
                level_region = Some(region);
                break;
            }
        }
    }
    // Read-back level (Jan 1, 2027): the level item reports
    // the EXP-derived level from the strip read. The badge
    // reads gathered above (identity strip, manual level
    // region, level strip) are a cross-check only: they can
    // agree or disagree in the note, but they never set,
    // override, or verify the level on their own. A
    // badge-only outcome is shown unverified, always.
    let badge_value = level_value;
    let badge_region = level_region;
    if let Some(lv) = implied {
        let note = match badge_value {
            Some(b) if b == lv => "badge agrees".to_string(),
            Some(b) => format!("badge reads Lv {b} - EXP wins"),
            None => String::new(),
        };
        let mut item = auto_scan_item(
            "level",
            "LV badge",
            true,
            &format!("Lv {lv}"),
            exp_confidence,
            exp_region,
            &note,
        );
        if exp_ok {
            remember(&mut discovered, "level", exp_region.unwrap_or(rect));
        } else {
            item.verified = false;
        }
        results.insert("level", item);
    } else if let Some(b) = badge_value {
        let mut item = auto_scan_item(
            "level",
            "LV badge",
            true,
            &format!("Lv {b}"),
            level_confidence,
            badge_region,
            "badge only - the level comes from EXP once it reads",
        );
        item.verified = false;
        results.insert("level", item);
    } else {
        results.insert(
            "level",
            auto_scan_item(
                "level",
                "LV badge",
                false,
                "",
                0.0,
                None,
                if level_tried {
                    "unreadable · manual kept"
                } else {
                    "not located · manual kept"
                },
            ),
        );
    }
    let (name, job, identity_confidence) = &identity;
    if let Some(job) = job {
        remember(&mut discovered, "identity", identity_region.unwrap_or(rect));
        let applied = *identity_confidence >= 0.88
            || (inputs.character.trim().is_empty() && inputs.job.trim().is_empty());
        if applied {
            outcome.identity_apply = Some((name.clone(), job.clone()));
        }
        let value = match name {
            Some(n) => format!("{n} · {job}"),
            None => job.clone(),
        };
        results.insert(
            "identity",
            auto_scan_item(
                "identity",
                "Character",
                true,
                &value,
                *identity_confidence,
                identity_region,
                if applied { "applied" } else { "kept manual" },
            ),
        );
    } else {
        results.insert(
            "identity",
            auto_scan_item(
                "identity",
                "Character",
                false,
                "",
                0.0,
                None,
                if identity_tried {
                    "not readable · manual kept"
                } else {
                    "not located · manual kept"
                },
            ),
        );
    }

    // --- Minimap map name ---
    let mut map_name: Option<String> = None;
    let mut map_confidence = 0.0f64;
    let mut map_region: Option<[i32; 4]> = None;
    if let Some(regions) = candidates.get("minimap") {
        for region in regions.clone() {
            let Some(image) = crop(region, first_frame) else { continue };
            outcome.last_crops.insert("minimap".into(), image.clone());
            // Votes keep insertion order, like Python's dict:
            // max() ties go to the first name voted.
            let mut votes: Vec<(String, f64)> = Vec::new();
            for text in ocr.texts(&image, 6, 2) {
                for line in text.lines().take(6) {
                    let (snapped, score) = snap_map_name(line, inputs.known_maps, 0.72);
                    if let Some(snapped) = snapped {
                        if score >= 0.72 {
                            match votes.iter_mut().find(|(n, _)| *n == snapped) {
                                Some((_, s)) => *s = s.max(score),
                                None => votes.push((snapped, score)),
                            }
                        }
                    }
                }
            }
            if let Some((best, score)) = votes
                .iter()
                .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap())
            {
                if *score > map_confidence {
                    map_name = Some(best.clone());
                    map_confidence = *score;
                    map_region = Some(region);
                }
            }
            if map_confidence >= 0.95 {
                break;
            }
        }
    }
    if let Some(name) = &map_name {
        remember(&mut discovered, "minimap", map_region.unwrap_or(rect));
        outcome.map_observed = Some(name.clone());
        results.insert(
            "map",
            auto_scan_item("map", "Map", true, name, map_confidence, map_region, ""),
        );
    } else {
        results.insert(
            "map",
            auto_scan_item("map", "Map", false, "", 0.0, None, "minimap unreadable"),
        );
    }

    // --- Pickup feed area ---
    // FIXED region (1.0.8, Bruno's direction): the feed is
    // the bottom-right box, derived from the window geometry
    // (reader::pickup_fixed_rect). The scan never searches
    // for it, never widens it, and never stores a discovered
    // pickup region; it only verifies whether feed lines are
    // visible inside the fixed box right now.
    let pickup_region = crate::reader::pickup_fixed_rect(rect);
    let mut pickup_events: Vec<PickupEvent> = Vec::new();
    let mut pickup_confidence = 0.0f64;
    let mut pickup_raw = String::new();
    if let Some(image) = crop(pickup_region, first_frame) {
        let (events, raw) = read_pickup_image(ocr, &image, known_items);
        outcome.last_crops.insert("pickup".into(), image);
        pickup_confidence =
            events.iter().map(|e| e.confidence).fold(0.0f64, f64::max);
        pickup_events = events;
        pickup_raw = raw;
    }
    outcome.last_raw.insert("pickup".into(), pickup_raw);
    if !pickup_events.is_empty() {
        let n = pickup_events.len();
        results.insert(
            "pickup",
            auto_scan_item(
                "pickup",
                "Pickup feed",
                true,
                &format!("{n} line{}", if n != 1 { "s" } else { "" }),
                pickup_confidence,
                Some(pickup_region),
                "",
            ),
        );
    } else {
        // The fixed box is located by construction; without a
        // feed-like line in it the scan must say UNVERIFIED
        // instead of counting it a success.
        let mut item = auto_scan_item(
            "pickup",
            "Pickup feed",
            true,
            "fixed feed box",
            0.55,
            Some(pickup_region),
            "no pickup lines visible yet - unverified",
        );
        item.verified = false;
        results.insert("pickup", item);
    }
    if !results.contains_key("pickup") {
        results.insert(
            "pickup",
            auto_scan_item("pickup", "Pickup feed", false, "", 0.0, None,
                           "not found · manual kept"),
        );
    }

    // --- Inventory mesos ---
    let meso_read = |frame: &Frame,
                     candidates: &BTreeMap<String, Vec<[i32; 4]>>|
     -> (Option<i64>, Option<[i32; 4]>, bool, f64) {
        if let Some(regions) = candidates.get("meso") {
            for region in regions {
                let Some(image) = crop(*region, frame) else { continue };
                let region_copy = *region;
                let (found, excluded) = meso_scan(&image, Some(&|bbox: [i32; 4]| {
                    meso_region_acceptable(
                        [
                            bbox[0] + region_copy[0],
                            bbox[1] + region_copy[1],
                            bbox[2] + region_copy[0],
                            bbox[3] + region_copy[1],
                        ],
                        rect,
                    )
                }));
                if excluded {
                    return (None, None, true, 0.0);
                }
                if let Some(found) = found {
                    let box_region = [
                        found.bbox[0] + region[0],
                        found.bbox[1] + region[1],
                        found.bbox[2] + region[0],
                        found.bbox[3] + region[1],
                    ];
                    if !meso_region_acceptable(box_region, rect) {
                        return (None, Some(box_region), false, 0.0);
                    }
                    return (Some(found.value), Some(box_region), false, found.score);
                }
            }
        }
        (None, None, false, 0.0)
    };
    let (first_value, first_region, first_excluded, first_score) =
        meso_read(first_frame, &candidates);
    let first_region = first_region;
    // Classification evidence (1.0.8 note accuracy): the
    // final meso note must name what the search actually
    // found, in one vocabulary - verified / shop or trade
    // window open / located but unreadable / inventory not
    // open. Probe EVERY candidate: the old probe stopped at
    // the first hit, so a strip box in an early candidate
    // masked a real panel in a later one and the note said
    // "status strip rejected" for the wrong reason.
    let mut meso_located = false;
    let mut meso_strip_only = false;
    if first_value.is_none() && !first_excluded {
        if let Some(regions) = candidates.get("meso") {
            for region in regions.clone() {
                let Some(image) = crop(region, first_frame) else { continue };
                let (probe, _) = meso_scan(&image, None);
                if let Some(probe) = probe {
                    let box_region = [
                        probe.bbox[0] + region[0],
                        probe.bbox[1] + region[1],
                        probe.bbox[2] + region[0],
                        probe.bbox[3] + region[1],
                    ];
                    if meso_region_acceptable(box_region, rect) {
                        meso_located = true;
                    } else {
                        meso_strip_only = true;
                    }
                }
            }
        }
    }
    if first_value.is_none() && first_region.is_some() {
        // meso_read located a box the veto rejected: strip.
        meso_strip_only = true;
    }
    // Read-back (Jan 1, 2027): one read of the first frame.
    // The single amount the scan reports is the amount it
    // read just now; the inventory tracker's own sanity
    // (baseline / delta rules) decides acceptance.
    let mut meso_excluded = first_excluded;
    let mut meso_value: Option<i64> = None;
    let mut meso_region: Option<[i32; 4]> = None;
    let mut meso_confidence = 0.0f64;
    if let Some(fv) = first_value {
        meso_value = Some(fv);
        meso_region = first_region;
        meso_confidence = first_score.clamp(0.75, 0.98);
        if let Some(r) = meso_region {
            if let Some(c) = crop(r, first_frame) {
                outcome.last_crops.insert("meso".into(), c);
            }
        }
    }
    let mut meso_accepted = false;
    if meso_value.is_some() {
        for _ in 0..3 {
            if meso_tracker.update(meso_value, false, 0.0) {
                meso_accepted = true;
                break;
            }
        }
        outcome.last_raw.insert(
            "meso".into(),
            format!("{} (auto scan)", crate::levelmath::fmt_int(meso_value.unwrap())),
        );
    } else if !meso_excluded {
        // Manual-region fallback, one read of the first
        // frame. Python guards on the effective "meso"
        // region, then reads via _read_meso_part, which (auto
        // regions on) scans the meso_search area with the
        // status-strip veto.
        let manual_region = inputs.effective_regions.get("meso").copied();
        let search_region = inputs
            .effective_regions
            .get("meso_search")
            .copied()
            .or(manual_region);
        match manual_region {
            Some(region) if meso_region_acceptable(region, rect) => {
                let value = search_region.and_then(|sr| {
                    crop(sr, first_frame).map(|image| {
                        let (found, excluded) = meso_scan(&image, Some(&|bbox: [i32; 4]| {
                            meso_region_acceptable(
                                [bbox[0] + sr[0], bbox[1] + sr[1],
                                 bbox[2] + sr[0], bbox[3] + sr[1]],
                                rect,
                            )
                        }));
                        if excluded {
                            meso_excluded = true;
                        }
                        found.map(|b| b.value)
                    })
                });
                match value.flatten() {
                    Some(v) => {
                        meso_value = Some(v);
                        meso_region = Some(region);
                        meso_confidence = 0.8;
                        for _ in 0..3 {
                            if meso_tracker.update(meso_value, false, 0.0) {
                                meso_accepted = true;
                                break;
                            }
                        }
                    }
                    None => {
                        // The manual panel is there and
                        // acceptable; its amount did not read.
                        meso_located = true;
                    }
                }
            }
            Some(_) => meso_strip_only = true,
            None => {}
        }
    }
    if first_value.is_some() || meso_value.is_some() {
        // An amount was read from an acceptable box at least
        // once; if it never reached verified acceptance, the
        // outcome is "located but unreadable", not "not open".
        meso_located = true;
    }
    outcome.meso_accepted = meso_accepted;
    if meso_value.is_some() && meso_accepted {
        remember(&mut discovered, "meso", meso_region.unwrap());
        results.insert(
            "meso",
            auto_scan_item(
                "meso",
                "Mesos",
                true,
                &crate::levelmath::fmt_int(meso_value.unwrap()),
                meso_confidence,
                meso_region,
                &format!("read back just now · {capture_note}"),
            ),
        );
    } else if meso_excluded {
        results.insert(
            "meso",
            auto_scan_item("meso", "Mesos", false, "", 0.0, None,
                           "shop or trade window open - close it and run Setup again"),
        );
    } else if meso_located {
        // Located but unverified, mirroring the pickup
        // pattern: the panel was found, its amount could not
        // be proven.
        let meso_value_text =
            meso_value.map_or(String::new(), |v| crate::levelmath::fmt_int(v));
        let mut item = auto_scan_item(
            "meso",
            "Mesos",
            true,
            &meso_value_text,
            meso_confidence,
            meso_region,
            "amount unreadable · manual kept",
        );
        item.verified = false;
        results.insert("meso", item);
    } else if meso_strip_only {
        results.insert(
            "meso",
            auto_scan_item("meso", "Mesos", false, "", 0.0, None,
                           "only the bottom status strip matched - open your inventory and run Setup again"),
        );
    } else {
        results.insert(
            "meso",
            auto_scan_item("meso", "Mesos", false, "", 0.0, None,
                           "inventory not open - open your inventory and run Setup again"),
        );
    }

    // Manual calibration clears only where the read-back
    // proved itself.
    if exp_ok {
        outcome.clear_manual.push("exp".into());
        outcome.clear_manual.push("level".into());
    }
    if !pickup_events.is_empty() {
        outcome.clear_manual.push("pickup".into());
    }
    if meso_accepted {
        outcome.clear_manual.push("meso".into());
    }

    // The pickup region is fixed: a stored discovered pickup
    // region must never be persisted back (repair on load
    // drops them too; this keeps the stored map clean at the
    // source).
    discovered.remove("pickup");
    outcome.discovered_relative = discovered;
    outcome.items = labels
        .iter()
        .map(|(key, _)| results.remove(key).expect("scan item"))
        .collect();
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::frame_from_rgba;

    fn expected() -> serde_json::Value {
        let path = format!("{}/tests/fixtures/expected.json", env!("CARGO_MANIFEST_DIR"));
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    fn load_frame(doc: &serde_json::Value, name: &str) -> Frame {
        let dir = format!("{}/tests/fixtures", env!("CARGO_MANIFEST_DIR"));
        let meta = &doc["frames"][name];
        frame_from_rgba(
            meta["width"].as_u64().unwrap() as usize,
            meta["height"].as_u64().unwrap() as usize,
            std::fs::read(format!("{dir}/{name}.rgba")).unwrap(),
        )
    }

    fn seed_templates() -> TemplateMap {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../frontend/public/data/digit-templates-seed.json"
        );
        crate::templates::templates_from_json(
            &std::fs::read_to_string(path).expect("seed templates"),
        )
    }

    #[test]
    fn v0919_repair_and_veto() {
        // Python v0.9.19 test vectors, plus the Dec 31, 2026
        // fixed-pickup rule: EVERY stored discovered pickup
        // region is dropped on load - the right-side game-world
        // one from Bruno's bad scan ([0.6756, 0.6513, 0.9969,
        // 0.9112]) and a chat-window one alike - because the
        // feed region is fixed by layout and no stored region
        // may override it.
        let mut discovered = HashMap::new();
        discovered.insert("exp".to_string(), [0.523, 0.95, 0.648, 0.985]);
        discovered.insert("meso".to_string(), [0.025, 0.965, 0.142, 0.985]);
        discovered.insert("pickup".to_string(), [0.8, 0.6, 0.99, 0.9]);
        let fixed = repair_discovered_regions(&discovered);
        let exp = fixed.get("exp").unwrap();
        assert!((exp[0] - 0.463).abs() < 1e-9, "{exp:?}");
        assert!(!fixed.contains_key("meso"));
        assert!(!fixed.contains_key("pickup"), "world-anchored pickup must drop");
        let mut discovered = HashMap::new();
        discovered.insert("pickup".to_string(), [0.164, 0.774, 0.624, 0.938]);
        let fixed = repair_discovered_regions(&discovered);
        assert!(!fixed.contains_key("pickup"), "chat-side pickup must drop too");
        assert!(!meso_region_acceptable([40, 965, 227, 985], [0, 0, 1600, 1000]));
        assert!(meso_region_acceptable([100, 800, 324, 822], [0, 0, 1600, 1000]));
    }

    #[test]
    fn v0919_consensus_rules() {
        let r = |e: i64, p: f64| {
            Some(ExpReading { exp: Some(e), percent: Some(p), ..Default::default() })
        };
        assert!(exp_readings_consensus(&[r(5807, 52.60), r(5807, 52.60), r(5807, 52.60)], 3));
        assert!(!exp_readings_consensus(&[r(5807, 52.60), r(807, 52.60), r(5807, 52.60)], 3));
        assert!(!exp_readings_consensus(&[r(5807, 52.60)], 3));
        assert!(!exp_readings_consensus(&[r(5807, 52.60), None, r(5807, 52.60)], 3));
        assert!(meso_values_consensus(&[Some(822097), Some(822097), Some(822097)], 3));
        assert!(!meso_values_consensus(&[Some(822097), Some(822097), Some(123)], 3));
    }

    #[test]
    fn anchor_search_matches_python() {
        let doc = expected();
        let frame = load_frame(&doc, "anchor-window");
        let mut templates = seed_templates();
        let hit = find_exp_anchor(&frame, [0, 0, 1600, 1000], None, &mut templates, &NoOcr)
            .expect("anchor");
        assert_eq!((hit.reading.exp, hit.reading.percent), (Some(5807), Some(52.60)));
        assert_eq!(hit.region, [714, 939, 1010, 986]);
        assert!((hit.confidence - 0.998).abs() < 0.01, "{}", hit.confidence);
    }

    #[test]
    fn meso_scan_veto_matches_python() {
        let doc = expected();
        let frame = load_frame(&doc, "meso-window");
        let win = [0, 0, 640, 1000];
        let (found, _) = meso_scan(&frame, Some(&|bbox: [i32; 4]| {
            meso_region_acceptable([bbox[0], bbox[1] + 700, bbox[2], bbox[3] + 700], win)
        }));
        let found = found.expect("vetoed scan finds inventory box");
        assert_eq!(found.value, 822097);
        assert_eq!(found.bbox, [40, 100, 265, 123]);
        let strip = load_frame(&doc, "meso-strip");
        let (found2, _) = meso_scan(&strip, Some(&|bbox: [i32; 4]| {
            meso_region_acceptable([bbox[0], bbox[1] + 900, bbox[2], bbox[3] + 900], win)
        }));
        assert!(found2.is_none());
        let (plain, excluded) = meso_scan(&frame, None);
        let plain = plain.expect("plain scan");
        assert_eq!(plain.bbox, [16, 265, 241, 286]);
        assert!(!excluded);
    }

    struct LevelOcr;
    impl OcrProvider for LevelOcr {
        fn texts(&self, _frame: &Frame, psm: u8, _max_variants: usize) -> Vec<String> {
            if psm == 7 {
                vec!["18".to_string()]
            } else {
                Vec::new()
            }
        }
    }

    fn blit(buf: &mut [u8], fw: u32, gray: &crate::reader::Gray, ox: u32, oy: u32) {
        for y in 0..gray.height {
            for x in 0..gray.width {
                let v = gray.px[(y * gray.width + x) as usize];
                let i = (((oy + y) * fw + (ox + x)) * 4) as usize;
                buf[i] = v;
                buf[i + 1] = v;
                buf[i + 2] = v;
                buf[i + 3] = 255;
            }
        }
    }

    #[test]
    fn scan_verifies_level_through_the_unified_read() {
        // Read-back scan (Jan 1, 2027; originally the 1.0.8
        // unified-read test): a composed frame whose EXP line
        // proves Lv 18 (5,138 = 37.46% of 13,716), with the
        // EXP bar drawn under the line at the same fill, and
        // whose manual level region is a tight digits-only
        // crop - the shape that failed every 1.0.7 scan. The
        // read-back scan must verify Lv 18 from the EXP strip
        // read (digits + percent + bar in agreement), with the
        // badge read agreeing as a cross-check, and the
        // outcome must not carry a stored pickup region back.
        use crate::reader::{predicted_regions_full, render_text};
        let (fw, fh) = (800u32, 300u32);
        let mut buf = vec![0u8; (fw * fh * 4) as usize];
        for i in (0..buf.len()).step_by(4) {
            buf[i + 3] = 255;
        }
        let exp_line = render_text("EXP 5,138 [37.46%]", 2.0, 1.0);
        blit(&mut buf, fw, &exp_line, 80, 258);
        // The EXP bar under the line: lime fill at 37.46%,
        // neutral track, spanning the labelled line's width.
        let bar_x1 = 78usize;
        let bar_x2 = bar_x1 + ((exp_line.width as f64) * 1.19).round() as usize;
        let fill_x2 = bar_x1 + ((bar_x2 - bar_x1) as f64 * 0.3746).round() as usize;
        for y in 276..286usize {
            for x in bar_x1..bar_x2 {
                let i = (y * fw as usize + x) * 4;
                let (r, g, b) = if x < fill_x2 { (180, 230, 30) } else { (190, 190, 190) };
                buf[i] = r;
                buf[i + 1] = g;
                buf[i + 2] = b;
            }
        }
        let digits = render_text("18", 3.0, 1.0);
        let level_region = [
            620,
            255,
            620 + digits.width as i32,
            255 + digits.height as i32,
        ];
        blit(&mut buf, fw, &digits, 620, 255);
        let frame = frame_from_rgba(fw as usize, fh as usize, buf);
        let window = [0, 0, fw as i32, fh as i32];

        let mut manual = HashMap::new();
        manual.insert("level".to_string(), level_region);
        let mut discovered = HashMap::new();
        discovered.insert("pickup".to_string(), [0.8, 0.6, 0.99, 0.9]);
        let inputs = ScanInputs {
            window,
            capture_method: "test".to_string(),
            current_level: None,
            last_known_level: None,
            effective_regions: predicted_regions_full(window).to_map(),
            manual_regions: manual,
            discovered_relative: discovered,
            known_maps: &[],
            character: String::new(),
            job: String::new(),
        };
        let mut templates = TemplateMap::new();
        let known = KnownItems::new(&[]);
        let mut meso_tracker = MesoInventoryTracker::default();
        let mut fresh = || Some(frame.clone());
        let outcome = run_auto_scan(
            &inputs,
            &frame,
            &mut fresh,
            &LevelOcr,
            &mut templates,
            &known,
            &mut meso_tracker,
        );
        let level = outcome.items.iter().find(|i| i.key == "level").unwrap();
        assert!(level.found && level.verified, "{level:?}");
        assert_eq!(level.value, "Lv 18");
        assert_eq!(level.note, "badge agrees", "{level:?}");
        let exp_item = outcome.items.iter().find(|i| i.key == "exp").unwrap();
        assert!(exp_item.verified, "{exp_item:?}");
        // Fixed pickup: the item reports the fixed rect, and
        // the bogus stored pickup region is gone from the
        // outcome that gets persisted.
        let pickup = outcome.items.iter().find(|i| i.key == "pickup").unwrap();
        assert_eq!(
            pickup.region,
            Some(crate::reader::pickup_fixed_rect(window)),
            "{pickup:?}"
        );
        assert!(
            !outcome.discovered_relative.contains_key("pickup"),
            "stored pickup regions are never persisted back"
        );
        // Meso vocabulary: nothing was located on this frame.
        let meso = outcome.items.iter().find(|i| i.key == "meso").unwrap();
        assert!(!meso.found, "{meso:?}");
        assert_eq!(
            meso.note,
            "inventory not open - open your inventory and run Setup again"
        );
    }

    #[test]
    fn scan_badge_only_level_is_never_verified() {
        // The Jan 1, 2027 failure shape at scan level: the
        // only level evidence is a badge read ("Lv 2" for a
        // Lv 18 character) and the EXP line does not read.
        // The badge value may be SHOWN, but the level item
        // must stay unverified and nothing may seed from it.
        use crate::reader::{predicted_regions_full, render_text};
        struct Badge2Ocr;
        impl OcrProvider for Badge2Ocr {
            fn texts(&self, _frame: &Frame, psm: u8, _max: usize) -> Vec<String> {
                if psm == 7 {
                    vec!["2".to_string()]
                } else {
                    Vec::new()
                }
            }
        }
        let (fw, fh) = (800u32, 300u32);
        let mut buf = vec![0u8; (fw * fh * 4) as usize];
        for i in (0..buf.len()).step_by(4) {
            buf[i + 3] = 255;
        }
        let digits = render_text("2", 3.0, 1.0);
        let level_region = [
            620,
            255,
            620 + digits.width as i32,
            255 + digits.height as i32,
        ];
        blit(&mut buf, fw, &digits, 620, 255);
        let frame = frame_from_rgba(fw as usize, fh as usize, buf);
        let window = [0, 0, fw as i32, fh as i32];
        let mut manual = HashMap::new();
        manual.insert("level".to_string(), level_region);
        let inputs = ScanInputs {
            window,
            capture_method: "test".to_string(),
            current_level: Some(18),
            last_known_level: Some(18),
            effective_regions: predicted_regions_full(window).to_map(),
            manual_regions: manual,
            discovered_relative: HashMap::new(),
            known_maps: &[],
            character: String::new(),
            job: String::new(),
        };
        let mut templates = TemplateMap::new();
        let known = KnownItems::new(&[]);
        let mut meso_tracker = MesoInventoryTracker::default();
        let mut fresh = || Some(frame.clone());
        let outcome = run_auto_scan(
            &inputs,
            &frame,
            &mut fresh,
            &Badge2Ocr,
            &mut templates,
            &known,
            &mut meso_tracker,
        );
        let level = outcome.items.iter().find(|i| i.key == "level").unwrap();
        assert!(level.found, "{level:?}");
        assert_eq!(level.value, "Lv 2");
        assert!(!level.verified, "badge-only level verified: {level:?}");
        assert!(level.note.contains("badge only"), "{level:?}");
        assert!(outcome.exp_seed.is_none());
        assert!(outcome.exp_sync_level.is_none());
        assert!(!outcome.clear_manual.contains(&"level".to_string()));
    }

    #[test]
    fn identity_parse() {
        let (name, job, conf) = parse_identity_text("Magician\nBadFrog");
        assert_eq!(name.as_deref(), Some("BadFrog"));
        assert_eq!(job.as_deref(), Some("Magician"));
        assert!(conf > 0.9);
        assert_eq!(parse_identity_text(""), (None, None, 0.0));
    }

    #[test]
    fn map_snap() {
        let known: Vec<String> = vec![
            "Henesys: Henesys".into(),
            "Perion: Perion".into(),
            "Ellinia: Ellinia".into(),
            "Kerning City: Kerning City".into(),
        ];
        let (name, score) = snap_map_name("Henesys", &known, 0.72);
        assert_eq!(name.as_deref(), Some("Henesys: Henesys"));
        assert_eq!(score, 1.0);
        let (name, _) = snap_map_name("zzzzqqqq", &known, 0.72);
        assert!(name.is_none());
    }
}
