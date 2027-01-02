//! Per-stage debug for the wired pipeline on one frame.
//! Prints what each stage sees and writes the stage crops
//! as PNGs beside the input for visual inspection.
//!
//! Usage: cargo run --release --example pipeline_debug -- <frame.png> [out-dir]

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use tracker_core::anchor::find_anchor;
use tracker_core::autoscan::OcrProvider;
use tracker_core::cnn::DigitCnn;
use tracker_core::digits::{parse_exp_line, read_number_line};
use tracker_core::feedocr::DictionaryResolver;
use tracker_core::mesopanel::{read_mesos, MesoRead};
use tracker_core::pickup::KnownItems;
use tracker_core::pipeline::{read_badge, read_feed, segment_feed_lines, segment_feed_lines_color, OcrLineRecognizer};
use tracker_core::feedocr::ItemNameRecognizer;
use tracker_core::reader::Gray;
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

fn save_gray_png(gray: &Gray, path: &PathBuf) {
    let file = std::fs::File::create(path).expect("create png");
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), gray.width, gray.height);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("png header");
    writer.write_image_data(&gray.px).expect("png data");
}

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
                    if feed { 0 } else { 255 }
                }
            };
            pgm.push(v);
        }
    }
    pgm
}

struct TesseractCli;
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
            let pgm = variant_pgm(frame, scale, mode);
            let spawned = Command::new("tesseract")
                .args(["stdin", "stdout", "--psm", &psm.to_string()])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn();
            if let Ok(mut child) = spawned {
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(&pgm);
                }
                if let Ok(output) = child.wait_with_output() {
                    let text = String::from_utf8_lossy(&output.stdout).to_string();
                    if !text.trim().is_empty() && !out.contains(&text) {
                        out.push(text);
                    }
                }
            }
        }
        out
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let frame_path = PathBuf::from(&args[1]);
    let out_dir = args
        .get(2)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp/pipeline-debug"));
    std::fs::create_dir_all(&out_dir).expect("out dir");
    let frame = load_png(&frame_path).expect("frame loads");
    println!("frame {}x{}", frame.width, frame.height);
    let cnn = DigitCnn::embedded().expect("cnn");
    let gray = frame.to_gray();

    // Anchor zone dump (bottom-right) for visual comparison
    // with the template.
    let zone = gray.crop(
        (frame.width as f64 * 0.55) as i32,
        (frame.height as f64 * 0.80) as i32,
        frame.width as i32,
        frame.height as i32,
    );
    save_gray_png(&zone, &out_dir.join("anchor-zone.png"));

    match find_anchor(&frame) {
        Some(anchor) => {
            println!(
                "anchor: x={} y={} scale={} score={:.4}",
                anchor.x, anchor.y, anchor.scale, anchor.score
            );
            let rois = anchor.rois(frame.width, frame.height);
            println!("rois: exp {:?} badge {:?} feed {:?}", rois.exp_line, rois.badge, rois.feed);
            let exp_crop = gray.crop(rois.exp_line[0], rois.exp_line[1], rois.exp_line[2], rois.exp_line[3]);
            save_gray_png(&exp_crop, &out_dir.join("exp-crop.png"));
            match read_number_line(&exp_crop, &cnn) {
                Some(read) => {
                    println!("exp line: text={:?} confidence={:.3} glyphs={}", read.text, read.confidence, read.glyph_count);
                    println!("parse: {:?}", parse_exp_line(&read.text));
                    if let Some((e, p)) = parse_exp_line(&read.text) {
                        let gate = tracker_core::validate_reading(e, p);
                        println!("table gate: accepted={} level={:?}", gate.accepted, gate.level);
                        println!("strict: {:?}", tracker_core::levelmath::level_from_exp_percent(e as i64, p));
                    }
                }
                None => println!("exp line: no glyphs read"),
            }
            println!("pipeline read_exp: {:?}", tracker_core::pipeline::read_exp(&frame, &rois, &cnn));
            println!("badge: {:?}", read_badge(&frame, &rois, &cnn));
            // Feed
            let [fx1, fy1, fx2, fy2] = rois.feed;
            let feed_frame = tracker_core::reader::frame_from(
                &frame, fx1.max(0) as usize, fy1.max(0) as usize,
                (fx2 - fx1) as usize, (fy2 - fy1) as usize,
            );
            save_gray_png(&feed_frame.to_gray(), &out_dir.join("feed-crop.png"));
            let feed_mask = tracker_core::pipeline::feed_text_mask(&feed_frame);
            save_gray_png(&feed_mask, &out_dir.join("feed-mask.png"));
            // Save each mask-segmented line image for OCR
            // inspection.
            let mask_lines = segment_feed_lines_color(&feed_frame);
            for (i, l) in mask_lines.iter().enumerate() {
                save_gray_png(l, &out_dir.join(&format!("feed-line-{i}.png")));
            }
            let lines = segment_feed_lines(&feed_frame.to_gray());
            println!("feed (gray): {} segmented lines", lines.len());
            let lines = segment_feed_lines_color(&feed_frame);
            println!("feed (mask): {} segmented lines", lines.len());
            let known = KnownItems::new(&[
                "Green Mushroom Cap".to_string(),
                "Tree Branch".to_string(),
                "Orange Mushroom Cap".to_string(),
            ]);
            let ocr = TesseractCli;
            let recogniser = OcrLineRecognizer { ocr: &ocr };
            let resolver = DictionaryResolver::new(&known);
            for (i, line) in lines.iter().enumerate() {
                let cands = recogniser.candidates(line);
                println!("  line {i} ({}x{}): candidates {:?}", line.width, line.height, cands);
                for c in &cands {
                    println!("    resolve({c:?}) -> {:?}", resolver.resolve(c.trim()));
                }
            }
            let (events, raw) = read_feed(&feed_frame, &ocr);
            println!("feed events: {events:?}");
            println!("feed raw: {raw:?}");
            for text in ocr.texts(&feed_frame, 6, 3) {
                println!("feed box OCR (psm 6): {text:?}");
            }
        }
        None => println!("anchor: NOT FOUND"),
    }
    // Anchor miss forensics: sweep the template scale set
    // across the full frame and report the best raw score, so
    // a near-threshold miss is distinguishable from a
    // wrong-place template.
    {
        // Template gray rebuilt the same way anchor.rs builds
        // it (brightest channel of the RGBA asset).
        let mut path = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        path.push("assets/anchor-buttons.rgba");
        let raw = std::fs::read(&path).expect("template asset");
        let mut px = Vec::with_capacity(raw.len() / 4);
        for chunk in raw.chunks_exact(4) {
            px.push(chunk[0].max(chunk[1]).max(chunk[2]));
        }
        let tpl = tracker_core::reader::Gray { width: 420, height: 51, px };
        let mut best = (f64::MIN, 0i32, 0i32, 0f64);
        for scale in [1.0f64, 0.9, 1.1, 0.8, 1.25] {
            let tw = ((420.0 * scale).round() as u32).max(8);
            let th = ((51.0 * scale).round() as u32).max(4);
            let t = tpl.resize(tw, th);
            let mut y = 0i32;
            while y + th as i32 <= gray.height as i32 {
                let mut x = 0i32;
                while x + tw as i32 <= gray.width as i32 {
                    let crop = gray.crop(x, y, x + tw as i32, y + th as i32);
                    // NCC via the correlation of the two patches,
                    // computed inline (anchor's ncc is private).
                    let n = (tw * th) as f64;
                    let (mut sa, mut sb) = (0.0f64, 0.0f64);
                    for i in 0..crop.px.len() {
                        sa += crop.px[i] as f64;
                        sb += t.px[i] as f64;
                    }
                    let (ma, mb) = (sa / n, sb / n);
                    let (mut cov, mut va, mut vb) = (0.0f64, 0.0f64, 0.0f64);
                    for i in 0..crop.px.len() {
                        let da = crop.px[i] as f64 - ma;
                        let db = t.px[i] as f64 - mb;
                        cov += da * db;
                        va += da * da;
                        vb += db * db;
                    }
                    let s = if va > 0.0 && vb > 0.0 {
                        cov / (va.sqrt() * vb.sqrt())
                    } else {
                        0.0
                    };
                    if s > best.0 {
                        best = (s, x, y, scale);
                    }
                    x += 16;
                }
                y += 8;
            }
        }
        println!(
            "anchor sweep: best raw score {:.4} at ({}, {}) scale {} (accept {:.2})",
            best.0, best.1, best.2, best.3, tracker_core::anchor::ACCEPT_SCORE
        );
    }
    match read_mesos(&frame, &cnn) {
        MesoRead::Accepted(v) => println!("mesos: accepted {v}"),
        MesoRead::Exact(v) => println!("mesos: accepted {v} (exact-grade finder read)"),
        MesoRead::Rejected(r) => println!("mesos: rejected ({r})"),
    }
    if let Some(found) = tracker_core::reader::find_meso_box(&frame) {
        println!("meso box: bbox {:?} value {}", found.bbox, found.value);
    } else {
        println!("meso box: none");
    }
    println!("crops written to {}", out_dir.display());
}
