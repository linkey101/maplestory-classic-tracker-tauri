//! Measurement harness (meso latency round): dump the
//! finder's per-read evidence (value, mean score, weakest
//! digit score/lead, white-box flag) for every corpus
//! frame, next to its labelled mesos truth. This is the
//! dump the exact-grade thresholds in mesopanel.rs were
//! set from.

use std::path::PathBuf;
use tracker_core::reader::find_meso_box;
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

fn run_set(name: &str, frames_dir: &PathBuf, labels_path: &PathBuf) {
    let labels_text = std::fs::read_to_string(labels_path).expect("labels readable");
    println!("== {name} ==");
    for line in labels_text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let label: serde_json::Value = serde_json::from_str(line).expect("label json");
        let file = label["file"].as_str().unwrap_or_default();
        let truth = label["labels"]["mesos"].as_u64();
        let Some(frame) = load_png(&frames_dir.join(file)) else {
            println!("{file}: PNG load failed");
            continue;
        };
        match find_meso_box(&frame) {
            Some(b) => println!(
                "{file}: truth={truth:?} found={} mean={:.3} min_score={:.3} min_lead={:.3} white_box={}",
                b.value, b.score, b.min_score, b.min_lead, b.white_box
            ),
            None => println!("{file}: truth={truth:?} found=NONE"),
        }
    }
}

fn main() {
    let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    root.push("../../corpus");
    run_set(
        "wgc",
        &root.join("v2-wgc"),
        &root.join("v2-wgc/labels.jsonl"),
    );
    run_set(
        "legacy",
        &root.join("v1/frames/legacy-sample-2027-01-01"),
        &root.join("v1/frames/legacy-sample-2027-01-01/labels.jsonl"),
    );
    // v1 labelled crops live in the fixtures dir as .rgba;
    // the panel test fixtures cover those separately.
}
