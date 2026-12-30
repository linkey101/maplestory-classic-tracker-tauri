#!/usr/bin/env python3
"""Phase 5 fixture pack: ground truth from the Python reader itself.

Decodes the real screen crops and builds the v0.9.19 synthetic
windows exactly as the Python test suite does, runs Python's own
readers/parsers over them, and writes raw RGBA frames plus an
expected.json manifest into crates/tracker-core/tests/fixtures/.
The Rust tests assert identical outputs on the same frames.

Run: python3 scripts/make_phase5_fixtures.py
"""
import importlib.util
import json
import re
import sys
from pathlib import Path

HOME = Path.home()
APP = HOME / "workspace/maplestory-classic-tracker/app"
FIX_SRC = HOME / "workspace/maplestory-tracker/tests/fixtures"
LIVE_LOG = HOME / "workspace/maplestory-tracker/pickup-debug-live-20261226.log"
OUT = Path(__file__).resolve().parent.parent / "crates/tracker-core/tests/fixtures"

spec = importlib.util.spec_from_file_location(
    "auto_tracker", APP / "MapleStoryClassicAutoTracker.py")
mod = importlib.util.module_from_spec(spec)
sys.modules["auto_tracker"] = mod
spec.loader.exec_module(mod)
rv = mod.reader_v2

from PIL import Image, ImageDraw  # noqa: E402

OUT.mkdir(parents=True, exist_ok=True)
expected = {"frames": {}}


def save_frame(name, image):
    rgba = image.convert("RGBA")
    (OUT / f"{name}.rgba").write_bytes(rgba.tobytes())
    expected["frames"][name] = {"width": rgba.width, "height": rgba.height}


def pair(reading):
    if reading is None:
        return None
    return {"exp": reading.exp, "percent": reading.percent}


# --- real crops ------------------------------------------------------------
exp_img = Image.open(FIX_SRC / "exp-status-crop.png")
strip_img = Image.open(FIX_SRC / "status-strip-crop.png")
save_frame("exp-status-crop", exp_img)
save_frame("status-strip-crop", strip_img)

render = rv.read_exp_render(exp_img)
expected["exp_crop_render"] = {"exp": render["exp"], "percent": render["percent"],
                               "score": render["score"]}
expected["exp_crop_template"] = pair(mod.template_exp_reading(exp_img))
badge, _raw = mod.template_level_from_strip(strip_img)
expected["strip_badge_level"] = badge
expected["template_coverage"] = mod.digit_template_coverage()
bar = rv.find_exp_bar(exp_img)
expected["exp_crop_bar"] = list(bar) if bar else None
meso_num, meso_conf = mod.template_number_reading(exp_img)
expected["exp_crop_template_number"] = {"value": meso_num, "confidence": meso_conf}

# --- v0.9.19 synthetic anchor window (mirrors the Python test) -------------
img = Image.new("RGB", (1600, 1000), (18, 20, 28))
text = rv.render_text("EXP 5,807 [52.60%]", 2.2)
img.paste(Image.new("RGB", text.size, (240, 240, 240)), (760, 955), text)
save_frame("anchor-window", img)
old = img.crop((int(0.523 * 1600), 940, int(0.648 * 1600), 985))
save_frame("anchor-clipped", old)
expected["anchor_clipped_render"] = pair(mod.render_exp_reading(old))
anchor = mod.find_exp_anchor(img, [0, 0, 1600, 1000])
expected["anchor"] = {
    "reading": pair(anchor["reading"]) if anchor else None,
    "region": anchor["region"] if anchor else None,
    "confidence": anchor["confidence"] if anchor else None,
}

# --- v0.9.19 synthetic meso window (mirrors the Python test) ---------------
mimg = Image.new("RGB", (640, 300), (25, 25, 35))
md = ImageDraw.Draw(mimg)
for x in range(0, 640, 80):
    md.rectangle([x, 0, x + 50, 40], fill=(120, 140, 160))
mtext = rv.render_text("822,097", 1.8)
md.rectangle([40, 100, 264, 122], outline=(230, 230, 230), width=2)
mimg.paste(Image.new("RGB", mtext.size, (240, 240, 240)), (90, 103), mtext)
md.rectangle([16, 265, 240, 285], outline=(230, 230, 230), width=2)
mimg.paste(Image.new("RGB", mtext.size, (240, 240, 240)), (66, 268), mtext)
save_frame("meso-window", mimg)
win = [0, 0, 640, 1000]
found, _ex = rv.meso_scan(
    mimg, accept=lambda b: mod.meso_region_acceptable(
        [b[0], b[1] + 700, b[2], b[3] + 700], win))
expected["meso_scan_vetoed"] = (
    {"value": found["value"], "bbox": list(found["bbox"])} if found else None)
strip = mimg.crop((0, 200, 640, 300))
save_frame("meso-strip", strip)
found2, _ex2 = rv.meso_scan(
    strip, accept=lambda b: mod.meso_region_acceptable(
        [b[0], b[1] + 900, b[2], b[3] + 900], win))
expected["meso_scan_strip_only"] = (
    {"value": found2["value"], "bbox": list(found2["bbox"])} if found2 else None)
found3, ex3 = rv.meso_scan(mimg)
expected["meso_scan_plain"] = (
    {"value": found3["value"], "bbox": list(found3["bbox"]),
     "excluded": ex3} if found3 else None)

# --- parse_exp_text ground truth -------------------------------------------
exp_texts = [
    "LV. 59  EXP 406,627 [35.45%]",
    "EXP. 16,756 [13.65%]",
    "[35.45%]",
    "EXP 1.234.567 [88.10%]",
    "EXP s.006 (91.68%)",
    "EXP 2.157130.60%",
    "EXP 4.4983163.59%",
    "EXP 2-610",
    "EXP 9,141 [10.34%]",
    "EXP 914 [10.34%]",
    "EXP 5,807 [52.60%]",
    "garbage with no numbers",
    "EXP 31 [7.53%]",
    "LV 14 EXP 2,513 [59.83%]",
]
expected["parse_exp_text"] = []
for t in exp_texts:
    r = mod.parse_exp_text(t)
    expected["parse_exp_text"].append(
        {"text": t, "exp": r.exp, "percent": r.percent, "level": r.level})

# --- live pickup log replay (78 real frames) --------------------------------
frames = []
for line in LIVE_LOG.read_text().splitlines():
    m = re.match(r"\[[^\]]+\]\s*(.*)", line)
    if m:
        frames.append(m.group(1))
assert len(frames) == 78, len(frames)
tracker = mod.FrameLineTracker(confirm_frames=2)
totals = mod.PickupTotals()
credited = []
for frame_text in frames:
    for event in tracker.update(mod.parse_pickup_text(frame_text)):
        totals.apply(event)
        credited.append({"kind": event.kind, "amount": event.amount,
                         "name": event.name})
expected["live_log_replay"] = {
    "frames": frames,
    "credited": credited,
    "meso_total": totals.meso_total,
    "exp_total": totals.exp_total,
    "exp_events": totals.exp_events,
    "items": dict(totals.items),
}

(OUT / "expected.json").write_text(json.dumps(expected, indent=1))
print("fixtures written to", OUT)
print("render:", expected["exp_crop_render"], "template:",
      expected["exp_crop_template"], "badge:", badge,
      "coverage:", expected["template_coverage"])
print("anchor:", expected["anchor"])
print("meso vetoed:", expected["meso_scan_vetoed"],
      "strip:", expected["meso_scan_strip_only"],
      "plain:", expected["meso_scan_plain"])
print("live log: meso", totals.meso_total, "exp_events",
      totals.exp_events, "items", dict(totals.items))
