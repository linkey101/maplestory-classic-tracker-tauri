# MapleStory Classic Tracker

The Tauri/Rust version of the MapleStory Classic Tracker,
feature-complete against the Python app (v0.9.31) per PARITY.md,
with the Dec 30, 2026 change notes applied. Personal use and free
sharing with friends; not for sale. Releases publish only on
Bruno's approval.

The tracker reads the game screen only. No HP/MP scanning, no
auto-pot, no game input, no reading of the game's memory or
files, and no network traffic except the update check. Same
rules as the Python app.

## What works

- **Live screen reader** (Rust `tracker-core` + Tauri shell):
  PrintWindow capture (occlusion-proof, validated BitBlt
  fallback), render-and-compare glyph reading of the EXP line,
  Tesseract OCR fallback, pickup-feed reading with fuzzy item
  matching and meso reconciliation, per-map sessions, and Auto
  scan discovery with a 3-capture consensus before regions are
  saved. The reader drives the session from the first validated
  read (the prototype's shadow-promotion gate was retired from
  the display path in 1.0.2; per-read validation is unchanged).
- **One-click Setup** on the main screen: runs Auto scan and the
  data recognition in one press and reports plainly what it
  found or why it failed. Start/Pause sits beside it, and the
  button reads Pause while a session runs.
- **Tracker column**: Start/Pause, Reset, Current EXP + percent,
  inventory mesos, kills/EXP/mesos per hour (live plus rolling
  5/15 min), TO LEVEL ETA, drops card with NPC values, session
  chart, level-up banner (+ optional beep), sessions auto-saved
  to `sessions-auto.csv` every 5 minutes and on stop.
- **Guide** with Class/Build dropdowns (25 builds, Ice/Lightning
  Standard default) and Skills / Build / Quests / Finder tabs,
  rendered from the Python app's own data: 48 quests, 72
  monsters, 1,402 drop entries, 917 indexed items, 1,124 guide
  assets. Quest maps with pins from a single transform, Finder
  with Monster / Item / Training modes, virtualized grids, class
  sub-filters, and Training EXP/hr from your own sessions or
  labelled estimates.
- **Settings / Setup panels**: Tracking and App settings
  (Advanced collapsed), calibration regions with manual fallback,
  a Save debug snapshot button, and a first-run runtime
  self-check (WebView2, Tesseract) in plain language.
- **Migration**: on first run the app looks for the Python
  tracker's data (Projects folder, then Downloads) and imports
  config, sessions, learned digit templates and quest check-offs
  read-only and losslessly. With no Python data it simply starts
  fresh; nothing depends on migration having run.

## Updates

The update flow mirrors the Python tracker (change note 6,
Dec 30, 2026): a check runs on launch (when the
update_notifications setting is on) and manually from the
hamburger menu or Settings → Check for updates. A passive
banner offers the new version with its release notes; nothing
downloads until "Download & install" is clicked, progress shows
in the banner, and "Restart now" appears only after install.
The channel is `latest.json` on the Tauri line's own single
public repo
(linkey101/maplestory-classic-tracker-tauri, which holds both
the source and the releases), served by tauri-plugin-updater
with mandatory minisign signature verification; the app's own
parse/compare logic lives in `frontend/src/updateManifest.ts`
and is fixture-tested.

**End-to-end apply needs a signed release.** Local builds are
unsigned by design (the build package builds with
`createUpdaterArtifacts` off and the signing private key is
never on the build machine or in this repo's working files),
so a locally built app's check correctly finds nothing
installable. Signed releases are produced by the GitHub Actions
workflow (`.github/workflows/tauri-release.yml` in the Tauri
repo `linkey101/maplestory-classic-tracker-tauri`, tag
`tauri-v*`), with `scripts/publish-tauri-release.mjs` kept as
the manual fallback. The whole flow — the merged repo, secrets,
tagging, and the source push — is documented in RELEASES.md.

## Run it

Web preview (any machine with Node; Svelte 5 + Vite):

```
npm run dev                   # Vite dev preview, http://localhost:1420
npm run build && npm run preview   # production build, served statically
```

Tests and benchmarks:

```
npm test                      # node tests: core, config, data manifest, shell, parity wiring
npm run stress                # DOM stress: tab/class/build switching, grid virtualization
cargo test --manifest-path crates/tracker-core/Cargo.toml
npm run bench
cargo run --release --manifest-path crates/tracker-core/Cargo.toml --example bench
```

Runtime requirements (finished app) are NOT build tools: the NSIS
installer auto-installs WebView2 (embedded bootstrapper, silent),
bundles Tesseract + eng.traineddata beside the exe, and the build
uses +crt-static so no VC++ runtime is needed. A first-run
`runtime_check` self-check reports anything missing in plain
language. Full design: RUNTIME-INSTALLER.md.

Desktop builds are produced by the GitHub Actions release
workflow (windows-latest) — see RELEASES.md. A local BrunoPC
build package exists as a fallback for unsigned test builds; it
is not the release route.
