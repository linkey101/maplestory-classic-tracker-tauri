# Clean-room pre-flight — TauriTracker-Build-Package.zip (2026-12-30)

Method: the shipped zip was extracted into a fresh empty directory (not
the dev tree) and exercised the way BrunoPC uses it, as far as Linux
allows. This gate exists because Bruno challenged untested packages on
Dec 30, 2026; it is now the standing gate before any package is sent.

## Results

| Step | Result |
| --- | --- |
| Clean `npm install` in the fresh extraction (no node_modules carried over) | PASS (49 packages) |
| `beforeBuildCommand` in shipped `tauri.conf.json` is exactly `npm run build` | PASS — the Dec 30 sync-data failure cannot recur; sync-data also exits 0 on bundled data when the Python path is absent (verified with the default path hidden) |
| `npm run build` (vite production build) | PASS (159 modules; one cosmetic Svelte deprecation warning) |
| `frontend/dist` produced; bundled `guide-data.json` parses and loads | PASS — 25 builds, 48 quests, 72 monsters, 1,124 guide assets |
| Shipped test suite in the extracted tree (`npm test`) | PASS — 68/68 |
| Build script line endings in the zip | PASS — CRLF throughout (233/233 after the Tesseract-step edit), 0 bare LF |
| `cargo check` / `cargo test` on tracker-core | PASS (warnings only; 69 tests pass) |
| Shell crate compile on Linux | BLOCKED (environment only) — `gdk-sys v0.19.0` needs the Linux system `gdk-3.0`; for the `x86_64-pc-windows-msvc` target the sole blocker reached is `ring v0.17.14`'s build script needing MSVC `cl.exe`/`lib.exe`, with `tauri-winres`/`llvm-rc` expected further along but unreached. Neither blocker applies on BrunoPC. |
| NSIS bundling | Cannot run on Linux — PROVEN on BrunoPC by his 10:34 build log (installer produced, 7.20 MiB) |

## Also fixed in this round of the package

- The build script bundles Tesseract from `C:\Program Files\Tesseract-OCR`
  into the app resources before building (previously only a README
  placeholder; the app also falls back to the system install at runtime,
  and the first-run self-check reports it if missing).
- The only step Bruno's 10:34 log had not yet proven is the final
  updater-artifact signing, which failed there for want of
  `TAURI_SIGNING_PRIVATE_KEY`. That key correctly stays off his PC:
  local builds now pass `--config tauri.local-build.json`
  (`{"bundle":{"createUpdaterArtifacts":false}}`) so they skip signing;
  signed updater artifacts come only from the official publish pipeline.
- The app binary now carries the Windows GUI subsystem attribute
  (release builds), and every child process the shell spawns
  (Tesseract, `reg query`) uses CREATE_NO_WINDOW, so no stray console
  window opens beside the app.
