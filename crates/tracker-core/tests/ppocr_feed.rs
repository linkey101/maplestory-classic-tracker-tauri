//! Stage-5 recogniser proof (feature `ppocr`): run the real
//! PP-OCRv5 English recogniser over the pickup-feed box of
//! Bruno's Jan 1 full screenshot and show the item line
//! resolves through the dictionary to Orange Mushroom Cap.
//!
//! Skips unless TRACKER_PPOCR_MODEL and TRACKER_PPOCR_DYLIB
//! point at the model file and the ONNX Runtime library.
#![cfg(feature = "ppocr")]

use std::path::PathBuf;
use tracker_core::feedocr::{DictionaryResolver, ItemNameRecognizer};
use tracker_core::pickup::KnownItems;
use tracker_core::ppocr::PpOcrRecognizer;
use tracker_core::Frame;

fn load_png(path: &PathBuf) -> Frame {
    let file = std::fs::File::open(path).expect("png file");
    let decoder = png::Decoder::new(file);
    let mut reader = decoder.read_info().expect("png info");
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).expect("png frame");
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf[..info.buffer_size()].to_vec(),
        png::ColorType::Rgb => buf[..info.buffer_size()]
            .chunks_exact(3)
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect(),
        _ => panic!("unexpected color type"),
    };
    Frame::new(info.width, info.height, rgba).expect("frame")
}

#[test]
fn ppocr_reads_the_jan1_feed_item_line() {
    let (Ok(model), Ok(dylib)) = (
        std::env::var("TRACKER_PPOCR_MODEL"),
        std::env::var("TRACKER_PPOCR_DYLIB"),
    ) else {
        eprintln!("skipping: TRACKER_PPOCR_MODEL/DYLIB unset");
        return;
    };
    let recognizer =
        PpOcrRecognizer::new(dylib.as_ref(), model.as_ref()).expect("recognizer loads");
    let mut path = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    path.push("../../corpus/v1/frames/jan1-full-screenshot.png");
    let frame = load_png(&path);
    let gray = frame.to_gray();
    // Fixed feed box (the v1.0.8 fractions of the 1922x1232
    // frame): x 1584..1912, y 867..1085. Slice into 6 rows and
    // recognise each; the two real lines sit in the box.
    let feed = gray.crop(1584, 867, 1912, 1085);
    let rows = 6u32;
    let row_h = feed.height / rows;
    let known = KnownItems::new(&["Orange Mushroom Cap".to_string()]);
    let resolver = DictionaryResolver::new(&known);
    let mut texts: Vec<String> = Vec::new();
    let mut resolved: Vec<String> = Vec::new();
    for r in 0..rows {
        let line = feed.crop(0, (r * row_h) as i32, feed.width as i32, ((r + 1) * row_h) as i32);
        for cand in recognizer.candidates(&line) {
            if let Some(name) = resolver.resolve(&cand) {
                resolved.push(name);
            }
            texts.push(cand);
        }
    }
    eprintln!("feed row texts: {texts:?}");
    eprintln!("resolved items: {resolved:?}");
    assert!(
        resolved.iter().any(|n| n == "Orange Mushroom Cap"),
        "the Orange Mushroom Cap line must resolve; raw texts: {texts:?}"
    );
}
