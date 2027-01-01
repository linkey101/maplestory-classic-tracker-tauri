//! Proof set for the font-matched reader, built from Bruno's
//! real captures. Every case is labelled with the value the
//! game was actually showing (read off the captures and the
//! Dec 31, 2026 diagnostics log). The reader must read every
//! labelled EXP value exactly; the two historical failure
//! shapes are pinned as cases: the 8-misread-as-3 frame
//! (Dec 31 debug crop, true 5,138 read as 5,133 by OCR) and
//! the clipped-leading-digit frames (the anchor-clipped
//! fixture's bare 807 must never be accepted as a strip read,
//! and the Jan 1 value 6,204 whose clipped form 204 the old
//! live route kept producing).
//!
//! Case inventory (bench/proof-set-2027-01-01.md has the full
//! table): (a) bruno-exp-search strip 5,138 @ 37.46 Lv 18;
//! (b) bruno-exp render 5,138 @ 37.46 (8-as-3 frame);
//! (c) jan1-strip 6,173 @ 45.01 Lv 18, badge 18, mesos 2,940;
//! (d) bruno-meso-search 2,026; (e) exp-status-crop strip
//! 2,513 @ 59.83 Lv 13 with bar agreement; (f) anchor window
//! strip 5,807 @ 52.60 Lv 17 and the clipped 807 rejection;
//! (g) the 6,204 @ 45.23 percent-pinning unit case.

use tracker_core::reader::{find_meso_box, read_exp_render, read_status_strip, BAR_TOLERANCE};
use tracker_core::Frame;

fn fixtures() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn rgba_frame(name: &str, w: u32, h: u32) -> Frame {
    let rgba = std::fs::read(fixtures().join(name)).unwrap();
    Frame { width: w, height: h, rgba }
}

fn pgm_frame(name: &str) -> Frame {
    let data = std::fs::read(fixtures().join(name)).unwrap();
    // Minimal P5 parser (fixtures have no comments).
    let mut idx = 0;
    let mut tokens: Vec<String> = Vec::new();
    while tokens.len() < 4 {
        while data[idx].is_ascii_whitespace() {
            idx += 1;
        }
        let start = idx;
        while !data[idx].is_ascii_whitespace() {
            idx += 1;
        }
        tokens.push(String::from_utf8_lossy(&data[start..idx]).into_owned());
    }
    idx += 1;
    let (w, h) = (tokens[1].parse::<u32>().unwrap(), tokens[2].parse::<u32>().unwrap());
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for v in &data[idx..idx + (w * h) as usize] {
        rgba.extend_from_slice(&[*v, *v, *v, 255]);
    }
    Frame { width: w, height: h, rgba }
}

#[test]
fn proof_a_bruno_exp_search_strip() {
    let frame = pgm_frame("bruno-exp-search.pgm");
    let read = read_status_strip(&frame, Some(18)).expect("strip read");
    assert_eq!(read.exp, Some(5138), "text: {}", read.text);
    assert_eq!(read.percent, Some(37.46));
    assert_eq!(read.level, Some(18));
    let bar = read.bar_percent.expect("bar measured");
    assert!((bar - 37.46).abs() <= BAR_TOLERANCE, "bar {bar}");
    assert!(read.accepted, "reason: {}", read.reason);
}

#[test]
fn proof_b_eight_misread_as_three_frame() {
    // The Dec 31 debug crop whose raw OCR read 5,133; the true
    // value is 5,138 (percent-pinned: 5,138 is 37.46% of the
    // Lv 18 requirement 13,716; 5,133 is not).
    let frame = pgm_frame("bruno-exp.pgm");
    let read = read_exp_render(&frame, None).expect("render read");
    assert_eq!(read.exp, Some(5138), "text: {}", read.text);
    assert!((read.percent - 37.46).abs() < 0.001);
}

#[test]
fn proof_c_jan1_strip() {
    let frame = rgba_frame("jan1-strip.rgba", 1922, 130);
    let read = read_status_strip(&frame, Some(18)).expect("strip read");
    assert_eq!(read.exp, Some(6173), "text: {}", read.text);
    assert_eq!(read.percent, Some(45.01));
    assert_eq!(read.level, Some(18));
    assert_eq!(read.badge_level, Some(18), "badge cross-check");
    let bar = read.bar_percent.expect("bar measured");
    assert!((bar - 45.01).abs() <= BAR_TOLERANCE, "bar {bar}");
    assert!(read.accepted, "reason: {}", read.reason);
}

#[test]
fn proof_c_jan1_meso() {
    let frame = rgba_frame("jan1-meso.rgba", 340, 70);
    let read = find_meso_box(&frame).expect("meso read");
    assert_eq!(read.value, 2940);
}

#[test]
fn proof_d_bruno_meso_search() {
    let frame = pgm_frame("bruno-meso-search.pgm");
    let read = find_meso_box(&frame).expect("meso read");
    assert_eq!(read.value, 2026);
}

#[test]
fn proof_e_exp_status_crop_strip() {
    let frame = rgba_frame("exp-status-crop.rgba", 220, 55);
    let read = read_status_strip(&frame, Some(13)).expect("strip read");
    assert_eq!(read.exp, Some(2513), "text: {}", read.text);
    assert_eq!(read.percent, Some(59.83));
    assert_eq!(read.level, Some(13));
    let bar = read.bar_percent.expect("bar measured");
    assert!((bar - 59.83).abs() <= BAR_TOLERANCE, "bar {bar}");
    assert!(read.accepted, "reason: {}", read.reason);
}

#[test]
fn proof_f_anchor_window_and_clipped_rejection() {
    // The full anchor window's EXP zone as a strip: the whole
    // line is present, so the read is exact.
    let window = rgba_frame("anchor-window.rgba", 1600, 1000);
    let zone = window
        .crop_abs([700, 920, 1020, 1000], [0, 0, 1600, 1000])
        .expect("zone crop");
    let read = read_status_strip(&zone, Some(17)).expect("strip read");
    assert_eq!(read.exp, Some(5807), "text: {}", read.text);
    assert_eq!(read.percent, Some(52.60));
    assert_eq!(read.level, Some(17));
    // The clipped crop alone (leading digit cut off) must
    // never be ACCEPTED as a strip read: without the label and
    // the full line, the strip reader does not produce an
    // accepted reading at all.
    let clipped = rgba_frame("anchor-clipped.rgba", 200, 45);
    if let Some(read) = read_status_strip(&clipped, Some(17)) {
        assert!(!read.accepted, "clipped read accepted: {read:?}");
        assert_ne!(read.exp, Some(807));
    }
}

#[test]
fn proof_g_percent_pinning_6204() {
    // Jan 1, 2027: Bruno's tracker card showed 204 at 45.23%
    // of 13,716; the true EXP was 6,204. The clipped candidate
    // must not validate at Lv 18, and the true value must pin
    // exactly.
    assert_eq!(
        tracker_core::levelmath::percent_rescue(6204, 45.23, 18),
        Some(6204)
    );
    assert_eq!(
        tracker_core::levelmath::level_from_exp_percent(204, 45.23),
        None
    );
    // The clipped candidate can never stand as itself at Lv 18:
    // percent rescue either rejects it or corrects it to the
    // pinned true value, never to 204.
    assert_ne!(
        tracker_core::levelmath::percent_rescue(204, 45.23, 18),
        Some(204)
    );
    let truth = tracker_core::validate_reading(6204, 45.23);
    assert!(truth.accepted && truth.level == Some(18));
}

#[test]
fn proof_badge_alone_never_sets_level() {
    // The Jan 1 failure shape: a badge-only "Lv 2" verification
    // with no EXP agreement. In the strip reader the level
    // comes only from the EXP derivation; feed a strip whose
    // EXP line is absent (meso crop) and no level can appear.
    let frame = rgba_frame("jan1-meso.rgba", 340, 70);
    assert!(read_status_strip(&frame, None).is_none());
}
