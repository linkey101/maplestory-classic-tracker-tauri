# Digit CNN for the MapleStory Classic Tracker

A tiny CNN that classifies single glyph cells from the status bar
(EXP digits) and the inventory mesos readout. It replaces per-glyph
template matching for the closed symbol set the tracker reads:
`0-9 . , [ ] % +` plus an `other` reject class.

## Pipeline

```
fontglyphs.rs (real extracted glyphs)
  -> extract_sprites.py   sprites/*.png + manifest.json (ink-alpha sprites)
  -> make_dataset.py      data/dataset.npz (synthetic composites, >= 50k)
  -> train_digit_cnn.py   crates/tracker-core/assets/digit-cnn.bin (MSCN1)
                          + data/metrics.json (evaluation)
```

### 1. Regenerate the sprites

```
python3 scripts/cnn/extract_sprites.py
```

Parses `crates/tracker-core/src/fontglyphs.rs` (STATUS_GLYPHS,
MESO_GLYPHS, BADGE_GLYPHS; bitmaps are Rust byte-string literals)
and writes one ink-alpha PNG per exemplar to `scripts/cnn/sprites/`
plus `manifest.json` with the character, font kind and source
capture for each sprite. (The underlying glyph table itself is
regenerated from the original captures by
`scripts/extract-font-glyphs.py`.)

Ink-alpha normalisation: per glyph, `alpha = clip((v - p10) /
(p99.5 - p10))`, so the bright-on-dark status font, the meso font
(the Rust table already stores it inverted to bright-on-dark) and
the badge font share one representation.

One class has no real exemplar: `+`. It is drawn synthetically in
`extract_sprites.py` in the same pixel style and flagged
`"synthetic": true` in the manifest.

### 2. Rebuild the dataset

```
python3 scripts/cnn/make_dataset.py            # 52,000 train samples
python3 scripts/cnn/make_dataset.py --train 100000 --val-per-class 400
```

Each sample is a glyph sprite composited onto a background:
dark patches cut from the real fixture crops
(`crates/tracker-core/tests/fixtures/`) and the debug crops in
`~/workspace/user/files/`, or a plain dark background with noise.
Augmentations (research report section 2c): placement jitter of
+-2 px, scale jitter around native size (0.68-1.22x; 0.5-1.22x
for the small punctuation glyphs, which render dot-sized in some
captures), brightness/contrast (gamma) jitter, bold/thin
morphological jitter (the Dec 26 capture renders the same font
blockier and heavier), the game's drop shadow (an offset dark
copy of the glyph, 80% of samples), cursor-shaped occlusion (a
small bright rounded blob, 9%), sensor noise, grey-level
posterisation, and occasional box blur / nearest-neighbour
resampling.

The `other` class is built from random UI fragments of the real
captures, partial/clipped glyphs, fragments of the EXP label
block, and synthetic marks (bars, button edges, specks).

Split: **by glyph source capture**. Sprites from the Dec 26, 2026
fixture capture are held out entirely and generate the validation
set only, so validation is not augmented copies of training
exemplars. Classes 0, 4, 6, 7 have no held-out exemplar and so no
validation samples; the training report says so explicitly.

### 3. Retrain and re-export

torch is not installed system-wide; use a CPU venv:

```
python3 -m venv /tmp/cnn-venv
/tmp/cnn-venv/bin/pip install --index-url https://download.pytorch.org/whl/cpu torch numpy pillow
/tmp/cnn-venv/bin/python scripts/cnn/train_digit_cnn.py            # 30 epochs
```

Two runs are made (see `bench/digit-cnn-training.md` for why):

```
# Run A: honest generalisation estimate (held-out source excluded)
/tmp/cnn-venv/bin/python scripts/cnn/train_digit_cnn.py \
    --no-export --metrics-out scripts/cnn/data/metrics_heldout.json

# Run B: production weights, trained on every real exemplar
python3 scripts/cnn/make_dataset.py --train-all --out dataset_all.npz
/tmp/cnn-venv/bin/python scripts/cnn/train_digit_cnn.py \
    --data scripts/cnn/data/dataset_all.npz --seed 7
```

Each run trains, evaluates (synthetic validation; the real
exemplars rendered clean; the real exemplars augmented), and Run B
exports `crates/tracker-core/assets/digit-cnn.bin` and **verifies
the export** by re-parsing the file and comparing every tensor
against the model. Metrics land in `scripts/cnn/data/metrics.json`
(Run B) and `metrics_heldout.json` (Run A); the human-readable
report is `bench/digit-cnn-training.md`. The shipped seed (7) was
selected from three Run B seeds as the one that reads all 52 real
exemplars correctly; that selection is stated in the report.

## The cell rule (the Rust side mirrors this exactly)

- Input: 1x16x16 grayscale float in [0, 1] (byte / 255), bright
  text on dark. (The Rust side inverts meso cells, which are dark
  on light, before classification, so the net only ever sees
  bright-on-dark.)
- The glyph bitmap is scaled to **at most 12 px tall**, keeping
  aspect ratio, and never upscaled: `scale = min(1, 12 / h)`,
  `new_w = round(w * scale)`, `new_h = round(h * scale)` (min 1).
- Pasted with its **baseline at row 13**: the glyph's bottom row
  lands on row 13 (0-based), i.e. `top = 13 - new_h + 1`.
- Horizontally centred: `left = (16 - new_w) // 2`.

Canonical implementation: `render_canonical()` in `common.py`.
Training augmentation jitters placement/scale around this rule;
inference always uses the rule itself.

## Architecture (fixed spec)

```
conv1: 8 filters 3x3, pad 1 -> ReLU -> maxpool 2x2     16x16 -> 8x8
conv2: 16 filters 3x3, pad 1 -> ReLU -> maxpool 2x2    8x8  -> 4x4
fc1:   256 -> 64, ReLU        (feature map 16x4x4 = 256)
fc2:   64 -> 17
```

Classes, in order: `0 1 2 3 4 5 6 7 8 9 . , [ ] % + other`.

## MSCN1 format

```
bytes 0..5   "MSCN1"
u32 LE       header length
header       JSON: {"classes":[...17 strings...],"input":[1,16,16]}
then tensors, in this exact order:
  conv1_w [8,1,3,3]    conv1_b [8]
  conv2_w [16,8,3,3]   conv2_b [16]
  fc1_w   [64,256]     fc1_b   [64]
  fc2_w   [17,64]      fc2_b   [17]
each tensor encoded as:
  u32 LE name length, name bytes,
  u32 LE ndim, dims as u32 LE each,
  f32 LE data, row-major
```

PyTorch `Linear` weights are `[out, in]` and are exported as-is;
the Rust side multiplies accordingly (fc takes `W @ x + b` with
the feature map flattened in (channel, row, col) order, matching
PyTorch's `flatten(1)` after the second maxpool).
