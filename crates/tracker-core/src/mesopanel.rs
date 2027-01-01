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
use crate::reader::{detect_money_window, find_meso_box};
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
    if detect_money_window(frame) {
        return MesoRead::Rejected("shop or trade window open");
    }
    let Some(found) = find_meso_box(frame) else {
        return MesoRead::Rejected("inventory panel not found");
    };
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
