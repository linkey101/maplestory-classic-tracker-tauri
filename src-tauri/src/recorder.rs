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
//! v1.0.10 post-mortem (BrunoPC, 2027-01-01): a recording stopped
//! producing frames on its own after ~3.5 minutes with no trace
//! anywhere. The worker loop swallowed every error — a frame
//! write error or a capture failure was skipped silently, forever,
//! while the run flag stayed set — and nothing in the recorder
//! path wrote to the diagnostics log. The session loop now lives
//! here (`run_session`) and EVERY exit path finalizes the shared
//! status with a plain-language stop reason and writes
//! `recorder_start` / `recorder_stop` entries through the shell's
//! diagnostics log closure. A recording ends only when the user
//! stops it, the stated frame limit is reached, the disk guard
//! trips, or a persistent capture/write failure is reported —
//! never silently.
//!
//! Kept free of Tauri types so it can be type-checked standalone.

use std::fs::{create_dir_all, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tracker_core::Frame;

/// Hard cap per recording session, stated in `session.json` and
/// in the stop reason when it is hit: at the recorder's 5 fps
/// cadence this is 60 minutes of play. The cap exists so a
/// forgotten recorder cannot fill the disk; the disk guard below
/// is the real protection and usually trips first.
pub const MAX_FRAMES: u32 = 18_000;

/// Disk guard: a recording stops (with the reason surfaced) when
/// the recordings volume drops below this much free space.
/// Checked before the first frame and every 50 frames.
pub const MIN_FREE_BYTES: u64 = 1 << 30; // 1 GiB

/// Stop reason when the user ends the recording. The frontend
/// compares against this exact string to decide whether to show
/// the "stopped early" suffix.
pub const USER_STOP_REASON: &str = "stopped by user";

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

fn now_unix_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

impl Recorder {
    /// Create `recordings/<timestamp>-<backend>/` under `base`
    /// (the app data dir) and write its `session.json`. The
    /// folder suffix is the backend string the caller passes;
    /// since the Jan 1, 2027 capture removal the only value
    /// there is is the one capture method's name ("wgc").
    pub fn start(base: &PathBuf, backend: &str, window_title: &str) -> Result<Recorder, String> {
        let stamp = now_unix_ms();
        let session_id = format!("{stamp}-{backend}");
        let dir = base.join("recordings").join(&session_id);
        create_dir_all(&dir)
            .map_err(|e| format!("recorder: cannot create {}: {e}", dir.display()))?;
        let meta = serde_json::json!({
            "session_id": session_id,
            "backend": backend,
            "window_title": window_title,
            "started_unix_ms": stamp,
            "frame_limit": MAX_FRAMES,
            "min_free_bytes": MIN_FREE_BYTES,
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

    /// Write one frame as PNG and append its index line. The
    /// count advances only after the frame and its index line
    /// are both on disk, so `count` always equals the number of
    /// frame files in the session folder. Any failure is an
    /// error the caller must surface — a recording must never
    /// degrade into silently writing nothing.
    pub fn record(&mut self, frame: &Frame, source: &str) -> Result<(), String> {
        let next = self.count + 1;
        let name = format!("frame-{next:06}.png");
        let path = self.dir.join(&name);
        write_png(&path, frame)?;
        let line = serde_json::json!({
            "n": next,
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
        self.count = next;
        Ok(())
    }

    /// Flush the index and return the final frame count.
    pub fn finish(mut self) -> u32 {
        let _ = self.index.flush();
        self.count
    }
}

/// The one recorder status shape, shared verbatim by the shell's
/// `recorder_start` / `recorder_stop` / `recorder_status`
/// commands and the frontend's `RecorderStatus` interface
/// (frontend/src/recorder.ts). Field names are the contract;
/// tests pin both sides.
#[derive(Debug, Clone, serde::Serialize)]
pub struct RecorderStatus {
    pub recording: bool,
    pub frames: u32,
    pub session_id: String,
    pub dir: String,
    pub backend: String,
    pub stop_reason: Option<String>,
}

impl RecorderStatus {
    pub fn idle() -> RecorderStatus {
        RecorderStatus {
            recording: false,
            frames: 0,
            session_id: String::new(),
            dir: String::new(),
            backend: String::new(),
            stop_reason: None,
        }
    }
}

/// Live session state shared between the recorder worker thread
/// (writer) and the shell commands (readers). Created by
/// `recorder_start`, kept after the session ends so the status
/// command can report the final count and stop reason.
pub struct RecorderShared {
    /// Run flag: the worker loops while this is set;
    /// `recorder_stop` clears it.
    pub recording: AtomicBool,
    /// True while the worker thread is alive (including its
    /// finalize step); `recorder_stop` waits on this so the
    /// status it returns is the final one.
    pub active: AtomicBool,
    pub frames: AtomicU32,
    pub session_id: String,
    pub dir: String,
    pub backend: String,
    pub stop_reason: Mutex<Option<String>>,
}

impl RecorderShared {
    pub fn new(session_id: &str, dir: &Path, backend: &str) -> RecorderShared {
        RecorderShared {
            recording: AtomicBool::new(true),
            active: AtomicBool::new(false),
            frames: AtomicU32::new(0),
            session_id: session_id.to_string(),
            dir: dir.display().to_string(),
            backend: backend.to_string(),
            stop_reason: Mutex::new(None),
        }
    }

    pub fn request_stop(&self) {
        self.recording.store(false, Ordering::SeqCst);
    }

    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::SeqCst)
    }

    pub fn snapshot(&self) -> RecorderStatus {
        RecorderStatus {
            recording: self.recording.load(Ordering::SeqCst),
            frames: self.frames.load(Ordering::SeqCst),
            session_id: self.session_id.clone(),
            dir: self.dir.clone(),
            backend: self.backend.clone(),
            stop_reason: self
                .stop_reason
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
        }
    }
}

/// One capture attempt for the recorder loop, mapped by the
/// shell from its window finder + pinned-backend capture.
pub enum CaptureStep {
    /// A captured game-window frame plus the label of the path
    /// that produced it ("WGC", "PrintWindow", "screen grab").
    Frame(Frame, String),
    /// The game window could not be found this attempt.
    NoWindow,
    /// Capture was attempted and failed.
    Failed(String),
}

/// Tunables for `run_session`; the defaults are the shipped
/// behaviour, tests shrink them.
#[derive(Debug, Clone)]
pub struct RunLimits {
    pub frame_limit: u32,
    pub min_free_bytes: u64,
    pub cadence: Duration,
    /// Consecutive NoWindow/Failed attempts before the session
    /// ends with a capture reason (25 ≈ 5 s at cadence).
    pub max_consecutive_misses: u32,
}

impl Default for RunLimits {
    fn default() -> Self {
        RunLimits {
            frame_limit: MAX_FRAMES,
            min_free_bytes: MIN_FREE_BYTES,
            cadence: Duration::from_millis(200),
            max_consecutive_misses: 25,
        }
    }
}

/// Run a recording session to its end on the calling thread.
/// `capture` produces one attempt per iteration; `log` receives
/// the `recorder_start` and `recorder_stop` diagnostics entries
/// (the shell forwards them to the reader diagnostics log).
///
/// The session ends — always with the reason stored in
/// `shared.stop_reason` and logged — when the user requests a
/// stop, the frame limit is reached, the disk guard trips, a
/// write fails, capture fails persistently, or the worker
/// panics (caught; the reason says so).
pub fn run_session<C, L>(
    mut rec: Recorder,
    shared: Arc<RecorderShared>,
    limits: RunLimits,
    mut capture: C,
    mut log: L,
) where
    C: FnMut() -> CaptureStep,
    L: FnMut(&serde_json::Value),
{
    shared.active.store(true, Ordering::SeqCst);
    log(&serde_json::json!({
        "kind": "recorder_start",
        "session_id": shared.session_id,
        "backend": shared.backend,
        "dir": shared.dir,
        "frame_limit": limits.frame_limit,
        "t": now_unix_secs(),
    }));
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run_loop(&mut rec, &shared, &limits, &mut capture)
    }));
    let reason = match outcome {
        Ok(reason) => reason,
        Err(_) => "recorder worker panicked".to_string(),
    };
    let frames = rec.finish();
    shared.frames.store(frames, Ordering::SeqCst);
    if let Ok(mut slot) = shared.stop_reason.lock() {
        *slot = Some(reason.clone());
    }
    shared.recording.store(false, Ordering::SeqCst);
    shared.active.store(false, Ordering::SeqCst);
    log(&serde_json::json!({
        "kind": "recorder_stop",
        "session_id": shared.session_id,
        "backend": shared.backend,
        "dir": shared.dir,
        "frames": frames,
        "reason": reason,
        "t": now_unix_secs(),
    }));
}

fn run_loop<C>(
    rec: &mut Recorder,
    shared: &Arc<RecorderShared>,
    limits: &RunLimits,
    capture: &mut C,
) -> String
where
    C: FnMut() -> CaptureStep,
{
    if let Some(reason) = disk_guard_reason(rec.dir(), limits) {
        return reason;
    }
    let mut misses: u32 = 0;
    loop {
        let started = Instant::now();
        if !shared.recording.load(Ordering::SeqCst) {
            return USER_STOP_REASON.to_string();
        }
        if rec.count >= limits.frame_limit {
            return format!("frame limit reached ({})", limits.frame_limit);
        }
        match capture() {
            CaptureStep::Frame(frame, source) => {
                misses = 0;
                if let Err(e) = rec.record(&frame, &source) {
                    return format!("frame write failed: {e}");
                }
                shared.frames.store(rec.count, Ordering::SeqCst);
                if rec.count % 50 == 0 {
                    if let Some(reason) = disk_guard_reason(rec.dir(), limits) {
                        return reason;
                    }
                }
            }
            CaptureStep::NoWindow => {
                misses += 1;
                if misses >= limits.max_consecutive_misses {
                    return "game window not found".to_string();
                }
            }
            CaptureStep::Failed(e) => {
                misses += 1;
                if misses >= limits.max_consecutive_misses {
                    return format!("capture failed: {e}");
                }
            }
        }
        let elapsed = started.elapsed();
        if elapsed < limits.cadence {
            std::thread::sleep(limits.cadence - elapsed);
        }
    }
}

fn disk_guard_reason(dir: &Path, limits: &RunLimits) -> Option<String> {
    let free = free_space_bytes(dir)?;
    if free < limits.min_free_bytes {
        Some(format!(
            "disk almost full ({} MB free)",
            free / (1024 * 1024)
        ))
    } else {
        None
    }
}

/// Free space available to the current user on the volume
/// holding `path`. Windows only (the recorder only runs
/// there); elsewhere None, which disables the guard.
#[cfg(windows)]
fn free_space_bytes(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(
            dir: *const u16,
            free_available: *mut u64,
            total: *mut u64,
            total_free: *mut u64,
        ) -> i32;
    }
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut free_available: u64 = 0;
    let mut total: u64 = 0;
    let mut total_free: u64 = 0;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free_available,
            &mut total,
            &mut total_free,
        )
    };
    if ok != 0 {
        Some(free_available)
    } else {
        None
    }
}

#[cfg(not(windows))]
fn free_space_bytes(_path: &Path) -> Option<u64> {
    None
}

/// PNG writer for corpus frames: strongest DEFLATE, adaptive
/// filter, and — when every alpha byte is 255, which both
/// capture paths guarantee (legacy forces alpha to 255, the
/// WGC conversion writes 255) — an RGB encode that drops the
/// constant alpha channel. That drop is lossless: the channel
/// carries no information, and any pixel with a non-255 alpha
/// keeps the frame on the RGBA path. No downscale, no lossy
/// step; frames are the game window exactly as captured (the
/// legacy path crops to the window rect, WGC captures the
/// window's own surface).
///
/// Measured on Bruno's real 1922x1232 corpus frame
/// (corpus/v1/frames/jan1-full-screenshot.png) with the
/// recorder probe: v1.0.10's default-settings RGBA encode was
/// 3,446,401 bytes; this writer produces 3,022,504 bytes
/// (12% smaller). Compression level alone was worth only ~1%
/// on this noisy game art; the alpha drop is the real saving.
/// Bruno's live v1.0.10 frames ran ~5.1 MB on busier scenes,
/// so expect roughly the same proportion off those.
pub fn write_png(path: &PathBuf, frame: &Frame) -> Result<(), String> {
    let file = File::create(path)
        .map_err(|e| format!("recorder: cannot create {}: {e}", path.display()))?;
    let writer = BufWriter::new(file);
    let opaque = frame.rgba.chunks_exact(4).all(|px| px[3] == 255);
    let mut encoder = png::Encoder::new(writer, frame.width, frame.height);
    encoder.set_color(if opaque {
        png::ColorType::Rgb
    } else {
        png::ColorType::Rgba
    });
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Best);
    encoder.set_adaptive_filter(png::AdaptiveFilterType::Adaptive);
    let mut png_writer = encoder
        .write_header()
        .map_err(|e| format!("recorder: png header: {e}"))?;
    if opaque {
        let rgb: Vec<u8> = frame
            .rgba
            .chunks_exact(4)
            .flat_map(|px| [px[0], px[1], px[2]])
            .collect();
        png_writer
            .write_image_data(&rgb)
            .map_err(|e| format!("recorder: png data: {e}"))?;
    } else {
        png_writer
            .write_image_data(&frame.rgba)
            .map_err(|e| format!("recorder: png data: {e}"))?;
    }
    Ok(())
}
