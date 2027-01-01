//! Digit-line reading for the new pipeline — programme stage 4
//! (research report 2027-01-01, §2b/§2c and §7 step 4).
//!
//! Segments a line image (bright text on dark; callers invert
//! the meso panel first) into glyph bitmaps, classifies each
//! glyph with the tiny CNN (cnn.rs), and falls back to
//! max-over-±2px-shift NCC against the extracted real glyph
//! sprites when the CNN is unsure. A glyph neither method can
//! read becomes '?' with confidence 0, so the caller's gates
//! reject the line rather than guess — wrong-but-plausible is
//! the failure this design refuses.
//!
//! This module only turns pixels into a string plus a
//! confidence. Whether the string may be believed (EXP-table
//! percent check, format, monotonicity) is the gate layer's job
//! (levelmath.rs / gate.rs), exactly as the research prescribes.

use crate::cnn::{render_cell, DigitCnn, CLASS_LABELS};
use crate::fontglyphs::{GlyphTemplate, MESO_GLYPHS, STATUS_GLYPHS};
use crate::reader::Gray;

/// CNN winner probability below which the NCC fallback gets its
/// say for that glyph.
const CNN_TRUST: f32 = 0.60;
/// NCC fallback acceptance: score and margin over the runner-up
/// label.
const NCC_ACCEPT: f64 = 0.88;
const NCC_MARGIN: f64 = 0.03;

#[derive(Debug, Clone)]
pub struct LineRead {
    pub text: String,
    /// Weakest glyph confidence in the line (0 when any glyph is
    /// unreadable).
    pub confidence: f64,
    pub glyph_count: usize,
}

/// One segmented glyph: its bitmap (original gray values, bbox
/// crop) and bbox in line coordinates.
#[derive(Debug, Clone)]
pub struct GlyphBox {
    pub bitmap: Gray,
    pub x1: u32,
    pub x2: u32,
}

/// Segment a bright-on-dark line into glyph bitmaps, sorted by
/// x. Components whose x-ranges overlap by more than half the
/// narrower width are merged (a glyph and its drop shadow, or a
/// broken glyph, present as stacked components).
pub fn segment_glyphs(line: &Gray) -> Vec<GlyphBox> {
    if line.width == 0 || line.height == 0 {
        return Vec::new();
    }
    let mut sorted_px: Vec<u8> = line.px.clone();
    sorted_px.sort_unstable();
    let median = sorted_px[sorted_px.len() / 2] as i32;
    let max = *sorted_px.last().unwrap() as i32;
    let thr = (median + (max - median) * 45 / 100).max(median + 25);
    let (w, h) = (line.width as usize, line.height as usize);
    let mut mask: Vec<bool> = line.px.iter().map(|&p| (p as i32) > thr).collect();
    // Drop horizontal rule rows: a row whose ink spans most of
    // the width in one run is a panel frame line or bevel (the
    // status strip crop catches the EXP bar's top border under
    // the text, and it bridges every glyph into one component).
    // A digit row never looks like that.
    for y in 0..h {
        let row = &mask[y * w..(y + 1) * w];
        let ink = row.iter().filter(|&&m| m).count();
        if ink * 5 > w * 3 {
            let (mut run, mut longest) = (0usize, 0usize);
            for &m in row {
                run = if m { run + 1 } else { 0 };
                longest = longest.max(run);
            }
            if longest * 5 > w * 3 {
                for m in &mut mask[y * w..(y + 1) * w] {
                    *m = false;
                }
            }
        }
    }
    let mut owner = vec![u32::MAX; w * h];
    let mut components: Vec<Vec<usize>> = Vec::new();
    for start in 0..w * h {
        if !mask[start] || owner[start] != u32::MAX {
            continue;
        }
        let id = components.len() as u32;
        let mut stack = vec![start];
        let mut cells = Vec::new();
        owner[start] = id;
        while let Some(idx) = stack.pop() {
            cells.push(idx);
            let (x, y) = (idx % w, idx / w);
            for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                    if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                        continue;
                    }
                    let nidx = ny as usize * w + nx as usize;
                    if mask[nidx] && owner[nidx] == u32::MAX {
                        owner[nidx] = id;
                        stack.push(nidx);
                    }
                }
            }
        }
        if cells.len() >= 2 {
            components.push(cells);
        }
    }
    // Bounding boxes, then x-overlap merging.
    let mut boxes: Vec<(u32, u32, u32, u32, Vec<usize>)> = components
        .into_iter()
        .map(|cells| {
            let (mut x1, mut y1, mut x2, mut y2) = (u32::MAX, u32::MAX, 0u32, 0u32);
            for &idx in &cells {
                let (x, y) = (idx as u32 % line.width, idx as u32 / line.width);
                x1 = x1.min(x);
                x2 = x2.max(x);
                y1 = y1.min(y);
                y2 = y2.max(y);
            }
            (x1, y1, x2, y2, cells)
        })
        .collect();
    boxes.sort_by_key(|b| b.0);
    let mut merged: Vec<(u32, u32, u32, u32, Vec<usize>)> = Vec::new();
    for b in boxes {
        if let Some(last) = merged.last_mut() {
            let overlap = (last.2.min(b.2) + 1).saturating_sub(last.0.max(b.0));
            let narrower = (last.2 - last.0 + 1).min(b.2 - b.0 + 1);
            if narrower > 0 && overlap * 2 > narrower {
                last.0 = last.0.min(b.0);
                last.1 = last.1.min(b.1);
                last.2 = last.2.max(b.2);
                last.3 = last.3.max(b.3);
                last.4.extend(b.4);
                continue;
            }
        }
        merged.push(b);
    }
    merged
        .into_iter()
        .map(|(x1, y1, x2, y2, cells)| {
            let (bw, bh) = (x2 - x1 + 1, y2 - y1 + 1);
            let mut px = vec![0u8; (bw * bh) as usize];
            for idx in cells {
                let (x, y) = (idx as u32 % line.width, idx as u32 / line.width);
                px[((y - y1) * bw + (x - x1)) as usize] = line.px[idx];
            }
            GlyphBox {
                bitmap: Gray {
                    width: bw,
                    height: bh,
                    px,
                },
                x1,
                x2,
            }
        })
        .collect()
}

/// Render a sprite into the 16x16 cell at a pixel offset (the
/// max-over-shift NCC fallback searches these offsets).
fn render_cell_shifted(glyph: &Gray, dx: i32, dy: i32) -> [f32; 256] {
    let base = render_cell(glyph);
    if dx == 0 && dy == 0 {
        return base;
    }
    let mut out = [0f32; 256];
    for y in 0..16i32 {
        for x in 0..16i32 {
            let (sx, sy) = (x - dx, y - dy);
            if (0..16).contains(&sx) && (0..16).contains(&sy) {
                out[(y * 16 + x) as usize] = base[(sy * 16 + sx) as usize];
            }
        }
    }
    out
}

fn pearson(a: &[f32; 256], b: &[f32; 256]) -> f64 {
    let (mut ma, mut mb) = (0f64, 0f64);
    for i in 0..256 {
        ma += a[i] as f64;
        mb += b[i] as f64;
    }
    ma /= 256.0;
    mb /= 256.0;
    let (mut cov, mut va, mut vb) = (0f64, 0f64, 0f64);
    for i in 0..256 {
        let (da, db) = (a[i] as f64 - ma, b[i] as f64 - mb);
        cov += da * db;
        va += da * da;
        vb += db * db;
    }
    if va <= 0.0 || vb <= 0.0 {
        return 0.0;
    }
    cov / (va.sqrt() * vb.sqrt())
}

/// NCC fallback: best (label, score) for a cell over all real
/// glyph sprites and ±2px shifts.
fn ncc_best(cell: &[f32; 256]) -> (String, f64, f64) {
    let mut best: (String, f64) = (String::new(), f64::MIN);
    let mut second = f64::MIN;
    let sprites: &[&[GlyphTemplate]] = &[STATUS_GLYPHS, MESO_GLYPHS];
    for set in sprites {
        for sprite in set.iter() {
            let label = sprite.ch.to_string();
            if !CLASS_LABELS.contains(&label.as_str()) {
                continue;
            }
            let bitmap = sprite.bitmap();
            for dy in -2..=2 {
                for dx in -2..=2 {
                    let cand = render_cell_shifted(&bitmap, dx, dy);
                    let score = pearson(cell, &cand);
                    if score > best.1 {
                        if best.0 != label {
                            second = second.max(best.1);
                        }
                        best = (label.clone(), score);
                    } else if label != best.0 && score > second {
                        second = score;
                    }
                }
            }
        }
    }
    (best.0, best.1, second)
}

/// Classify one segmented glyph. Returns (label, confidence);
/// label is "?" when neither method can read it.
pub fn classify_glyph(glyph: &Gray, cnn: &DigitCnn) -> (String, f64) {
    let cell = render_cell(glyph);
    let (idx, prob, _) = cnn.classify(&cell);
    let cnn_label = cnn.classes[idx].clone();
    if prob >= CNN_TRUST && cnn_label != "other" {
        return (cnn_label, prob as f64);
    }
    let (label, score, second) = ncc_best(&cell);
    if score >= NCC_ACCEPT && score - second >= NCC_MARGIN {
        return (label, score);
    }
    if cnn_label != "other" && prob >= 0.35 {
        // Weak CNN read with no NCC rescue: keep it, but at its
        // true (low) confidence — the line gate decides.
        return (cnn_label, prob as f64);
    }
    ("?".to_string(), 0.0)
}

/// Read a whole digit line. Leading/trailing unreadable glyphs
/// (e.g. the EXP label block at the edge of a generous crop) are
/// trimmed; an unreadable glyph in the middle poisons the
/// confidence to 0 so the line is rejected downstream.
pub fn read_number_line(line: &Gray, cnn: &DigitCnn) -> Option<LineRead> {
    let glyphs = segment_glyphs(line);
    if glyphs.is_empty() {
        return None;
    }
    let mut parts: Vec<(String, f64)> = glyphs
        .iter()
        .map(|g| classify_glyph(&g.bitmap, cnn))
        .collect();
    while parts.first().map(|p| p.0 == "?").unwrap_or(false) {
        parts.remove(0);
    }
    while parts.last().map(|p| p.0 == "?").unwrap_or(false) {
        parts.pop();
    }
    if parts.is_empty() {
        return None;
    }
    let confidence = parts.iter().map(|p| p.1).fold(1.0f64, f64::min);
    let text: String = parts.iter().map(|p| p.0.as_str()).collect();
    Some(LineRead {
        text,
        confidence,
        glyph_count: parts.len(),
    })
}

/// Parse a read EXP line ("6.173 [45.01%]", separators may be
/// '.' or ',') into (exp, percent). The dot/comma ambiguity at
/// 3 px is real (see bench/digit-cnn-training.md), so position
/// is the grammar: in the integer part both are thousands
/// separators and are stripped; in the percent part the first
/// separator IS the decimal point.
pub fn parse_exp_line(text: &str) -> Option<(u64, f64)> {
    let lb = text.find('[')?;
    let exp: String = text[..lb]
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect();
    if exp.is_empty() {
        return None;
    }
    let rest = &text[lb + 1..];
    let mut pct = String::new();
    let mut seen_sep = false;
    for c in rest.chars() {
        if c.is_ascii_digit() {
            pct.push(c);
        } else if (c == '.' || c == ',') && !seen_sep && !pct.is_empty() {
            pct.push('.');
            seen_sep = true;
        } else {
            break;
        }
    }
    if pct.is_empty() {
        return None;
    }
    Some((exp.parse().ok()?, pct.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fontglyphs::STATUS_GLYPHS;

    #[test]
    fn parses_exp_line_with_either_separator() {
        assert_eq!(parse_exp_line("6.173[45.01%]"), Some((6173, 45.01)));
        assert_eq!(parse_exp_line("6,173[45,01%]"), Some((6173, 45.01)));
        assert_eq!(parse_exp_line("204[45.23%]"), Some((204, 45.23)));
        assert_eq!(parse_exp_line("no bracket"), None);
        assert_eq!(parse_exp_line("[45.01%]"), None);
    }

    #[test]
    fn segments_a_rendered_digit() {
        // A real extracted '8' sprite on a dark field segments
        // into exactly one glyph.
        let eight = STATUS_GLYPHS
            .iter()
            .find(|g| g.ch == '8')
            .expect("status 8 sprite")
            .bitmap();
        let mut line = Gray::new(30, 16, 20);
        for y in 0..eight.height {
            for x in 0..eight.width {
                let v = eight.px[(y * eight.width + x) as usize];
                if v > 0 {
                    line.px[((y + 2) * 30 + x + 10) as usize] = v;
                }
            }
        }
        let glyphs = segment_glyphs(&line);
        assert_eq!(glyphs.len(), 1, "glyphs: {}", glyphs.len());
    }
}
