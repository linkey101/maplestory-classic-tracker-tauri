//! OCR text parsers, ported from the Python app:
//! `parse_exp_text`, `parse_level_text`, `parse_meso_text`.
//!
//! Python's percent regex uses a lookbehind (`(?<![A-Za-z0-9])`)
//! which the Rust regex crate does not support; the ports scan
//! candidate start positions and apply the same preceding-char
//! check in code, which is exactly equivalent for these
//! patterns. Digit-confusion repair applies ONLY inside numeric
//! tokens, never to words.

use crate::gate::ExpReading;
use crate::levelmath::{clean_int, implied_exp_requirement, nearest_table_level};
use regex::Regex;
use std::sync::LazyLock;

const NUM: &str = "0-9sSoOlI|!BgqZz";
static PERCENT_ANCHORED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"^([{NUM}]{{1,3}}(?:[.,][{NUM}]{{1,2}})?)\s*%"
    ))
    .unwrap()
});
static LEVEL_RE: LazyLock<Regex> = LazyLock::new(|| {
    regex::RegexBuilder::new(&format!(
        r"\b(?:L\.?\s*V\.?|LEVEL|[LI1]\s*V)\s*[:#.,]?\s*([{NUM}]{{1,3}})\b"
    ))
    .case_insensitive(true)
    .build()
    .unwrap()
});
static EXP_RE: LazyLock<Regex> = LazyLock::new(|| {
    regex::RegexBuilder::new(&format!(
        r"EXP\.?\s*[:#]?\s*([{NUM}](?:[{NUM},\.\s\-–—]{{0,14}}[{NUM}])?)"
    ))
    .case_insensitive(true)
    .build()
    .unwrap()
});
static FALLBACK_TOKEN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(r"[{NUM}][{NUM},\.\-–—]*")).unwrap()
});
static MESO_TOKEN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\d[\d,\.]*\d|\d").unwrap());

/// Python `repair_numeric_token`: OCR letter/digit confusions
/// mapped back to digits inside one token.
pub fn repair_numeric_token(token: &str) -> String {
    token
        .chars()
        .map(|c| match c {
            's' | 'S' => '5',
            'O' | 'o' => '0',
            'l' | 'I' | '|' | '!' => '1',
            'B' => '8',
            'g' | 'q' => '9',
            'Z' | 'z' => '2',
            _ => c,
        })
        .collect()
}

fn is_num_char(c: char) -> bool {
    c.is_ascii_digit() || "sSoOlI|!BgqZz".contains(c)
}

fn score_opt(exp: Option<i64>, percent: Option<f64>) -> f64 {
    let implied = implied_exp_requirement(exp.map(|e| e as f64), percent);
    match nearest_table_level(implied) {
        Some((_, _, ratio)) => ratio,
        None => f64::INFINITY,
    }
}

/// First percent match whose preceding char is not [A-Za-z0-9]
/// (Python `_PERCENT_RE.search` with its lookbehind). Returns
/// (token, start, end) in byte offsets.
fn percent_search(raw: &str) -> Option<(String, usize, usize)> {
    let bytes = raw.as_bytes();
    let mut start = 0usize;
    while start <= bytes.len() {
        if start > 0 && (bytes[start - 1] as char).is_ascii_alphanumeric() {
            // Python lookbehind checks the char before the match;
            // a non-ASCII preceding char is not in [A-Za-z0-9]
            // either, but byte-wise continuation bytes are >=
            // 0x80 and not alphanumeric, matching Python's
            // char-wise check closely enough for OCR text.
        } else if let Some(caps) = PERCENT_ANCHORED.captures(&raw[start..]) {
            let m = caps.get(0).unwrap();
            return Some((
                caps.get(1).unwrap().as_str().to_string(),
                start + m.start(),
                start + m.end(),
            ));
        }
        // Advance one char.
        if start >= bytes.len() {
            break;
        }
        start += raw[start..].chars().next().unwrap().len_utf8();
    }
    None
}

/// Python `_PERCENT_RE.sub(" ", raw)`.
fn percent_sub(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = String::new();
    let mut pos = 0usize;
    while pos < bytes.len() {
        let prev_ok = pos == 0 || !(bytes[pos - 1] as char).is_ascii_alphanumeric();
        if prev_ok {
            if let Some(caps) = PERCENT_ANCHORED.captures(&raw[pos..]) {
                let m = caps.get(0).unwrap();
                if m.start() == 0 && m.end() > 0 {
                    out.push(' ');
                    pos += m.end();
                    continue;
                }
            }
        }
        let ch = raw[pos..].chars().next().unwrap();
        out.push(ch);
        pos += ch.len_utf8();
    }
    out
}

fn parse_percent_token(token: &str) -> Option<f64> {
    let cleaned = repair_numeric_token(token).replace(',', ".");
    cleaned.parse::<f64>().ok()
}

/// Python `parse_level_text`.
pub fn parse_level_text(text: &str, allow_bare: bool) -> Option<u32> {
    if let Some(caps) = LEVEL_RE.captures(text) {
        let candidate = clean_int(&repair_numeric_token(caps.get(1).unwrap().as_str()))?;
        return if (1..=200).contains(&candidate) {
            Some(candidate as u32)
        } else {
            None
        };
    }
    if allow_bare {
        let repaired = repair_numeric_token(text);
        let stripped: String = repaired.chars().filter(|c| c.is_ascii_digit()).collect();
        if !stripped.is_empty() && text.trim().chars().count() <= stripped.len() + 3 {
            if let Ok(candidate) = stripped.parse::<i64>() {
                if (1..=200).contains(&candidate) {
                    return Some(candidate as u32);
                }
            }
        }
    }
    None
}

/// (digits, factor) with/without a glued bracket suffix (Python
/// `_glue_strip_variants`).
fn glue_strip_variants(exp_digits: &str) -> Vec<(String, f64)> {
    let mut variants = vec![(exp_digits.to_string(), 1.0)];
    for glue in ["31", "13", "1", "3"] {
        if exp_digits.len() > glue.len() && exp_digits.ends_with(glue) {
            variants.push((
                exp_digits[..exp_digits.len() - glue.len()].to_string(),
                0.999 - 0.0005 * glue.len() as f64,
            ));
        }
    }
    variants
}

/// Candidate (score, exp, percent) parses for a bracket glued
/// between EXP and percent (Python `_glued_bracket_candidates`).
fn glued_bracket_candidates(raw: &str) -> Vec<(f64, i64, f64)> {
    let Some(pct_pos) = raw.rfind('%') else { return Vec::new() };
    if pct_pos == 0 {
        return Vec::new();
    }
    let before = raw[..pct_pos].trim_end();
    // Trailing blob: longest suffix of numeric-class chars
    // (NUM + , . space) starting with a NUM char.
    let chars: Vec<char> = before.chars().collect();
    let mut start = chars.len();
    while start > 0 {
        let c = chars[start - 1];
        if is_num_char(c) || c == ',' || c == '.' || c.is_whitespace() {
            start -= 1;
        } else {
            break;
        }
    }
    // The blob must start with a NUM char; shrink from the left.
    while start < chars.len() && !is_num_char(chars[start]) {
        start += 1;
    }
    if start >= chars.len() {
        return Vec::new();
    }
    let blob: String = chars[start..].iter().collect();
    // Tail: ^(.*)[.,]\s*(NUM{2})$ with greedy head (rightmost sep).
    let blob_chars: Vec<char> = blob.chars().collect();
    let mut tail: Option<(String, String)> = None;
    for pos in (0..blob_chars.len()).rev() {
        if blob_chars[pos] != '.' && blob_chars[pos] != ',' {
            continue;
        }
        let rest: String = blob_chars[pos + 1..].iter().collect();
        let rest = rest.trim_start();
        let rest_chars: Vec<char> = rest.chars().collect();
        if rest_chars.len() == 2 && rest_chars.iter().all(|c| is_num_char(*c)) {
            tail = Some((
                blob_chars[..pos].iter().collect(),
                rest_chars.iter().collect(),
            ));
            break;
        }
    }
    let Some((head, fraction_token)) = tail else { return Vec::new() };
    let head_digits: String = repair_numeric_token(&head)
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect();
    if head_digits.len() <= 3 {
        return Vec::new();
    }
    let Ok(fraction) = repair_numeric_token(&fraction_token).parse::<i64>() else {
        return Vec::new();
    };
    let mut candidates = Vec::new();
    for width in [1usize, 2, 3] {
        if head_digits.len() <= width {
            continue;
        }
        let pct_int: i64 = head_digits[head_digits.len() - width..].parse().unwrap_or(0);
        let percent = pct_int as f64 + fraction as f64 / 100.0;
        if !(percent > 0.0 && percent <= 100.0) {
            continue;
        }
        let exp_digits = &head_digits[..head_digits.len() - width];
        for (digits, penalty) in glue_strip_variants(exp_digits) {
            if digits.is_empty() {
                continue;
            }
            let Ok(exp) = digits.parse::<i64>() else { continue };
            candidates.push((score_opt(Some(exp), Some(percent)) * penalty, exp, percent));
        }
    }
    candidates
}

/// Is this a well-formed EXP status line: an EXP label, digits,
/// and a bracket percent, in that order — the game's status-bar
/// format "EXP 6,173 [45.01%]" (OCR bracket garble included:
/// "(45.29%", "6.173145.01%1" still carry the label and a
/// percent token). Free-text OCR garble from elsewhere on
/// screen has neither and must never become an EXP candidate:
/// on Jan 1, 2027 the fallback token scan turned "Pie 42B4/
/// JOH) PAP 14.65 /7| 4S BBS)" into EXP 4284 and "hier soa 7)
/// PAP 10S bss)" into EXP 105, and both were accepted into
/// live state. A candidate is acceptable ONLY from text that
/// passes this check.
pub fn exp_line_well_formed(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    let label = (0..bytes.len().saturating_sub(2)).find(|&i| {
        bytes[i].eq_ignore_ascii_case(&b'E')
            && bytes[i + 1].eq_ignore_ascii_case(&b'X')
            && bytes[i + 2].eq_ignore_ascii_case(&b'P')
    });
    let Some(label) = label else { return false };
    let Some((_, pct_start, _)) = percent_search(raw) else { return false };
    // The percent token must follow the label, with at least
    // one digit (the EXP total) between them.
    pct_start > label
        && raw[label..pct_start].chars().any(|c| c.is_ascii_digit())
}

/// Parse "EXP 2,513 [59.83%]" style OCR text (Python
/// `parse_exp_text`).
pub fn parse_exp_text(text: &str) -> ExpReading {
    let raw = text;
    let mut percent_over = false;
    let mut percent: Option<f64> = None;
    if let Some((token, _, _)) = percent_search(raw) {
        let candidate = parse_percent_token(&token);
        match candidate {
            Some(c) if (0.0..=100.0).contains(&c) => percent = Some(c),
            Some(c) if c > 100.0 => {
                percent = None;
                percent_over = true;
            }
            _ => {}
        }
    }

    let level = parse_level_text(raw, false);

    let mut exp: Option<i64> = None;
    let without_percent = percent_sub(raw);
    if let Some(caps) = EXP_RE.captures(&without_percent) {
        exp = clean_int(&repair_numeric_token(caps.get(1).unwrap().as_str()));
    } else {
        let mut numbers: Vec<i64> = Vec::new();
        for m in FALLBACK_TOKEN_RE.find_iter(&without_percent) {
            let token = m.as_str();
            if !token.chars().any(|c| c.is_ascii_digit()) {
                continue;
            }
            if let Some(value) = clean_int(&repair_numeric_token(token)) {
                if Some(value) != level.map(|l| l as i64) && value <= 999_999_999 {
                    numbers.push(value);
                }
            }
        }
        exp = numbers.into_iter().max();
    }

    let candidates = glued_bracket_candidates(raw);
    if !candidates.is_empty() {
        let mut sorted = candidates.clone();
        sorted.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        let (best_score, best_exp, best_percent) = sorted[0];
        if best_score <= 1.10 && best_score <= score_opt(exp, percent) * 1.01 {
            exp = Some(best_exp);
            percent = Some(best_percent);
        }
    } else if let (Some(e), Some(p)) = (exp, percent) {
        if p != 0.0 {
            let mut raw_score = score_opt(Some(e), Some(p));
            if raw_score > 1.10 {
                for (digits, penalty) in glue_strip_variants(&e.to_string())[1..].iter() {
                    let Ok(candidate) = digits.parse::<i64>() else { continue };
                    let score = score_opt(Some(candidate), Some(p)) * penalty;
                    if score <= 1.10 && score < raw_score {
                        exp = Some(candidate);
                        raw_score = score;
                    }
                }
            }
        }
    }

    if let (Some(e), Some(p)) = (exp, percent) {
        if p != 0.0 {
            let mut raw_score = score_opt(Some(e), Some(p));
            if raw_score > 1.03 {
                for shift in [e / 10, e / 100] {
                    if shift <= 0 {
                        continue;
                    }
                    let score = score_opt(Some(shift), Some(p));
                    if score <= 1.03 && score < raw_score {
                        exp = Some(shift);
                        raw_score = score;
                        break;
                    }
                }
            }
        }
    }

    if let (Some(e), Some(l)) = (exp, level) {
        if let Some(needed) = crate::exp_needed(l) {
            if e > needed as i64 {
                exp = None;
            }
        }
    }

    if percent_over && percent.is_none() {
        exp = None;
    }
    if exp.map_or(false, |e| e > 999_999_999) {
        exp = None;
    }
    if let Some(e) = exp {
        if percent.is_none() && level.is_none() && e < 10 {
            exp = None;
        }
    }

    ExpReading {
        exp,
        percent,
        level,
        raw: raw.trim().to_string(),
        ..Default::default()
    }
}

/// Largest plausible meso total in OCR text (Python
/// `parse_meso_text`).
pub fn parse_meso_text(text: &str) -> Option<i64> {
    MESO_TOKEN_RE
        .find_iter(text)
        .filter_map(|m| clean_int(m.as_str()))
        .max()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn python_ground_truth_cases() {
        let path = format!("{}/tests/fixtures/expected.json", env!("CARGO_MANIFEST_DIR"));
        let doc: Value =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        for case in doc["parse_exp_text"].as_array().unwrap() {
            let text = case["text"].as_str().unwrap();
            let got = parse_exp_text(text);
            assert_eq!(got.exp, case["exp"].as_i64(), "exp for {text:?}");
            assert_eq!(got.percent, case["percent"].as_f64(), "percent for {text:?}");
            assert_eq!(
                got.level.map(|l| l as i64),
                case["level"].as_i64(),
                "level for {text:?}"
            );
        }
    }

    #[test]
    fn well_formed_exp_line_shapes() {
        // The game's real line and its OCR-garbled forms.
        assert!(exp_line_well_formed("EXP 6,173 [45.01%]"));
        assert!(exp_line_well_formed("EXP 5.138 [37.46%]"));
        assert!(exp_line_well_formed("12/7021 EXP 6.204 (45.29%"));
        assert!(exp_line_well_formed("EXP 6.173145.01%1"));
        assert!(exp_line_well_formed("EXP 3.337 163.07%1"));
        // The Jan 1, 2027 live garbles: no EXP label, no
        // percent sign. Both were accepted as EXP 4284 / 105
        // by the fallback token scan before the veto.
        assert!(!exp_line_well_formed("Pie 42B4/ JOH) PAP 14.65 /7| 4S BBS)"));
        assert!(!exp_line_well_formed("hier soa 7) PAP 10S bss)"));
        // Label without a percent, percent without a label.
        assert!(!exp_line_well_formed("EXP 6,173"));
        assert!(!exp_line_well_formed("damage 45.01%"));
        assert!(!exp_line_well_formed(""));
    }

    #[test]
    fn meso_and_level_basics() {
        assert_eq!(parse_meso_text("Mesos 1,234,567"), Some(1234567));
        assert_eq!(parse_meso_text("no digits"), None);
        assert_eq!(parse_level_text("LV 16", false), Some(16));
        assert_eq!(parse_level_text("LVls", false), Some(15));
        assert_eq!(parse_level_text("garbage 42 here", false), None);
        assert_eq!(parse_level_text("14", true), Some(14));
        assert_eq!(parse_level_text("HP 8492 / MP 311", false), None);
    }
}
