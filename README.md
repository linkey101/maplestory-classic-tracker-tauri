# MapleStory Classic Tracker — Tauri prototype

Started Dec 29, 2026, beside the Python app (v0.9.19), which stays the
real tracker until this reaches parity. Personal use, not for sale.
**Do not publish or share this build without Bruno's approval.**

## What works today

- Core tracker UI in the Python app's colours: Start/Pause, Reset,
  Current EXP + percent, EXP/mesos per hour, kills estimate, to-level
  ETA, drops list.
- Guide with Class/Build dropdowns (25 builds, Ice/Lightning Standard
  default) and Skills / Gear / Training / Finder / Build / Quests tabs,
  rendered from the Python app's own `guide-data.json` (48 quests) and
  `monsters.json` (72 monsters) plus its 1,091 guide assets, copied by
  `scripts/sync-data.mjs` (Python data stays the source of truth).
- Map pan/zoom on Training and Finder: drag to pan, wheel zooms at the
  cursor 1x–4x, double-click or Reset returns to fit, pins stay glued.
- A manual "prototype feed" stands in for the screen reader: type an
  EXP + percent reading or a pickup line and it goes through the same
  validation gate as Python (percent/requirement match, EXP never over
  the level requirement, level-jump veto for decimal-shift misreads).
- **Shadow reader** (Dec 29, 2026): Start shadow captures the game
  window with PrintWindow (PW_RENDERFULLCONTENT, occlusion-proof,
  validated BitBlt screen-grab fallback — same route as Python
  v0.9.19), reads EXP by render-and-compare glyph matching ported
  from `reader_v2.py`, and reads pickup lines via colour-mask +
  external Tesseract with a render-and-compare (+NN) amount
  cross-check. It only observes: shadow reads never feed the
  session. Each manual EXP/pickup entry is scored agree / disagree /
  no-read against the latest shadow read; promotion needs >= 98%
  agreement over >= 200 looks. Polls every 700 ms, unchanged pickup
  frames skip OCR. Windows-only; the web preview says so.
- Rust `tracker-core` crate with the ported EXP table, reading gate,
  pickup parser, session maths, and the render-and-compare reader
  (`reader.rs`); Tauri shell exposes `load_data`,
  `validate_reading_cmd`, `parse_pickup`, `session_read_exp`,
  `shadow_start/stop/status`, `shadow_compare_exp/pickup` over IPC,
  emitting `shadow-reading` events from a worker thread.

Not yet: live shadow verification on BrunoPC (needs the Windows
build below), Auto scan discovery, Item Finder, Stats,
Settings/Setup, compact shapes, splash, self-update, session CSV.
No HP/MP scanning, no game input, no process memory — same rules
as the Python app.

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

Web preview (any machine with Node; Svelte 5 + Vite since Phase 2):

```
npm run dev                   # Vite dev preview, http://localhost:1420
npm run build && npm run preview   # production build, served statically
```

Tests and benchmarks:

```
npm test                      # node tests: core, config, data manifest, shell
npm run stress                # DOM stress: 20x tab + 20x class/build switches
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

Desktop build (BrunoPC, Windows) — feasibility, nothing installed
without Bruno's approval: the shell type-checks for
`x86_64-pc-windows-msvc` including tests (build box, Dec 29, 2026;
needs `llvm-rc` on PATH there). No .exe yet because linking needs
the MSVC toolchain on Windows. On BrunoPC it needs, if not already
present: Rust (rustup, MSVC host), Visual Studio Build Tools with
the C++ workload (linker + Windows SDK), WebView2 runtime (ships
with Windows 11), the Tauri CLI (`cargo install tauri-cli
--version "^2"`), and Tesseract OCR for pickup lines (already
installed for the Python tracker). Then from this folder
`cargo tauri dev` for a live shadow test or `cargo tauri build`
for an NSIS installer. First live check: game visible, Start
shadow, confirm the panel names PrintWindow and reads EXP agreeing
with the Python tracker.

## Performance snapshot (Dec 29, 2026, Linux build box)

Same work, three runtimes. Guide/monster JSON load and Finder search
are a wash; the hot validation loop is where Rust pulls away.

| Work | Python | JS (webview) | Rust |
|---|---|---|---|
| Load guide+monsters JSON | 10.0 ms | 9.6 ms | — |
| Finder search ×1000 | 3.6 ms | 3.2 ms | — |
| Parse pickup line ×100k | — | 33.8 ms | 12.2 ms |
| Validate EXP reading ×10k | — | 27.5 ms | 2.9 ms |

The real win to measure next is capture + OCR frame cost and UI
redraw under resize, where Tk canvas redraws are the Python app's
known pain. That needs the Windows reader (ARCHITECTURE.md).
