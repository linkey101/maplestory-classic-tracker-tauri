//! Windows window capture. One method only: Windows Graphics
//! Capture (see wgc.rs), the researched replacement from the
//! Jan 1, 2027 programme. The legacy PrintWindow/BitBlt path
//! was removed on Jan 1, 2027 (Bruno's call, after WGC proved
//! itself live on BrunoPC): PrintWindow is disqualified for
//! DirectX (black/stale frames, UIPI), and a one-method
//! capture cannot silently be the other method — the failure
//! mode that hid for a whole day behind the old backend
//! switch. Every consumer — the live loops, the preview, the
//! recorder, and the reader's strip fallback — captures
//! through `capture_window`, so they all read WGC frames;
//! the fallback is a READER fallback, not a capture fallback.
//!
//! Read-only pixels: no process memory, no input, and regions
//! are chosen by the caller (never HP/MP).

use tracker_core::reader::is_game_window_title;
use tracker_core::Frame;

/// The one capture method's name, used where a recording or
/// a diagnostics entry names how its frames were made
/// (recording folders carry the `-wgc` suffix).
pub const CAPTURE_METHOD: &str = "wgc";

/// Capture the game window via Windows Graphics Capture. The
/// returned label names the path that produced the frame
/// ("WGC") for the diagnostics log.
pub fn capture_window(win: &GameWindow) -> Result<(Frame, &'static str), String> {
    crate::wgc::capture_latest(win)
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

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::c_void;

    type Hwnd = *mut c_void;

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn EnumWindows(cb: extern "system" fn(Hwnd, isize) -> i32, lparam: isize) -> i32;
        fn IsWindowVisible(hwnd: Hwnd) -> i32;
        fn GetWindowTextLengthW(hwnd: Hwnd) -> i32;
        fn GetWindowTextW(hwnd: Hwnd, buf: *mut u16, max: i32) -> i32;
        fn GetWindowRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
    }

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
}

#[cfg(windows)]
pub use win::find_game_window;
