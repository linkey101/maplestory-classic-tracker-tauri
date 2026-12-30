# Change-notes batch — bench record (Dec 30, 2026)

Bruno's 8 change notes from the first live BrunoPC run of the
Tauri build (PLAN.md), implemented as one batch. Build-box
numbers (Linux, node 24); WebView2/BrunoPC proof of the visual
items is still Bruno's next run, as with every phase.

## Note 5 — expanded Item grid fling (bench/grid-fling.mjs)

Simulated hard momentum fling through the whole expanded grid
(917 items, 230 rows × 150 px = 34,500 px, viewport 336 px,
peak velocity 260 px/frame decaying to a 90 px/frame floor,
353 frames). The rendered window is modelled one frame behind
the scroll position, which is the best case for any
state-driven renderer:

| | Before | After |
|---|---|---|
| Scroll buffer | 150 px (1 overscan row) | 336 px (one full viewport, `scrollBufferPx`) |
| Blank frames | 6 / 352 | **0 / 352** |
| Worst blank frame | 98 px of the 336 px viewport (~29%) | 0 px |
| Window commits | 704 (uncoalesced, 120 Hz events) | 352 (rAF-coalesced, 1/frame) |
| Commit JS cost (whole fling) | 0.4 ms | 0.2 ms |

Diagnosis of the original slowness, in order of impact:
1. **Buffer too small.** 1 overscan row (150 px) cannot cover a
   fling frame at 260 px/frame: the viewport lands past the
   rendered window and paints spacer until the next commit —
   the blank Bruno saw. Fixed by buffering a full viewport on
   both sides; live tiles rise from ~24 to at most 40 (8 rows ×
   4 + selection row), still nowhere near 917.
2. **Icon decode on the scroll path.** 917 unique item icons,
   631 KiB total (avg 705 B), were fetched/decoded only when a
   tile mounted. `iconCache.preloadIcons` now decodes the whole
   visible result set in the background (chunks of 24, yielding
   between chunks; queue+drain overhead for all 917 measured at
   44 ms with a no-op loader — real decode is the browser's,
   off the scroll path), and tiles carry `decoding="async"`.
3. **Uncoalesced scroll commits.** Each scroll event wrote
   state; now one commit per animation frame, taken from the
   latest position.

## Notes 1–4, 6–8 — verification

- Tests: `npm test` 85/85 (was 68; +17 across
  change-notes.test.ts, updater-manifest.test.ts, and the
  finder.test.ts replacements), `npm run stress` 203 checks
  ok (was 200; training tile count updated 6 → 5 for note 7,
  expand live-tile bound still ≤ 40 under the bigger buffer),
  tracker-core `cargo test` 69/69 unchanged, `npm run check`
  (tsc) clean, `npm run build` clean.
- Note 1 layout audit is a test, not an eyeball: every
  component style is scanned for bare `1fr` grid tracks and
  fixed pixel widths > 460 px; the audit caught one extra bare
  grid (QuestsTab `.details`) during the batch. The Manual Feed
  overflow was structural: two default-width inputs (~170 px
  each) plus a nowrap button in a 420 px column — the inputs
  now share the row via flex.
- Note 6 check/parse path: fixture latest.json (1.1.0) parses,
  compares, and offers; same/older/malformed/no-Windows-artifact
  manifests all resolve to current/error, never an offer.
  Download/apply remains the plugin's, gated on a real signed
  release from the publish pipeline (no key material locally).

## Follow-ups (Dec 30, 2026, from Bruno's screenshots of the rebuilt app)

Four fixes after the batch above:

1. **Settings panel on the right.** The Settings/Setup panel
   column in App.svelte rendered first in the row (left edge);
   it now renders last, after tracker and guide, anchored to
   the window's right edge under the header buttons — same
   340px width and slide-in, divider moved to its left side.
   Both panels share the one `.panel-col` section, so Setup
   moved with Settings.
2. **"Update check failed: undefined".** Root cause found in
   the plugin source (tauri-plugin-updater 2.14.1, error.rs):
   the plugin serializes its Rust errors as plain strings, so
   the JS rejection is a string and `(e as Error).message` was
   undefined. updater.ts now routes rejections through
   formatUpdateError / classifyUpdateCheckError
   (updateLogic.ts, tested in tests/updater-errors.test.ts):
   strings, Errors, and message-less objects all produce real
   text, never "undefined"; the plugin's ReleaseNotFound
   ("Could not fetch a valid release JSON from the remote" —
   what a 404 from the not-yet-published latest.json endpoint
   produces) and other 404/not-found wordings classify as
   not-published and surface as a calm "No updates available
   yet." on manual checks; a manifest missing this platform
   stays a genuine error. Install errors use the same
   formatter.
3. **Stats labels centred per segment.** The bar labels
   alternated two rows and were edge-clamped, so INT 315 read
   as centred while LUK 47 sat flush right. The rule is now a
   pure function (statVisual.ts): label x = segment centre,
   one shared baseline for every stat; numerically tested in
   change-notes.test.ts.
4. **Expanded-grid icons (real app).** Tiles mounted with
   names but no icons despite the note-5 preload. Gaps: the
   decoded Image was dropped after decode() (retention left
   to engine eviction), and the queue walked display order
   from index 0 (a jump/fling outran it). iconCache now
   retains decoded images session-long keyed by URL, and
   VirtualList's new onrange callback lets FinderTab
   prioritize the rendered range ± one window of lookahead.
   Bench (grid-fling.mjs, icon section; single decode lane at
   6 ms/icon is a stated modelling assumption — this box has
   no image pipeline): post-fling settle 2,847 ms → 208 ms;
   jump + slow scroll ends at 0 cold tiles (was 16, still
   fully cold); mid-fling at full speed the lane is saturated
   in both models. WebView2 proof remains BrunoPC's.

Tests for the follow-up round: `npm test` 102/102,
`npm run stress` 203 checks ok, tracker-core `cargo test`
69/69, tsc clean. (One unrelated failure appeared mid-round
in the release-workflow test added by the concurrent GitHub
Actions workstream: its workflow comment named the
local-build override file literally, tripping that test's
naive string check. The comment was reworded — no build
behaviour changed — and RELEASES.md landed seconds later;
the suite is green. Flagged here for reconciliation.)
