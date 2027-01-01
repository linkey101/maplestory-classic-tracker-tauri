//! Windows Graphics Capture (WGC) backend — programme stage 1
//! (research report 2027-01-01, §1 and §7 step 1).
//!
//! WGC reads the DWM-composited per-window surface, so it captures
//! the game window occluded, handles DirectX content that BitBlt
//! returns black, and — unlike PrintWindow — never sends a window
//! message to the (elevated) game process, which UIPI would block.
//! This module owns a capture session for one window and hands out
//! the newest frame on demand; the polling workers keep their
//! existing cadence and simply ask for the latest frame.
//!
//! Read-only pixels: no process memory, no input, no hooks.
//!
//! Kept deliberately free of Tauri types so it can be type-checked
//! standalone for the Windows target (the full shell build is only
//! possible on Windows; see bench notes in PLAN.md).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tracker_core::Frame;

use crate::capture::GameWindow;

/// One captured WGC frame, converted to the tracker's RGBA layout.
#[derive(Clone)]
pub struct WgcFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub captured_at: Instant,
    pub sequence: u64,
}

type Shared = Arc<Mutex<Option<WgcFrame>>>;

/// A running WGC session for one game window.
pub struct WgcSource {
    shared: Shared,
    #[cfg(windows)]
    control: Option<
        windows_capture::capture::CaptureControl<win::LatestFrameHandler, String>,
    >,
    pub hwnd: isize,
}

impl WgcSource {
    /// The newest frame, if one arrived within `max_age`.
    pub fn latest(&self, max_age: Duration) -> Option<Frame> {
        let guard = self.shared.lock().ok()?;
        let frame = guard.as_ref()?;
        if frame.captured_at.elapsed() > max_age {
            return None;
        }
        Frame::new(frame.width, frame.height, frame.rgba.clone())
    }

    /// Sequence number of the newest frame (0 when none yet), so
    /// callers and the diagnostics log can prove frames are fresh
    /// and advancing rather than stale.
    pub fn latest_sequence(&self) -> u64 {
        self.shared
            .lock()
            .map(|g| g.as_ref().map(|f| f.sequence).unwrap_or(0))
            .unwrap_or(0)
    }
}

#[cfg(not(windows))]
pub fn start(_win: &GameWindow) -> Result<WgcSource, String> {
    Err("Windows Graphics Capture is Windows-only".into())
}

#[cfg(windows)]
mod win {
    use super::*;
    use windows_capture::{
        capture::{Context, GraphicsCaptureApiHandler},
        frame::Frame as CaptureFrame,
        graphics_capture_api::InternalCaptureControl,
        settings::{
            ColorFormat, CursorCaptureSettings, DirtyRegionSettings,
            DrawBorderSettings, MinimumUpdateIntervalSettings,
            SecondaryWindowSettings, Settings,
        },
        window::Window,
    };

    /// Handler that keeps only the newest frame, converted to RGBA.
    pub struct LatestFrameHandler {
        shared: Shared,
        scratch: Vec<u8>,
        sequence: u64,
    }

    impl GraphicsCaptureApiHandler for LatestFrameHandler {
        type Flags = Shared;
        type Error = String;

        fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
            Ok(Self {
                shared: ctx.flags,
                scratch: Vec::new(),
                sequence: 0,
            })
        }

        fn on_frame_arrived(
            &mut self,
            frame: &mut CaptureFrame,
            _capture_control: InternalCaptureControl,
        ) -> Result<(), Self::Error> {
            let buffer = frame
                .buffer()
                .map_err(|e| format!("WGC frame buffer: {e:?}"))?;
            let (w, h) = (buffer.width(), buffer.height());
            let raw = buffer.as_nopadding_buffer(&mut self.scratch);
            // ColorFormat::Bgra8: swap B/R into the tracker's RGBA.
            let mut rgba = Vec::with_capacity(raw.len());
            for px in raw.chunks_exact(4) {
                rgba.extend_from_slice(&[px[2], px[1], px[0], 255]);
            }
            self.sequence += 1;
            let snapshot = WgcFrame {
                width: w,
                height: h,
                rgba,
                captured_at: Instant::now(),
                sequence: self.sequence,
            };
            if let Ok(mut guard) = self.shared.lock() {
                *guard = Some(snapshot);
            }
            Ok(())
        }
    }

    pub fn start(win: &GameWindow) -> Result<WgcSource, String> {
        let shared: Shared = Arc::new(Mutex::new(None));
        let window = Window::from_raw_hwnd(win.hwnd as *mut std::ffi::c_void);
        // The cursor stays in the capture on purpose: the corpus and
        // the mesos occlusion tests must see the same pixels the
        // legacy path saw, cursor included (research §6). The yellow
        // capture border is left at the system default: removing it
        // needs the borderless-consent capability an unpackaged
        // binary cannot declare, and the border is drawn around the
        // window, not over the interior crops we read.
        let settings = Settings::new(
            window,
            CursorCaptureSettings::WithCursor,
            DrawBorderSettings::Default,
            SecondaryWindowSettings::Exclude,
            MinimumUpdateIntervalSettings::Default,
            DirtyRegionSettings::Default,
            ColorFormat::Bgra8,
            shared.clone(),
        );
        let control = LatestFrameHandler::start_free_threaded(settings)
            .map_err(|e| format!("WGC start failed: {e:?}"))?;
        let source = WgcSource {
            shared,
            control: Some(control),
            hwnd: win.hwnd,
        };
        // Pre-warm: wait briefly for the first frame so the first
        // poll after a backend switch is a real frame, not a miss.
        let deadline = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < deadline {
            if source.latest_sequence() > 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        Ok(source)
    }
}

#[cfg(windows)]
pub use win::start;

impl Drop for WgcSource {
    fn drop(&mut self) {
        #[cfg(windows)]
        if let Some(control) = self.control.take() {
            let _ = control.stop();
        }
    }
}

/// Process-wide WGC session, (re)started whenever the target
/// window changes. The polling workers call `capture_latest` the
/// same way they called the legacy capture, so the backend switch
/// is transparent to them.
static SESSION: Mutex<Option<WgcSource>> = Mutex::new(None);

pub fn capture_latest(win: &GameWindow) -> Result<(Frame, &'static str), String> {
    let mut guard = SESSION
        .lock()
        .map_err(|_| "WGC session lock poisoned".to_string())?;
    let needs_start = match guard.as_ref() {
        None => true,
        Some(source) => source.hwnd != win.hwnd,
    };
    if needs_start {
        *guard = Some(start(win)?);
    }
    let source = guard.as_ref().expect("session just ensured");
    match source.latest(Duration::from_secs(2)) {
        Some(frame) => Ok((frame, "WGC")),
        None => Err("WGC: no fresh frame yet".into()),
    }
}

/// Drop the running session (backend switched away, or shutdown),
/// so the capture session and its border do not linger.
pub fn stop_session() {
    if let Ok(mut guard) = SESSION.lock() {
        *guard = None;
    }
}
