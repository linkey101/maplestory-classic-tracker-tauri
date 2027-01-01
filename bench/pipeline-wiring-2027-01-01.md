# Pipeline live wiring + replay gate — Jan 1, 2027

The researched pipeline (anchor → CNN digits → panel mesos →
fixed-box feed) is wired in as the LIVE reader over the proven
WGC capture. No version bump, no push, no publish in this round.

## Wiring

- `LiveEngine::poll_with_pipeline` (tracker-core) is the poll
  both shell workers now call (session + preview). Per poll:
  capture → `find_anchor` → derived ROIs → CNN EXP line
  (NCC fallback inside `digits::read_number_line`,
  `parse_exp_line` grammar, EXP-table percent gate + strict
  level agreement) → panel mesos on the 4 s clock → feed over
  the fixed bottom-right box → the unchanged engine (poison
  guards, self-heal, MesoLedger, detection, accounting).
- Fallback: anchor not found (or CNN unavailable) → the whole
  poll falls back to the retired strip reader; the outcome
  records `read_path` and `anchor_score` on EVERY poll. At 5
  consecutive anchor misses the part status carries
  "anchor: status bar buttons not found - using the backup
  reader", and `liveStatusText` renders it as
  "live · status bar not found - using the backup reader".
- Diagnostics: every heartbeat JSON gains `path` +
  `anchor_score`; read-path transitions log unthrottled
  (`kind: "read_path"`, from/to/score/streak).
- Setup: `run_scan` runs `pipeline::anchor_check` on the first
  frame; on an anchor hit the checklist leads with a
  "Buttons anchor" item (scale + match %), the EXP / level /
  meso items become pipeline read-backs (level verified only
  from EXP; a badge alone is "seen but not verified"), and the
  pipeline's verified EXP seeds the engine preferentially.
  Legacy scan items (identity, map, pickup) and region
  persistence are untouched; the new path reads no regions.

## Anchor template fix (found by the replay gate)

The shipped 420x51 whole-trio template scored 0.43-0.67 on the
WGC frame: per-button measurement showed CASH SHOP and MENU
render pixel-identically across the legacy and WGC capture
sources (NCC 1.000 each), while SHORT CUT's sheet icon
anti-aliases differently per source (0.41). The template is
now the CASH SHOP + MENU pair (277x43, from legacy
frame-000934), ROI offsets re-measured from the pair's
top-left, and both corpus frames anchor at score 1.000.
A regression test pins the pair against the WGC crop.

## Mesos

`find_meso_box` returns None on BOTH corpus frames with the
inventory open and the amount plainly legible (483,455 /
474,445): the whole-frame half-resolution scan never isolates
the amount. A bottom-left-quadrant full-resolution second
chance was added inside `mesopanel::read_mesos` and still
returns None — the finder's component classification rejects
the real amount in both frames, for a reason not yet pinned
down. Mesos therefore REJECTS on every labelled frame (safe,
never wrong) and remains the top open item: the live
MesoLedger keeps working off the fallback path's meso reads
meanwhile, but the pipeline's own panel reader is not yet
earning its place. Needs a dedicated finder-debugging round
on real panel crops.

## Feed

The pipeline feed path recognises the whole fixed box through
the shell OCR provider (psm 6, the route that produced the
Dec 31 - Jan 1 live credits) and decides per line with the
deterministic parser + dictionary resolver. Two measured
dead ends, kept in the code as documented experiments:
mask segmentation (colour mask + morphology) and per-line
psm 7 OCR both fail on this frame — the feed text is an
~11 px translucent overlay whose pixels over green scenery
measure saturation 66-121, so colour masks fragment and
Tesseract returns near-miss garble ("cained mesos (ag)" for
the meso line; the parser's full-line gate correctly refuses
it). On this corpus the feed REJECTS every labelled line and
credits nothing wrong. PP-OCR (feature-off, unbundled) is
the researched fix and stays Bruno's packaging call.

## Replay gate (examples/replay_gate.rs)

Corpus: 1 WGC frame (of the 112 on BrunoPC — the wiring
context had no device file access; see corpus/v2-wgc/
SOURCES.md) + 4 legacy frames. Each frame is polled 3x at
1.5 s engine steps through one fresh engine; verdicts judge
engine state after the group.

| set | field | labelled | exact | rejected | accepted-wrong |
| --- | --- | --- | --- | --- | --- |
| wgc | EXP | 1 | 1 | 0 | 0 |
| wgc | level | 1 | 1 | 0 | 0 |
| wgc | mesos | 1 | 0 | 1 | 0 |
| wgc | feed | 3 | 0 | 3 | 0 |
| legacy | EXP | 4 | 3 | 1 | 0 |
| legacy | level | 4 | 4 | 0 | 0 |
| legacy | mesos | 1 | 0 | 1 | 0 |
| legacy | feed | 1 | 0 | 1 | 0 |

ACCEPTED-WRONG = 0 everywhere (the gate's hard requirement).
Notes: legacy frame-000227's EXP "rejection" is the engine's
no-change semantics (identical bar to the previous frame:
accepted on its first presentation, nothing new to accept);
the CNN reads the value exactly (12,113-class reads verified
per frame in the debug tool). The pipeline EXP percent reads
37.82 where the label says 37.92 on the WGC frame: the CNN
segmented 13 glyphs (the label block contributes a stray
glyph the parser trims) and read the bracket as 37.82 — a
0.10-point miss inside the harness's 0.15 tolerance; the EXP
value and level are exact. Flagged honestly rather than
tuned away.

## Suites

- cargo test (tracker-core, debug): 104 lib + 6 + 6 + 9
  integration/proof tests, all pass.
- npm test: 208 pass (incl. new tests/pipeline-live.test.ts
  pinning the shell wiring, heartbeat fields, Setup anchor
  merge, and the status wording).
- npm run check (tsc): clean.
- npm run stress: ok, no failures.
- Shell (src-tauri) cannot compile on the Linux VM; the
  edited live.rs passes rustfmt --check and was reviewed
  against the core API field by field. CI remains the compile
  proof, as in every prior round.

## Blockers for the next test build

1. Mesos panel finder rejects real open panels (above).
2. Feed credits nothing on this corpus through Tesseract;
   PP-OCR packaging decision is Bruno's.
3. Corpus is 5 frames, not 500+: pull the remaining WGC
   recording frames from BrunoPC (needs a context with
   device file access) and grow the gate before calling the
   pipeline certified.
4. Percent-only EXP format (~Lv 57+) yields no pipeline EXP
   read (the grammar needs digits before '['); the fallback
   covers anchor misses, not this case.
