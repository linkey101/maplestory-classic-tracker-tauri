//! Per-stage performance bench for the wired pipeline
//! (Jan 1, 2027 performance round).
//!
//! Times each pipeline stage over the corpus v2-wgc frames
//! (Bruno's real WGC recording, 1922x1232) and the full
//! LiveEngine::poll_with_pipeline in two shapes:
//!   cold   — a fresh engine per poll, so every poll pays the
//!            full anchor search + CNN segmentation;
//!   steady — one engine polling the same frame repeatedly,
//!            so the ROI change gates are warm (the live
//!            shape while Bruno stands in one map).
//!
//! Feed timing uses NoOcr: the live feed's OCR is a Tesseract
//! subprocess whose cost is the shell's, not the core's, and
//! the feed box hash gate already skips it when the box is
//! unchanged. Everything else is the real code path.
//!
//! Usage: cargo run --release --example perf_bench

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::time::Instant;
use tracker_core::anchor::find_anchor;
use tracker_core::autoscan::NoOcr;
use tracker_core::cnn::DigitCnn;
use tracker_core::live::{LiveEngine, LiveSettings};
use tracker_core::pipeline::{read_badge, read_exp, read_feed, read_mesos_panel};
use tracker_core::templates::TemplateMap;
use tracker_core::Frame;

fn load_png(path: &PathBuf) -> Option<Frame> {
    let file = std::fs::File::open(path).ok()?;
    let decoder = png::Decoder::new(file);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width, info.height);
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf[..info.buffer_size()].to_vec(),
        png::ColorType::Rgb => buf[..info.buffer_size()]
            .chunks_exact(3)
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect(),
        png::ColorType::Grayscale => buf[..info.buffer_size()]
            .iter()
            .flat_map(|&g| [g, g, g, 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => buf[..info.buffer_size()]
            .chunks_exact(2)
            .flat_map(|c| [c[0], c[0], c[0], c[1]])
            .collect(),
        png::ColorType::Indexed => return None,
    };
    Frame::new(w, h, rgba)
}

fn mean_ms(samples: &[f64]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    samples.iter().sum::<f64>() / samples.len() as f64
}

fn main() {
    let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    root.push("../../corpus/v2-wgc/frames");
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&root)
        .expect("corpus frames dir")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().map(|x| x == "png").unwrap_or(false))
        .collect();
    paths.sort();
    let frames: Vec<(String, Frame)> = paths
        .iter()
        .filter_map(|p| {
            load_png(p).map(|f| {
                (
                    p.file_name().unwrap().to_string_lossy().to_string(),
                    f,
                )
            })
        })
        .collect();
    println!("frames: {}", frames.len());
    let cnn = DigitCnn::embedded().expect("embedded CNN");

    // ------------------------------------------------ stages
    let stage_names = ["to_gray", "anchor(full)", "exp", "badge", "panel", "feed(NoOcr)"];
    let mut stage_ms: Vec<Vec<f64>> = vec![Vec::new(); stage_names.len()];
    const STAGE_REPS: usize = 5;
    for (_name, frame) in &frames {
        let rois = find_anchor(frame).map(|a| a.rois(frame.width, frame.height));
        for _ in 0..STAGE_REPS {
            let t = Instant::now();
            let _ = frame.to_gray();
            stage_ms[0].push(t.elapsed().as_secs_f64() * 1000.0);

            let t = Instant::now();
            let _ = find_anchor(frame);
            stage_ms[1].push(t.elapsed().as_secs_f64() * 1000.0);

            if let Some(rois) = &rois {
                let t = Instant::now();
                let _ = read_exp(frame, rois, &cnn);
                stage_ms[2].push(t.elapsed().as_secs_f64() * 1000.0);

                let t = Instant::now();
                let _ = read_badge(frame, rois, &cnn);
                stage_ms[3].push(t.elapsed().as_secs_f64() * 1000.0);
            }

            let t = Instant::now();
            let _ = read_mesos_panel(frame, &cnn);
            stage_ms[4].push(t.elapsed().as_secs_f64() * 1000.0);

            if let Some(rois) = &rois {
                let [x1, y1, x2, y2] = rois.feed;
                let crop = tracker_core::reader::frame_from(
                    frame,
                    x1.max(0) as usize,
                    y1.max(0) as usize,
                    (x2 - x1) as usize,
                    (y2 - y1) as usize,
                );
                let t = Instant::now();
                let _ = read_feed(&crop, &NoOcr);
                stage_ms[5].push(t.elapsed().as_secs_f64() * 1000.0);
            }
        }
    }
    println!("\n== per-stage mean ms ({} frames x {} reps) ==", frames.len(), STAGE_REPS);
    for (i, name) in stage_names.iter().enumerate() {
        println!("  {name:<14} {:>8.2} ms", mean_ms(&stage_ms[i]));
    }

    // ------------------------------------------------ full poll, cold
    let regions: BTreeMap<String, [i32; 4]> = BTreeMap::new();
    let manual: HashMap<String, [i32; 4]> = HashMap::new();
    let mut cold_ms = Vec::new();
    for (_name, frame) in &frames {
        let window = [0, 0, frame.width as i32, frame.height as i32];
        for _ in 0..3 {
            let mut engine = LiveEngine::new(LiveSettings::default(), &[]);
            let mut templates = TemplateMap::new();
            let t = Instant::now();
            let out = engine.poll_with_pipeline(
                frame, window, &regions, &manual, &mut templates, &NoOcr, &[], 5000.0, true,
            );
            cold_ms.push(t.elapsed().as_secs_f64() * 1000.0);
            std::hint::black_box(out.read_path);
        }
    }
    println!(
        "\n== poll_with_pipeline, fresh engine per poll ==\n  mean {:>8.2} ms  (max {:.2})",
        mean_ms(&cold_ms),
        cold_ms.iter().cloned().fold(0.0f64, f64::max)
    );

    // ------------------------------------------------ full poll, steady state
    // One engine per frame, the same frame polled repeatedly:
    // the first poll is cold, the rest run with warm ROI gates
    // and (after this round) a warm anchor cache. Engine time
    // steps 0.3 s — the live poll cadence (poll_ms = 300) —
    // so the steady-state numbers price the time-based gates
    // at the rate they actually fire live: the panel stage
    // runs every poll since the meso latency round, and its
    // 1 s relocate throttle for unlocated / weakly-located
    // panels lands every ~4th poll here, not every poll as
    // the old 1.5 s steps made it look.
    let mut steady_first = Vec::new();
    let mut steady_rest = Vec::new();
    let (mut t_anchor, mut t_exp, mut t_feed, mut t_panel, mut t_total) =
        (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
    let (mut steady_polls, mut panel_ran_count) = (0u32, 0u32);
    let (mut panel_gated, mut panel_full) = (0u32, 0u32);
    let mut t_panel_full = 0.0f64;
    for (_name, frame) in &frames {
        let window = [0, 0, frame.width as i32, frame.height as i32];
        let mut engine = LiveEngine::new(LiveSettings::default(), &[]);
        let mut templates = TemplateMap::new();
        let mut now = 5000.0f64;
        for i in 0..24 {
            let t = Instant::now();
            let out = engine.poll_with_pipeline(
                frame, window, &regions, &manual, &mut templates, &NoOcr, &[], now, true,
            );
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            if i == 0 {
                steady_first.push(ms);
            } else {
                steady_rest.push(ms);
                steady_polls += 1;
                t_anchor += out.timings.anchor_ms;
                t_exp += out.timings.exp_ms;
                t_feed += out.timings.feed_ms;
                t_total += out.timings.total_ms;
                if out.timings.panel_ran {
                    panel_ran_count += 1;
                    t_panel += out.timings.panel_ms;
                    if out.timings.panel_ms < 10.0 {
                        panel_gated += 1;
                    } else {
                        panel_full += 1;
                        t_panel_full += out.timings.panel_ms;
                    }
                }
            }
            std::hint::black_box(out.read_path);
            now += 0.3;
        }
    }
    let n = steady_polls.max(1) as f64;
    println!(
        "  per-stage mean over steady polls: anchor {:.2} ms, exp {:.2} ms, feed {:.2} ms, total {:.2} ms",
        t_anchor / n,
        t_exp / n,
        t_feed / n,
        t_total / n
    );
    if panel_ran_count > 0 {
        println!(
            "  panel stage: ran on {}/{} steady polls, mean {:.2} ms when ran",
            panel_ran_count,
            steady_polls,
            t_panel / panel_ran_count as f64
        );
        println!(
            "    of those: {} change-gated (<10 ms), {} full reads (mean {:.2} ms)",
            panel_gated,
            panel_full,
            if panel_full > 0 { t_panel_full / panel_full as f64 } else { 0.0 }
        );
    }
    println!("\n== poll_with_pipeline, one engine, repeated frame ==");
    println!("  first poll mean {:>8.2} ms", mean_ms(&steady_first));
    println!(
        "  polls 2..24 mean {:>8.2} ms  (max {:.2})",
        mean_ms(&steady_rest),
        steady_rest.iter().cloned().fold(0.0f64, f64::max)
    );
    let steady = mean_ms(&steady_rest);
    if steady > 0.0 {
        println!(
            "  steady-state poll rate at zero sleep: {:.1} polls/s; busy fraction at poll_ms=300: {:.1}%",
            1000.0 / steady,
            steady / 300.0 * 100.0
        );
    }
}
