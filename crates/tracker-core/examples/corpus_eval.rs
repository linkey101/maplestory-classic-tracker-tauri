//! Corpus evaluation harness — programme stages 3, 4, 5, 6.
//!
//! Runs the NEW pipeline (anchor localisation, CNN+NCC digit
//! reader, mesos panel reader, feed parser + dictionary) and,
//! for the digit head-to-head, the RETIRED font-matched strip
//! reader, over the versioned corpus in corpus/v1 and prints
//! per-field numbers the Meso Tracker way: exact matches,
//! rejections, and accepted-wrong counted separately. The stage
//! gates (accepted-wrong EXP = 0; exact-match >= 99.5% after
//! gating; anchor >= 99%) can only be CERTIFIED on a 500+ frame
//! corpus; on today's handful of frames this harness reports
//! what it sees and says so.
//!
//! Usage: cargo run --release --example corpus_eval [-- corpus-dir]

use std::path::PathBuf;
use tracker_core::anchor::find_anchor;
use tracker_core::cnn::DigitCnn;
use tracker_core::digits::{parse_exp_line, read_number_line};
use tracker_core::feedocr::DictionaryResolver;
use tracker_core::mesopanel::{read_mesos, MesoRead};
use tracker_core::pickup::KnownItems;
use tracker_core::reader::read_status_strip;
use tracker_core::{parse_pickup_line, validate_reading, Frame, Pickup};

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

/// (Moved into tracker_core::digits::parse_exp_line; the
/// harness calls that.)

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
            "{name:<10} labelled {:>3}  exact {:>3}  rejected {:>3}  accepted-wrong {:>3}",
            self.labelled, self.exact, self.rejected, self.accepted_wrong
        )
    }
}

fn main() {
    let corpus_dir = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
            p.push("../../corpus/v1");
            p
        });
    let labels_text =
        std::fs::read_to_string(corpus_dir.join("labels.jsonl")).expect("labels.jsonl");
    let cnn = DigitCnn::embedded().expect("embedded CNN weights");
    let known = KnownItems::new(&["Orange Mushroom Cap".to_string()]);
    let resolver = DictionaryResolver::new(&known);

    let mut exp_new = FieldStats::default();
    let mut exp_old = FieldStats::default();
    let mut meso_new = FieldStats::default();
    let mut anchor_found = 0usize;
    let mut anchor_total = 0usize;
    let mut anchor_false_pos = 0usize;
    let mut anchor_absent = 0usize;
    let mut feed_total = 0usize;
    let mut feed_correct = 0usize;
    let feed_wrong = 0usize;

    for line in labels_text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let label: serde_json::Value = serde_json::from_str(line).expect("label json");
        let file = label["file"].as_str().unwrap_or_default();
        let Some(frame) = load_png(&corpus_dir.join(file)) else {
            println!("{file}: PNG load failed");
            continue;
        };
        let fields = &label["labels"];
        let truth_exp = fields["exp"].as_u64();
        let truth_pct = fields["percent"].as_f64();
        let truth_level = fields["level"].as_u64().map(|v| v as u32);
        let truth_meso = fields["mesos"].as_u64();

        // --- Anchor (stage 3): expectation comes from the
        // label's anchor_present flag (the button cluster is
        // physically in frame only for the two jan1 captures).
        let anchor_present = label["anchor_present"].as_bool().unwrap_or(false);
        let anchor = find_anchor(&frame);
        if anchor_present {
            anchor_total += 1;
            if anchor.is_some() {
                anchor_found += 1;
            }
        } else {
            anchor_absent += 1;
            if anchor.is_some() {
                anchor_false_pos += 1;
            }
        }

        // --- EXP: new pipeline (anchor ROI -> CNN line -> gates).
        // Only meaningful on frames that contain the anchor: the
        // pipeline's unit of work is a full frame.
        if let (Some(t_exp), Some(t_pct)) = (truth_exp, truth_pct) {
            if anchor_present {
                exp_new.labelled += 1;
                let mut accepted: Option<(u64, f64)> = None;
                if let Some(a) = anchor {
                    let r = a.rois(frame.width, frame.height).exp_line;
                    let gray = frame.to_gray();
                    let crop = gray.crop(r[0], r[1], r[2], r[3]);
                    if let Some(read) = read_number_line(&crop, &cnn) {
                        if let Some((exp, pct)) = parse_exp_line(&read.text) {
                            let gate = validate_reading(exp, pct);
                            let level_ok = match (gate.level, truth_level) {
                                (Some(g), Some(t)) => g == t,
                                _ => gate.accepted,
                            };
                            if gate.accepted && level_ok {
                                accepted = Some((exp, pct));
                            }
                        }
                    }
                }
                match accepted {
                    Some((exp, pct)) if exp == t_exp && (pct - t_pct).abs() < 0.005 => {
                        exp_new.exact += 1;
                        println!("{file}: EXP new exact");
                    }
                    Some((exp, pct)) => {
                        exp_new.accepted_wrong += 1;
                        println!("{file}: EXP new ACCEPTED-WRONG read {exp} @ {pct} (truth {t_exp} @ {t_pct})");
                    }
                    None => {
                        exp_new.rejected += 1;
                        println!("{file}: EXP new rejected");
                    }
                }
            }

            // --- EXP: retired font-matched reader (head-to-head).
            exp_old.labelled += 1;
            match read_status_strip(&frame, truth_level) {
                Some(read) => {
                    let exp_ok = read.exp == Some(t_exp);
                    let pct_ok = read
                        .percent
                        .map(|p| (p - t_pct).abs() < 0.005)
                        .unwrap_or(false);
                    if exp_ok && pct_ok {
                        exp_old.exact += 1;
                    } else {
                        exp_old.accepted_wrong += 1;
                    }
                }
                None => exp_old.rejected += 1,
            }
        }

        // --- Mesos panel (stage 6).
        if let Some(t_meso) = truth_meso {
            meso_new.labelled += 1;
            match read_mesos(&frame, &cnn) {
                MesoRead::Accepted(v) | MesoRead::Exact(v) if v == t_meso => {
                    meso_new.exact += 1
                }
                MesoRead::Accepted(_) | MesoRead::Exact(_) => meso_new.accepted_wrong += 1,
                MesoRead::Rejected(_) => meso_new.rejected += 1,
            }
        }

        // --- Feed lines (stage 5, deterministic parser +
        // dictionary on the labelled line text).
        if let Some(lines) = fields["feed_lines"].as_array() {
            for entry in lines {
                let Some(text) = entry.as_str() else { continue };
                feed_total += 1;
                match parse_pickup_line(text) {
                    Some(Pickup::Meso { .. }) | Some(Pickup::Exp { .. }) => {
                        feed_correct += 1;
                    }
                    Some(Pickup::Item { name, .. }) => {
                        match resolver.resolve(&name) {
                            Some(_) => feed_correct += 1,
                            None => {}
                        }
                    }
                    None => {}
                }
            }
        }
    }

    println!("== corpus_eval over {} ==", corpus_dir.display());
    println!(
        "anchor     present {anchor_total}  found {anchor_found}  absent {anchor_absent}  false-positives {anchor_false_pos}"
    );
    println!("{}", exp_new.line("EXP new"));
    println!("{}", exp_old.line("EXP old"));
    println!("{}", meso_new.line("MESOS new"));
    println!(
        "feed       lines {feed_total}  parsed/resolved {feed_correct}  wrong-accepted {feed_wrong}"
    );
    println!(
        "NOTE: certification thresholds (>=99% / >=99.5%) require the 500+ frame \
         recorded corpus; counts above are the frames on disk today."
    );
}
