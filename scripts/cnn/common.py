#!/usr/bin/env python3
"""Shared code for the digit CNN pipeline: the class list, the
canonical 16x16 cell rendering, the augmentation suite and the
background-patch pool.

THE CELL RULE (the Rust inference mirrors this exactly):
  - Input cell: 16x16 grayscale, bright text on dark, values in
    [0, 1] (byte / 255).
  - The glyph bitmap is scaled to AT MOST 12 px tall, keeping
    aspect ratio, and never upscaled (scale = min(1, 12 / h);
    new_w = round(w * scale), new_h = round(h * scale), each at
    least 1).
  - It is pasted with its baseline at row 13: the glyph's bottom
    row lands on row 13 (0-based), i.e. top = 13 - new_h + 1.
  - Horizontally centred: left = (16 - new_w) // 2.

Augmentation (training only) jitters placement by up to +-2 px
around that canonical position, jitters scale/brightness/
contrast, adds the game's drop shadow, occasional cursor-shaped
occlusion and sensor noise, per the research report section 2c.
"""

import json
import os

import numpy as np
from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
PROTO = os.path.abspath(os.path.join(HERE, "..", ".."))
SPRITES_DIR = os.path.join(HERE, "sprites")
FIXTURES = os.path.join(PROTO, "crates", "tracker-core", "tests", "fixtures")
USER_FILES = os.path.expanduser("~/workspace/user/files")

CLASSES = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9",
           ".", ",", "[", "]", "%", "+", "other"]
CLASS_IDX = {c: i for i, c in enumerate(CLASSES)}
CELL = 16
BASELINE_ROW = 13
MAX_GLYPH_H = 12

# Sources held out of training: the Dec 26 fixture capture has a
# visibly different rendering (dimmer, different anti-aliasing),
# so it is a genuine held-out capture, not augmented copies.
HELD_OUT_SOURCES = {"dec26_fixture"}


# ------------------------------------------------------------ sprites

def load_sprites():
    """Return the manifest entries with `alpha` arrays attached."""
    with open(os.path.join(SPRITES_DIR, "manifest.json")) as f:
        manifest = json.load(f)
    for m in manifest:
        m["alpha"] = (
            np.asarray(
                Image.open(os.path.join(SPRITES_DIR, m["file"])).convert("L")
            ).astype(np.float32)
            / 255.0
        )
    return manifest


def glyph_sprites(manifest):
    return [m for m in manifest if m["kind"] != "label"]


# ------------------------------------------------------------ cell render

def scale_alpha(alpha, scale):
    """Resize an alpha mask by `scale` (bilinear), min size 1."""
    h, w = alpha.shape
    nh = max(1, int(round(h * scale)))
    nw = max(1, int(round(w * scale)))
    if (nh, nw) == (h, w):
        return alpha
    im = Image.fromarray((alpha * 255).astype(np.uint8))
    return (
        np.asarray(im.resize((nw, nh), Image.BILINEAR)).astype(np.float32)
        / 255.0
    )


def canonical_scale(h):
    return min(1.0, MAX_GLYPH_H / h)


def paste_cell(bg, alpha, dx=0, dy=0, ink=255.0, shadow=True, rng=None):
    """Composite an (already scaled) alpha mask onto a 16x16
    background (float, 0..255) at the canonical position plus the
    (dx, dy) offset. Returns float 0..255."""
    out = bg.astype(np.float32).copy()
    h, w = alpha.shape
    top = BASELINE_ROW - h + 1 + dy
    left = (CELL - w) // 2 + dx
    # destination / source slices
    y0, y1 = max(0, top), min(CELL, top + h)
    x0, x1 = max(0, left), min(CELL, left + w)
    if y1 <= y0 or x1 <= x0:
        return out
    sy0, sx0 = y0 - top, x0 - left
    a = alpha[sy0 : sy0 + (y1 - y0), sx0 : sx0 + (x1 - x0)]
    region = out[y0:y1, x0:x1]
    if shadow:
        # The game renders a dark copy of the glyph offset by
        # (+1, +1); on a dark bar it mostly deepens the surround.
        sh = np.zeros_like(a)
        sh[1:, 1:] = a[:-1, :-1]
        region = region * (1.0 - 0.55 * sh)
    out[y0:y1, x0:x1] = region * (1.0 - a) + ink * a
    return out


def render_canonical(alpha, bg_value=0.0):
    """The no-augmentation reference render: canonical scale and
    position, full-bright ink on a plain black cell."""
    a = scale_alpha(alpha, canonical_scale(alpha.shape[0]))
    bg = np.full((CELL, CELL), bg_value, dtype=np.float32)
    return paste_cell(bg, a, ink=255.0, shadow=False) / 255.0


# ------------------------------------------------------------ backgrounds

def _gray_rgba(path, w, h):
    raw = np.fromfile(path, dtype=np.uint8)
    if raw.size != w * h * 4:
        return None
    rgb = raw.reshape(h, w, 4)[:, :, :3].astype(np.float32)
    return rgb.max(axis=2)  # brightest channel, as the reader uses


def _gray_pgm(path):
    with open(path, "rb") as f:
        data = f.read()
    idx, tokens = 0, []
    while len(tokens) < 4:
        while data[idx : idx + 1].isspace():
            idx += 1
        if data[idx : idx + 1] == b"#":
            while data[idx : idx + 1] != b"\n":
                idx += 1
            continue
        s = idx
        while not data[idx : idx + 1].isspace():
            idx += 1
        tokens.append(data[s:idx])
    idx += 1
    w, h = int(tokens[1]), int(tokens[2])
    return (
        np.frombuffer(data[idx : idx + w * h], dtype=np.uint8)
        .reshape(h, w)
        .astype(np.float32)
    )


def load_background_images():
    """Real captures usable as background texture (grayscale,
    brightest channel). Includes light inventory panels; the
    patch sampler filters for dark patches."""
    imgs = []
    exp_path = os.path.join(FIXTURES, "expected.json")
    if os.path.exists(exp_path):
        frames = json.load(open(exp_path)).get("frames", {})
        for name, meta in frames.items():
            p = os.path.join(FIXTURES, f"{name}.rgba")
            if os.path.exists(p):
                g = _gray_rgba(p, meta["width"], meta["height"])
                if g is not None:
                    imgs.append((f"fixture:{name}", g))
    for extra, (w, h) in {
        "jan1-strip.rgba": (1922, 130),
        "jan1-meso.rgba": (340, 70),
    }.items():
        p = os.path.join(FIXTURES, extra)
        if os.path.exists(p):
            g = _gray_rgba(p, w, h)
            if g is not None:
                imgs.append((f"fixture:{extra}", g))
    for d in (FIXTURES, USER_FILES):
        if not os.path.isdir(d):
            continue
        for fn in sorted(os.listdir(d)):
            if fn.endswith(".pgm"):
                try:
                    imgs.append((f"{os.path.basename(d)}:{fn}",
                                 _gray_pgm(os.path.join(d, fn))))
                except Exception:
                    pass
    return imgs


class BackgroundPool:
    """Samples dark 16x16 background patches from real captures,
    plus plain dark synthetic backgrounds."""

    def __init__(self, rng, max_mean=110.0):
        self.rng = rng
        self.patches = []
        for name, img in load_background_images():
            if img.shape[0] < CELL or img.shape[1] < CELL:
                continue
            # coarse scan for dark patches (text-free-ish is fine:
            # faint texture is realistic; bright text patches are
            # kept out here and used for the 'other' class instead)
            for _ in range(400):
                y = rng.integers(0, img.shape[0] - CELL)
                x = rng.integers(0, img.shape[1] - CELL)
                p = img[y : y + CELL, x : x + CELL]
                if p.mean() < max_mean and np.percentile(p, 95) < 170:
                    self.patches.append(p.copy())
        self.images = load_background_images()

    def sample(self):
        r = self.rng.random()
        if self.patches and r < 0.62:
            return self.patches[self.rng.integers(len(self.patches))].copy()
        if r < 0.85:
            # plain dark with a soft vertical gradient + noise
            base = self.rng.uniform(0, 70)
            grad = np.linspace(0, self.rng.uniform(-12, 12), CELL)[:, None]
            bg = np.full((CELL, CELL), base, dtype=np.float32) + grad
            return bg + self.rng.normal(0, 3.0, (CELL, CELL)).astype(np.float32)
        # uniform dark, near-black to mid grey
        return np.full(
            (CELL, CELL), self.rng.uniform(0, 95), dtype=np.float32
        )

    def random_patch_any(self):
        """A patch of any brightness from a real capture (used
        for 'other' fragments and occluders)."""
        name, img = self.images[self.rng.integers(len(self.images))]
        if img.shape[0] < CELL or img.shape[1] < CELL:
            return np.zeros((CELL, CELL), dtype=np.float32)
        y = self.rng.integers(0, img.shape[0] - CELL)
        x = self.rng.integers(0, img.shape[1] - CELL)
        return img[y : y + CELL, x : x + CELL].copy()


# ------------------------------------------------------------ augmentation

def augment_render(alpha, pool, rng, other_clips=None):
    """Render one augmented training cell for a glyph sprite.
    Returns float32 16x16 in [0, 1]."""
    h = alpha.shape[0]
    # small glyphs ('.' ',') get a wider shrink range: in the
    # Dec 26 capture the comma renders at 3 px tall, dot-sized,
    # which the meso comma (6 px) only reaches when shrunk hard
    lo = 0.5 if h <= 6 else 0.68
    scale = canonical_scale(h) * rng.uniform(lo, 1.22)
    a = scale_alpha(alpha, scale)
    # contrast / gamma on the ink mask
    gamma = rng.uniform(0.75, 1.35)
    a = np.clip(a, 0, 1) ** gamma
    # bold / thin jitter: the Dec 26 capture renders the same font
    # noticeably blockier and heavier than the Jan 1 / Dec 31
    # captures; morphological jitter bridges that style gap
    if rng.random() < 0.30 and a.max() > 0.3 and a.sum() > 6:
        from PIL import ImageFilter

        im = Image.fromarray((a * 255).astype(np.uint8))
        im = im.filter(
            ImageFilter.MaxFilter(3) if rng.random() < 0.5
            else ImageFilter.MinFilter(3)
        )
        a2 = np.asarray(im).astype(np.float32) / 255.0
        # keep the morph only if it neither erases the glyph
        # (thin '[' ']' strokes) nor floods the cell
        if a2.max() > 0.3 and 0.4 < a2.sum() / max(a.sum(), 1e-6) < 2.5:
            a = a2
    if rng.random() < 0.18:
        # nearest-neighbour resample look (hard pixel edges)
        im = Image.fromarray((a * 255).astype(np.uint8))
        a = np.asarray(im.resize(im.size, Image.NEAREST)).astype(np.float32) / 255.0
    bg = pool.sample()
    ink = rng.uniform(140, 255)
    dx = int(rng.integers(-2, 3))
    dy = int(rng.integers(-2, 3))
    cell = paste_cell(bg, a, dx=dx, dy=dy, ink=ink,
                      shadow=rng.random() < 0.8, rng=rng)
    if rng.random() < 0.09:
        cell = cursor_occlusion(cell, rng)
    cell = cell + rng.normal(0, rng.uniform(1.5, 9.0), (CELL, CELL))
    if rng.random() < 0.25:
        # posterise: some captures quantise grey levels hard
        levels = rng.choice([6, 10, 16, 32])
        cell = np.round(cell / 255.0 * (levels - 1)) / (levels - 1) * 255.0
    if rng.random() < 0.12:
        im = Image.fromarray(np.clip(cell, 0, 255).astype(np.uint8))
        cell = np.asarray(im.filter(_box_blur())).astype(np.float32)
    return np.clip(cell, 0, 255).astype(np.float32) / 255.0


def _box_blur():
    from PIL import ImageFilter

    return ImageFilter.BoxBlur(0.6)


def cursor_occlusion(cell, rng):
    """A small bright rounded blob (the mouse cursor) over part
    of the cell, as in the live captures."""
    out = cell.copy()
    cx = rng.uniform(3, 13)
    cy = rng.uniform(3, 13)
    rx = rng.uniform(2.0, 4.5)
    ry = rng.uniform(2.5, 5.5)
    yy, xx = np.mgrid[0:CELL, 0:CELL]
    d = ((xx - cx) / rx) ** 2 + ((yy - cy) / ry) ** 2
    blob = np.clip(1.5 - d, 0, 1)
    val = rng.uniform(200, 255)
    out = out * (1 - blob * 0.92) + val * (blob * 0.92)
    return out


def render_other(pool, rng, sprites, label_alphas):
    """One 'other' sample: a random UI fragment, a partial /
    clipped glyph, a label fragment, or a synthetic mark."""
    kind = rng.random()
    if kind < 0.38:
        # random real-capture patch containing some bright
        # structure (bars, text edges, icons) but not a centred
        # glyph cell
        for _ in range(12):
            p = pool.random_patch_any()
            if p.max() > 140 and 12 < p.mean() < 190:
                return np.clip(
                    p + rng.normal(0, 4, (CELL, CELL)), 0, 255
                ).astype(np.float32) / 255.0
        return np.clip(pool.random_patch_any(), 0, 255) / 255.0
    if kind < 0.68 and sprites:
        # partial / clipped glyph: rendered far off-centre or
        # with most of it erased
        s = sprites[rng.integers(len(sprites))]
        a = scale_alpha(s["alpha"], canonical_scale(s["alpha"].shape[0]))
        bg = pool.sample()
        dx = int(rng.choice([-8, -7, 7, 8, -6, 6]))
        dy = int(rng.choice([-7, 6, -6, 7, 0]))
        if rng.random() < 0.5:
            dx, dy = 0, 0
            a = a.copy()
            if rng.random() < 0.5:
                a[:, : a.shape[1] // 2 + 1] = 0
            else:
                a[: a.shape[0] // 2 + 1, :] = 0
        cell = paste_cell(bg, a, dx=dx, dy=dy,
                          ink=rng.uniform(170, 255), shadow=True)
        return np.clip(cell, 0, 255).astype(np.float32) / 255.0
    if kind < 0.84 and label_alphas:
        # fragment of the EXP label block (letters, not digits)
        la = label_alphas[rng.integers(len(label_alphas))]
        y = rng.integers(0, max(1, la.shape[0] - 10))
        x = rng.integers(0, max(1, la.shape[1] - 10))
        frag = la[y : y + 10, x : x + 10]
        bg = pool.sample()
        cell = paste_cell(
            bg,
            np.pad(frag, ((0, max(0, 10 - frag.shape[0])),
                          (0, max(0, 10 - frag.shape[1]))))[:10, :10]
            if frag.size else frag,
            dx=int(rng.integers(-2, 3)), dy=int(rng.integers(-2, 3)),
            ink=rng.uniform(180, 255), shadow=True,
        )
        return np.clip(cell, 0, 255).astype(np.float32) / 255.0
    # synthetic mark: bar, bracket edge, cross, random strokes
    bg = pool.sample()
    cell = bg.copy()
    t = rng.integers(4)
    if t == 0:  # horizontal bar
        y = int(rng.integers(2, 14))
        cell[y : y + int(rng.integers(1, 3)), 1:15] = rng.uniform(150, 255)
    elif t == 1:  # vertical bar
        x = int(rng.integers(2, 14))
        cell[1:15, x : x + int(rng.integers(1, 3))] = rng.uniform(150, 255)
    elif t == 2:  # scattered dots / specks
        for _ in range(int(rng.integers(3, 14))):
            cell[int(rng.integers(16)), int(rng.integers(16))] = rng.uniform(140, 255)
    else:  # hollow rectangle (button edge)
        cell[2:14, 2] = cell[2:14, 13] = rng.uniform(140, 230)
        cell[2, 2:14] = cell[13, 2:14] = rng.uniform(140, 230)
    cell = cell + rng.normal(0, 4, (CELL, CELL))
    return np.clip(cell, 0, 255).astype(np.float32) / 255.0
