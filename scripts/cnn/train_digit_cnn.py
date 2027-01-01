#!/usr/bin/env python3
"""Train the tiny digit CNN (fixed spec; the Rust inference is
written to this exact architecture) and export MSCN1 weights.

Architecture:
  conv1: 8 filters 3x3 pad 1 -> ReLU -> maxpool 2x2   (16x16 -> 8x8)
  conv2: 16 filters 3x3 pad 1 -> ReLU -> maxpool 2x2  (8x8 -> 4x4)
  fc1: 256 -> 64, ReLU
  fc2: 64 -> 17
Classes (order fixed): 0-9 . , [ ] % + other
Input: 1x16x16 grayscale float in [0,1], bright on dark.

MSCN1 export (to crates/tracker-core/assets/digit-cnn.bin):
  bytes 0..5: "MSCN1"
  u32 LE: header length
  header JSON: {"classes": [...17...], "input": [1, 16, 16]}
  then tensors in this exact order: conv1_w [8,1,3,3], conv1_b [8],
  conv2_w [16,8,3,3], conv2_b [16], fc1_w [64,256], fc1_b [64],
  fc2_w [17,64], fc2_b [17]; each encoded as u32 LE name length,
  name bytes, u32 LE ndim, dims as u32 LE each, then f32 LE data
  in row-major order. PyTorch Linear weights are [out, in] and
  are exported as-is.

Evaluation (all written to scripts/cnn/data/metrics.json):
  - validation accuracy on the held-out-source synthetic set
  - accuracy on the REAL extracted glyph exemplars rendered into
    cells with no augmentation (per class, every miss named)
  - accuracy on real exemplars with the augmentation suite
    applied (40 renders per exemplar)

Run (CPU torch venv):
  python3 -m venv /tmp/cnn-venv
  /tmp/cnn-venv/bin/pip install --index-url https://download.pytorch.org/whl/cpu torch
  /tmp/cnn-venv/bin/python scripts/cnn/train_digit_cnn.py
"""

import argparse
import json
import os
import struct
import sys

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import common  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
DATA = os.path.join(HERE, "data", "dataset.npz")
OUT_BIN = os.path.join(
    common.PROTO, "crates", "tracker-core", "assets", "digit-cnn.bin"
)
METRICS = os.path.join(HERE, "data", "metrics.json")

TENSOR_ORDER = [
    ("conv1_w", "conv1.weight"), ("conv1_b", "conv1.bias"),
    ("conv2_w", "conv2.weight"), ("conv2_b", "conv2.bias"),
    ("fc1_w", "fc1.weight"), ("fc1_b", "fc1.bias"),
    ("fc2_w", "fc2.weight"), ("fc2_b", "fc2.bias"),
]


def build_model(torch):
    nn = torch.nn

    class DigitCNN(nn.Module):
        def __init__(self):
            super().__init__()
            self.conv1 = nn.Conv2d(1, 8, 3, padding=1)
            self.conv2 = nn.Conv2d(8, 16, 3, padding=1)
            self.fc1 = nn.Linear(256, 64)
            self.fc2 = nn.Linear(64, 17)

        def forward(self, x):
            x = torch.nn.functional.max_pool2d(
                torch.nn.functional.relu(self.conv1(x)), 2)
            x = torch.nn.functional.max_pool2d(
                torch.nn.functional.relu(self.conv2(x)), 2)
            x = x.flatten(1)
            x = torch.nn.functional.relu(self.fc1(x))
            return self.fc2(x)

    return DigitCNN()


def export_mscn1(model, path):
    sd = model.state_dict()
    header = json.dumps(
        {"classes": common.CLASSES, "input": [1, 16, 16]},
        separators=(",", ":"),
    ).encode()
    buf = bytearray()
    buf += b"MSCN1"
    buf += struct.pack("<I", len(header))
    buf += header
    for out_name, sd_name in TENSOR_ORDER:
        t = sd[sd_name].detach().cpu().numpy().astype("<f4")
        name = out_name.encode()
        buf += struct.pack("<I", len(name)) + name
        buf += struct.pack("<I", t.ndim)
        for d in t.shape:
            buf += struct.pack("<I", int(d))
        buf += t.tobytes(order="C")
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as f:
        f.write(buf)
    return len(buf)


def verify_mscn1(path, model):
    """Re-parse the exported file and check every tensor against
    the model, byte for byte."""
    data = open(path, "rb").read()
    assert data[:5] == b"MSCN1", "bad magic"
    (hlen,) = struct.unpack_from("<I", data, 5)
    header = json.loads(data[9 : 9 + hlen])
    assert header["classes"] == common.CLASSES
    assert header["input"] == [1, 16, 16]
    off = 9 + hlen
    sd = model.state_dict()
    for out_name, sd_name in TENSOR_ORDER:
        (nlen,) = struct.unpack_from("<I", data, off)
        off += 4
        name = data[off : off + nlen].decode()
        off += nlen
        assert name == out_name, name
        (ndim,) = struct.unpack_from("<I", data, off)
        off += 4
        dims = struct.unpack_from("<" + "I" * ndim, data, off)
        off += 4 * ndim
        ref = sd[sd_name].detach().cpu().numpy()
        assert tuple(dims) == ref.shape, (name, dims, ref.shape)
        n = int(np.prod(dims))
        vals = np.frombuffer(data, dtype="<f4", count=n, offset=off)
        off += 4 * n
        assert np.array_equal(vals.reshape(dims), ref.astype("<f4")), name
    assert off == len(data), (off, len(data))
    return True


def predict(torch, model, X_uint8, batch=4096):
    model.eval()
    preds = []
    with torch.no_grad():
        for i in range(0, len(X_uint8), batch):
            x = torch.from_numpy(
                X_uint8[i : i + batch].astype(np.float32) / 255.0
            ).reshape(-1, 1, 16, 16)
            preds.append(model(x).argmax(1).numpy())
    return np.concatenate(preds)


def per_class(y_true, y_pred):
    out = {}
    for ci, cls in enumerate(common.CLASSES):
        mask = y_true == ci
        if mask.sum():
            out[cls] = {
                "n": int(mask.sum()),
                "acc": float((y_pred[mask] == ci).mean()),
            }
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--epochs", type=int, default=30)
    ap.add_argument("--batch", type=int, default=256)
    ap.add_argument("--lr", type=float, default=2e-3)
    ap.add_argument("--seed", type=int, default=20270101)
    ap.add_argument("--data", default=DATA)
    ap.add_argument("--metrics-out", default=METRICS)
    ap.add_argument("--no-export", action="store_true",
                    help="evaluate only; do not write the weights bin")
    args = ap.parse_args()

    import torch

    torch.manual_seed(args.seed)
    torch.set_num_threads(max(1, min(4, os.cpu_count() or 1)))
    d = np.load(args.data)
    Xtr, ytr = d["X_train"], d["y_train"]
    Xva, yva = d["X_val"], d["y_val"]
    print(f"train {len(ytr)}  val {len(yva)}  torch {torch.__version__}")

    model = build_model(torch)
    opt = torch.optim.Adam(model.parameters(), lr=args.lr)
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=args.epochs)
    lossf = torch.nn.CrossEntropyLoss()
    n = len(ytr)
    final_loss = None
    for ep in range(args.epochs):
        model.train()
        perm = np.random.default_rng(args.seed + ep).permutation(n)
        tot, nb = 0.0, 0
        for i in range(0, n, args.batch):
            idx = perm[i : i + args.batch]
            x = torch.from_numpy(
                Xtr[idx].astype(np.float32) / 255.0
            ).reshape(-1, 1, 16, 16)
            y = torch.from_numpy(ytr[idx])
            opt.zero_grad()
            loss = lossf(model(x), y)
            loss.backward()
            opt.step()
            tot += float(loss)
            nb += 1
        sched.step()
        final_loss = tot / nb
        pv = predict(torch, model, Xva)
        print(f"epoch {ep + 1}/{args.epochs}  loss {final_loss:.4f}  "
              f"val acc {(pv == yva).mean():.4f}")

    metrics = {
        "train_size": int(len(ytr)),
        "val_size": int(len(yva)),
        "epochs": args.epochs,
        "batch": args.batch,
        "lr": args.lr,
        "final_train_loss": final_loss,
        "torch_version": torch.__version__,
        "seed": args.seed,
    }

    pv = predict(torch, model, Xva)
    metrics["val_acc"] = float((pv == yva).mean())
    metrics["val_per_class"] = per_class(yva, pv)

    # ---- real exemplars, canonical (no augmentation) ----
    manifest = common.load_sprites()
    glyphs = common.glyph_sprites(manifest)
    cells, ys, names = [], [], []
    for m in glyphs:
        cells.append((common.render_canonical(m["alpha"]) * 255).astype(np.uint8))
        ys.append(common.CLASS_IDX[m["ch"]])
        names.append(f"{m['ch']!r} [{m['kind']}/{m['source']}] {m['provenance']}")
    cells = np.stack(cells)
    ys = np.array(ys)
    pr = predict(torch, model, cells)
    metrics["real_clean_acc"] = float((pr == ys).mean())
    metrics["real_clean_n"] = int(len(ys))
    metrics["real_clean_per_class"] = per_class(ys, pr)
    metrics["real_clean_misses"] = [
        {"glyph": names[i], "true": common.CLASSES[ys[i]],
         "pred": common.CLASSES[pr[i]]}
        for i in range(len(ys)) if pr[i] != ys[i]
    ]
    # held-out-source subset of the clean real eval
    ho = np.array([m["source"] in common.HELD_OUT_SOURCES for m in glyphs])
    if ho.any():
        metrics["real_clean_heldout_acc"] = float((pr[ho] == ys[ho]).mean())
        metrics["real_clean_heldout_n"] = int(ho.sum())
        metrics["real_clean_heldout_misses"] = [
            {"glyph": names[i], "true": common.CLASSES[ys[i]],
             "pred": common.CLASSES[pr[i]]}
            for i in range(len(ys)) if ho[i] and pr[i] != ys[i]
        ]

    # ---- real exemplars, with augmentation ----
    rng = np.random.default_rng(args.seed + 99)
    pool = common.BackgroundPool(np.random.default_rng(args.seed + 5))
    reps = 40
    acells, ays = [], []
    for m in glyphs:
        for _ in range(reps):
            acells.append(
                (common.augment_render(m["alpha"], pool, rng) * 255).astype(np.uint8)
            )
            ays.append(common.CLASS_IDX[m["ch"]])
    acells = np.stack(acells)
    ays = np.array(ays)
    apr = predict(torch, model, acells)
    metrics["real_aug_acc"] = float((apr == ays).mean())
    metrics["real_aug_n"] = int(len(ays))
    metrics["real_aug_per_class"] = per_class(ays, apr)
    metrics["real_aug_per_exemplar"] = [
        {
            "glyph": names[i],
            "acc": float((apr[i * reps : (i + 1) * reps] == ays[i * reps]).mean()),
        }
        for i in range(len(glyphs))
    ]

    if args.no_export:
        metrics["weights_path"] = None
        metrics["weights_bytes"] = 0
    else:
        size = export_mscn1(model, OUT_BIN)
        verify_mscn1(OUT_BIN, model)
        metrics["weights_path"] = OUT_BIN
        metrics["weights_bytes"] = size
    with open(args.metrics_out, "w") as f:
        json.dump(metrics, f, indent=1)
    print(json.dumps({k: metrics[k] for k in
                      ("val_acc", "real_clean_acc", "real_aug_acc",
                       "real_clean_heldout_acc", "final_train_loss")},
                     indent=1))
    if not args.no_export:
        print(f"exported + verified {OUT_BIN} ({metrics['weights_bytes']} bytes)")
    print(f"metrics -> {args.metrics_out}")


if __name__ == "__main__":
    main()
