//! Windows window capture. Two backends behind one entry point
//! (`capture_window`), switchable at runtime for the programme's
//! A/B comparison (research report 2027-01-01, §7 step 1):
//!
//! - `legacy`: PrintWindow (PW_RENDERFULLCONTENT) with a validated
//!   BitBlt screen-grab fallback — the v1.0.x path, raw user32/gdi32
//!   FFI, no extra crates.
//! - `wgc`: Windows Graphics Capture (see wgc.rs), the researched
//!   replacement. The default stays `legacy` until the WGC path
//!   has proven itself on BrunoPC (stage-1 gate); the frame
//!   recorder is how that proof gets collected.
//!
//! Read-only pixels: no process memory, no input, and regions are
//! chosen by the caller (never HP/MP).

use std::sync::atomic::{AtomicU8, Ordering};
use tracker_core::reader::{frame_is_usable, is_game_window_title};
use tracker_core::Frame;

/// Capture backend selector. Persisted as the `capture_backend`
/// config string ("legacy" | "wgc"); the default is Legacy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureBackend {
    Legacy,
    Wgc,
}

static BACKEND: AtomicU8 = AtomicU8::new(0); // 0 = Legacy, 1 = Wgc

pub fn capture_backend() -> CaptureBackend {
    match BACKEND.load(Ordering::Relaxed) {
        1 => CaptureBackend::Wgc,
        _ => CaptureBackend::Legacy,
    }
}

pub fn backend_name(backend: CaptureBackend) -> &'static str {
    match backend {
        CaptureBackend::Legacy => "legacy",
        CaptureBackend::Wgc => "wgc",
    }
}

pub fn capture_backend_name() -> &'static str {
    backend_name(capture_backend())
}

pub fn set_capture_backend(backend: CaptureBackend) {
    BACKEND.store(
        match backend {
            CaptureBackend::Legacy => 0,
            CaptureBackend::Wgc => 1,
        },
        Ordering::Relaxed,
    );
    if backend == CaptureBackend::Legacy {
        crate::wgc::stop_session();
    }
}

pub fn backend_from_name(name: &str) -> CaptureBackend {
    match name {
        "wgc" => CaptureBackend::Wgc,
        _ => CaptureBackend::Legacy,
    }
}

/// Capture the game window with an explicitly chosen backend,
/// regardless of the live global selection. The frame recorder
/// pins the backend that was selected when the recording
/// started, so a mid-recording backend switch (which retargets
/// the live path) can never silently change what a recording
/// is made of — the recording's folder, index and diagnostics
/// entries all name this pinned backend.
pub fn capture_window_as(
    win: &GameWindow,
    backend: CaptureBackend,
) -> Result<(Frame, &'static str), String> {
    match backend {
        CaptureBackend::Legacy => capture_window_legacy(win),
        CaptureBackend::Wgc => crate::wgc::capture_latest(win),
    }
}

/// Capture the game window with the active backend. The returned
/// label names the path that produced the frame ("WGC",
/// "PrintWindow", "screen grab") for the diagnostics log.
pub fn capture_window(win: &GameWindow) -> Result<(Frame, &'static str), String> {
    capture_window_as(win, capture_backend())
}

#[derive(Debug, Clone)]
pub struct GameWindow {
    pub hwnd: isize,
    pub title: String,
    pub rect: [i32; 4], // screen coords, x2/y2 exclusive
}

#[cfg(not(windows))]
pub fn find_game_window() -> Option<GameWindow> {
    None
}

#[cfg(not(windows))]
pub fn capture_window_legacy(_win: &GameWindow) -> Result<(Frame, &'static str), String> {
    Err("screen capture is Windows-only; shadow mode runs on BrunoPC".into())
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::c_void;

    type Hwnd = *mut c_void;
    type Hdc = *mut c_void;
    type Hbitmap = *mut c_void;

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct BitmapInfoHeader {
        bi_size: u32,
        bi_width: i32,
        bi_height: i32,
        bi_planes: u16,
        bi_bit_count: u16,
        bi_compression: u32,
        bi_size_image: u32,
        bi_x_pels_per_meter: i32,
        bi_y_pels_per_meter: i32,
        bi_clr_used: u32,
        bi_clr_important: u32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn EnumWindows(cb: extern "system" fn(Hwnd, isize) -> i32, lparam: isize) -> i32;
        fn IsWindowVisible(hwnd: Hwnd) -> i32;
        fn GetWindowTextLengthW(hwnd: Hwnd) -> i32;
        fn GetWindowTextW(hwnd: Hwnd, buf: *mut u16, max: i32) -> i32;
        fn GetWindowRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
        fn GetWindowDC(hwnd: Hwnd) -> Hdc;
        fn GetDC(hwnd: Hwnd) -> Hdc;
        fn ReleaseDC(hwnd: Hwnd, dc: Hdc) -> i32;
        fn PrintWindow(hwnd: Hwnd, dc: Hdc, flags: u32) -> i32;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn CreateCompatibleDC(dc: Hdc) -> Hdc;
        fn CreateCompatibleBitmap(dc: Hdc, w: i32, h: i32) -> Hbitmap;
        fn SelectObject(dc: Hdc, obj: Hbitmap) -> Hbitmap;
        fn DeleteObject(obj: Hbitmap) -> i32;
        fn DeleteDC(dc: Hdc) -> i32;
        fn BitBlt(
            dst: Hdc,
            x: i32,
            y: i32,
            w: i32,
            h: i32,
            src: Hdc,
            sx: i32,
            sy: i32,
            rop: u32,
        ) -> i32;
        fn GetDIBits(
            dc: Hdc,
            bmp: Hbitmap,
            start: u32,
            lines: u32,
            bits: *mut u8,
            info: *mut BitmapInfoHeader,
            usage: u32,
        ) -> i32;
    }

    const PW_RENDERFULLCONTENT: u32 = 2;
    const SRCCOPY: u32 = 0x00CC_0020;

    extern "system" fn enum_cb(hwnd: Hwnd, lparam: isize) -> i32 {
        unsafe {
            let found = &mut *(lparam as *mut Vec<GameWindow>);
            if IsWindowVisible(hwnd) == 0 {
                return 1;
            }
            let n = GetWindowTextLengthW(hwnd);
            if n <= 0 {
                return 1;
            }
            let mut buf = vec![0u16; (n + 1) as usize];
            if GetWindowTextW(hwnd, buf.as_mut_ptr(), n + 1) <= 0 {
                return 1;
            }
            let title = String::from_utf16_lossy(&buf[..n as usize]);
            if !is_game_window_title(&title) {
                return 1;
            }
            let mut r = Rect::default();
            if GetWindowRect(hwnd, &mut r) == 0 {
                return 1;
            }
            if r.right - r.left < 320 || r.bottom - r.top < 240 {
                return 1;
            }
            found.push(GameWindow {
                hwnd: hwnd as isize,
                title,
                rect: [r.left, r.top, r.right, r.bottom],
            });
            1
        }
    }

    pub fn find_game_window() -> Option<GameWindow> {
        let mut found: Vec<GameWindow> = Vec::new();
        unsafe {
            EnumWindows(enum_cb, &mut found as *mut Vec<GameWindow> as isize);
        }
        found
            .into_iter()
            .max_by_key(|w| (w.rect[2] - w.rect[0]) as i64 * (w.rect[3] - w.rect[1]) as i64)
    }

    /// Render into a fresh compatible bitmap via `draw`, read back BGRA.
    fn grab_with<F: FnOnce(Hdc) -> bool>(src_dc: Hdc, w: i32, h: i32, draw: F) -> Option<Frame> {
        if w <= 0 || h <= 0 {
            return None;
        }
        unsafe {
            let mem_dc = CreateCompatibleDC(src_dc);
            if mem_dc.is_null() {
                return None;
            }
            let bitmap = CreateCompatibleBitmap(src_dc, w, h);
            if bitmap.is_null() {
                DeleteDC(mem_dc);
                return None;
            }
            let old = SelectObject(mem_dc, bitmap);
            let ok = draw(mem_dc);
            let frame = if ok {
                let mut header = BitmapInfoHeader {
                    bi_size: std::mem::size_of::<BitmapInfoHeader>() as u32,
                    bi_width: w,
                    bi_height: -h, // top-down rows
                    bi_planes: 1,
                    bi_bit_count: 32,
                    ..Default::default()
                };
                let mut bgra = vec![0u8; (w * h * 4) as usize];
                let lines = GetDIBits(
                    mem_dc,
                    bitmap,
                    0,
                    h as u32,
                    bgra.as_mut_ptr(),
                    &mut header,
                    0,
                );
                if lines == h {
                    for px in bgra.chunks_exact_mut(4) {
                        px.swap(0, 2); // BGRA -> RGBA
                        px[3] = 255;
                    }
                    Frame::new(w as u32, h as u32, bgra)
                } else {
                    None
                }
            } else {
                None
            };
            SelectObject(mem_dc, old);
            DeleteObject(bitmap);
            DeleteDC(mem_dc);
            frame
        }
    }

    fn printwindow_capture(win: &GameWindow) -> Option<Frame> {
        let (w, h) = (win.rect[2] - win.rect[0], win.rect[3] - win.rect[1]);
        unsafe {
            let dc = GetWindowDC(win.hwnd as Hwnd);
            if dc.is_null() {
                return None;
            }
            let frame = grab_with(dc, w, h, |mem_dc| {
                PrintWindow(win.hwnd as Hwnd, mem_dc, PW_RENDERFULLCONTENT) != 0
            });
            ReleaseDC(win.hwnd as Hwnd, dc);
            frame
        }
    }

    fn screen_grab(win: &GameWindow) -> Option<Frame> {
        let (w, h) = (win.rect[2] - win.rect[0], win.rect[3] - win.rect[1]);
        unsafe {
            let dc = GetDC(std::ptr::null_mut());
            if dc.is_null() {
                return None;
            }
            let frame = grab_with(dc, w, h, |mem_dc| {
                BitBlt(mem_dc, 0, 0, w, h, dc, win.rect[0], win.rect[1], SRCCOPY) != 0
            });
            ReleaseDC(std::ptr::null_mut(), dc);
            frame
        }
    }

    pub fn capture_window_legacy(win: &GameWindow) -> Result<(Frame, &'static str), String> {
        if let Some(frame) = printwindow_capture(win) {
            if frame_is_usable(&frame) {
                return Ok((frame, "PrintWindow"));
            }
        }
        // Black/failed PrintWindow surface: plain screen grab of the
        // window rect, exactly as Python v0.9.19 falls back.
        match screen_grab(win) {
            Some(frame) if frame_is_usable(&frame) => Ok((frame, "screen grab")),
            _ => Err("capture failed (PrintWindow and screen grab both unusable)".into()),
        }
    }
}

#[cfg(windows)]
pub use win::{capture_window_legacy, find_game_window};
