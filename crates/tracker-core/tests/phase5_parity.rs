//! Phase 5 parity integration tests: the Rust reader stack
//! against fixtures generated from the PYTHON implementation
//! (scripts/make_phase5_fixtures.py) on identical inputs.
//!
//! Ground truths in fixtures/expected.json were produced by
//! running the Python v0.9.31 reader functions themselves, not
//! hand-computed.

use serde_json::Value;
use std::collections::BTreeMap;
use tracker_core::autoscan::{find_exp_anchor, meso_values_consensus, OcrProvider};
use tracker_core::levelmath::level_from_exp_percent;
use tracker_core::pickup::{parse_pickup_text, FrameLineTracker, KnownItems, PickupTotals};
use tracker_core::reader::{find_exp_bar, frame_from_rgba, read_exp_render};
use tracker_core::gate::ExpReading;
use tracker_core::templates::{
    template_exp_reading, template_level_from_strip, templates_from_json, TemplateMap,
};
use tracker_core::Frame;

fn fixtures_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn expected() -> Value {
    let text = std::fs::read_to_string(fixtures_dir().join("expected.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn load_frame(exp: &Value, name: &str) -> Frame {
    let dims = &exp["frames"][name];
    let (w, h) = (dims["width"].as_u64().unwrap() as usize, dims["height"].as_u64().unwrap() as usize);
    let rgba = std::fs::read(fixtures_dir().join(format!("{name}.rgba"))).unwrap();
    frame_from_rgba(w, h, rgba)
}

fn seed_templates() -> TemplateMap {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../frontend/public/data/digit-templates-seed.json");
    let text = std::fs::read_to_string(path).unwrap();
    templates_from_json(&text)
}

struct NoOcr;
impl OcrProvider for NoOcr {
    fn texts(&self, _frame: &Frame, _psm: u8, _max: usize) -> Vec<String> {
        Vec::new()
    }
}

#[test]
fn render_reader_matches_python_on_exp_crop() {
    let exp = expected();
    let frame = load_frame(&exp, "exp-status-crop");
    let truth = &exp["exp_crop_render"];
    let read = read_exp_render(&frame, None).expect("render read");
    assert_eq!(read.exp, Some(truth["exp"].as_i64().unwrap() as u64));
    assert!((read.percent - truth["percent"].as_f64().unwrap()).abs() < 0.001);
    // Score supersession (Jan 1, 2027): the pinned Python
    // score (0.9282) was the hand-template match on this REAL
    // capture. The font-matched reader matches the same
    // capture against glyphs extracted from it and scores
    // 0.9969; value and percent parity stays exact, and the
    // score must now beat the Python hand-template score.
    assert!(
        read.score > truth["score"].as_f64().unwrap(),
        "font-matched score {} should beat the Python hand-template score",
        read.score
    );
}

#[test]
fn template_reader_matches_python_on_exp_crop() {
    let exp = expected();
    let frame = load_frame(&exp, "exp-status-crop");
    let templates = seed_templates();
    let truth = &exp["exp_crop_template"];
    let reading = template_exp_reading(&frame, &templates, None).expect("template read");
    assert_eq!(reading.exp, Some(truth["exp"].as_i64().unwrap()));
    assert!((reading.percent.unwrap() - truth["percent"].as_f64().unwrap()).abs() < 0.001);
    // Percent-authoritative level proof, Python-identical.
    assert_eq!(level_from_exp_percent(2513, 59.83), Some(13));
}

#[test]
fn badge_level_matches_python() {
    let exp = expected();
    let frame = load_frame(&exp, "status-strip-crop");
    let templates = seed_templates();
    let (level, _) = template_level_from_strip(&frame, &templates).expect("badge read");
    assert_eq!(level as i64, exp["strip_badge_level"].as_i64().unwrap());
}

#[test]
fn exp_bar_finder_matches_python() {
    let exp = expected();
    let frame = load_frame(&exp, "exp-status-crop");
    let truth: Vec<i64> = exp["exp_crop_bar"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_i64().unwrap())
        .collect();
    let bbox = find_exp_bar(&frame).expect("bar found");
    assert_eq!(vec![bbox.0 as i64, bbox.1 as i64, bbox.2 as i64, bbox.3 as i64], truth);
}

#[test]
fn anchor_search_finds_clipped_exp_like_python() {
    let exp = expected();
    let window = load_frame(&exp, "anchor-window");
    let templates = seed_templates();
    let mut templates = seed_templates();
    let window_rect = [0, 0, window.width as i32, window.height as i32];
    let anchor = find_exp_anchor(&window, window_rect, None, &mut templates, &NoOcr).expect("anchor");
    let truth = &exp["anchor"];
    assert_eq!(anchor.reading.exp, Some(truth["reading"]["exp"].as_i64().unwrap()));
    assert!(
        (anchor.reading.percent.unwrap() - truth["reading"]["percent"].as_f64().unwrap()).abs()
            < 0.001
    );
    let region: Vec<i64> = truth["region"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_i64().unwrap())
        .collect();
    let region_i32: Vec<i32> = region.iter().map(|v| *v as i32).collect();
    assert_eq!(anchor.region.to_vec(), region_i32);
    // The clipped crop alone reads the known-bad 807 (the
    // v0.9.19 bug the anchor search exists to defeat).
    let clipped = load_frame(&exp, "anchor-clipped");
    let bad = read_exp_render(&clipped, None).expect("clipped read");
    assert_eq!(bad.exp, Some(exp["anchor_clipped_render"]["exp"].as_i64().unwrap() as u64));
    // Consensus rules: identical triples agree, a clipped
    // middle frame does not.
    let mk = |exp: i64, percent: f64| {
        Some(ExpReading { exp: Some(exp), percent: Some(percent), ..Default::default() })
    };
    assert!(tracker_core::autoscan::exp_readings_consensus(
        &[mk(5807, 52.60), mk(5807, 52.60), mk(5807, 52.60)], 3));
    assert!(!tracker_core::autoscan::exp_readings_consensus(
        &[mk(5807, 52.60), mk(807, 52.60), mk(5807, 52.60)], 3));
    assert!(meso_values_consensus(&[Some(822097), Some(822097), Some(822097)], 3));
}

#[test]
fn live_log_replay_matches_python_totals() {
    // The Dec 26, 2026 live pickup-debug log (78 frames) replayed
    // through the real monsters.json item index: Python credits
    // exactly 165 mesos, 6 EXP-line events and the item counts
    // below. Rust must match to the meso.
    let exp = expected();
    let truth = &exp["live_log_replay"];
    let monsters_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../frontend/public/data/monsters.json");
    let monsters_text = std::fs::read_to_string(monsters_path).unwrap();
    let known = KnownItems::from_monsters_json(&monsters_text);
    let mut tracker = FrameLineTracker::default();
    let mut totals = PickupTotals::default();
    let mut clock = 0.0f64;
    let mut credited_mine: Vec<(String, i64, String)> = Vec::new();
    for frame_value in truth["frames"].as_array().unwrap() {
        let text = frame_value.as_str().unwrap();
        let events = parse_pickup_text(&known, text);
        let credited = tracker.update(&events, Some(clock), false);
        for event in &credited {
            totals.apply(event);
            credited_mine.push((event.kind.to_string(), event.amount, event.name.clone()));
        }
        clock += 0.7;
    }
    // The full credited event sequence must match Python's,
    // event for event, including signed adjustments, with ONE
    // intentional exception (Dec 31, 2026 phantom-meso
    // hardening, Bruno's brief): fuzzy meso reads in frames
    // that carry no independent feed proof (no known-item
    // drop, EXP line, or full gained-mesos line in the same
    // text) are capped below the strong-line threshold and
    // need a repeat sighting. Three of Python's credits in
    // this sparse debug log (0.7 s change-triggered frames,
    // sparser than the 300 ms live poll, where real lines
    // repeat) were single sightings of exactly that shape:
    // meso 5, 14 and 12. They are the documented cost of the
    // hardening; every other event, including all full-line
    // meso credits, matches Python exactly.
    let credited_theirs: Vec<(String, i64, String)> = truth["credited"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["kind"].as_str().unwrap().to_string(),
                c["amount"].as_i64().unwrap(),
                c["name"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    // Non-meso events match Python exactly, in order. Meso
    // credits match as a multiset minus the three documented
    // single-sighting fuzzy credits (their exact positions in
    // the sequence shift when a neighbouring line's credit
    // lands one frame later, so order is not asserted for
    // meso).
    let non_meso = |v: &Vec<(String, i64, String)>| {
        v.iter().filter(|(k, _, _)| k != "meso").cloned().collect::<Vec<_>>()
    };
    assert_eq!(non_meso(&credited_mine), non_meso(&credited_theirs));
    let meso_multiset = |v: &Vec<(String, i64, String)>| {
        let mut amounts: Vec<i64> = v
            .iter()
            .filter(|(k, _, _)| k == "meso")
            .map(|(_, a, _)| *a)
            .collect();
        amounts.sort_unstable();
        amounts
    };
    let mut expected_meso = meso_multiset(&credited_theirs);
    for amount in [5, 14, 12] {
        let pos = expected_meso.iter().position(|a| *a == amount).unwrap();
        expected_meso.remove(pos);
    }
    assert_eq!(meso_multiset(&credited_mine), expected_meso);
    assert_eq!(
        totals.meso_total,
        truth["meso_total"].as_i64().unwrap() - 31,
        "only the three documented single-sighting fuzzy credits may differ"
    );
    assert_eq!(totals.exp_events as i64, truth["exp_events"].as_i64().unwrap());
    // Item counts: PickupTotals no longer carries an item
    // map (session drop tracking was removed Jan 1, 2027),
    // so the counts are rebuilt from the credited event
    // sequence itself — the same events the totals used to
    // consume, adjustments included, non-positive nets
    // dropped exactly as the old map dropped them.
    let mut items: BTreeMap<String, i64> = BTreeMap::new();
    for (kind, amount, name) in &credited_mine {
        if kind == "item" {
            *items.entry(name.clone()).or_insert(0) += amount;
        }
    }
    items.retain(|_, count| *count > 0);
    let expected_items: BTreeMap<String, i64> = truth["items"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), v.as_i64().unwrap()))
        .collect();
    assert_eq!(items, expected_items);
}
