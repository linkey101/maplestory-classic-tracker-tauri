# Runtime installer design: build tools vs runtime requirements

Bruno's ask: "make the app auto install requirements to launch/run."
There are two different sets of requirements. Mixing them up is how
friends end up told to install Rust.

## 1. Build tools — only on the machine that BUILDS the app (BrunoPC)

Needed to compile the app from source. Installed
once by the BrunoPC build package's `Build-Tauri-Tracker.cmd` via official winget packages,
unattended except the one Windows administrator (UAC) prompt:

| Tool | winget id | Why |
|---|---|---|
| Rust (rustup, MSVC host) | `Rustlang.Rustup` | compiler + cargo |
| Visual Studio 2022 Build Tools, C++ workload | `Microsoft.VisualStudio.2022.BuildTools` (`--add Microsoft.VisualStudio.Workload.VCTools --includeRecommended`) | MSVC linker + Windows SDK |
| Node.js LTS | `OpenJS.NodeJS.LTS` | Tauri helper scripts (serve/sync-data) |
| Tauri CLI v2 | via `cargo install tauri-cli --version "^2" --locked` | `cargo tauri build` |
| Tesseract OCR | `UB-Mannheim.TesseractOCR` | build-time source of the bundled copy (below) |

Friends NEVER need any of this.

## 2. Runtime requirements — every machine that RUNS the finished app

| Requirement | How the finished installer covers it | Manual step for friends |
|---|---|---|
| WebView2 runtime | `tauri.conf.json` → `bundle.windows.webviewInstallMode = { type: "embedBootstrapper", silent: true }`: the NSIS setup embeds the official WebView2 bootstrapper and installs it silently when missing. Ships with Windows 11, so usually already present. | None |
| Tesseract OCR + `eng.traineddata` | Bundled. At build time on BrunoPC, Install.cmd copies `tesseract.exe`, its DLLs and `tessdata\eng.traineddata` from the official UB-Mannheim install into `src-tauri\resources\tesseract\`; the config maps that folder to `tesseract\` beside the app exe, and `shadow.rs` looks there first (setting `TESSDATA_PREFIX` to the bundled tessdata). | None |
| VC++ runtime | Not required. Install.cmd builds with `RUSTFLAGS=-C target-feature=+crt-static`, statically linking the CRT into the exe. | None |
| Guide/monster data + assets | Already bundled as app resources (`frontend/data`). | None |

NSIS `installMode` is `currentUser`: no administrator prompt for
friends either.

## 3. First-run self-check (in the app)

`src-tauri/src/selfcheck.rs`, exposed as the `runtime_check` IPC
command and shown by the frontend on startup:

- WebView2: registry check for the EdgeUpdate WebView2 client entry.
- Tesseract: the same probe the reader uses; reports whether the
  found copy is the bundled one.
- Result: a "Setup check ok" line when all is well, or a short
  plain-language list of what is missing and the fix (re-run setup —
  setup is what installs/bundles these, so there is no separate
  manual install to point anyone at). EXP reading is noted as
  unaffected when only Tesseract is missing.

## 4. What a friend does (the whole list)

1. Run the finished app's setup exe (one file, from the GitHub
   release, when Bruno approves publishing).
2. Launch the app. The self-check line confirms WebView2 + Tesseract.
3. Have MapleStory visible, press Start / Start shadow.

No Rust, no Visual Studio, no Node, no separate Tesseract or
WebView2 downloads, no administrator prompt.

## 5. Build paths (today)

Signed releases are built by the GitHub Actions workflow on
windows-latest (see RELEASES.md) — that is the installer friends
receive. The BrunoPC build package (`Build-Tauri-Tracker.cmd`,
build tools in section 1) remains as a fallback for unsigned
local test builds; it performs the same runtime packaging steps
above (bundled Tesseract copy, `+crt-static` build), so the NSIS
installer it produces under
`src-tauri\target\release\bundle\nsis\` is the same
no-manual-installs installer described in section 2, minus the
updater signature. Nothing is published without Bruno's approval.
