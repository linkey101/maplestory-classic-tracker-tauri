# Sources for corpus v2-wgc

Frames from Bruno's first Windows Graphics Capture recording on
BrunoPC, made with the v1.0.11 test build on Jan 1, 2027:

    C:\Users\bruno\AppData\Roaming\ca.clowdiacreates.maplestory-tracker\
        recordings\1798840557630-wgc   (112 frames + session/index)

## What could be ingested, and what could not

**Only 1 of the 112 frames is in this corpus.** The wiring task
ran in an agent context where the device file-transfer command
(`files.upload` via `device.invoke`) is not available — only
device listing/description are — so the planned ~30-frame spread
plus the session/index files could NOT be pulled. The single
frame here is the one the parent agent had already uploaded to
the VM while verifying the recording live:

| Corpus file | Origin | Notes |
| --- | --- | --- |
| `frames/frame-000051.png` | `~/uploads/a1f86be7-c1b0-47c8-8ef0-6de6b19b3427/frame-000051.png` (device upload of recording frame 51, Jan 1, 2027) | 1922x1232, byte-identical copy. The remaining 111 frames and the session/index files remain on BrunoPC in the recording folder above, untouched. |

## Labels

Labels were verified by direct visual inspection of the frame
during ingest (status bar, LV badge, inventory panel and the
pickup feed are all legible in it):

- EXP 6,325 [37.92%], LV. 19 (BadFrog, Magician), Forest of Wisdom
- Inventory open: 483,455 MESOS
- Feed lines (bottom-right box, display-truncated by the game):
  "You have gained mesos (+29)", "Green Mushroo... x1 earned.
  (Etc)" (the item is Green Mushroom Cap), "You received EXP
  (+11)"

The replay gate (`crates/tracker-core/examples/replay_gate.rs`)
reads `labels.jsonl` in this folder. One frame cannot certify
anything; it is a smoke gate until the rest of the recording is
pulled from BrunoPC.

## Addendum (Jan 1, 2027, meso-finder debugging round)

The corpus now holds 12 frames from the recording (every 10th:
000001, 000011, ..., 000111), pulled from BrunoPC after the
wiring round. All 12 are labelled in `labels.jsonl` by direct
visual inspection of status-bar and inventory crops:

- Frames 1 and 11: inventory closed (mesos null), EXP 6,125
  [36.72%] and 6,137 [36.79%], Lv 19.
- Frames 21-111: inventory open; mesos climbs 483,321 ->
  483,350 -> 483,412 -> 483,455 (frame 51, as before) ->
  483,488, where it stays through frame 111. EXP climbs
  6,149 -> 6,377 [38.23%], Lv 19 throughout.
- Frame 81 is the darkened fade/portal-transition frame (its
  much smaller file size is the fade's flat darkness, not a
  different scene); its values were read from a 3x-brightened
  crop, where they are fully legible, and match frame 71
  exactly.

Feed lines are labelled only on frame 51 (as before); the
other frames' feed boxes were not certified line by line, so
the keys are omitted rather than guessed.
