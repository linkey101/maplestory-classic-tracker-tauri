//! Phase 5 bench: cost of one full live poll on a synthetic
//! 1922x1232 game window (Bruno's real window size), Linux
//! numbers. Budget: <= 5% of one core at the 700 ms cadence,
//! i.e. <= 35 ms of CPU per poll.
//!
//! Run: cargo run --release --offline --example phase5_bench

use std::collections::{BTreeMap, HashMap};
use std::time::Instant;
use tracker_core::autoscan::NoOcr;
use tracker_core::live::{LiveEngine, LiveSettings};
use tracker_core::pickup::KnownItems;
use tracker_core::reader::{frame_from, render_text};
use tracker_core::templates::{templates_from_json, TemplateMap};
use tracker_core::Frame;

fn paste(frame: &mut Frame, patch: &Frame, x: usize, y: usize) {
    for row in 0..patch.height as usize {
        let dst = ((y + row) * frame.width as usize + x) * 4;
        let src = (row * patch.width as usize) * 4;
        let len = patch.width as usize * 4;
        frame.rgba[dst..dst + len].copy_from_slice(&patch.rgba[src..src + len]);
    }
}

fn gray_frame(gray: &tracker_core::reader::Gray) -> Frame {
    let mut rgba = Vec::with_capacity((gray.width * gray.height * 4) as usize);
    for v in &gray.px {
        rgba.extend_from_slice(&[*v, *v, *v, 255]);
    }
    Frame { width: gray.width, height: gray.height, rgba }
}

fn main() {
    // Synthetic window: dark UI, EXP line in the EXP region,
    // a couple of pickup lines in the pickup region.
    let (win_w, win_h) = (1922u32, 1232u32);
    let mut frame = Frame {
        width: win_w,
        height: win_h,
        rgba: vec![24u8; (win_w * win_h * 4) as usize],
    };
    // EXP region per Python prediction for this window size is
    // around [1019, 1177, 1229, 1213]; draw the line there.
    let exp_line = gray_frame(&render_text("EXP 5,807 [52.60%]", 3.0, 1.0));
    paste(&mut frame, &exp_line, 1019, 1180);
    let feed = gray_frame(&render_text("You have gained mesos (+24)", 2.0, 1.0));
    paste(&mut frame, &feed, 1300, 800);

    let window = [3195, 2, 3195 + win_w as i32, 2 + win_h as i32];
    let mut regions: BTreeMap<String, [i32; 4]> = BTreeMap::new();
    regions.insert("exp".into(), [4214, 1179, 4424, 1215]);
    regions.insert("pickup".into(), [4500, 801, 5110, 1120]);
    regions.insert("meso_search".into(), [3235, 1100, 3800, 1230]);
    let manual: HashMap<String, [i32; 4]> = HashMap::new();

    let seed = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../frontend/public/data/digit-templates-seed.json"),
    )
    .unwrap();
    let mut templates: TemplateMap = templates_from_json(&seed);
    let known = KnownItems::new(&["Slime Bubble".to_string(), "Tree Branch".to_string()]);

    let mut settings = LiveSettings::default();
    settings.shadow_promoted = true; // render drives: worst case work
    let mut engine = LiveEngine::new(settings, &[]);

    // Warm-up (first poll does the baseline + caches).
    let _ = engine.poll(&frame, window, &regions, &manual, &mut templates, &NoOcr, &known, &[], 1000.0, true);

    // Steady-state polls on an unchanged frame (hash-skip path).
    let n = 200;
    let started = Instant::now();
    for i in 0..n {
        let _ = engine.poll(
            &frame, window, &regions, &manual, &mut templates, &NoOcr, &known, &[],
            1000.0 + (i as f64 + 1.0) * 0.7, true,
        );
    }
    let steady_ms = started.elapsed().as_secs_f64() * 1000.0 / n as f64;

    // Changed-frame polls (full read path every poll): nudge the
    // EXP line by one pixel each time so hashes never hit.
    let started = Instant::now();
    for i in 0..n {
        let mut changed = frame.clone();
        let patch = frame_from(&changed, 1019, 1180, 210, 33);
        let _ = patch;
        // Flip one pixel inside the EXP region.
        let idx = ((1185 + (i % 20)) * win_w as usize + 1100) * 4;
        changed.rgba[idx] = changed.rgba[idx].wrapping_add(1);
        let _ = engine.poll(
            &changed, window, &regions, &manual, &mut templates, &NoOcr, &known, &[],
            2000.0 + (i as f64 + 1.0) * 0.7, true,
        );
    }
    let changed_ms = started.elapsed().as_secs_f64() * 1000.0 / n as f64;

    println!("phase5 bench (Linux, release build)");
    println!("  steady poll (unchanged frame): {steady_ms:.3} ms");
    println!("  changed-frame poll (full read): {changed_ms:.3} ms");
    println!(
        "  core usage at 700 ms cadence: steady {:.2}%, changed {:.2}% (budget <= 5%)",
        steady_ms / 700.0 * 100.0,
        changed_ms / 700.0 * 100.0
    );
}
