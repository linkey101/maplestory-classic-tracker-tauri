#!/usr/bin/env python3
"""Build the synthetic training / validation dataset for the
digit CNN.

Composites: glyph sprites (from `extract_sprites.py`) rendered
onto background patches cut from real captures (fixture crops in
`crates/tracker-core/tests/fixtures/` and the debug crops in
`~/workspace/user/files/`), plus plain dark backgrounds with
noise, with the full augmentation suite from `common.py`
(+-2 px shifts, scale jitter, brightness/contrast jitter, drop
shadow, occasional cursor occlusion, sensor noise).

Split: by glyph SOURCE capture. Sprites from the Dec 26, 2026
fixture capture (`dec26_fixture`, a visibly different rendering)
are held out entirely: the validation set is generated only
from those sprites, so validation accuracy is not measured on
augmented copies of training exemplars. Classes with no held-out
exemplar (0, 4, 6, 7) get no validation samples; that is stated
in the training report rather than papered over. The synthetic
'+' sprite belongs to no capture and is used in both splits.

Output: `scripts/cnn/data/dataset.npz` (X/y for train and val,
uint8 cells) plus `dataset_meta.json`.

Run: python3 scripts/cnn/extract_sprites.py   # first
     python3 scripts/cnn/make_dataset.py [--train 52000] [--val-per-class 300]
"""

import argparse
import json
import os
import sys

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import common  # noqa: E402

DATA_DIR = os.path.join(os.path.dirname(os.path.abspath(__file__)), "data")


def build_split(sprites_by_class, n_per_class, pool, rng, label_alphas):
    X = np.zeros((n_per_class * len(common.CLASSES), 16, 16), dtype=np.uint8)
    y = np.zeros(n_per_class * len(common.CLASSES), dtype=np.int64)
    counts = {}
    i = 0
    for ci, cls in enumerate(common.CLASSES):
        sprites = sprites_by_class.get(cls, [])
        made = 0
        if cls == "other":
            for _ in range(n_per_class):
                cell = common.render_other(pool, rng, _flat(sprites_by_class),
                                           label_alphas)
                X[i] = (cell * 255).astype(np.uint8)
                y[i] = ci
                i += 1
                made += 1
        else:
            if not sprites:
                continue
            for _ in range(n_per_class):
                s = sprites[rng.integers(len(sprites))]
                cell = common.augment_render(s["alpha"], pool, rng)
                X[i] = (cell * 255).astype(np.uint8)
                y[i] = ci
                i += 1
                made += 1
        counts[cls] = made
        print(f"  class {cls!r}: {made}")
    return X[:i], y[:i], counts


def _flat(by_class):
    out = []
    for v in by_class.values():
        out.extend(v)
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--train", type=int, default=52000,
                    help="total training samples (rounded per class)")
    ap.add_argument("--val-per-class", type=int, default=300)
    ap.add_argument("--seed", type=int, default=20270101)
    ap.add_argument("--out", default="dataset.npz")
    ap.add_argument("--train-all", action="store_true",
                    help="also train on the held-out source sprites "
                         "(final production run; the validation set "
                         "is still generated from them, so its "
                         "numbers are no longer held-out)")
    args = ap.parse_args()

    rng = np.random.default_rng(args.seed)
    manifest = common.load_sprites()
    glyphs = common.glyph_sprites(manifest)
    labels = [m for m in manifest if m["kind"] == "label"]
    label_alphas = [m["alpha"] for m in labels]

    train_by_class, val_by_class = {}, {}
    for m in glyphs:
        if m["source"] in common.HELD_OUT_SOURCES:
            val_by_class.setdefault(m["ch"], []).append(m)
            if args.train_all:
                train_by_class.setdefault(m["ch"], []).append(m)
        else:
            train_by_class.setdefault(m["ch"], []).append(m)
    # The synthetic '+' has no capture to hold out; allow it in val too.
    if "+" in train_by_class:
        val_by_class.setdefault("+", []).extend(train_by_class["+"])

    print("train sprites per class:",
          {k: len(v) for k, v in sorted(train_by_class.items())})
    print("val (held-out source) sprites per class:",
          {k: len(v) for k, v in sorted(val_by_class.items())})

    pool = common.BackgroundPool(np.random.default_rng(args.seed + 7))
    print(f"background pool: {len(pool.patches)} dark patches "
          f"from {len(pool.images)} captures")

    per_class = args.train // len(common.CLASSES)
    print(f"building train: {per_class} per class ...")
    Xtr, ytr, ctr = build_split(train_by_class, per_class, pool,
                                np.random.default_rng(args.seed + 1),
                                label_alphas)
    print("building validation (held-out source sprites) ...")
    Xva, yva, cva = build_split(val_by_class, args.val_per_class, pool,
                                np.random.default_rng(args.seed + 2),
                                label_alphas)

    os.makedirs(DATA_DIR, exist_ok=True)
    out = os.path.join(DATA_DIR, args.out)
    np.savez_compressed(out, X_train=Xtr, y_train=ytr, X_val=Xva, y_val=yva)
    meta = {
        "classes": common.CLASSES,
        "train_counts": ctr,
        "val_counts": cva,
        "train_total": int(len(ytr)),
        "val_total": int(len(yva)),
        "held_out_sources": sorted(common.HELD_OUT_SOURCES),
        "train_all": bool(args.train_all),
        "seed": args.seed,
        "background_patches": len(pool.patches),
        "background_captures": [n for n, _ in pool.images],
    }
    with open(os.path.join(DATA_DIR, "dataset_meta.json"), "w") as f:
        json.dump(meta, f, indent=1)
    print(f"wrote {out}: train {len(ytr)}, val {len(yva)}")


if __name__ == "__main__":
    main()
