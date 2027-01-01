# Screen-reading programme — stage record (2027-01-01)

Bruno scrapped the v1.0.2–v1.0.9 reader line (live scanning,
Setup, font matching) on Jan 1, 2027 and approved the
researched pipeline (research_notes/
maplestory-screen-reading-methods-20270101-1847/report.md).
This file records what the programme built and the gate
numbers it measured. NO release was cut, no version bumped.

## Stage 1 — WGC capture + frame recorder (shell)

- src-tauri/src/wgc.rs: Windows Graphics Capture per-window
  latest-frame source (windows-capture 2.1.0), global session
  manager, 1.5 s pre-warm.
- src-tauri/src/capture.rs: backend dispatch
  (CaptureBackend::{Legacy, Wgc}); legacy PrintWindow/BitBlt
  kept for A/B. Default stays Legacy. Setting
  `capture_backend` persisted via config.rs.
- src-tauri/src/recorder.rs + commands recorder_start/stop/
  status: records full frames (PNG) + frames.jsonl timestamps
  to app data `recordings/<unix_ms>-<backend>/`, ~200 ms
  cadence, 5,000-frame cap.
- Frontend: Settings panel gained a Capture group (backend
  select + Record frames toggle) wired to the commands.
- Verification: standalone probe crate with the three modules
  passes `cargo check --target x86_64-pc-windows-msvc`. The
  full src-tauri crate cannot compile on this Linux VM
  (pre-existing ring/MSVC build-script failure, unrelated).
- UNPROVEN until BrunoPC: WGC vs the elevated game window,
  WGC capture border behaviour, occlusion behaviour, and the
  WGC-vs-legacy A/B on identical mesos scenes (the recorder
  exists to collect exactly that).

## Stage 2 — Corpus

- corpus/v1: 14 unique labelled frames (full 2, strip 4,
  crop 5, panel 3); labels carry exp (7), percent (7),
  level (7), mesos (5), feed_lines (2: one positive pair, one
  verified negative), plus an anchor_present flag added for
  the stage-3 accounting. Sources and truth provenance in
  corpus/v1/SOURCES.md; duplicates (repo fixtures identical
  to the Dec 31 debug set) included once.
- Honest count: 14 of the 500+ target. The recorder is how
  the rest gets collected; nothing was fabricated.

## Stage 3 — Anchor localisation

- crates/tracker-core/src/anchor.rs: CASH SHOP / MENU /
  SHORT CUT button-cluster template (extracted from Bruno's
  Jan 1 screenshot), coarse-to-fine NCC over 5 scales,
  accept at 0.75; ROIs derived for the EXP line, LV badge,
  bar strip, and the fixed feed box. No discovery, no saved
  regions, no Setup.
- Corpus: found 2/2 where present (score 1.000 on the strip
  fixture), 0 false positives on 12 absent frames.
- The ≥99% gate is NOT certifiable on 14 frames; it awaits
  the recorded corpus.

## Stage 4 — Digit recogniser (CNN vs retired reader)

- Training (scripts/cnn/, bench/digit-cnn-training.md):
  51,986 synthetic composites from 51 real glyph sprites;
  shipped net reads 52/52 real exemplars clean, 90.4% under
  augmentation; held-out-capture generalisation 76.2%
  synthetic / 12/13 clean, with '.' vs ',' at 3 px the known
  ambiguity (resolved by position grammar in
  digits::parse_exp_line).
- Inference: cnn.rs (pure-Rust MSCN1 forward pass, no ML
  runtime) + digits.rs (segmentation with horizontal-rule
  removal, CNN primary, max-over-shift NCC fallback, '?'
  poisoning so gates reject). Three segmentation lessons
  were earned on the real strip: the bar's top border row
  bridges glyphs (rule-row removal), the percent '.' can be
  a 2-px component (area floor 2), and the EXP ROI must stop
  before the button cluster.
- Corpus head-to-head (examples/corpus_eval.rs):
  - EXP new (anchor → CNN line → EXP-table gate): 2/2
    exact, 0 rejected, 0 accepted-wrong. The Jan 1 full
    screenshot reads "6,173[45.01%]" glyph-perfect.
  - EXP old (retired font-matched strip reader): 5/7 exact,
    2 rejected, 0 accepted-wrong.
  - Gates: accepted-wrong EXP = 0 ✓. Exact-match ≥99.5%
    cannot be certified on 2 full frames; unproven pending
    the recorded corpus.

## Stage 5 — Feed pipeline

- feedocr.rs: ItemNameRecognizer trait + DictionaryResolver
  (exact match, game-truncation unique-prefix, leading-word
  prefixes cut at the first digit, KnownItems::canonical at
  ≥0.85; unresolved names are dropped, never guessed).
- ppocr.rs (feature `ppocr`, ort load-dynamic): PP-OCRv5
  English mobile recogniser-only. Model acquired from
  RapidOCR's Hugging Face mirror, SHA-256 verified
  (c3461add…), stored at prototype/models/ with the ONNX
  Runtime library; NOT bundled into the app yet (packaging
  decision for Bruno).
- Proof (tests/ppocr_feed.rs): on the Jan 1 full
  screenshot's real feed box, the recogniser read
  "orange Mushro..1 eared. (Eto)" from raw pixels and the
  resolver credited Orange Mushroom Cap; the garbled meso
  line ("ygu have gained mesos (419)") was credited by
  nothing — the strict deterministic parser stays in charge
  of meso/EXP lines. Corpus labelled lines: 2/2
  parsed/resolved, 0 wrong-accepted.
- The 200 ms cadence applies at the live layer (the
  recorder already runs at ~200 ms); wiring the new feed
  reader into the live loop is part of the shipping step,
  not this programme.

## Stage 6 — Mesos panel

- mesopanel.rs: per-open anchoring (find_meso_box), shop/
  trade exclusion, polarity decisiveness (light panel or
  dark render; the ambiguous middle rejects), relative
  occlusion test (a component 2.5x the line's median glyph
  width rejects), and a two-recogniser agreement gate (CNN
  pipeline vs the legacy scan's value; disagreement
  rejects).
- Corpus: 5/5 exact, 0 rejected, 0 accepted-wrong —
  including 2,940 read from the full screenshot and 2,026
  from the Dec 31 search crop, all at confidence 1.00.
- Occlusion: a unit test paints an opaque blob over the
  real panel's digit row and the read rejects
  (mesopanel::tests::real_panel_reads_and_occlusion_rejects).

## Suites

- tracker-core: 91 lib tests + 6 phase5 + 6 phase6 + 9
  proof-set, all passing (default features); ppocr_feed
  passing with the feature on.
- Frontend: npm test 193/193, tsc clean, stress 265 checks
  0 failures.
- Shell modules: Windows-target cargo check via probe
  crate (see stage 1 caveat).

## Cleanup

- PLAN.md records the scrap and this programme.
- Removed from the goal workspace: package-fresh/,
  package-fresh-v2/ … package-fresh-v8/,
  release-draft-1.0.0/ (superseded local build-package
  scratch). Kept: TauriTracker-Build-Package.zip (named
  fallback), bench/, release-notes/, all docs.
- Untouched, as instructed: the Python tracker, both
  GitHub repos, the updater key, BrunoPC.
