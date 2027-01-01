//! The researched reading pipeline, wired live (Jan 1, 2027).
//!
//! Per frame: button-cluster anchor localisation (anchor.rs)
//! derives every region of interest — no discovery, no stored
//! regions — the CNN digit reader (digits.rs, NCC fallback)
//! reads the EXP line under the EXP-table percent gate, the
//! anchored panel reader (mesopanel.rs) reads inventory mesos
//! when the panel is cleanly open, and the pickup feed is read
//! from the FIXED bottom-right box with item names decided by
//! the dictionary resolver (feedocr.rs): the recogniser behind
//! the `ItemNameRecognizer` trait proposes raw strings (the
//! shell's OCR provider in this build; PP-OCR stays behind its
//! feature, unbundled), the deterministic parser handles the
//! fixed-format meso/EXP lines, and an item is credited only
//! when the resolver confirms the name. Unresolved names are
//! dropped, never guessed.
//!
//! This module turns pixels into readings. Whether a reading
//! may move a session is the engine's job (live.rs: the
//! confirmation gate, ExpTracker vetoes, the poison guards and
//! the self-heal are unchanged and apply to pipeline readings
//! exactly as to any other source).

use crate::anchor::{Anchor, Rois};
use crate::autoscan::OcrProvider;
use crate::cnn::DigitCnn;
use crate::digits::{parse_exp_line, read_number_line};
use crate::feedocr::{DictionaryResolver, ItemNameRecognizer};
use crate::levelmath::{fmt_int, level_from_exp_percent};
use crate::mesopanel::{read_mesos, MesoRead};
use crate::pickup::{parse_pickup_line, KnownItems, PickupEvent};
use crate::reader::Gray;
use crate::Frame;

/// A pipeline EXP read that passed BOTH percent gates (the
/// table gate in `validate_reading` and the strict implied-
/// level check the self-heal trusts). `confidence` is the
/// weakest glyph confidence in the line.
#[derive(Debug, Clone)]
pub struct PipelineExp {
    pub exp: u64,
    pub percent: f64,
    pub level: u32,
    pub raw: String,
    pub confidence: f64,
}

/// Minimum weakest-glyph confidence for a pipeline EXP read to
/// be marked confident (the engine's candidate path handles
/// the rest: an unconfident read needs a repeat sighting).
pub const EXP_CONFIDENT_FLOOR: f64 = 0.5;

/// Read the EXP line from the anchor-derived ROI. Returns None
/// when the line cannot be read or either percent gate refuses
/// it — a rejection, never a guess.
pub fn read_exp(frame: &Frame, rois: &Rois, cnn: &DigitCnn) -> Option<PipelineExp> {
    let gray = frame.to_gray();
    let crop = gray.crop(rois.exp_line[0], rois.exp_line[1], rois.exp_line[2], rois.exp_line[3]);
    if crop.width == 0 || crop.height == 0 {
        return None;
    }
    let line = read_number_line(&crop, cnn)?;
    let (exp, percent) = parse_exp_line(&line.text)?;
    let gate = crate::validate_reading(exp, percent);
    if !gate.accepted {
        return None;
    }
    // Strict agreement: the implied level from the strict
    // check must be the gate's level. This is the check that
    // keeps a clipped or shifted read (the Jan 1 failure
    // shape) out even when the loose table gate would pass it.
    let strict = level_from_exp_percent(exp as i64, percent)?;
    if gate.level != Some(strict) {
        return None;
    }
    Some(PipelineExp {
        exp,
        percent,
        level: strict,
        raw: format!(
            "EXP {} [{}%] (pipeline)",
            fmt_int(exp as i64),
            format!("{percent:.2}")
        ),
        confidence: line.confidence,
    })
}

/// Read the LV badge digits from the anchor-derived ROI.
/// Cross-check only: the caller must never let this set or
/// verify the level (the Jan 1 rule); it exists so a
/// disagreement can be surfaced.
pub fn read_badge(frame: &Frame, rois: &Rois, cnn: &DigitCnn) -> Option<u32> {
    let gray = frame.to_gray();
    let crop = gray.crop(rois.badge[0], rois.badge[1], rois.badge[2], rois.badge[3]);
    if crop.width == 0 || crop.height == 0 {
        return None;
    }
    let line = read_number_line(&crop, cnn)?;
    // The badge box holds the "LV." label block plus the
    // digits; the level is the trailing digit run.
    let digits: String = line
        .text
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit())
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    if digits.is_empty() || digits.len() > 3 {
        return None;
    }
    let level: u32 = digits.parse().ok()?;
    (1..=100).contains(&level).then_some(level)
}

/// Inventory mesos through the anchored panel reader, in the
/// engine's (value, raw, excluded) shape: a shop/trade window
/// is the excluded case (the amount on screen is not the
/// inventory balance); every other rejection is a plain
/// no-read with the panel reader's reason as the raw text.
pub fn read_mesos_panel(frame: &Frame, cnn: &DigitCnn) -> (Option<i64>, String, bool) {
    match read_mesos(frame, cnn) {
        MesoRead::Accepted(value) => (Some(value as i64), format!("{value} (panel)"), false),
        MesoRead::Rejected(reason) => {
            let excluded = reason == "shop or trade window open";
            (None, reason.to_string(), excluded)
        }
    }
}

// ------------------------------------------------------------ feed

/// The recogniser behind the feedocr trait in this build: the
/// shell's OCR provider read per line image (single-line mode).
/// PP-OCR implements the same trait behind its feature and is
/// not bundled (Bruno's packaging call, still open).
pub struct OcrLineRecognizer<'a> {
    pub ocr: &'a dyn OcrProvider,
}

impl ItemNameRecognizer for OcrLineRecognizer<'_> {
    fn candidates(&self, line: &Gray) -> Vec<String> {
        let frame = gray_frame(line);
        self.ocr.texts(&frame, 7, 2)
    }
}

/// A Gray image as an RGBA Frame (grayscale), for providers
/// that take frames.
pub fn gray_frame(gray: &Gray) -> Frame {
    let mut rgba = Vec::with_capacity((gray.width * gray.height * 4) as usize);
    for &v in &gray.px {
        rgba.extend_from_slice(&[v, v, v, 255]);
    }
    Frame {
        width: gray.width,
        height: gray.height,
        rgba,
    }
}

/// Segment a feed-box crop into text line images. The feed
/// text renders in the game's light face with a dark outline
/// over arbitrary scenery, so luminance alone cannot separate
/// lines over a bright background (the whole box reads as
/// ink). The text's signature is colour: bright and low
/// saturation (white/yellow/cyan UI text, the same test the
/// shell's OCR colour-mask variant encodes). Rows carrying
/// mask pixels group into lines; groups closer than a text
/// gap merge; slivers are dropped. Line images come from the
/// mask itself, tightened horizontally, so the recogniser
/// sees clean black-on-white text.
pub fn segment_feed_lines(crop: &Gray) -> Vec<Gray> {
    // Kept for compatibility with callers holding a Gray:
    // luminance-only segmentation (works over dark scenery).
    segment_bands(crop, 150, 4)
}

/// The feed text mask of a colour crop: 255 where a pixel
/// looks like UI text (bright, low saturation, or the yellow
/// meso-line face), 0 elsewhere.
pub fn feed_text_mask(crop: &Frame) -> Gray {
    let mut px = vec![0u8; (crop.width * crop.height) as usize];
    for (i, chunk) in crop.rgba.chunks_exact(4).enumerate() {
        let (r, g, b) = (chunk[0] as i32, chunk[1] as i32, chunk[2] as i32);
        let mx = r.max(g).max(b);
        let mn = r.min(g).min(b);
        // Feed text is light grey/white with a dark outline,
        // rendered translucently over the scenery, so over a
        // saturated green background its pixels keep a raised
        // saturation: the window is mx-mn < 72, wider than a
        // strict neutral test (which measured only fragments
        // of the real lines on Bruno's frames) but still far
        // below raw foliage saturation (90-130). The yellow
        // meso face gets its own clause because its blue
        // channel is genuinely low.
        let neutral = mx > 165 && mx - mn < 72;
        let yellow = r > 170 && g > 150 && b < 120 && (r - b) > 60;
        px[i] = if neutral || yellow { 255 } else { 0 };
    }
    // Morphological close (dilate then erode, 3x3): the feed
    // glyphs are thin strokes with a dark outline; closing
    // fills the 1-2 px anti-aliased seams inside a line so the
    // line's rows form one band, while the ~6 px blank leading
    // between lines stays blank.
    let closed = dilate(&Gray { width: crop.width, height: crop.height, px }, 1);
    let closed = erode(&closed, 1);
    // Density cleanup, column-aware: a real text line's mask
    // pixels cluster in glyph strokes, so in a 40 px window
    // along the row they stay sparse; a bright scenery blob
    // that passed the colour test fills its windows densely.
    // Zeroing any pixel whose 40x9 neighbourhood is more than
    // half mask removes blob interiors while leaving text
    // (and thin blob edges, which the band rules then drop).
    density_clean(&closed)
}

/// Zero mask pixels whose local neighbourhood (41x9) is more
/// than half mask: blob interiors, not glyph strokes.
fn density_clean(img: &Gray) -> Gray {
    let (w, h) = (img.width as i32, img.height as i32);
    // Integral image for O(1) window sums.
    let mut integral = vec![0u32; ((w + 1) * (h + 1)) as usize];
    let iw = (w + 1) as usize;
    for y in 0..h {
        let mut row_sum = 0u32;
        for x in 0..w {
            row_sum += (img.px[(y * w + x) as usize] > 127) as u32;
            integral[((y + 1) as usize) * iw + (x + 1) as usize] =
                integral[(y as usize) * iw + (x + 1) as usize] + row_sum;
        }
    }
    let sum = |x1: i32, y1: i32, x2: i32, y2: i32| -> u32 {
        let (x1, y1) = (x1.max(0), y1.max(0));
        let (x2, y2) = (x2.min(w), y2.min(h));
        if x2 <= x1 || y2 <= y1 {
            return 0;
        }
        let (x1, y1, x2, y2) = (x1 as usize, y1 as usize, x2 as usize, y2 as usize);
        integral[y2 * iw + x2] + integral[y1 * iw + x1]
            - integral[y1 * iw + x2]
            - integral[y2 * iw + x1]
    };
    let mut px = img.px.clone();
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            if px[i] <= 127 {
                continue;
            }
            let s = sum(x - 20, y - 4, x + 21, y + 5);
            let area = ((x + 21).min(w) - (x - 20).max(0)) * ((y + 5).min(h) - (y - 4).max(0));
            if area > 0 && (s as f64) > 0.5 * area as f64 {
                px[i] = 0;
            }
        }
    }
    Gray { width: img.width, height: img.height, px }
}

fn dilate(img: &Gray, r: i32) -> Gray {
    morph(img, r, true)
}

fn erode(img: &Gray, r: i32) -> Gray {
    morph(img, r, false)
}

fn morph(img: &Gray, r: i32, dilate: bool) -> Gray {
    let (w, h) = (img.width as i32, img.height as i32);
    let mut out = vec![0u8; img.px.len()];
    for y in 0..h {
        for x in 0..w {
            let mut v = if dilate { 0u8 } else { 255u8 };
            for dy in -r..=r {
                for dx in -r..=r {
                    let (xx, yy) = (x + dx, y + dy);
                    if xx < 0 || yy < 0 || xx >= w || yy >= h {
                        continue;
                    }
                    let p = img.px[(yy * w + xx) as usize];
                    v = if dilate { v.max(p) } else { v.min(p) };
                }
            }
            out[(y * w + x) as usize] = v;
        }
    }
    Gray { width: img.width, height: img.height, px: out }
}

/// Row-band segmentation over a binary-ish image: rows with
/// at least `min_ink` pixels above `thr` group into bands,
/// bridging fully blank gaps up to `gap_bridge` px (default
/// band logic bridges 5: a text line's internal leading is
/// ~2 px after the mask close, the inter-line leading ~6 px);
/// bands shorter than 7 px are dropped; each band is cropped
/// with 2 px padding and tightened horizontally to its ink.
fn segment_bands(img: &Gray, thr: u8, min_ink: usize) -> Vec<Gray> {
    segment_bands_gap(img, thr, min_ink, 5)
}

fn segment_bands_gap(img: &Gray, thr: u8, min_ink: usize, gap_bridge: u32) -> Vec<Gray> {
    segment_bands_gap_min(img, thr, min_ink, gap_bridge, 7)
}

fn segment_bands_gap_min(
    img: &Gray,
    thr: u8,
    min_ink: usize,
    gap_bridge: u32,
    min_height: u32,
) -> Vec<Gray> {
    if img.width == 0 || img.height == 0 {
        return Vec::new();
    }
    let w = img.width as usize;
    let mut ink_row = vec![false; img.height as usize];
    for (y, row) in img.px.chunks_exact(w).enumerate() {
        ink_row[y] = row.iter().filter(|&&p| p > thr).count() >= min_ink;
    }
    let mut groups: Vec<(u32, u32)> = Vec::new();
    let mut y = 0u32;
    while y < img.height {
        if !ink_row[y as usize] {
            y += 1;
            continue;
        }
        let start = y;
        let mut last_ink = y;
        let mut probe = y;
        // Extend through ink rows, bridging blank gaps up to
        // the bridge limit (a text line's internal leading).
        while probe < img.height {
            if ink_row[probe as usize] {
                last_ink = probe;
                y = probe;
            } else if probe - last_ink > gap_bridge {
                break;
            }
            probe += 1;
        }
        y = last_ink + 1;
        if last_ink + 1 - start >= min_height {
            groups.push((start, last_ink + 1));
        }
    }
    groups
        .into_iter()
        .map(|(y1, y2)| {
            let py1 = (y1 as i32 - 2).max(0);
            let py2 = (y2 as i32 + 2).min(img.height as i32);
            // Tighten horizontally to the band's ink.
            let (mut x1, mut x2) = (img.width as i32, 0i32);
            let iw = img.width as i32;
            for yy in py1..py2 {
                for xx in 0..iw {
                    if img.px[(yy * iw + xx) as usize] > thr {
                        x1 = x1.min(xx);
                        x2 = x2.max(xx + 1);
                    }
                }
            }
            if x2 <= x1 {
                return img.crop(0, py1, img.width as i32, py2);
            }
            img.crop((x1 - 2).max(0), py1, (x2 + 2).min(img.width as i32), py2)
        })
        .collect()
}

/// Segment the colour feed crop into line images via its
/// text mask. The mask bands use a zero blank-gap bridge:
/// after the morphological close a line's own rows are
/// contiguous, and the measured inter-line leading is ~6 px,
/// so ANY fully blank row separates lines (a bridge of even
/// 5 px merged all three real lines plus the scenery between
/// them into one 205 px band on Bruno's WGC frame).
pub fn segment_feed_lines_color(crop: &Frame) -> Vec<Gray> {
    let mask = feed_text_mask(crop);
    segment_bands_gap_min(&mask, 127, 3, 0, 8)
}

/// Quantity in an "xN" token of a feed line, if present.
fn earned_qty(text: &str) -> i64 {
    let bytes = text.as_bytes();
    for i in 0..bytes.len() {
        if bytes[i] == b'x' || bytes[i] == b'X' {
            let rest: String = text[i + 1..]
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let Ok(qty) = rest.parse::<i64>() {
                if (1..=99).contains(&qty) {
                    return qty;
                }
            }
        }
    }
    1
}

/// One feed line's worth of OCR candidates -> at most one
/// event. Fixed-format lines go through the deterministic
/// parser; an item the parser names is credited only when
/// the dictionary resolver confirms it; a line the parser
/// cannot shape can still credit an item when the resolver
/// recognises the name in it (the stage-5 garble path).
fn line_event(
    candidates: &[String],
    known: &KnownItems,
    resolver: &DictionaryResolver,
) -> Option<PickupEvent> {
    for cand in candidates {
        for segment in cand.lines() {
            let segment = segment.trim();
            if segment.is_empty() {
                continue;
            }
            if let Some(event) = parse_pickup_line(known, segment) {
                if event.kind == "item" && resolver.resolve(&event.name).is_none() {
                    // The parser's fuzzy path credited a name
                    // the stricter resolver refuses: drop it.
                    continue;
                }
                return Some(event);
            }
            if segment.to_lowercase().contains("earned") {
                if let Some(name) = resolver.resolve(segment) {
                    let mut ev = PickupEvent::new("item", earned_qty(segment));
                    ev.name = name;
                    ev.raw = segment.to_string();
                    ev.confidence = 0.85;
                    return Some(ev);
                }
            }
        }
    }
    None
}

/// Read the pickup feed from its fixed box: recognise the
/// WHOLE box (the shell provider's psm 6 multi-line pass over
/// the colour-mask variant — the route that demonstrably
/// produced the Dec 31 - Jan 1 live credits), then decide per
/// recognised text line. Per-line OCR of mask-segmented
/// fragments was tried first and measured strictly worse:
/// Tesseract at psm 7 on 11 px native text returns garbage
/// even from clean mask lines (the mask route is kept for
/// segmentation experiments and the debug tool). Events are
/// decided by the same rules either way: the deterministic
/// parser for fixed-format lines, the dictionary resolver as
/// the gate for item names, and the resolver's garble path
/// for lines the parser cannot shape.
pub fn read_feed(
    crop: &Frame,
    ocr: &dyn OcrProvider,
    known: &KnownItems,
) -> (Vec<PickupEvent>, String) {
    let resolver = DictionaryResolver::new(known);
    let mut events = Vec::new();
    let mut raw_lines: Vec<String> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for text in ocr.texts(crop, 6, 3) {
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || seen.iter().any(|s| s == line) {
                continue;
            }
            seen.push(line.to_string());
            if let Some(event) = line_event(&[line.to_string()], known, &resolver) {
                raw_lines.push(event.raw.clone());
                events.push(event);
            }
        }
        // Near-miss diagnostics: a line carrying a feed
        // keyword whose amount or name did not survive is
        // worth one stderr note in debug builds — the
        // live failure mode of this reader is silence.
        #[cfg(debug_assertions)]
        for line in text.lines() {
            let l = line.to_lowercase();
            if (l.contains("meso") || l.contains("earned") || l.contains("received"))
                && line_event(&[line.trim().to_string()], known, &resolver).is_none()
            {
                eprintln!("feed near-miss (no credit): {line:?}");
            }
        }
    }
    (events, raw_lines.join("\n"))
}

// ------------------------------------------------------------ Setup

/// The Setup anchor check (the new path's Setup): was the
/// button cluster found, at what scale, and what do EXP,
/// level and mesos read back as from THIS frame. No region
/// discovery; nothing here reads or writes stored regions.
#[derive(Debug, Clone)]
pub struct AnchorCheck {
    pub anchor: Option<Anchor>,
    pub exp: Option<PipelineExp>,
    /// EXP-implied level (the only level a read-back may
    /// call verified).
    pub level: Option<u32>,
    /// Badge digits, unverified by construction.
    pub badge: Option<u32>,
    pub meso: (Option<i64>, String, bool),
}

pub fn anchor_check(frame: &Frame, cnn: &DigitCnn) -> AnchorCheck {
    let meso = read_mesos_panel(frame, cnn);
    let Some(anchor) = crate::anchor::find_anchor(frame) else {
        return AnchorCheck {
            anchor: None,
            exp: None,
            level: None,
            badge: None,
            meso,
        };
    };
    let rois = anchor.rois(frame.width, frame.height);
    let exp = read_exp(frame, &rois, cnn);
    let level = exp.as_ref().map(|e| e.level);
    let badge = read_badge(frame, &rois, cnn);
    AnchorCheck {
        anchor: Some(anchor),
        exp,
        level,
        badge,
        meso,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture_rgba(name: &str, w: u32, h: u32) -> Frame {
        let mut path = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        path.push("tests/fixtures");
        path.push(name);
        let raw = std::fs::read(&path).expect("fixture readable");
        Frame::new(w, h, raw).expect("fixture frame")
    }

    #[test]
    fn anchor_check_reads_back_the_jan1_strip() {
        // The Jan 1 strip: EXP 6,173 [45.01%], Lv 18. The
        // anchor check must find the cluster and read the
        // line back with the level EXP implies.
        let cnn = DigitCnn::embedded().expect("embedded weights");
        let frame = fixture_rgba("jan1-strip.rgba", 1922, 130);
        let check = anchor_check(&frame, &cnn);
        let anchor = check.anchor.expect("cluster found");
        assert!((anchor.scale - 1.0).abs() < 0.01, "scale {}", anchor.scale);
        let exp = check.exp.expect("EXP read back");
        assert_eq!(exp.exp, 6173);
        assert!((exp.percent - 45.01).abs() < 0.005, "percent {}", exp.percent);
        assert_eq!(check.level, Some(18));
    }

    #[test]
    fn anchor_check_reports_no_anchor_on_a_text_window() {
        let cnn = DigitCnn::embedded().expect("embedded weights");
        let frame = fixture_rgba("anchor-window.rgba", 1600, 1000);
        let check = anchor_check(&frame, &cnn);
        assert!(check.anchor.is_none());
        assert!(check.exp.is_none());
        assert!(check.level.is_none());
    }

    #[test]
    fn feed_line_event_credits_only_resolved_items() {
        let known = KnownItems::new(&[
            "Green Mushroom Cap".to_string(),
            "Tree Branch".to_string(),
        ]);
        let resolver = DictionaryResolver::new(&known);
        // Clean fixed-format lines credit directly.
        let ev = line_event(
            &["You have gained mesos (+29)".to_string()],
            &known,
            &resolver,
        )
        .expect("meso line");
        assert_eq!((ev.kind, ev.amount), ("meso", 29));
        let ev = line_event(
            &["You received EXP (+11)".to_string()],
            &known,
            &resolver,
        )
        .expect("exp line");
        assert_eq!((ev.kind, ev.amount), ("exp", 11));
        // The game's own truncation resolves through the
        // dictionary.
        let ev = line_event(
            &["Green Mushroo... x1 earned. (Etc)".to_string()],
            &known,
            &resolver,
        )
        .expect("truncated item line");
        assert_eq!(ev.name, "Green Mushroom Cap");
        assert_eq!(ev.amount, 1);
        // Garble that resolves to nothing credits nothing.
        assert!(line_event(
            &["xqr zzz blorp earned. (Etc)".to_string()],
            &known,
            &resolver,
        )
        .is_none());
    }
}
