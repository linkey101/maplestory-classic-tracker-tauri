//! Shadow mode: capture + read beside the manual/Python feed and
//! report what the Rust reader *would* have counted. Nothing here
//! touches the session; promotion needs >= 98% agreement over
//! >= 200 looks (see ARCHITECTURE.md). No HP/MP regions, no game
//! input, no process memory.

use serde::Serialize;
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tracker_core::reader::{shadow_read_frame, ExpRead};
use tracker_core::{Frame, Pickup};

use crate::capture::{capture_window, find_game_window};

#[derive(Debug, Clone, Serialize)]
pub struct ShadowReading {
    pub at_ms: u64,
    pub method: String,
    pub window_title: Option<String>,
    pub window_rect: Option<[i32; 4]>,
    pub exp: Option<ExpRead>,
    /// EXP+percent gate verdict when a read exists.
    pub exp_gate: Option<String>,
    pub pickup_lines: Vec<String>,
    pub pickups: Vec<Pickup>,
    /// Render-and-compare (+NN) amounts, cross-check for OCR lines.
    pub pickup_amounts_render: Vec<u64>,
    pub error: Option<String>,
}

impl ShadowReading {
    fn failed(at_ms: u64, error: String) -> ShadowReading {
        ShadowReading {
            at_ms,
            method: String::new(),
            window_title: None,
            window_rect: None,
            exp: None,
            exp_gate: None,
            pickup_lines: Vec::new(),
            pickups: Vec::new(),
            pickup_amounts_render: Vec::new(),
            error: Some(error),
        }
    }
}

/// One live shadow look: find window, PrintWindow capture (screen
/// grab fallback), read EXP + pickup. Never mutates the session.
pub fn shadow_look(
    at_ms: u64,
    known_level: Option<u32>,
    last_pickup_hash: &mut Option<u64>,
) -> ShadowReading {
    let Some(win) = find_game_window() else {
        return ShadowReading::failed(
            at_ms,
            "game window not found (is MapleStory Classic running and visible?)".into(),
        );
    };
    match capture_window(&win) {
        Ok((frame, method)) => {
            let (exp, exp_gate, lines, pickups, amounts) = shadow_read_frame(
                &frame,
                win.rect,
                known_level,
                last_pickup_hash,
                &ocr_pickup_lines,
            );
            ShadowReading {
                at_ms,
                method: method.to_string(),
                window_title: Some(win.title),
                window_rect: Some(win.rect),
                exp,
                exp_gate,
                pickup_lines: lines,
                pickups,
                pickup_amounts_render: amounts,
                error: None,
            }
        }
        Err(e) => {
            let mut r = ShadowReading::failed(at_ms, e);
            r.window_title = Some(win.title);
            r.window_rect = Some(win.rect);
            r
        }
    }
}

// ------------------------------------------------------------ pickup OCR
// Same route as Python: colour-mask the feed text (bright yellow /
// cyan / near-white), upscale, external Tesseract. The feed font is
// proportional, so OCR reads the words and render-and-compare
// cross-checks the (+NN) amounts.

/// Tesseract lookup order: (1) the copy bundled with the app by the
/// NSIS installer at <app exe dir>\tesseract\tesseract.exe (friends
/// need no manual install), (2) tesseract on PATH, (3) a system-wide
/// UB-Mannheim install. Returns (exe, tessdata dir when bundled,
/// bundled_with_app).
pub(crate) fn find_tesseract() -> Option<(String, Option<std::path::PathBuf>, bool)> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let bundled = dir.join("tesseract").join("tesseract.exe");
            if bundled.is_file() {
                let tessdata = bundled
                    .parent()
                    .map(|p| p.join("tessdata"))
                    .filter(|d| d.join("eng.traineddata").is_file());
                return Some((bundled.to_string_lossy().into_owned(), tessdata, true));
            }
        }
    }
    let candidates = [
        "tesseract".to_string(),
        r"C:\Program Files\Tesseract-OCR\tesseract.exe".to_string(),
        r"C:\Program Files (x86)\Tesseract-OCR\tesseract.exe".to_string(),
    ];
    for c in candidates {
        let mut probe = Command::new(&c);
        crate::no_window(&mut probe);
        if probe
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok()
        {
            return Some((c, None, false));
        }
    }
    None
}

/// For the first-run self-check: (path when found, bundled_with_app).
pub(crate) fn tesseract_probe() -> (Option<String>, bool) {
    match find_tesseract() {
        Some((path, _, bundled)) => (Some(path), bundled),
        None => (None, false),
    }
}

/// Colour-masked, upscaled grayscale PGM bytes for Tesseract stdin.
fn pickup_pgm(frame: &Frame) -> Vec<u8> {
    let scale = if frame.width < 500 { 3 } else { 2 };
    let (w, h) = (frame.width * scale, frame.height * scale);
    let mut out = format!("P5\n{w} {h}\n255\n").into_bytes();
    out.reserve((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let i = (((y / scale) * frame.width + (x / scale)) * 4) as usize;
            let (r, g, b) = (
                frame.rgba[i] as i32,
                frame.rgba[i + 1] as i32,
                frame.rgba[i + 2] as i32,
            );
            // Feed text: bright yellow, cyan, or near-white.
            let feed = (r > 180 && g > 150 && b < 130)
                || (g > 180 && b > 180 && r < 160)
                || (r > 200 && g > 200 && b > 200);
            out.push(if feed { 0 } else { 255 }); // dark text on white for OCR
        }
    }
    out
}

pub fn ocr_pickup_lines(frame: &Frame) -> Vec<String> {
    let Some((tesseract, tessdata, _bundled)) = find_tesseract() else {
        return Vec::new();
    };
    let pgm = pickup_pgm(frame);
    let mut cmd = Command::new(&tesseract);
    crate::no_window(&mut cmd);
    cmd.args(["stdin", "stdout", "--psm", "6"]);
    if let Some(dir) = &tessdata {
        cmd.env("TESSDATA_PREFIX", dir);
    }
    let mut child = match cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(_) => return Vec::new(),
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(&pgm);
    }
    // Bounded wait: a hung OCR must not wedge the shadow worker.
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
            _ => {
                let _ = child.kill();
                return Vec::new();
            }
        }
    }
    match child.wait_with_output() {
        Ok(out) => String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect(),
        Err(_) => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pickup_pgm_masks_feed_colours() {
        // One yellow pixel, one scenery pixel.
        let frame = Frame::new(2, 1, vec![255, 220, 60, 255, 40, 90, 40, 255]).unwrap();
        let pgm = pickup_pgm(&frame);
        let header = b"P5\n6 3\n255\n";
        assert!(pgm.starts_with(header));
        assert_eq!(pgm[header.len()], 0, "yellow feed text -> dark");
        assert_eq!(pgm[header.len() + 3], 255, "scenery -> white");
    }
}
