#!/usr/bin/env python3
"""Extract the MapleStory Classic UI glyph set from Bruno's real
captures and generate `crates/tracker-core/src/fontglyphs.rs`.

Why: the reader's original templates were hand-drawn 5x7 shapes.
On Bruno's real status bar the game's '7' scored 0.617 against
the hand shape and a real '8' was read as '3' by OCR (Dec 31,
2026). The font-matched reader instead matches against glyph
bitmaps extracted from captures whose values are known exactly:

  status font (bright on dark, brightest-channel gray):
    - Jan 1 screenshot  "EXP 6.173 [45.01%]"  Lv 18, 1922x1232
    - Dec 31 debug exp  "EXP 5.138 [37.46%]"  Lv 18
    - Dec 26 fixture    "EXP 2,513 [59.83%]"  (exp-status-crop)
  meso font (dark on the light inventory panel, inverted):
    - Dec 31 debug meso "2,026"
    - Jan 1 screenshot  "2,940"
  badge digits (white on orange boxes, Jan 1 screenshot): "18"

Every glyph below is a component of one of those lines, labelled
by the known string. The script asserts component shapes while
zipping components to characters, so a changed source fails
loudly instead of silently mislabelling a glyph.

Run: python3 scripts/extract-font-glyphs.py
Writes: crates/tracker-core/src/fontglyphs.rs and a contact
sheet at /tmp/fontmatch/contact.png for visual verification.
"""

import os
import sys

import numpy as np
from PIL import Image, ImageDraw

HOME = os.path.expanduser("~")
PROTO = os.path.join(HOME, "workspace/goals/tauri-tracker-prototype/prototype")
SHOT = os.path.join(HOME, "workspace/user/media_library/image/image-b430875a.png")
EXP_PGM = os.path.join(HOME, "workspace/user/files/exp.pgm")
MESO_PGM = os.path.join(HOME, "workspace/user/files/meso.pgm")
ESC_RGBA = os.path.join(PROTO, "crates/tracker-core/tests/fixtures/exp-status-crop.rgba")
OUT_RS = os.path.join(PROTO, "crates/tracker-core/src/fontglyphs.rs")


# ------------------------------------------------------------ segmentation

def label_components(mask):
    """Run-length union-find components, 8-connectivity.
    Returns (x1, y1, x2, y2, area) sorted by (y1, x1)."""
    H, W = mask.shape
    parent, runs = [], []

    def find(i):
        while parent[i] != i:
            parent[i] = parent[parent[i]]
            i = parent[i]
        return i

    prev = []
    for y in range(H):
        cur, x = [], 0
        row = mask[y]
        while x < W:
            if row[x]:
                x1 = x
                while x < W and row[x]:
                    x += 1
                idx = len(runs)
                runs.append((y, x1, x - 1))
                parent.append(idx)
                cur.append(idx)
            else:
                x += 1
        j = 0
        for idx in cur:
            _, x1, x2 = runs[idx]
            while j < len(prev) and runs[prev[j]][2] < x1 - 1:
                j += 1
            k = j
            while k < len(prev) and runs[prev[k]][1] <= x2 + 1:
                a, b = find(idx), find(prev[k])
                if a != b:
                    parent[max(a, b)] = min(a, b)
                k += 1
        prev = cur
    groups, first = {}, {}
    for idx, (y, x1, x2) in enumerate(runs):
        r = find(idx)
        first.setdefault(r, (y, x1))
        g = groups.setdefault(r, [x1, y, x2, y, 0])
        g[0] = min(g[0], x1)
        g[2] = max(g[2], x2)
        g[3] = y
        g[4] += x2 - x1 + 1
    comps = [tuple(v) for v in groups.values()]
    comps.sort(key=lambda c: (c[1], c[0]))
    return comps


def threshold(gray, frac):
    flat = gray.flatten()
    bg = np.percentile(flat, 25)
    ink = np.percentile(flat, 99)
    return bg + frac * (ink - bg)


def segment(gray, frac):
    thr = threshold(gray, frac)
    return [c for c in label_components(gray > thr) if c[4] >= 2]


# ------------------------------------------------------------ zipper

def line_filter(comps):
    """Keep only components on the dominant text line: the
    cluster of tall components sharing a baseline, plus anything
    overlapping its band (the taller label, baseline dots).
    Bars and neighbouring lines fall outside the band."""
    tall = [c for c in comps if c[3] - c[1] + 1 >= 9]
    if not tall:
        return comps
    tall.sort(key=lambda c: c[1])
    best = []
    for c in tall:
        cluster = [d for d in tall if abs(d[1] - c[1]) <= 2]
        if len(cluster) > len(best):
            best = cluster
    y1 = min(c[1] for c in best)
    y2 = max(c[3] for c in best)
    return [c for c in comps if c[3] >= y1 - 7 and c[1] <= y2 + 2]


def zip_line(comps, tokens, label_h=13):
    """Map x-sorted components to the known token string.

    - leading tall components (h >= label_h) are the bold EXP
      label block and are skipped;
    - small components (h <= 5) are consumed only when the
      expected token is '.' or ',' (the label's own trailing
      dot is skipped the same way);
    - '%' consumes 1-3 consecutive components (rings + slash
      may split) and yields their union bbox.
    Returns {token_index: (x1, y1, x2, y2)}.
    """
    comps = sorted(comps, key=lambda c: c[0])
    out = {}
    i = 0
    # skip the label block
    while i < len(comps) and comps[i][3] - comps[i][1] + 1 >= label_h:
        i += 1
    for t, tok in enumerate(tokens):
        assert i < len(comps), f"ran out of components at token {tok!r}"
        if tok in ".,":
            c = comps[i]
            h = c[3] - c[1] + 1
            assert h <= 6, f"{tok!r} expected a small comp, got {c}"
            out[t] = c[:4]
            i += 1
        elif tok == "%":
            j = i
            while j < len(comps) and not (
                comps[j][2] - comps[j][0] + 1 <= 3
                and comps[j][3] - comps[j][1] + 1 >= 9
                and j > i
            ):
                j += 1
            group = comps[i:j]
            assert 1 <= len(group) <= 3, f"% group size {len(group)}"
            out[t] = (
                min(c[0] for c in group),
                min(c[1] for c in group),
                max(c[2] for c in group),
                max(c[3] for c in group),
            )
            i = j
        else:
            # skip stray small comps (label dot) before a tall token
            while i < len(comps) and comps[i][3] - comps[i][1] + 1 <= 5:
                i += 1
            assert i < len(comps), f"ran out of components at token {tok!r}"
            c = comps[i]
            h = c[3] - c[1] + 1
            assert h >= 9, f"{tok!r} expected a tall comp, got {c}"
            out[t] = c[:4]
            i += 1
    return out


def crop_bitmap(gray, bbox):
    x1, y1, x2, y2 = bbox
    return gray[y1 : y2 + 1, x1 : x2 + 1].astype(np.uint8)


# ------------------------------------------------------------ sources

def load_pgm(path):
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
    return np.frombuffer(data[idx : idx + w * h], dtype=np.uint8).reshape(h, w).astype(int)


# (char, bitmap, provenance)
status_glyphs = []
label_templates = []
meso_glyphs = []
badge_glyphs = []


def add_status(ch, bmp, prov):
    status_glyphs.append((ch, bmp, prov))


# --- A: Jan 1 screenshot, "EXP 6.173 [45.01%]" ---
shot = np.asarray(Image.open(SHOT).convert("RGB")).astype(int)
gray = shot.max(axis=2)
crop = gray[1170:1210, 1000:1240]
comps = segment(crop, 0.5)
tokens = list("6.173[45.01%]")
boxes = zip_line(line_filter(comps), tokens)
for t, tok in enumerate(tokens):
    x1, y1, x2, y2 = boxes[t]
    bmp = crop_bitmap(crop, (x1, y1, x2, y2))
    add_status(tok, bmp, f"screenshot Jan 1, EXP 6.173 [45.01%], comp ({x1+1000},{y1+1170})-({x2+1000},{y2+1170})")

# --- B: Dec 31 debug exp crop, "EXP 5.138 [37.46%]" ---
# (the crop also holds the tail of "MP [702/702]"; the EXP
# segment starts at x=115)
exp_full = load_pgm(EXP_PGM)
exp = exp_full[:, 115:]
comps = segment(exp, 0.5)
tokens = list("5.138[37.46%]")
boxes = zip_line(line_filter(comps), tokens)
for t, tok in enumerate(tokens):
    bmp = crop_bitmap(exp, boxes[t])
    add_status(tok, bmp, f"debug exp.pgm Dec 31, EXP 5.138 [37.46%], comp {boxes[t]}")

# --- C: Dec 26 fixture, "EXP 2,513 [59.83%]" ---
raw = np.fromfile(ESC_RGBA, dtype=np.uint8).reshape(55, 220, 4)
esc = raw[:, :, :3].max(axis=2).astype(int)
comps = segment(esc, 0.22)
tokens = list("2,513[59.83%]")
boxes = zip_line(line_filter(comps), tokens)
for t, tok in enumerate(tokens):
    bmp = crop_bitmap(esc, boxes[t])
    add_status(tok, bmp, f"exp-status-crop Dec 26, EXP 2,513 [59.83%], comp {boxes[t]}")

# Label blocks: the union bbox of the tall components left of
# the first digit on the same line (the game renders "EXP." as
# one bold block; its letters merge, so the label is matched
# as a whole template, not letter by letter).
def label_box(comps, boxes):
    fx = min(b[0] for b in boxes.values())
    y1 = min(b[1] for b in boxes.values())
    y2 = max(b[3] for b in boxes.values())
    tall = [c for c in comps
            if c[3] - c[1] + 1 >= 13 and c[2] < fx and c[3] >= y1 - 7 and c[1] <= y2 + 2]
    assert tall, "no label comps"
    return (min(c[0] for c in tall), min(c[1] for c in tall),
            max(c[2] for c in tall), max(c[3] for c in tall))

# (recompute per source with that source's own segmentation)
_a_comps = segment(crop, 0.5)
_a_boxes = zip_line(line_filter(_a_comps), list("6.173[45.01%]"))
label_templates.append((crop_bitmap(crop, label_box(_a_comps, _a_boxes)),
                        "screenshot Jan 1, EXP label block"))
_b_comps = segment(exp, 0.5)
_b_boxes = zip_line(line_filter(_b_comps), list("5.138[37.46%]"))
label_templates.append((crop_bitmap(exp, label_box(_b_comps, _b_boxes)),
                        "debug exp.pgm Dec 31, EXP label block"))
_c_comps = segment(esc, 0.22)
_c_boxes = zip_line(line_filter(_c_comps), list("2,513[59.83%]"))
label_templates.append((crop_bitmap(esc, label_box(_c_comps, _c_boxes)),
                        "exp-status-crop Dec 26, EXP label block"))

# --- D: screenshot meso, "2,940" (inverted: dark on light) ---
inv = 255 - gray[1162:1232, 200:300]
comps = [c for c in segment(inv, 0.5) if c[2] - c[0] + 1 <= 24 and c[3] - c[1] + 1 <= 16]
tokens = list("2,940")
boxes = zip_line(line_filter(comps), tokens, label_h=99)
for t, tok in enumerate(tokens):
    bmp = crop_bitmap(inv, boxes[t])
    meso_glyphs.append((tok, bmp, f"screenshot Jan 1, 2,940 MESOS, comp {boxes[t]}"))

# --- E: Dec 31 meso.pgm, "2,026" (inverted) ---
meso = load_pgm(MESO_PGM)
inv = 255 - meso[225:255, 225:330]
comps = [c for c in segment(inv, 0.5) if c[2] - c[0] + 1 <= 24 and c[3] - c[1] + 1 <= 16]
tokens = list("2,026")
boxes = zip_line(line_filter(comps), tokens, label_h=99)
for t, tok in enumerate(tokens):
    bmp = crop_bitmap(inv, boxes[t])
    meso_glyphs.append((tok, bmp, f"debug meso.pgm Dec 31, 2,026 MESOS, comp {boxes[t]}"))

# --- F: badge digits "18" (white mask inside the orange boxes) ---
white = shot[:, :, :].min(axis=2)
badge_zone = white[1190:1218, 400:450]
comps = [c for c in segment(badge_zone, 0.5) if c[3] - c[1] + 1 >= 6]
comps = sorted(comps, key=lambda c: c[0])
assert len(comps) >= 2, f"badge comps: {comps}"
for ch, c in zip("18", comps[:2]):
    bmp = crop_bitmap(badge_zone, c[:4])
    badge_glyphs.append((ch, bmp, f"screenshot Jan 1, LV badge {ch}, comp {c}"))


# ------------------------------------------------------------ badge vs status check

def correlate(a, b):
    a = a.astype(float).flatten()
    b = b.astype(float).flatten()
    a = a - a.mean()
    b = b - b.mean()
    d = np.sqrt((a * a).sum() * (b * b).sum())
    return float((a * b).sum() / d) if d else 0.0


def resized(bmp, h, w=None):
    im = Image.fromarray(bmp)
    if w is None:
        w = max(1, round(im.width * h / im.height))
    return np.asarray(im.resize((w, h), Image.BILINEAR)).astype(int)


status8 = [bmp for ch, bmp, _ in status_glyphs if ch == "8"]
badge8 = [bmp for ch, bmp, _ in badge_glyphs if ch == "8"]
badge_status_corr = None
if status8 and badge8:
    badge_status_corr = max(
        correlate(resized(badge8[0], s.shape[0], s.shape[1]), s) for s in status8
    )
    print(f"badge '8' vs status '8' correlation: {badge_status_corr:.3f}")


# ------------------------------------------------------------ emit Rust

def hexbytes(bmp):
    return "".join(f"\\x{v:02x}" for v in bmp.flatten())


def emit(name, glyphs):
    lines = [f"pub static {name}: &[GlyphTemplate] = &["]
    for ch, bmp, prov in glyphs:
        h, w = bmp.shape
        lines.append(f"    // {prov}")
        lines.append(
            f'    GlyphTemplate {{ ch: {ch!r}, w: {w}, h: {h}, data: b"{hexbytes(bmp)}" }},'
        )
    lines.append("];")
    return "\n".join(lines)


header = """//! Glyph templates extracted from Bruno's real captures by
//! `scripts/extract-font-glyphs.py` (rerun that script to
//! regenerate this file; do not hand-edit the bitmaps).
//!
//! Provenance: every bitmap is one labelled component of a
//! status-bar or inventory line whose value is known exactly
//! (see the per-glyph comments). Status font sources: the
//! Jan 1, 2027 full game screenshot ("EXP 6.173 [45.01%]"),
//! the Dec 31, 2026 debug crop ("EXP 5.138 [37.46%]") and the
//! Dec 26, 2026 fixture ("EXP 2,513 [59.83%]"). Meso font
//! sources: "2,026" (Dec 31 debug) and "2,940" (Jan 1
//! screenshot). Badge digits: the Jan 1 LV badge ("18").
//!
//! The status digits are 11 px tall in every capture, at both
//! window sizes Bruno has used: the game renders this UI at a
//! fixed pixel size, so these templates match at native size
//! and are only ever resized by a pixel or two.

pub struct GlyphTemplate {
    pub ch: char,
    pub w: u32,
    pub h: u32,
    pub data: &'static [u8],
}

impl GlyphTemplate {
    pub fn bitmap(&self) -> crate::reader::Gray {
        crate::reader::Gray {
            width: self.w,
            height: self.h,
            px: self.data.to_vec(),
        }
    }
}

"""

def emit_labels(name, items):
    lines = [f"pub static {name}: &[GlyphTemplate] = &["]
    for bmp, prov in items:
        h, w = bmp.shape
        lines.append(f"    // {prov}")
        lines.append(
            "    GlyphTemplate { ch: '?', w: %d, h: %d, data: b\"%s\" },"
            % (w, h, hexbytes(bmp))
        )
    lines.append("];")
    return "\n".join(lines)


with open(OUT_RS, "w") as f:
    f.write(header)
    f.write(emit_labels("EXP_LABELS", label_templates))
    f.write("\n\n")
    f.write(emit("STATUS_GLYPHS", status_glyphs))
    f.write("\n\n")
    f.write(emit("MESO_GLYPHS", meso_glyphs))
    f.write("\n\n")
    f.write(emit("BADGE_GLYPHS", badge_glyphs))
    f.write("\n")

# ------------------------------------------------------------ contact sheet

all_glyphs = (
    [("status",) + g for g in status_glyphs]
    + [("meso",) + g for g in meso_glyphs]
    + [("badge",) + g for g in badge_glyphs]
)
scale = 6
cell_w, cell_h = 90, 110
cols = 8
rows = (len(all_glyphs) + cols - 1) // cols
sheet = Image.new("L", (cols * cell_w, rows * cell_h), 40)
draw = ImageDraw.Draw(sheet)
for i, (kind, ch, bmp, prov) in enumerate(all_glyphs):
    cx, cy = (i % cols) * cell_w, (i // cols) * cell_h
    im = Image.fromarray(bmp).resize(
        (bmp.shape[1] * scale, bmp.shape[0] * scale), Image.NEAREST
    )
    sheet.paste(im, (cx + 4, cy + 20))
    draw.text((cx + 4, cy + 4), f"{kind} {ch!r}", fill=255)
os.makedirs("/tmp/fontmatch", exist_ok=True)
sheet.save("/tmp/fontmatch/contact.png")

print(f"status glyphs: {len(status_glyphs)} "
      f"({sorted(set(c for c, _, _ in status_glyphs))})")
print(f"meso glyphs: {len(meso_glyphs)} "
      f"({sorted(set(c for c, _, _ in meso_glyphs))})")
print(f"badge glyphs: {len(badge_glyphs)}")
print(f"label templates: {len(label_templates)} "
      f"({[ (b.shape[1], b.shape[0]) for b, _ in label_templates]})")
print(f"wrote {OUT_RS}")
