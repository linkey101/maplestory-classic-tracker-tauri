//! First-run runtime self-check for the finished app.
//!
//! Runtime requirements are deliberately separate from build tools:
//! a friend installing the finished app needs NO Rust, NO Visual
//! Studio, NO Node. The NSIS installer covers the runtime itself:
//!   - WebView2: tauri.conf.json sets webviewInstallMode to
//!     embedBootstrapper (silent), so setup installs it automatically
//!     when missing (it ships with Windows 11 anyway).
//!   - Tesseract OCR + eng.traineddata: bundled as app resources
//!     under tesseract\ beside the app exe (see RUNTIME-INSTALLER.md);
//!     shadow.rs looks there first.
//!   - VC++ runtime: not needed; the release build is made with
//!     RUSTFLAGS=-C target-feature=+crt-static (see Install.cmd), so
//!     the CRT is linked into the exe.
//! This check runs at startup and reports anything still missing in
//! plain language, instead of the reader silently finding nothing.

use serde::Serialize;

#[derive(Serialize, Clone)]
pub struct RuntimeCheck {
    pub webview2_installed: bool,
    pub tesseract_found: bool,
    pub tesseract_bundled: bool,
    pub tesseract_path: Option<String>,
    pub problems: Vec<String>,
}

#[cfg(windows)]
fn webview2_installed() -> bool {
    // Presence of the EdgeUpdate client entry for the WebView2 runtime.
    const KEYS: [&str; 2] = [
        r"HKLM\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
        r"HKLM\SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
    ];
    KEYS.iter().any(|k| {
        let mut cmd = std::process::Command::new("reg");
        crate::no_window(&mut cmd);
        cmd.args(["query", k])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    })
}

#[cfg(not(windows))]
fn webview2_installed() -> bool {
    false // web preview / non-Windows: the check is informational only
}

pub fn runtime_check() -> RuntimeCheck {
    let webview2 = webview2_installed();
    let (tess_path, tess_bundled) = crate::shadow::tesseract_probe();
    let mut problems = Vec::new();
    if !webview2 {
        problems.push(
            "WebView2 is missing. It is normally installed automatically by the app setup; \
             re-run the setup, or install 'Microsoft Edge WebView2 Runtime' once."
                .to_string(),
        );
    }
    if tess_path.is_none() {
        problems.push(
            "Tesseract OCR was not found (pickup lines will not be read; EXP still works). \
             It is bundled with the app, so re-running the app setup restores it."
                .to_string(),
        );
    }
    RuntimeCheck {
        webview2_installed: webview2,
        tesseract_found: tess_path.is_some(),
        tesseract_bundled: tess_bundled,
        tesseract_path: tess_path,
        problems,
    }
}
