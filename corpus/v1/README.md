# Corpus v1: MapleStory Classic Tracker screen-reading programme

Assembled 2027-01-01 from only the captures and fixtures already on disk.
Every frame in `frames/` is a copy converted to PNG; originals were never
moved or modified. Labels are in `labels.jsonl` (one JSON object per
frame); provenance for every copied source file is in `SOURCES.md`.

## Counts (honest)

- **Total frames: 14**
- By kind:
  - `full`: 2
  - `strip`: 4
  - `crop`: 5
  - `panel`: 3
- Frames carrying each field label (non-null in `labels.jsonl`):
  - `exp`: 7 frames (the same 7 also carry `percent` and `level`)
  - `level`: 7 frames
  - `mesos`: 5 frames
  - `feed_lines`: 2 frames (1 positive, with 2 lines, on
    `jan1-full-screenshot`; 1 verified negative, `[]`, on
    `debug-pickup-world`). All other frames have `feed_lines: null`,
    meaning unknown / not applicable, not "no feed lines".

## What this is, and what it is not

The programme target is **500+ labelled frames**. This v1 is only what
exists on disk today: **14 frames**. It is not a 500-frame corpus, and
nothing here pads that gap.

- No duplicates were counted. The four repo fixtures `bruno-exp.pgm`,
  `bruno-exp-search.pgm`, `bruno-meso-search.pgm` and
  `bruno-pickup-world.pgm` are byte-identical (md5-verified) to the
  Dec 31, 2026 debug files `exp.pgm`, `exp_search.pgm`, `meso.pgm` and
  `pickup.pgm` in `~/workspace/user/files/`. Each such image appears
  **once** in this corpus, with both origin paths recorded in
  `SOURCES.md` and in its label record.
- No augmented variants are included, and augmented variants do not
  count as corpus frames.
- Three frames are synthetic fixtures, not real game captures:
  `anchor-window`, `meso-window` and `meso-strip` (rendered by
  `scripts/make_phase5_fixtures.py`). They are labelled as synthetic in
  their label notes. `anchor-clipped` is a crop of the synthetic
  anchor window.
- Unknown fields are `null` with an explanatory note, never guessed.
  Two cases deserve special care:
  - `debug-exp`: `debug.json`'s own `exp: 5133` field is the old
    reader's wrong read (8 misread as 3). The labelled truth is
    5,138 @ 37.46%, Lv 18.
  - `anchor-clipped`: the EXP leading digit is clipped. Labelled
    `exp: null` with the note "clipped, reject"; the visible 807
    fragment must never be accepted as a reading.

## How the remainder will be collected

The remaining frames toward the 500+ target are to be collected with
the new frame recorder on BrunoPC, from real gameplay captures, and
labelled the same way (verified truth only, unknowns as `null`).
They are not in this v1 and are not claimed here.

## Verification

Every PNG in `frames/` was opened with PIL during assembly and its
dimensions checked against its `labels.jsonl` record; all 14 matched.
Cross-checks: `bench/proof-set-2027-01-01.md`,
`crates/tracker-core/tests/proof_set.rs`, and
`crates/tracker-core/tests/fixtures/expected.json`.
