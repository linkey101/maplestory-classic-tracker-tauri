//! Replay gate for the wired pipeline (Jan 1, 2027).
//!
//! Replays recorded full frames through the REAL live path
//! (LiveEngine::poll_with_pipeline: anchor -> CNN digits ->
//! panel mesos -> fixed-box feed -> the unchanged engine
//! gates) in order, and reports per field — EXP, level,
//! mesos, feed items — the Meso Tracker numbers: exact /
//! rejected / accepted-wrong. ACCEPTED-WRONG MUST BE 0 for
//! the wiring to ship; the process exits non-zero when it is
//! not.
//!
//! Each labelled frame is presented for three polls (the
//! recorder captured near-identical frames back to back; a
//! still character is the normal case, and the engine's
//! candidate confirmation is allowed its repeat sighting).
//! The verdict for a frame is taken from its last poll.
//! Polls step 1.5 s of engine time so the 4 s meso clock
//! fires once per frame group.
//!
//! Feed OCR uses a Tesseract CLI provider mirroring the
//! shell's variants when a `tesseract` binary is on PATH;
//! without one it falls back to NoOcr and says so — feed
//! lines then count as rejected, never as wrong, and the
//! report states the limitation instead of hiding it.
//!
//! Usage: cargo run --release --example replay_gate [-- <set> ...]
//! Sets: wgc (corpus/v2-wgc), legacy (the legacy sample in
//! corpus/v1). Default: both.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use tracker_core::autoscan::{NoOcr, OcrProvider};
use tracker_core::live::{LiveEngine, LiveSettings};
use tracker_core::pickup::KnownItems;
use tracker_core::templates::TemplateMap;
use tracker_core::{parse_pickup_line, Frame, Pickup};

// ------------------------------------------------------------ PNG loading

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

// ------------------------------------------------------------ Tesseract CLI

/// The shell's OCR variant recipe (src-tauri live.rs): mode
/// 0 mean gray, mode 1 brightest channel, mode 2 feed colour
/// mask, as an upscale PGM piped to the tesseract binary.
fn variant_pgm(frame: &Frame, scale: u32, mode: u8) -> Vec<u8> {
    let (w, h) = (frame.width * scale, frame.height * scale);
    let mut pgm = format!("P5\n{w} {h}\n255\n").into_bytes();
    pgm.reserve((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let i = (((y / scale) * frame.width + (x / scale)) * 4) as usize;
            let (r, g, b) = (
                frame.rgba[i] as u16,
                frame.rgba[i + 1] as u16,
                frame.rgba[i + 2] as u16,
            );
            let v = match mode {
                0 => ((r + g + b) / 3) as u8,
                1 => r.max(g).max(b) as u8,
                _ => {
                    let feed = (r > 150 && g > 150 && b < 140)
                        || (g > 150 && b > 150 && r < 140)
                        || (r > 170 && g > 170 && b > 170);
                    if feed {
                        0
                    } else {
                        255
                    }
                }
            };
            pgm.push(v);
        }
    }
    pgm
}

struct TesseractCli;

impl TesseractCli {
    fn available() -> bool {
        Command::new("tesseract")
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
    fn run(pgm: &[u8], psm: u8) -> Option<String> {
        let mut child = Command::new("tesseract")
            .args(["stdin", "stdout", "--psm", &psm.to_string()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(pgm);
        }
        let out = child.wait_with_output().ok()?;
        Some(String::from_utf8_lossy(&out.stdout).to_string())
    }
}

impl OcrProvider for TesseractCli {
    fn texts(&self, frame: &Frame, psm: u8, max_variants: usize) -> Vec<String> {
        let cap = max_variants.clamp(1, 3);
        let mut variants: Vec<(u32, u8)> = vec![(2, 0), (3, 1)];
        if psm == 6 || psm == 11 {
            variants.push((3, 2));
        }
        let mut out: Vec<String> = Vec::new();
        for (scale, mode) in variants {
            if out.len() >= cap {
                break;
            }
            if let Some(text) = Self::run(&variant_pgm(frame, scale, mode), psm) {
                if !text.trim().is_empty() && !out.contains(&text) {
                    out.push(text);
                }
            }
        }
        out
    }
}

// ------------------------------------------------------------ gate bookkeeping

#[derive(Default)]
struct FieldStats {
    labelled: usize,
    exact: usize,
    rejected: usize,
    accepted_wrong: usize,
}

impl FieldStats {
    fn line(&self, name: &str) -> String {
        format!(
            "{name:<8} labelled {:>3}  exact {:>3}  rejected {:>3}  accepted-wrong {:>3}",
            self.labelled, self.exact, self.rejected, self.accepted_wrong
        )
    }
}

struct SetSpec {
    name: &'static str,
    frames_dir: PathBuf,
    labels_path: PathBuf,
}

fn corpus_root() -> PathBuf {
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("../../corpus");
    p
}

fn expected_feed_events(label: &serde_json::Value) -> Vec<(String, String, i64)> {
    // (kind, canonical name, amount); name empty for meso/exp.
    let mut out = Vec::new();
    let fields = &label["labels"];
    let items: Vec<String> = fields["feed_items"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    if let Some(lines) = fields["feed_lines"].as_array() {
        for entry in lines {
            let Some(text) = entry.as_str() else { continue };
            match parse_pickup_line(text) {
                Some(Pickup::Meso { qty }) => out.push(("meso".into(), String::new(), qty as i64)),
                Some(Pickup::Exp { qty }) => out.push(("exp".into(), String::new(), qty as i64)),
                Some(Pickup::Item { qty, .. }) => {
                    // The canonical name comes from the label's
                    // feed_items (the game truncates the line).
                    let name = items
                        .iter()
                        .find(|n| {
                            let first = n.split_whitespace().next().unwrap_or("");
                            text.contains(first)
                        })
                        .cloned()
                        .unwrap_or_default();
                    out.push(("item".into(), name, qty as i64));
                }
                None => {}
            }
        }
    }
    out
}

fn run_set(spec: &SetSpec, ocr: &dyn OcrProvider, known: &KnownItems) -> (FieldStats, FieldStats, FieldStats, FieldStats) {
    let labels_text = std::fs::read_to_string(&spec.labels_path).expect("labels readable");
    let mut engine = LiveEngine::new(LiveSettings::default(), &[]);
    let mut templates = TemplateMap::new();
    let manual = std::collections::HashMap::new();
    let regions = BTreeMap::new();
    let mut now = 5000.0f64;
    let (mut exp_s, mut lvl_s, mut meso_s, mut feed_s) = (
        FieldStats::default(),
        FieldStats::default(),
        FieldStats::default(),
        FieldStats::default(),
    );
    for line in labels_text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let label: serde_json::Value = serde_json::from_str(line).expect("label json");
        let file = label["file"].as_str().unwrap_or_default();
        let Some(frame) = load_png(&spec.frames_dir.join(file)) else {
            println!("{}: {file}: PNG load failed", spec.name);
            continue;
        };
        let fields = &label["labels"];
        let truth_exp = fields["exp"].as_u64();
        let truth_pct = fields["percent"].as_f64();
        let truth_level = fields["level"].as_u64().map(|v| v as u32);
        let truth_meso = fields["mesos"].as_u64();
        let window = [0, 0, frame.width as i32, frame.height as i32];
        // Three polls per frame; verdict from the last one.
        let mut last_out = None;
        let mut accepted_any = false;
        let mut credited: Vec<(String, String, i64)> = Vec::new();
        for _ in 0..3 {
            let out = engine.poll_with_pipeline(
                &frame, window, &regions, &manual, &mut templates, ocr, known, &[], now, true,
            );
            now += 1.5;
            accepted_any = accepted_any || out.exp_accepted;
            println!(
                "  poll: path={} exp_accepted={} last_exp={:?} last_pct={:?} level={:?} part_errors={:?}",
                out.read_path,
                out.exp_accepted,
                engine.exp_tracker.last_exp,
                engine.exp_tracker.last_percent,
                engine.level_detector.current,
                out.part_errors
            );
            for ev in &out.credited_events {
                credited.push((ev.kind.to_string(), ev.name.clone(), ev.amount));
            }
            last_out = Some(out);
        }
        let out = last_out.unwrap();
        println!(
            "{}: {file}: path={} anchor={}",
            spec.name,
            out.read_path,
            out.anchor_score
                .map(|s| format!("{s:.3}"))
                .unwrap_or_else(|| "-".into())
        );
        // EXP: the verdict judges the engine STATE after the
        // frame group, not the last poll's accept flag. A
        // static bar accepts on its first poll and then
        // correctly reports "no new reading" (cached) on the
        // repeats; that is acceptance, not rejection. A wrong
        // state value after any acceptance in the group is
        // accepted-wrong; no acceptance at all is rejected.
        if let (Some(t_exp), Some(t_pct)) = (truth_exp, truth_pct) {
            exp_s.labelled += 1;
            let state_ok = engine.exp_tracker.last_exp == Some(t_exp as i64)
                && engine
                    .exp_tracker
                    .last_percent
                    .map(|p| (p - t_pct).abs() <= 0.15)
                    .unwrap_or(false);
            if accepted_any && state_ok {
                exp_s.exact += 1;
            } else if accepted_any {
                exp_s.accepted_wrong += 1;
                println!(
                    "  EXP ACCEPTED-WRONG: engine {} @ {:?}, truth {t_exp} @ {t_pct}",
                    engine.exp_tracker.last_exp.unwrap_or(-1),
                    engine.exp_tracker.last_percent
                );
            } else {
                exp_s.rejected += 1;
            }
        }
        // Level (engine state after the frame group)
        if let Some(t_level) = truth_level {
            lvl_s.labelled += 1;
            match engine.level_detector.current {
                Some(v) if v == t_level => lvl_s.exact += 1,
                Some(v) => {
                    lvl_s.accepted_wrong += 1;
                    println!("  LEVEL ACCEPTED-WRONG: engine Lv {v}, truth Lv {t_level}");
                }
                None => lvl_s.rejected += 1,
            }
        }
        // Mesos (labelled frames only)
        if let Some(t_meso) = truth_meso {
            meso_s.labelled += 1;
            match engine.meso_tracker.last {
                Some(v) if v == t_meso as i64 => meso_s.exact += 1,
                Some(v) => {
                    meso_s.accepted_wrong += 1;
                    println!("  MESOS ACCEPTED-WRONG: engine {v}, truth {t_meso}");
                }
                None => meso_s.rejected += 1,
            }
        }
        // Feed lines: an expected line counts exact when it
        // was credited at ANY poll of the group (the engine's
        // line tracker dedupes repeats, so a standing line
        // credits once, on its first poll).
        let expected = expected_feed_events(&label);
        let mut unmatched = credited.clone();
        for (kind, name, amount) in &expected {
            feed_s.labelled += 1;
            let pos = unmatched.iter().position(|(k, n, a)| {
                k == kind && a == amount && (kind != "item" || n == name)
            });
            match pos {
                Some(i) => {
                    unmatched.remove(i);
                    feed_s.exact += 1;
                }
                None => feed_s.rejected += 1,
            }
        }
        for (kind, name, amount) in &unmatched {
            feed_s.accepted_wrong += 1;
            println!("  FEED ACCEPTED-WRONG: credited {kind} {name} x{amount} not in the frame");
        }
    }
    (exp_s, lvl_s, meso_s, feed_s)
}

fn main() {
    let root = corpus_root();
    let all = vec![
        SetSpec {
            name: "wgc",
            frames_dir: root.join("v2-wgc"),
            labels_path: root.join("v2-wgc/labels.jsonl"),
        },
        SetSpec {
            name: "legacy",
            frames_dir: root.join("v1/frames/legacy-sample-2027-01-01"),
            labels_path: root.join("v1/frames/legacy-sample-2027-01-01/labels.jsonl"),
        },
    ];
    let wanted: Vec<String> = std::env::args().skip(1).collect();
    let sets: Vec<&SetSpec> = all
        .iter()
        .filter(|s| wanted.is_empty() || wanted.iter().any(|w| w == s.name))
        .collect();

    let monsters_path = root.join("../frontend/public/data/monsters.json");
    let known = std::fs::read_to_string(&monsters_path)
        .map(|text| KnownItems::from_monsters_json(&text))
        .unwrap_or_else(|_| {
            KnownItems::new(&[
                "Green Mushroom Cap".to_string(),
                "Tree Branch".to_string(),
                "Orange Mushroom Cap".to_string(),
            ])
        });

    let tess = TesseractCli::available();
    let ocr: Box<dyn OcrProvider> = if tess {
        Box::new(TesseractCli)
    } else {
        Box::new(NoOcr)
    };
    println!(
        "feed OCR: {}",
        if tess {
            "tesseract CLI (shell-equivalent variants)"
        } else {
            "UNAVAILABLE in this environment (NoOcr) - feed lines count as rejected, never wrong"
        }
    );

    let mut wrong_total = 0usize;
    for spec in sets {
        let (e, l, m, f) = run_set(spec, ocr.as_ref(), &known);
        println!("== replay gate: {} ==", spec.name);
        println!("{}", e.line("EXP"));
        println!("{}", l.line("LEVEL"));
        println!("{}", m.line("MESOS"));
        println!("{}", f.line("FEED"));
        wrong_total += e.accepted_wrong + l.accepted_wrong + m.accepted_wrong + f.accepted_wrong;
    }
    println!("accepted-wrong total: {wrong_total} (must be 0)");
    if wrong_total > 0 {
        std::process::exit(1);
    }
}
