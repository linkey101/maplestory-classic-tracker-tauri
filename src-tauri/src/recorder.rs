//! Frame recorder — programme stage 1/2 (research report
//! 2027-01-01, §5 and §7 step 2).
//!
//! Records full captured frames (PNG) plus a JSONL index with
//! timestamps into a per-session folder, so a labelled corpus can
//! be collected on BrunoPC and every later reader change can be
//! regression-run against real play instead of tuned live. This is
//! also the shipped debug-crop logging the research prescribes:
//! what the live capture path actually saw is on disk, not a
//! mystery.
//!
//! Frames stay on the local machine, in the app data dir. Nothing
//! is uploaded anywhere. Read-only: recording never touches the
//! game beyond the capture the tracker already performs.
//!
//! Kept free of Tauri types so it can be type-checked standalone.

use std::fs::{create_dir_all, File};
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tracker_core::Frame;

/// Hard cap per recording session: at the recorder's 5 fps cadence
/// this is ~17 minutes of play, roughly 2-4 GB worst case at
/// 1922x1232. The cap exists so a forgotten recorder cannot fill
/// the disk; the status string reports when it is hit.
pub const MAX_FRAMES: u32 = 5_000;

pub struct Recorder {
    dir: PathBuf,
    index: BufWriter<File>,
    pub backend: String,
    pub count: u32,
    started: Instant,
    session_id: String,
}

fn now_unix_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

impl Recorder {
    /// Create `recordings/<timestamp>-<backend>/` under `base`
    /// (the app data dir) and write its `session.json`.
    pub fn start(base: &PathBuf, backend: &str, window_title: &str) -> Result<Recorder, String> {
        let stamp = now_unix_ms();
        let session_id = format!("{stamp}-{backend}");
        let dir = base.join("recordings").join(&session_id);
        create_dir_all(&dir).map_err(|e| format!("recorder: cannot create {}: {e}", dir.display()))?;
        let meta = serde_json::json!({
            "session_id": session_id,
            "backend": backend,
            "window_title": window_title,
            "started_unix_ms": stamp,
            "note": "Full frames from the live capture path, for corpus labelling. Local only.",
        });
        std::fs::write(
            dir.join("session.json"),
            serde_json::to_string_pretty(&meta).unwrap_or_default(),
        )
        .map_err(|e| format!("recorder: cannot write session.json: {e}"))?;
        let index_file = File::create(dir.join("frames.jsonl"))
            .map_err(|e| format!("recorder: cannot create frames.jsonl: {e}"))?;
        Ok(Recorder {
            dir,
            index: BufWriter::new(index_file),
            backend: backend.to_string(),
            count: 0,
            started: Instant::now(),
            session_id,
        })
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    pub fn dir(&self) -> &PathBuf {
        &self.dir
    }

    pub fn elapsed_ms(&self) -> u128 {
        self.started.elapsed().as_millis()
    }

    /// Write one frame as PNG and append its index line. Returns
    /// false when the session cap has been reached (the caller
    /// should stop the recorder).
    pub fn record(&mut self, frame: &Frame, source: &str) -> Result<bool, String> {
        if self.count >= MAX_FRAMES {
            return Ok(false);
        }
        self.count += 1;
        let name = format!("frame-{:06}.png", self.count);
        let path = self.dir.join(&name);
        write_png(&path, frame)?;
        let line = serde_json::json!({
            "n": self.count,
            "t_ms": self.elapsed_ms(),
            "unix_ms": now_unix_ms(),
            "backend": self.backend,
            "source": source,
            "width": frame.width,
            "height": frame.height,
            "file": name,
        });
        writeln!(self.index, "{line}").map_err(|e| format!("recorder: index write: {e}"))?;
        self.index
            .flush()
            .map_err(|e| format!("recorder: index flush: {e}"))?;
        Ok(true)
    }
}

/// Minimal RGBA8 PNG writer (the `png` crate; no filtering smarts
/// needed for corpus frames, correctness over compression).
pub fn write_png(path: &PathBuf, frame: &Frame) -> Result<(), String> {
    let file = File::create(path).map_err(|e| format!("recorder: cannot create {}: {e}", path.display()))?;
    let writer = BufWriter::new(file);
    let mut encoder = png::Encoder::new(writer, frame.width, frame.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut png_writer = encoder
        .write_header()
        .map_err(|e| format!("recorder: png header: {e}"))?;
    png_writer
        .write_image_data(&frame.rgba)
        .map_err(|e| format!("recorder: png data: {e}"))?;
    Ok(())
}
