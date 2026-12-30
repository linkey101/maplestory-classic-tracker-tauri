//! Render-and-compare digit template engine, ported from the
//! Python app (seed digits "123589"; 0/4/6/7 auto-learn from
//! validated reads). No third-party deps: the mask, component
//! segmentation and bitmap maths mirror the PIL versions
//! (box-resize with coverage averaging, threshold > 90).
//!
//! The Learn digits UI is trimmed from the Tauri build; the
//! auto-learn ENGINE stays (PARITY 1.4). Persistence of the
//! learned store is the caller's job (the whole merged store is
//! written, exactly like Python writes seed+learned back out).

use crate::gate::ExpReading;
use crate::levelmath::exp_candidate_score;
use crate::Frame;
use serde_json::Value;
use std::collections::BTreeMap;

pub const TEMPLATE_W: usize = 12;
pub const TEMPLATE_H: usize = 16;

fn bright_at(rgba: &[u8], i: usize) -> bool {
    let r = rgba[i * 4] as i32;
    let g = rgba[i * 4 + 1] as i32;
    let b = rgba[i * 4 + 2] as i32;
    let (hi, lo) = (r.max(g).max(b), r.min(g).min(b));
    (lo > 135 && hi - lo < 60) || (r > 185 && g > 155 && b < 125)
}

fn orange_at(rgba: &[u8], i: usize) -> bool {
    let r = rgba[i * 4] as i32;
    let g = rgba[i * 4 + 1] as i32;
    let b = rgba[i * 4 + 2] as i32;
    r > 200 && g > 85 && g < 165 && b < 60
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Component {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
    pub count: usize,
    pub dot: bool,
}

impl Component {
    pub fn w(&self) -> usize { self.x1 - self.x0 }
    pub fn h(&self) -> usize { self.y1 - self.y0 }
}

fn flood_components(
    mask: &[bool],
    width: usize,
    height: usize,
) -> Vec<(usize, usize, usize, usize, usize, Vec<bool>)> {
    let mut seen = vec![false; width * height];
    let mut out = Vec::new();
    for sy in 0..height {
        for sx in 0..width {
            let start = sy * width + sx;
            if !mask[start] || seen[start] {
                continue;
            }
            let mut stack = vec![(sx, sy)];
            seen[start] = true;
            let (mut minx, mut miny, mut maxx, mut maxy) = (sx, sy, sx, sy);
            let mut pixels: Vec<(usize, usize)> = Vec::new();
            while let Some((cx, cy)) = stack.pop() {
                pixels.push((cx, cy));
                minx = minx.min(cx);
                miny = miny.min(cy);
                maxx = maxx.max(cx);
                maxy = maxy.max(cy);
                for dy in -1i32..=1 {
                    for dx in -1i32..=1 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let (nx, ny) = (cx as i32 + dx, cy as i32 + dy);
                        if nx < 0 || ny < 0 || nx >= width as i32 || ny >= height as i32 {
                            continue;
                        }
                        let ni = ny as usize * width + nx as usize;
                        if mask[ni] && !seen[ni] {
                            seen[ni] = true;
                            stack.push((nx as usize, ny as usize));
                        }
                    }
                }
            }
            let (w, h) = (maxx + 1 - minx, maxy + 1 - miny);
            let mut local = vec![false; w * h];
            for (px, py) in &pixels {
                local[(py - miny) * w + (px - minx)] = true;
            }
            out.push((minx, miny, maxx + 1, maxy + 1, pixels.len(), local));
        }
    }
    out
}

/// Connected bright components that look like digits/dots
/// (Python `segment_digit_components`): only dot/digit shapes
/// are returned, sorted by (x0, y0).
pub fn segment_digit_components(
    rgba: &[u8],
    width: usize,
    height: usize,
) -> Vec<(Component, Vec<bool>)> {
    let mask: Vec<bool> = (0..width * height).map(|i| bright_at(rgba, i)).collect();
    let mut out: Vec<(Component, Vec<bool>)> = Vec::new();
    for (x0, y0, x1, y1, count, local) in flood_components(&mask, width, height) {
        let (w, h) = (x1 - x0, y1 - y0);
        let is_dot = h <= 5 && w <= 6 && count >= 3;
        let is_digit = (6..=30).contains(&h) && (1..=24).contains(&w) && count >= 6;
        if is_dot || is_digit {
            out.push((Component { x0, y0, x1, y1, count, dot: is_dot }, local));
        }
    }
    out.sort_by_key(|(c, _)| (c.x0, c.y0));
    out
}

/// PIL `Image.resize((12, 16), BOX)` equivalent + the Python
/// threshold (> 90 of 255).
pub fn normalize_bitmap(local: &[bool], w: usize, h: usize) -> [u8; TEMPLATE_W * TEMPLATE_H] {
    let mut out = [0u8; TEMPLATE_W * TEMPLATE_H];
    if w == 0 || h == 0 {
        return out;
    }
    let sx = w as f64 / TEMPLATE_W as f64;
    let sy = h as f64 / TEMPLATE_H as f64;
    for oy in 0..TEMPLATE_H {
        for ox in 0..TEMPLATE_W {
            let (x0, x1) = (ox as f64 * sx, (ox + 1) as f64 * sx);
            let (y0, y1) = (oy as f64 * sy, (oy + 1) as f64 * sy);
            let mut total = 0.0f64;
            let mut area = 0.0f64;
            let mut py = y0.floor() as i64;
            while (py as f64) < y1 {
                if py >= 0 && (py as usize) < h {
                    let cov_y = (y1.min((py + 1) as f64) - y0.max(py as f64)).max(0.0);
                    let mut px = x0.floor() as i64;
                    while (px as f64) < x1 {
                        if px >= 0 && (px as usize) < w {
                            let cov_x = (x1.min((px + 1) as f64) - x0.max(px as f64)).max(0.0);
                            let cov = cov_x * cov_y;
                            area += cov;
                            if local[py as usize * w + px as usize] {
                                total += cov;
                            }
                        }
                        px += 1;
                    }
                }
                py += 1;
            }
            let value = if area > 0.0 { total / area * 255.0 } else { 0.0 };
            out[oy * TEMPLATE_W + ox] = if value > 90.0 { 1 } else { 0 };
        }
    }
    out
}

pub fn bitmap_score(a: &[u8; 192], b: &[u8; 192]) -> f64 {
    let same = a.iter().zip(b.iter()).filter(|(x, y)| x == y).count();
    same as f64 / 192.0
}

pub type TemplateMap = BTreeMap<char, Vec<[u8; 192]>>;

pub fn templates_from_json(text: &str) -> TemplateMap {
    let mut out: TemplateMap = BTreeMap::new();
    let Ok(doc) = serde_json::from_str::<Value>(text) else { return out };
    let Some(map) = doc.get("templates").and_then(|t| t.as_object()) else { return out };
    for (ch, bitmaps_v) in map {
        let Some(ch) = ch.chars().next().filter(|c| c.is_ascii_digit()) else { continue };
        if ch.len_utf8() != 1 {
            continue;
        }
        let Some(bitmaps) = bitmaps_v.as_array() else { continue };
        for rows_entry in bitmaps.iter().take(16) {
            let Some(rows_arr) = rows_entry.as_array() else { continue };
            if rows_arr.len() != TEMPLATE_H {
                continue;
            }
            let mut bmp = [0u8; 192];
            let mut ok = true;
            for (y, row) in rows_arr.iter().enumerate() {
                let Some(s) = row.as_str() else { ok = false; break };
                if s.len() != TEMPLATE_W || !s.chars().all(|c| c == '0' || c == '1') {
                    ok = false;
                    break;
                }
                for (x, c) in s.chars().enumerate() {
                    bmp[y * TEMPLATE_W + x] = if c == '1' { 1 } else { 0 };
                }
            }
            if ok {
                out.entry(ch).or_default().push(bmp);
            }
        }
    }
    out
}

pub fn templates_to_json(templates: &TemplateMap) -> String {
    let mut map = serde_json::Map::new();
    for (ch, bitmaps) in templates {
        let arr: Vec<Value> = bitmaps
            .iter()
            .map(|bmp| {
                let rows: Vec<Value> = (0..TEMPLATE_H)
                    .map(|y| {
                        let s: String = (0..TEMPLATE_W)
                            .map(|x| if bmp[y * TEMPLATE_W + x] == 1 { '1' } else { '0' })
                            .collect();
                        Value::String(s)
                    })
                    .collect();
                Value::Array(rows)
            })
            .collect();
        map.insert(ch.to_string(), Value::Array(arr));
    }
    serde_json::json!({ "templates": map }).to_string()
}

pub fn coverage(templates: &TemplateMap) -> String {
    "0123456789"
        .chars()
        .filter(|c| templates.get(c).map_or(false, |v| !v.is_empty()))
        .collect()
}

/// (best char, best score, margin over runner-up). Python
/// `classify_digit` (ties broken by higher char, as Python's
/// reverse sort on (score, char) does).
pub fn classify_digit(bitmap: &[u8; 192], templates: &TemplateMap) -> (Option<char>, f64, f64) {
    let mut scored: Vec<(f64, char)> = Vec::new();
    for (ch, bitmaps) in templates {
        if bitmaps.is_empty() {
            continue;
        }
        let best = bitmaps.iter().map(|b| bitmap_score(bitmap, b)).fold(0.0f64, f64::max);
        scored.push((best, *ch));
    }
    if scored.is_empty() {
        return (None, 0.0, 0.0);
    }
    scored.sort_by(|a, b| b.partial_cmp(a).unwrap());
    let (best_score, best_char) = scored[0];
    let margin = best_score - if scored.len() > 1 { scored[1].0 } else { 0.0 };
    (Some(best_char), best_score, margin)
}

#[derive(Debug, Clone)]
pub struct SeqItem {
    pub comp: Component,
    pub bitmap: [u8; 192],
    pub ch: Option<char>,
    pub score: f64,
    pub margin: f64,
}

/// Classify every digit/dot component, left to right (Python
/// `template_digit_sequence`).
pub fn template_digit_sequence(frame: &Frame, templates: &TemplateMap) -> Vec<SeqItem> {
    let comps = segment_digit_components(&frame.rgba, frame.width as usize, frame.height as usize);
    let mut out = Vec::new();
    for (comp, local) in comps {
        let bitmap = normalize_bitmap(&local, comp.w(), comp.h());
        if comp.dot {
            out.push(SeqItem { comp, bitmap, ch: Some('.'), score: 1.0, margin: 1.0 });
        } else {
            let (ch, score, margin) = classify_digit(&bitmap, templates);
            out.push(SeqItem { comp, bitmap, ch, score, margin });
        }
    }
    out
}

fn sequence_confident(items: &[SeqItem], min_score: f64, avg_score: f64) -> bool {
    let digits: Vec<&SeqItem> = items.iter().filter(|i| i.ch != Some('.')).collect();
    if digits.is_empty() || digits.iter().any(|i| i.ch.is_none()) {
        return false;
    }
    let scores: Vec<f64> = digits.iter().map(|i| i.score).collect();
    scores.iter().all(|s| *s >= min_score)
        && scores.iter().sum::<f64>() / scores.len() as f64 >= avg_score
}

fn over_requirement(exp: i64, level: Option<u32>) -> bool {
    match level.and_then(crate::exp_needed) {
        Some(needed) => exp > needed as i64,
        None => false,
    }
}

fn decimal_shift_fit(exp: i64, percent: f64, level: Option<u32>) -> Option<i64> {
    let needed = level.and_then(crate::exp_needed)? as i64;
    if exp == 0 {
        return None;
    }
    for shift in [exp / 10, exp / 100] {
        if shift > 0 && shift <= needed && percent != 0.0
            && exp_candidate_score(Some(shift), Some(percent)) <= 1.03
        {
            return Some(shift);
        }
    }
    None
}

/// EXP + percent from digit templates (Python
/// `template_exp_reading`).
pub fn template_exp_reading(
    frame: &Frame,
    templates: &TemplateMap,
    level: Option<u32>,
) -> Option<ExpReading> {
    let mut sequence: Vec<SeqItem> = template_digit_sequence(frame, templates)
        .into_iter()
        .filter(|i| i.ch == Some('.') || i.score >= 0.65)
        .collect();
    while sequence.last().map_or(false, |i| i.ch == Some('.')) {
        sequence.pop();
    }
    let text: String = sequence.iter().map(|i| i.ch.unwrap_or('?')).collect();
    let chars: Vec<char> = text.chars().collect();
    let mut best: Option<(f64, i64, f64, usize)> = None; // score, exp, pct, start
    for start in 0..chars.len() {
        let candidate = &chars[start..];
        for pct_len in [1usize, 2, 3] {
            if candidate.len() < pct_len + 3 {
                continue;
            }
            let split = candidate.len() - (pct_len + 2);
            let mut exp_text: String = candidate[..split].iter().collect();
            while exp_text.ends_with('.') {
                exp_text.pop();
            }
            let pct_digits: String = candidate[split..].iter().collect();
            if !pct_digits.chars().all(|c| c.is_ascii_digit())
                || exp_text.is_empty()
                || !exp_text.chars().next().unwrap().is_ascii_digit()
                || exp_text.contains("..")
            {
                continue;
            }
            let pct_int: String = pct_digits[..pct_len].to_string();
            let pct_frac: String = pct_digits[pct_len..].to_string();
            let Ok(percent) = format!("{pct_int}.{pct_frac}").parse::<f64>() else { continue };
            let exp_digits: String = exp_text.chars().filter(|c| *c != '.').collect();
            let Ok(exp) = exp_digits.parse::<i64>() else { continue };
            if exp == 0 || !(0.0..=100.0).contains(&percent) {
                continue;
            }
            let score = exp_candidate_score(Some(exp), Some(percent));
            if best.map_or(true, |(bs, _, _, _)| score < bs) {
                best = Some((score, exp, percent, start));
            }
        }
    }
    let (score, mut exp, percent, start) = best?;
    if score > 1.03 {
        return None;
    }
    let used = &sequence[start..];
    if !sequence_confident(used, 0.80, 0.87) {
        return None;
    }
    if !used.is_empty() {
        let first = &used[0];
        let fh = first.comp.h() as i64;
        for item in &sequence[..start] {
            let ih = item.comp.h() as i64;
            let gap = first.comp.x0 as i64 - item.comp.x1 as i64;
            if item.ch.is_some()
                && item.ch != Some('.')
                && item.score >= 0.80
                && (ih - fh).abs() <= (2.0f64.max(0.25 * fh as f64)) as i64
                && (-2 <= gap && gap <= 6i64.max(fh))
            {
                return None;
            }
        }
        for pair in used.windows(2) {
            let lh = pair[0].comp.h();
            if pair[1].comp.x0 as i64 - pair[0].comp.x1 as i64
                > 18i64.max((2.5 * lh as f64) as i64)
            {
                return None;
            }
        }
    }
    if over_requirement(exp, level) {
        exp = decimal_shift_fit(exp, percent, level)?;
    }
    Some(ExpReading {
        exp: Some(exp),
        percent: Some(percent),
        raw: format!("EXP {} [{}%] (template)", crate::levelmath::fmt_int(exp), fmt_pct(percent)),
        ..Default::default()
    })
}

fn fmt_pct(p: f64) -> String {
    // Python f"{percent:.2f}"
    format!("{p:.2}")
}

/// Plain digit run (Python `template_number_reading`):
/// (value, mean confidence).
pub fn template_number_reading(
    frame: &Frame,
    templates: &TemplateMap,
    max_digits: usize,
) -> (Option<i64>, f64) {
    let sequence: Vec<SeqItem> = template_digit_sequence(frame, templates)
        .into_iter()
        .filter(|i| i.ch != Some('.'))
        .collect();
    if sequence.is_empty() || sequence.len() > max_digits {
        return (None, 0.0);
    }
    if !sequence_confident(&sequence, 0.84, 0.90) {
        return (None, 0.0);
    }
    let text: String = sequence.iter().map(|i| i.ch.unwrap()).collect();
    let confidence = sequence.iter().map(|i| i.score).sum::<f64>() / sequence.len() as f64;
    (text.parse().ok(), confidence)
}

/// Orange LV badge rectangles in a status-bar image (Python
/// `_orange_badge_boxes`).
pub fn orange_badge_boxes(frame: &Frame) -> Vec<(usize, usize, usize, usize)> {
    let mask: Vec<bool> = (0..frame.width * frame.height)
        .map(|i| orange_at(&frame.rgba, i as usize))
        .collect();
    let mut boxes: Vec<(usize, usize, usize, usize)> = flood_components(&mask, frame.width as usize, frame.height as usize)
        .into_iter()
        .filter(|(x0, y0, x1, y1, count, _)| {
            let (w, h) = (x1 - x0, y1 - y0);
            (10..=34).contains(&w) && (10..=34).contains(&h) && *count >= 60
        })
        .map(|(x0, y0, x1, y1, _, _)| (x0, y0, x1, y1))
        .collect();
    boxes.sort();
    boxes
}

/// Level from the orange LV badge boxes (Python
/// `template_level_from_strip`): (level, raw label).
pub fn template_level_from_strip(
    frame: &Frame,
    templates: &TemplateMap,
) -> Option<(u32, String)> {
    let boxes = orange_badge_boxes(frame);
    for pair in boxes.windows(2) {
        let (first, second) = (pair[0], pair[1]);
        if (first.1 as i64 - second.1 as i64).abs() > 3
            || !(0..=8).contains(&(second.0 as i64 - first.2 as i64))
        {
            continue;
        }
        let mut digits = String::new();
        let mut ok = true;
        for box_ in [first, second] {
            let crop = crate::reader::frame_from(frame, box_.0, box_.1, box_.2 - box_.0, box_.3 - box_.1);
            let (value, _) = template_number_reading(&crop, templates, 1);
            match value {
                Some(v) => digits.push_str(&v.to_string()),
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if ok && digits.len() == 2 {
            if let Ok(level) = digits.parse::<u32>() {
                if (1..=100).contains(&level) {
                    return Some((level, format!("LV {level} (template badge)")));
                }
            }
        }
    }
    None
}

/// Learn digit bitmaps from a frame with known text (Python
/// `learn_digit_templates`). Mutates the merged store; the
/// caller persists it. Returns how many new templates stored.
pub fn learn_digit_templates(
    templates: &mut TemplateMap,
    frame: &Frame,
    expected: &str,
    max_width: usize,
) -> usize {
    let expected_digits: Vec<char> =
        expected.chars().filter(|c| c.is_ascii_digit()).collect();
    let mut sequence: Vec<(Component, [u8; 192])> =
        segment_digit_components(&frame.rgba, frame.width as usize, frame.height as usize)
            .into_iter()
            .filter(|(c, _)| !c.dot && c.w() <= max_width)
            .map(|(c, local)| (c, normalize_bitmap(&local, c.w(), c.h())))
            .collect();
    if sequence.len() > expected_digits.len() && !expected_digits.is_empty() {
        let run_start = sequence.len() - expected_digits.len();
        let extra_last = sequence[run_start - 1].0;
        let run_first = sequence[run_start].0;
        let run_h = run_first.h() as i64;
        let gap = run_first.x0 as i64 - extra_last.x1 as i64;
        if gap <= 6i64.max(run_h) {
            return 0;
        }
        sequence = sequence.split_off(run_start);
    }
    if expected_digits.is_empty() || sequence.len() != expected_digits.len() {
        return 0;
    }
    let heights: Vec<usize> = sequence.iter().map(|(c, _)| c.h()).collect();
    let hmax = *heights.iter().max().unwrap();
    let hmin = *heights.iter().min().unwrap();
    if hmax - hmin > 4usize.max((0.4 * hmax as f64) as usize) {
        return 0;
    }
    for pair in sequence.windows(2) {
        let lh = pair[0].0.h();
        if pair[1].0.x0 as i64 - pair[0].0.x1 as i64 > 18i64.max((2.5 * lh as f64) as i64) {
            return 0;
        }
    }
    let mut learned = 0usize;
    for ((_, bitmap), ch) in sequence.iter().zip(expected_digits.iter()) {
        let known = templates.entry(*ch).or_default();
        if known.iter().any(|old| bitmap_score(bitmap, old) > 0.97) {
            continue;
        }
        if known.len() >= 8 {
            known.remove(0);
        }
        known.push(*bitmap);
        learned += 1;
    }
    learned
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::frame_from_rgba;

    fn load_fixture(name: &str) -> (Frame, Value) {
        let dir = format!("{}/tests/fixtures", env!("CARGO_MANIFEST_DIR"));
        let doc: Value = serde_json::from_str(
            &std::fs::read_to_string(format!("{dir}/expected.json")).unwrap(),
        )
        .unwrap();
        let meta = &doc["frames"][name];
        let rgba = std::fs::read(format!("{dir}/{name}.rgba")).unwrap();
        (
            frame_from_rgba(
                meta["width"].as_u64().unwrap() as usize,
                meta["height"].as_u64().unwrap() as usize,
                rgba,
            ),
            doc,
        )
    }

    fn seed_templates() -> TemplateMap {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../frontend/public/data/digit-templates-seed.json"
        );
        templates_from_json(&std::fs::read_to_string(path).expect("seed templates"))
    }

    #[test]
    fn seed_coverage_matches_python() {
        assert_eq!(coverage(&seed_templates()), "123589");
    }

    #[test]
    fn template_read_matches_python_fixture() {
        let (frame, _) = load_fixture("exp-status-crop");
        let t = seed_templates();
        let got = template_exp_reading(&frame, &t, None).expect("template read");
        assert_eq!((got.exp, got.percent), (Some(2513), Some(59.83)));
    }

    #[test]
    fn badge_level_matches_python_fixture() {
        let (frame, _) = load_fixture("status-strip-crop");
        let t = seed_templates();
        let got = template_level_from_strip(&frame, &t).expect("badge level");
        assert_eq!(got.0, 13);
    }

    #[test]
    fn templates_json_round_trip() {
        let t = seed_templates();
        let back = templates_from_json(&templates_to_json(&t));
        assert_eq!(coverage(&back), coverage(&t));
        for (ch, bitmaps) in &t {
            assert_eq!(back.get(ch).map(|v| v.len()), Some(bitmaps.len()));
            for (a, b) in bitmaps.iter().zip(back.get(ch).unwrap().iter()) {
                assert_eq!(a, b);
            }
        }
    }

    #[test]
    fn learn_refuses_misaligned_frame() {
        // The EXP crop's digit run does not align 1:1 with a
        // wrong expected string, so nothing is learned.
        let (frame, _) = load_fixture("exp-status-crop");
        let mut t = seed_templates();
        let before: usize = t.values().map(|v| v.len()).sum();
        let learned = learn_digit_templates(&mut t, &frame, "999", 10);
        assert_eq!(learned, 0);
        let after: usize = t.values().map(|v| v.len()).sum();
        assert_eq!(before, after);
    }
}
