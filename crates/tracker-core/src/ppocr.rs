//! PP-OCRv5 recogniser-only for pickup-feed item names —
//! programme stage 5 (research report 2027-01-01, §2a).
//!
//! Feature-gated behind `ppocr` (ONNX Runtime via the `ort`
//! crate, load-dynamic: the runtime library is supplied at
//! run time, never downloaded by the app). Detection is
//! skipped by design — the feed box geometry is fixed — so
//! this runs the recogniser directly on line crops:
//! resize to height 48 keeping aspect, normalise with
//! mean/std 0.5 (RapidOCR recipe), CTC-decode with the
//! model's embedded character dictionary.
//!
//! Model: en_PP-OCRv5_rec_mobile.onnx (RapidOCR's English
//! PP-OCRv5 mobile recogniser, Apache-2.0; SHA-256
//! c3461add59bb4323ecba96a492ab75e06dda42467c9e3d0c18db5d1d21924be8,
//! verified on acquisition). It is loaded from a caller-given
//! path (the app's models folder); it is NOT embedded in the
//! binary. Raw output goes through feedocr's
//! DictionaryResolver before anything is credited — this
//! recogniser only proposes.

use crate::feedocr::ItemNameRecognizer;
use crate::reader::Gray;
use ort::environment::Environment;
use ort::session::Session;
use ort::value::Tensor;
use std::sync::{Mutex, OnceLock};

static ENV: OnceLock<Environment> = OnceLock::new();

pub struct PpOcrRecognizer {
    session: Mutex<Session>,
    chars: Vec<String>,
}

impl PpOcrRecognizer {
    /// `dylib_path`: the ONNX Runtime shared library
    /// (libonnxruntime.so / onnxruntime.dll). `model_path`:
    /// the recogniser ONNX file.
    pub fn new(
        dylib_path: &std::path::Path,
        model_path: &std::path::Path,
    ) -> Result<Self, String> {
        let env = ENV.get_or_init(|| {
            ort::init_from(dylib_path)
                .expect("ort init_from")
                .build()
                .expect("ort environment")
        });
        let session = Session::builder(env)
            .map_err(|e| e.to_string())?
            .commit_from_file(model_path)
            .map_err(|e| e.to_string())?;
        let dict: String = {
            let metadata = session.metadata().map_err(|e| e.to_string())?;
            metadata
                .custom("character")
                .ok_or("model has no embedded character dictionary")?
                .to_string()
        };
        let chars: Vec<String> = dict
            .split('\n')
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .collect();
        if chars.is_empty() {
            return Err("empty character dictionary".into());
        }
        Ok(Self {
            session: Mutex::new(session),
            chars,
        })
    }

    fn recognize_line(&self, line: &Gray) -> Option<String> {
        if line.width == 0 || line.height == 0 {
            return None;
        }
        const H: u32 = 48;
        let w = ((H as f64 * line.width as f64 / line.height as f64).ceil() as u32)
            .clamp(8, 960);
        let resized = line.resize(w, H);
        // NCHW, BGR channel order, (px/255 - 0.5) / 0.5.
        let mut input = vec![0f32; 3 * (H * w) as usize];
        for y in 0..H {
            for x in 0..w {
                let v = resized.px[(y * w + x) as usize] as f32 / 255.0;
                let n = (v - 0.5) / 0.5;
                for c in 0..3 {
                    input[c * (H * w) as usize + (y * w + x) as usize] = n;
                }
            }
        }
        let tensor = Tensor::from_array(([1usize, 3, H as usize, w as usize], input)).ok()?;
        let mut session = self.session.lock().ok()?;
        let outputs = session.run(ort::inputs![tensor]).ok()?;
        let (_, data) = outputs[0].try_extract_tensor::<f32>().ok()?;
        // Output layout [1, T, C]: find T and C from the data
        // length is ambiguous, so read the shape instead.
        let shape: Vec<usize> = outputs[0]
            .shape()
            .iter()
            .map(|&d| d.max(0) as usize)
            .collect();
        if shape.len() != 3 || shape[0] != 1 {
            return None;
        }
        let (steps, classes) = (shape[1], shape[2]);
        if data.len() < steps * classes {
            return None;
        }
        // CTC decode: argmax per step, collapse repeats, drop
        // blank (0). Class i maps to chars[i-1]; a trailing
        // extra class (blank + chars + space layout) is a
        // space.
        let mut text = String::new();
        let mut prev = usize::MAX;
        for t in 0..steps {
            let row = &data[t * classes..(t + 1) * classes];
            let (best, _) = row
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))?;
            if best != prev && best != 0 {
                if best <= self.chars.len() {
                    text.push_str(&self.chars[best - 1]);
                } else {
                    text.push(' ');
                }
            }
            prev = best;
        }
        let text = text.trim().to_string();
        if text.is_empty() {
            None
        } else {
            Some(text)
        }
    }
}

impl ItemNameRecognizer for PpOcrRecognizer {
    fn candidates(&self, line: &Gray) -> Vec<String> {
        self.recognize_line(line).into_iter().collect()
    }
}
