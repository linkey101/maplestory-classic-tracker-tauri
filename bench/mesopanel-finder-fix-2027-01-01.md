# Meso panel finder fix — Jan 1, 2027

Dedicated debugging round for the wiring round's top blocker:
`find_meso_box` returned None on both labelled corpus frames
with the inventory open and the amount plainly legible
(483,455 WGC / 474,445 legacy), so the panel reader rejected
everything. It no longer does. No version bump, no push.

## Root cause (three stacked failures, all in the finder)

1. **Line grouping shattered the amount.** The filled scan
   grouped components with the shared `line_groups_mode`,
   whose single left-to-right pass only ever compares a
   component against the MOST RECENT group. On a full frame,
   a same-height component from another row whose x falls
   between two digits steals the "last group" slot; the next
   digit then fails y-overlap against that foreign group and
   starts a new fragment. Measured on frame-000051: the
   amount split into [4] + [83.455] (the 5-digit fragment
   then died on the '8' lead, below); on legacy frame-000934
   it split 3+3 and no group ever formed. The shared
   grouping is Python parity for the cropped-strip readers
   and is untouched; the filled scan now has its own
   row-aware grouping (`meso_line_groups` in reader.rs):
   each component joins the existing row it actually aligns
   with (median-band y-overlap, smallest x gap, 3h cap).
2. **The '8' lead floor.** The meso font has no true '8'
   exemplar (status-font fallback), and on the real panel
   the '8' classifies correctly at 0.725 with a lead of
   only 0.031 — under the finder's 0.04 lead floor, which
   broke the prefix. Floor is now 0.02 for the filled path,
   documented in code: a near-tie under 0.02 still breaks,
   and no value ships on the finder's say-so alone (the
   CNN agreement below arbitrates).
3. **The meso '1' read as '.'.** A narrow full-height '1'
   correlates with the '.' template under the positional
   search (0.860 on frame-000021's 483,321), and the
   trailing "separator" invalidated the thousands
   grouping. A full-height (>= 0.8 line height),
   digit-width (>= 3 px) component classified as a
   separator is now re-classified against digits only;
   1-2 px slivers (minimap header strokes) keep their
   separator read.

## Gate added by the fix's own false positive

Restoring grouping recall immediately produced a wrong
finder candidate: the quest helper's "30 / 30" progress
lines, dark text on light parchment, read as 30,300 and
passed the old panel checks (bright neighbourhood > 150,
one row above). The panel-row check is now a **white-box
check**: the rows at top-2 and bottom+3 across the digit
span must be >= 0.90 solid white (> 230). Measured: every
real panel in the corpus scores 0.95-1.00 on both rows;
the quest parchment scores 0.65. The 30,300 candidate is
gone from all three closed-inventory legacy frames.

Candidate selection also changed from first-in-scan-order
to highest mean score across thresholds: bright scenery
(the minimap header) can pass every gate on some frames
and would otherwise pre-empt the panel by position. Real
panels score 0.82-0.87; scenery candidates 0.70-0.79.

## Numbers

Panel reader (`mesopanel::read_mesos`, end to end) over
every labelled frame, after the fix:

| set | frame | truth | verdict |
| --- | --- | --- | --- |
| wgc | 000001 | closed | rejected |
| wgc | 000011 | closed | rejected |
| wgc | 000021 | 483,321 | **exact** |
| wgc | 000031 | 483,350 | **exact** |
| wgc | 000041 | 483,412 | rejected (CNN veto) |
| wgc | 000051 | 483,455 | **exact** |
| wgc | 000061 | 483,488 | rejected (CNN veto) |
| wgc | 000071 | 483,488 | rejected (CNN veto) |
| wgc | 000081 | 483,488 | rejected (fade frame) |
| wgc | 000091 | 483,488 | rejected (CNN veto) |
| wgc | 000101 | 483,488 | rejected (CNN veto) |
| wgc | 000111 | 483,488 | rejected (CNN veto) |
| legacy | 000004 | closed | rejected |
| legacy | 000227 | closed | rejected |
| legacy | 000660 | closed | rejected |
| legacy | 000934 | 474,445 | **exact** |
| v1 | jan1-meso | 2,940 | **exact** |
| v1 | jan1-full | 2,940 | **exact** |
| v1 | debug-meso-search | 2,026 | **exact** |
| v1 | meso-window (synthetic) | 822,097 | **exact** |

**Accepted-wrong: 0 everywhere.** The finder now proposes
the exact correct value on every open-panel frame except
the fade frame; the remaining rejections are the second
recogniser's veto, i.e. the safety contract working:

- The CNN (trained on status-font composites) misreads
  this panel font: the meso '1' puts its mass on the EXP
  line's '[' class (frame-000041: CNN line "483,4[2"), and
  one '8' variant is read as '6' at 0.96 confidence
  (frames 61-111: CNN line "483,468" for 483,488). That
  is a digit-training-data problem in digits.rs/cnn.rs,
  outside this round's scope, and it is now THE blocker
  for panel mesos: the finder side is done.
- Frame-000081 is the darkened portal/fade frame; the
  finder cannot see the panel through the fade and
  rejects, which is correct behaviour.

corpus_eval: MESOS new 5/5 exact, 0 rejected, 0 wrong
(was 3/5 at stage 6 with a crop-fed finder; the wiring
round's full-frame pipeline read 0).

replay_gate (engine level): MESOS wgc 10 labelled /
0 exact / 10 rejected / 0 wrong; legacy 1 / 0 / 1 / 0;
accepted-wrong total 0. The engine verdict understates
the reader: `MesoInventoryTracker` needs two consistent
sightings of one value, the gate fires the panel reader
about once per 3-poll frame group, and the recorded
values change between frames (483,321 -> 483,350 -> ...),
so confirmation can only latch on the repeated-value
frames — exactly the ones the CNN veto blocks. In live
play the reader fires every 4 s against a balance that
persists for minutes. EXP/LEVEL in the gate are unchanged
(EXP accepted-wrong 0; the known 37.82-vs-37.92 percent
tolerance note from the wiring round stands).

## Corpus

All 12 WGC frames are now labelled in corpus/v2-wgc/
labels.jsonl by visual inspection (EXP/percent/level for
all; mesos for the 10 open frames; frames 1 and 11 are
inventory-closed). Frame-000081 is the small file: a
darkened fade/portal-transition frame whose values were
read from a 3x-brightened crop and match frame 71.

## Suites

- cargo test (tracker-core): 112 lib + 6 + 6 + 9, all
  pass. New regression tests in mesopanel.rs pin frames
  21/31/51 and legacy 934 as exact end-to-end reads and
  the closed-inventory frame as never-accept.
- Scope kept: reader.rs meso finder + mesopanel.rs and
  its tests, corpus labels. No live-loop, frontend, feed,
  or CNN changes; no anchor hints were needed (the failure
  was grouping, not search).
