//! Mesos panel reading — programme stage 6 (research report
//! 2027-01-01, §6 and §7 step 6).
//!
//! Mesos is the one target that lives in a movable, occludable,
//! sometimes-transparent panel, which is exactly why it failed
//! live while the fixed bottom bar behaved. This reader is built
//! to REJECT rather than misread:
//!
//! 1. The panel is located fresh on every read (the existing
//!    `find_meso_box` scan — per-open anchoring, never a saved
//!    region).
//! 2. A shop/trade/storage window open means no read at all
//!    (the amount on screen is not the inventory balance).
//! 3. The amount box must look like the clean filled panel
//!    (bright background fraction), and its digit row must
//!    segment into digit-sized glyphs — an oversized merged
//!    component is the signature of a cursor or another window
//!    overlapping the digits, and rejects the read.
//! 4. The amount is read by the new digit pipeline AND by the
//!    legacy scan's own value; the read is accepted only when
//!    both agree. Two different recognisers disagreeing is a
//!    rejection, never a coin flip.

use crate::cnn::DigitCnn;
use crate::digits::{read_number_line, segment_glyphs};
use crate::reader::{detect_money_window, find_meso_box, MesoBox};
use crate::Frame;

#[derive(Debug, Clone, PartialEq)]
pub enum MesoRead {
    Accepted(u64),
    Rejected(&'static str),
}

/// Occlusion test, relative to the line's own glyphs: a
/// cursor or window edge merging into the digit row produces
/// a component far wider than the line's median glyph (native
/// digits are uniform; a merged blob is 2.5x+). Absolute caps
/// stay as a backstop for degenerate lines.
const OCCLUSION_WIDTH_RATIO: f64 = 2.5;
const OCCLUSION_HEIGHT_RATIO: f64 = 1.8;
const ABS_MAX_GLYPH: u32 = 64;
/// The filled panel is light: at least this fraction of the
/// amount box must be bright for the panel to count as cleanly
/// visible (not transparent, not covered).
const MIN_BRIGHT_FRACTION: f64 = 0.45;
/// A dark-rendered amount box must be at most this bright
/// (a dense digit row legitimately covers ~20-25% of its
/// box; the ambiguous zone between this and
/// MIN_BRIGHT_FRACTION is what rejects).
const MAX_DARK_FRACTION: f64 = 0.35;

pub fn read_mesos(frame: &Frame, cnn: &DigitCnn) -> MesoRead {
    read_mesos_located(frame, cnn).0
}

/// Like `read_mesos`, but also returns the located amount
/// box ([x1, y1, x2, y2] in frame pixels) whenever the
/// finder located one — accepted or rejected after locating
/// — so the caller can change-gate later reads on that
/// exact box (Jan 1, 2027 performance round): while the
/// box's pixels are unchanged the read's outcome is
/// unchanged (the readers are deterministic), and the
/// whole-frame locate scan does not have to run again.
/// The two pre-locate rejections (shop window, panel not
/// found) return no box: there is nothing to gate on.
pub fn read_mesos_located(frame: &Frame, cnn: &DigitCnn) -> (MesoRead, Option<[i32; 4]>) {
    if detect_money_window(frame) {
        return (MesoRead::Rejected("shop or trade window open"), None);
    }
    let Some(found) = find_meso_box(frame) else {
        // The framed scan reads the whole frame at half
        // resolution; on wide frames (Bruno's 1936x1239) its
        // components merge the amount's glyphs with the panel
        // frame and the amount is never isolated. Second
        // chance: the same scan over the bottom-left quadrant
        // at full resolution, where the inventory panel lives
        // when open. Still the same finder and the same gates.
        let quad = crate::reader::frame_from(
            frame,
            0,
            (frame.height / 2) as usize,
            (frame.width / 2) as usize,
            (frame.height - frame.height / 2) as usize,
        );
        let Some(found_q) = find_meso_box(&quad) else {
            return (MesoRead::Rejected("inventory panel not found"), None);
        };
        let y_off = (frame.height / 2) as i32;
        let found = MesoBox {
            bbox: [
                found_q.bbox[0],
                found_q.bbox[1] + y_off,
                found_q.bbox[2],
                found_q.bbox[3] + y_off,
            ],
            value: found_q.value,
            score: found_q.score,
        };
        return finish_located(frame, &found, cnn);
    };
    finish_located(frame, &found, cnn)
}

fn finish_located(
    frame: &Frame,
    found: &MesoBox,
    cnn: &DigitCnn,
) -> (MesoRead, Option<[i32; 4]>) {
    let read = finish_meso_read(frame, found, cnn);
    (read, Some(found.bbox))
}

fn finish_meso_read(frame: &Frame, found: &MesoBox, cnn: &DigitCnn) -> MesoRead {
    let gray = frame.to_gray();
    let [x1, y1, x2, y2] = found.bbox;
    let crop = gray.crop(x1 - 2, y1 - 2, x2 + 2, y2 + 2);
    if crop.width == 0 || crop.height == 0 {
        return MesoRead::Rejected("amount box off-frame");
    }
    let bright = crop.px.iter().filter(|&&p| p > 160).count() as f64
        / crop.px.len().max(1) as f64;
    // Polarity: the real panel is dark digits on a light panel
    // (bright fraction high); a dark render is the opposite.
    // Either is readable, but the panel must be decisively one
    // or the other — a mid-bright box is a covered or
    // transparent panel, and rejects.
    let inverted = if bright >= MIN_BRIGHT_FRACTION {
        crop.inverted()
    } else if bright <= MAX_DARK_FRACTION {
        crop.clone()
    } else {
        return MesoRead::Rejected("panel not cleanly visible");
    };
    let glyphs = segment_glyphs(&inverted);
    if glyphs.is_empty() {
        return MesoRead::Rejected("no digits in amount box");
    }
    let mut widths: Vec<u32> = glyphs.iter().map(|g| g.bitmap.width).collect();
    let mut heights: Vec<u32> = glyphs.iter().map(|g| g.bitmap.height).collect();
    widths.sort_unstable();
    heights.sort_unstable();
    let med_w = widths[widths.len() / 2] as f64;
    let med_h = heights[heights.len() / 2] as f64;
    if glyphs.iter().any(|g| {
        g.bitmap.width > ABS_MAX_GLYPH
            || g.bitmap.height > ABS_MAX_GLYPH
            || (g.bitmap.width as f64) > med_w * OCCLUSION_WIDTH_RATIO
            || (g.bitmap.height as f64) > med_h * OCCLUSION_HEIGHT_RATIO
    }) {
        return MesoRead::Rejected("amount occluded");
    }
    let Some(line) = read_number_line(&inverted, cnn) else {
        return MesoRead::Rejected("amount unreadable");
    };
    let digits_only: String = line
        .text
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect();
    let Ok(parsed) = digits_only.parse::<u64>() else {
        return MesoRead::Rejected("amount unparseable");
    };
    if found.value < 0 || parsed != found.value as u64 {
        return MesoRead::Rejected("readers disagree");
    }
    MesoRead::Accepted(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture(name: &str, w: u32, h: u32) -> Frame {
        let mut path = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        path.push("tests/fixtures");
        path.push(name);
        let raw = std::fs::read(path).expect("fixture");
        Frame::new(w, h, raw).expect("frame")
    }

    pub(crate) fn corpus_frame(rel: &str) -> Frame {
        let mut path = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        path.push("../../");
        path.push(rel);
        let file = std::fs::File::open(&path).expect("corpus png");
        let decoder = png::Decoder::new(file);
        let mut reader = decoder.read_info().expect("png info");
        let mut buf = vec![0u8; reader.output_buffer_size()];
        let info = reader.next_frame(&mut buf).expect("png frame");
        let (w, h) = (info.width, info.height);
        let rgba = match info.color_type {
            png::ColorType::Rgba => buf[..info.buffer_size()].to_vec(),
            png::ColorType::Rgb => buf[..info.buffer_size()]
                .chunks_exact(3)
                .flat_map(|c| [c[0], c[1], c[2], 255])
                .collect(),
            other => panic!("corpus color type {other:?}"),
        };
        Frame::new(w, h, rgba).expect("frame")
    }

    #[test]
    fn real_open_panels_read_exactly() {
        // Regression for the full-frame grouping failure
        // (Jan 1, 2027): the shared single-pass line grouping
        // shattered the amount line on real frames, so the
        // panel finder rejected panels whose amount is
        // plainly legible. Both labelled corpus panels must
        // now read exactly, end to end (finder + CNN
        // agreement).
        let cnn = DigitCnn::embedded().expect("embedded weights");
        // Frame 21 pins the full-height-separator fix: its
        // amount ends in the meso '1', which the classifier
        // first read as '.'.
        let wgc21 = corpus_frame("corpus/v2-wgc/frames/frame-000021.png");
        assert_eq!(read_mesos(&wgc21, &cnn), MesoRead::Accepted(483_321));
        let wgc31 = corpus_frame("corpus/v2-wgc/frames/frame-000031.png");
        assert_eq!(read_mesos(&wgc31, &cnn), MesoRead::Accepted(483_350));
        let wgc = corpus_frame("corpus/v2-wgc/frames/frame-000051.png");
        assert_eq!(read_mesos(&wgc, &cnn), MesoRead::Accepted(483_455));
        let legacy =
            corpus_frame("corpus/v1/frames/legacy-sample-2027-01-01/frame-000934.png");
        assert_eq!(read_mesos(&legacy, &cnn), MesoRead::Accepted(474_445));
    }

    #[test]
    fn closed_inventory_frame_never_accepts() {
        // Legacy frame-000004: Perion town, inventory closed,
        // no meso amount anywhere on screen. The read must
        // reject, never invent a balance.
        let cnn = DigitCnn::embedded().expect("embedded weights");
        let frame =
            corpus_frame("corpus/v1/frames/legacy-sample-2027-01-01/frame-000004.png");
        match read_mesos(&frame, &cnn) {
            MesoRead::Accepted(v) => panic!("closed-inventory frame accepted {v}"),
            MesoRead::Rejected(reason) => {
                eprintln!("closed-inventory read rejected: {reason}");
            }
        }
    }

    #[test]
    fn synthetic_panel_rejects_until_recognisers_agree() {
        // meso-window.rgba is a synthetic panel whose amount the
        // legacy scan reads as 822097. The verdict must never be
        // a wrong acceptance: either the digit pipeline agrees
        // (accept) or the read rejects.
        let frame = fixture("meso-window.rgba", 640, 300);
        let cnn = DigitCnn::embedded().expect("embedded weights");
        match read_mesos(&frame, &cnn) {
            MesoRead::Accepted(v) => assert_eq!(v, 822_097),
            MesoRead::Rejected(_) => {}
        }
    }

    #[test]
    fn real_panel_reads_and_occlusion_rejects() {
        // jan1-meso.rgba: Bruno's real inventory crop, 2,940.
        let cnn = DigitCnn::embedded().expect("embedded weights");
        let frame = fixture("jan1-meso.rgba", 340, 70);
        assert_eq!(read_mesos(&frame, &cnn), MesoRead::Accepted(2_940));
        // Paint an opaque blob over the digit row (the amount
        // sits at [218,41]-[260,54] in this crop): the read
        // must reject, never guess through the occlusion.
        let mut occluded = frame.clone();
        for y in 38..58u32 {
            for x in 225..255u32 {
                let i = ((y * occluded.width + x) * 4) as usize;
                occluded.rgba[i] = 245;
                occluded.rgba[i + 1] = 245;
                occluded.rgba[i + 2] = 245;
                occluded.rgba[i + 3] = 255;
            }
        }
        match read_mesos(&occluded, &cnn) {
            MesoRead::Accepted(v) => panic!("occluded read accepted {v}"),
            MesoRead::Rejected(reason) => {
                eprintln!("occluded read rejected: {reason}");
            }
        }
    }
}


