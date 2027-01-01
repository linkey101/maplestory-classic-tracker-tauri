//! Level maths shared by every reader path, ported from the Python
//! app (implied_exp_requirement / nearest_table_level /
//! level_from_exp_percent / exp_level_sync_candidate /
//! restored_level / _exp_candidate_score). Percent is authoritative:
//! an EXP+percent pair proves a level only when the implied
//! requirement lands on the Classic table.

use crate::exp_needed;

/// Python `round()` (banker's rounding, half to even) for the places
/// the Python geometry code relies on it.
pub fn py_round(x: f64) -> i64 {
    let floor = x.floor();
    let diff = x - floor;
    if diff < 0.5 {
        floor as i64
    } else if diff > 0.5 {
        floor as i64 + 1
    } else if (floor as i64) % 2 == 0 {
        floor as i64
    } else {
        floor as i64 + 1
    }
}

/// Level requirement implied by an EXP total + percent pair.
pub fn implied_exp_requirement(exp: Option<f64>, percent: Option<f64>) -> Option<f64> {
    let exp = exp?;
    let percent = percent?;
    if !(exp > 0.0 && percent > 0.0 && percent <= 100.0) {
        return None;
    }
    let implied = exp * 100.0 / percent;
    (implied.is_finite() && implied > 0.0).then_some(implied)
}

/// (level, requirement, ratio) of the table entry nearest the
/// implied requirement. Ratio >= 1 (1.0 = exact).
pub fn nearest_table_level(implied: Option<f64>) -> Option<(u32, u64, f64)> {
    let implied = implied?;
    if !(implied > 0.0) || !implied.is_finite() {
        return None;
    }
    let mut best: Option<(u32, u64, f64)> = None;
    for level in 1..100u32 {
        let needed = exp_needed(level)? as f64;
        let ratio = (implied / needed).max(needed / implied);
        if best.map_or(true, |b| ratio < b.2) {
            best = Some((level, needed as u64, ratio));
        }
    }
    best
}

/// Level implied by EXP+percent, or None when it does not prove one
/// (Python default max_ratio 1.06; the reading gate uses 1.25 via
/// `validate_reading`, Auto scan consensus uses this strict form).
pub fn level_from_exp_percent(exp: i64, percent: f64) -> Option<u32> {
    level_from_exp_percent_ratio(exp, percent, 1.06)
}

pub fn level_from_exp_percent_ratio(exp: i64, percent: f64, max_ratio: f64) -> Option<u32> {
    let implied = implied_exp_requirement(Some(exp as f64), Some(percent))?;
    let nearest = nearest_table_level(Some(implied))?;
    if nearest.2 > max_ratio {
        return None;
    }
    if exp > nearest.1 as i64 {
        return None;
    }
    Some(nearest.0)
}

/// How far an (exp, percent) pair's implied requirement sits from
/// the nearest table requirement, as a ratio (Python
/// `_exp_candidate_score`). 1.0 is exact; infinity when unprovable.
pub fn exp_candidate_score(exp: Option<i64>, percent: Option<f64>) -> f64 {
    let implied = implied_exp_requirement(exp.map(|e| e as f64), percent);
    match nearest_table_level(implied) {
        Some((_, _, ratio)) => ratio,
        None => f64::INFINITY,
    }
}

/// Percent-authoritative rescue (Dec 31, 2026 rework): the
/// bracket percent is read from its own glyphs and is
/// authoritative. When the level is known, the displayed
/// percent (2 dp) pins the true EXP to the integers v with
/// round(v / needed * 100, 2) == percent — usually a range of
/// one or two values. If the candidate EXP falls outside that
/// range but a pinned value differs from it by a single digit
/// (the classic 8-read-as-3 error: Bruno's real read 5,133 at
/// 37.46% on Lv 18, where only 5,138 is consistent), return
/// the pinned value instead of rejecting the read wholesale.
/// Returns None when no pinned value is a one-digit neighbour
/// of the candidate (a genuinely inconsistent read).
pub fn percent_rescue(exp: i64, percent: f64, level: u32) -> Option<i64> {
    let needed = exp_needed(level)? as i64;
    if exp <= 0 || !(percent > 0.0 && percent <= 100.0) || needed <= 0 {
        return None;
    }
    // Displayed percent is the true value rounded to 2 dp;
    // widen by a hair for float safety.
    let lo = ((percent - 0.0051) / 100.0 * needed as f64).ceil() as i64;
    let hi = ((percent + 0.0051) / 100.0 * needed as f64).floor() as i64;
    if lo > hi {
        return None;
    }
    if (lo..=hi).contains(&exp) {
        return Some(exp); // already consistent
    }
    let one_digit_neighbour = |a: i64, b: i64| -> bool {
        let (a, b) = (a.to_string(), b.to_string());
        a.len() == b.len()
            && a.chars().zip(b.chars()).filter(|(x, y)| x != y).count() == 1
    };
    let pinned: Vec<i64> = (lo..=hi).filter(|v| one_digit_neighbour(exp, *v)).collect();
    if pinned.len() == 1 {
        Some(pinned[0])
    } else {
        None
    }
}

/// Single-source level from a clean EXP+percent pair (v0.9.18).
/// Upward / near corrections sync at once; a far drop below the
/// current or last proven level never syncs from one pair.
///
/// LEVEL JUMP GUARD (Jan 1, 2027): a sync candidate may never
/// exceed the highest proven level (current or last known) by
/// more than one. On Jan 1 a poisoned state walked the stored
/// level from 18 to 80 (requirement 3,517,093) on garbage
/// pairs whose implied level was far above the proven one;
/// a genuine level-up is always exactly +1, and anything
/// larger belongs to the deliberate repair/self-heal paths,
/// never to per-read sync.
pub fn exp_level_sync_candidate(
    exp: i64,
    percent: f64,
    current: Option<u32>,
    last_known: Option<u32>,
) -> Option<u32> {
    let candidate = level_from_exp_percent(exp, percent)?;
    if let Some(cur) = current {
        if (candidate as i64) < (cur as i64) - 2 {
            return None;
        }
    }
    if let Some(known) = last_known {
        if (candidate as i64) < (known as i64) - 2 {
            return None;
        }
    }
    let proven_ceiling = match (current, last_known) {
        (Some(c), Some(k)) => Some(c.max(k)),
        (Some(c), None) => Some(c),
        (None, Some(k)) => Some(k),
        (None, None) => None,
    };
    if let Some(ceiling) = proven_ceiling {
        if candidate > ceiling + 1 {
            return None;
        }
    }
    Some(candidate)
}

/// Startup level: last proven level beats a stale low field.
pub fn restored_level(field_level: Option<u32>, last_known: Option<u32>) -> Option<u32> {
    match (field_level, last_known) {
        (field, Some(known)) => {
            if field.map_or(true, |f| (f as i64) < (known as i64) - 2) {
                Some(known)
            } else {
                field.or(Some(known))
            }
        }
        (field, None) => field,
    }
}

/// Python `f"{value:,}"` thousands grouping.
pub fn fmt_int(value: i64) -> String {
    let negative = value < 0;
    let digits = value.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if negative {
        format!("-{out}")
    } else {
        out
    }
}

/// Python `clean_int`: digits only, None when there are none.
pub fn clean_int(text: &str) -> Option<i64> {
    let digits: String = text.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        None
    } else {
        digits.parse::<i64>().ok()
    }
}

/// difflib.SequenceMatcher ratio (Ratcliff-Obershelp longest-match
/// recursion), as Python uses it for fuzzy name matching. Strings
/// here are short (item names, identity lines), so difflib's
/// autojunk heuristic (only active for inputs over 200 chars) never
/// engages on this data.
pub fn sequence_ratio(a: &str, b: &str) -> f64 {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let total = a.len() + b.len();
    if total == 0 {
        return 1.0;
    }
    let matches = matching_blocks_total(&a, &b);
    2.0 * matches as f64 / total as f64
}

fn longest_match(a: &[char], b: &[char]) -> (usize, usize, usize) {
    // (a_start, b_start, size) of the longest contiguous match.
    let mut best = (0usize, 0usize, 0usize);
    // b2j index like difflib.
    let mut b2j: std::collections::HashMap<char, Vec<usize>> = std::collections::HashMap::new();
    for (j, ch) in b.iter().enumerate() {
        b2j.entry(*ch).or_default().push(j);
    }
    let mut j2len: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
    for (i, ca) in a.iter().enumerate() {
        let mut newj2len: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
        if let Some(js) = b2j.get(ca) {
            for &j in js {
                let k = j2len.get(&(j.wrapping_sub(1))).copied().unwrap_or(0) + 1;
                newj2len.insert(j, k);
                if k > best.2 {
                    best = (i + 1 - k, j + 1 - k, k);
                }
            }
        }
        j2len = newj2len;
    }
    best
}

fn matching_blocks_total(a: &[char], b: &[char]) -> usize {
    if a.is_empty() || b.is_empty() {
        return 0;
    }
    let (ai, bi, size) = longest_match(a, b);
    if size == 0 {
        return 0;
    }
    matching_blocks_total(&a[..ai], &b[..bi])
        + size
        + matching_blocks_total(&a[ai + size..], &b[bi + size..])
}

/// difflib quick_ratio: upper bound from character multiset overlap.
pub fn sequence_quick_ratio(a: &str, b: &str) -> f64 {
    let total = a.chars().count() + b.chars().count();
    if total == 0 {
        return 1.0;
    }
    let mut counts: std::collections::HashMap<char, i64> = std::collections::HashMap::new();
    for c in a.chars() {
        *counts.entry(c).or_default() += 1;
    }
    let mut matches = 0i64;
    for c in b.chars() {
        let n = counts.get(&c).copied().unwrap_or(0);
        if n > 0 {
            matches += 1;
            counts.insert(c, n - 1);
        }
    }
    2.0 * matches as f64 / total as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_proofs_match_python() {
        // From the Python suite: 5,807 at 52.60% proves Lv 17; the
        // clipped 807 at the same percent proves nothing.
        assert_eq!(level_from_exp_percent(5807, 52.60), Some(17));
        assert_eq!(level_from_exp_percent(807, 52.60), None);
        assert_eq!(level_from_exp_percent(2513, 59.83), Some(13));
        assert_eq!(level_from_exp_percent(2774, 31.38), Some(16));
        // Sync candidate: far drop below last known never syncs.
        assert_eq!(exp_level_sync_candidate(5807, 52.60, Some(1), Some(17)), Some(17));
        assert_eq!(exp_level_sync_candidate(100, 1.13, Some(88), Some(88)), None);
        // Jump guard (Jan 1, 2027): a pair implying Lv 80 over a
        // proven Lv 18 never syncs; the genuine +1 does; +2 does
        // not. 334 at 2.00% implies Lv 19 (needs 16,680); a pair
        // implying Lv 20 (needs 20,216): 399 at 2.00%.
        assert_eq!(exp_level_sync_candidate(334, 2.00, Some(18), Some(18)), Some(19));
        assert_eq!(exp_level_sync_candidate(399, 2.00, Some(18), Some(18)), None);
        assert_eq!(exp_level_sync_candidate(317709, 9.03, Some(18), Some(18)), None);
        assert_eq!(restored_level(Some(1), Some(17)), Some(17));
        assert_eq!(restored_level(Some(16), Some(17)), Some(16));
        assert!((exp_candidate_score(Some(2513), Some(59.83)) - 1.0).abs() < 0.01);
    }

    #[test]
    fn percent_rescue_pins_bruno_value() {
        // Bruno's real Dec 31, 2026 read: OCR gave 5,133 at
        // 37.46% with Lv 18 known (needs 13,716). The percent
        // pins EXP to [5137.2, 5138.6], so 5,138 is the only
        // consistent value and a one-digit neighbour of 5,133.
        assert_eq!(percent_rescue(5133, 37.46, 18), Some(5138));
        // A consistent read passes through unchanged.
        assert_eq!(percent_rescue(5138, 37.46, 18), Some(5138));
        assert_eq!(percent_rescue(2513, 59.83, 13), Some(2513));
        // A read that is not a one-digit neighbour of any
        // pinned value stays rejected.
        assert_eq!(percent_rescue(4000, 37.46, 18), None);
        assert_eq!(percent_rescue(9133, 37.46, 18), None);
        // No known level, no rescue.
        assert_eq!(percent_rescue(5133, 37.46, 0), None);
    }

    #[test]
    fn difflib_ratio_parity() {
        // Values cross-checked against CPython difflib.
        assert!((sequence_ratio("squishy liquid", "squishy liquid") - 1.0).abs() < 1e-9);
        assert!((sequence_ratio("abcd", "abce") - 0.75).abs() < 1e-9);
        assert!((sequence_ratio("kitten", "sitting") - 8.0 / 13.0).abs() < 1e-9);
        // Verified against CPython difflib directly.
        assert!((sequence_ratio("hennessy", "henesys") - 0.8).abs() < 1e-9);
        assert!((sequence_ratio("magician", "magiciaan") - 0.9411764705882353).abs() < 1e-9);
        assert!((sequence_quick_ratio("hennessy", "henesys") - 0.9333333333333333).abs() < 1e-9);
        assert!(sequence_quick_ratio("abcd", "abce") >= sequence_ratio("abcd", "abce"));
    }
}
