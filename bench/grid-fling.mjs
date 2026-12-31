// Grid fling bench (change note 5, Dec 30, 2026): the expanded
// Item grid (917 items, 4 columns, 150 px rows, 336 px viewport)
// under a hard momentum fling, BEFORE vs AFTER the fix.
//
// Model: the rendered row window always lags the scroll
// position by one frame (any rAF/state-driven renderer does).
// A frame shows blank spacer wherever the viewport has moved
// outside the window rendered for the previous frame's
// position, extended by the scroll buffer on both sides.
//   BEFORE: buffer = overscanRows(1) x rowH = 150 px; scroll
//     commits uncoalesced (up to 2 per frame at 120 Hz events).
//   AFTER:  buffer = scrollBufferPx(2, 150, 336) = 336 px (one
//     full viewport); commits rAF-coalesced to 1 per frame;
//     icons pre-decoded in the background (iconCache), so no
//     decode work lands on the scroll path at all.
// Fling profile: initial velocity 260 px/frame (15,600 px/s —
// a hard flick), decaying x0.94 per frame, across the full
// 34,350 px grid. Numbers are the build box's JS costs; the
// WebView2 paint proof is BrunoPC's, like every phase bench.
import { readFileSync, statSync } from 'node:fs';
import { buildItemIndex } from '../frontend/src/items.ts';
import { layoutAtlas } from '../frontend/src/iconAtlas.ts';
import { computeOffsets, scrollBufferPx, visibleRange } from '../frontend/src/virt.ts';
import {
  isIconReady, preloadIcons, prioritizeIcons, resetIconCache, retainedIconCount,
} from '../frontend/src/iconCache.ts';

const guide = JSON.parse(readFileSync(new URL('../frontend/public/data/guide-data.json', import.meta.url)));
const monsters = JSON.parse(readFileSync(new URL('../frontend/public/data/monsters.json', import.meta.url))).monsters;
const index = buildItemIndex(monsters, guide);

const COLS = 4, ROW_H = 150, VIEW_H = 336;
const rows = Math.ceil(index.length / COLS);
const offsets = computeOffsets(rows, () => ROW_H);
const total = offsets[rows];

// Fling trajectory: positions per frame. Peak velocity
// 260 px/frame decaying to a 90 px/frame momentum floor,
// sustained until the grid end (a full top-to-bottom flick
// through all 230 rows).
const positions = [0];
{
  let v = 260;
  let p = 0;
  while (p < total - VIEW_H) {
    p = Math.min(total - VIEW_H, p + v);
    positions.push(p);
    v = Math.max(90, v * 0.97);
  }
}

function simulate(bufferPx, commitsPerFrame, reps = 30) {
  let blankFrames = 0;
  let blankPxFrames = 0;
  let maxBlankPx = 0;
  let commits = 0;
  let commitCostMs = 0;
  let prevTop = positions[0];
  for (let k = 1; k < positions.length; k++) {
    const top = positions[k];
    // Window rendered from the PREVIOUS frame's position.
    const [f, l] = visibleRange(offsets, prevTop, VIEW_H, bufferPx);
    const renderedTop = offsets[f];
    const renderedBottom = offsets[l + 1];
    const blankTop = Math.max(0, renderedTop - top);
    const blankBottom = Math.max(0, (top + VIEW_H) - renderedBottom);
    const blank = blankTop + blankBottom;
    if (blank > 0) { blankFrames++; blankPxFrames += blank; maxBlankPx = Math.max(maxBlankPx, blank); }
    // Commit cost for this frame: window maths + row data prep,
    // repeated for a stable micro-measurement, then averaged.
    for (let c = 0; c < commitsPerFrame; c++) {
      const t = performance.now();
      for (let rep = 0; rep < reps; rep++) {
        const [cf, cl] = visibleRange(offsets, top, VIEW_H, bufferPx);
        let n = 0;
        for (let r = cf; r <= cl; r++) {
          const slice = index.slice(r * COLS, Math.min(index.length, (r + 1) * COLS));
          n += slice.length;
        }
        void n;
      }
      commitCostMs += (performance.now() - t) / reps;
      commits++;
    }
    prevTop = top;
  }
  return { blankFrames, blankPxFrames, maxBlankPx, commits, commitCostMs };
}

const before = simulate(1 * ROW_H, 2);
const afterBuffer = scrollBufferPx(2, ROW_H, VIEW_H);
const after = simulate(afterBuffer, 1);

console.log(`grid: ${index.length} items, ${rows} rows, total ${total}px, viewport ${VIEW_H}px`);
console.log(`fling: ${positions.length} frames, peak velocity 260 px/frame, momentum floor 90 px/frame`);
console.log(`BEFORE (buffer 150px, uncoalesced): blank frames ${before.blankFrames}/${positions.length - 1}, `
  + `blank px-frames ${before.blankPxFrames}, worst frame ${before.maxBlankPx}px blank, `
  + `commits ${before.commits}, commit cost ${before.commitCostMs.toFixed(1)} ms`);
console.log(`AFTER  (buffer ${afterBuffer}px, rAF-coalesced): blank frames ${after.blankFrames}/${positions.length - 1}, `
  + `blank px-frames ${after.blankPxFrames}, worst frame ${after.maxBlankPx}px blank, `
  + `commits ${after.commits}, commit cost ${after.commitCostMs.toFixed(1)} ms`);

// Icon payload: what the old model decoded on the scroll path.
const iconFiles = new Set(index.map(e => e.icon));
let iconBytes = 0;
for (const f of iconFiles) {
  iconBytes += statSync(new URL(`../frontend/public/data/guide-assets/${f}`, import.meta.url)).size;
}
console.log(`icons: ${iconFiles.size} unique item icons, ${(iconBytes / 1024).toFixed(0)} KiB total `
  + `(avg ${(iconBytes / iconFiles.size).toFixed(0)} B)`);

// Preload throughput with a no-op loader (queue/drain overhead
// only — real decode happens in the browser, off the scroll
// path, chunked at 24 with yields).
resetIconCache();
let loadedCount = 0;
const t = performance.now();
const queued = preloadIcons(index.map(e => `assets/${e.icon}`), () => {
  loadedCount++;
  return Promise.resolve();
});
while (loadedCount < queued) await new Promise(r => setTimeout(r, 1));
console.log(`preload: queued ${queued} icons, queue+drain overhead ${(performance.now() - t).toFixed(1)} ms (no-op loader)`);

// Icon readiness under the fling (Dec 30, 2026 follow-up).
// The window maths above proves the rendered window never
// shows blank SPACER; it says nothing about icons — this bench
// box has no image pipeline, so the first version never saw
// Bruno's real-app symptom (tiles mounting with names but no
// icons, catching up slowly while scrolling). This section
// drives the REAL iconCache through the same fling trajectory
// with a latency loader: a single decode lane at 6 ms/icon
// (an explicit modelling assumption for an engine decoding
// small PNGs one lane at a time — the WebView's true decode
// threading and per-request cost are part of what only
// BrunoPC can prove). Both runs start the shipped linear
// warm-up and the fling at the same instant:
//   BEFORE: nothing else — the queue walks display order
//     while the fling outruns it.
//   AFTER:  every frame, the rendered range ± one window of
//     lookahead is prioritized (FinderTab's warmAround), and
//     decoded icons are retained for the session.
// Metric: "cold tiles" — tiles in the VISIBLE viewport whose
// icon is not decoded at that frame. Two scenarios:
//  - FLING: the full-speed trajectory above. At 260 px/frame
//    the viewport crosses ~125 items per decode chunk while
//    the lane decodes 24 — decode bandwidth is saturated and
//    NO ordering can paint icons mid-flight; both runs are
//    ~fully cold during the fling itself (printed, not
//    asserted). What ordering decides is the SETTLE: how long
//    after the fling stops until the landed viewport is fully
//    decoded. AFTER prioritizes the landing range throughout
//    the fling, so it settles almost immediately; BEFORE's
//    queue is still walking display order from mid-grid.
//  - JUMP + SLOW SCROLL: expand, jump deep into the grid
//    (scrollToIndex / a hard flick that lands mid-list), then
//    scroll at a normal pace. This is Bruno's pattern: AFTER
//    pulls the jump target's icons to the front and the
//    viewport warms within the scroll; BEFORE's linear queue
//    is still near the top of the list, so every tile is cold.
const iconUrls = index.map(e => `data/guide-assets/${e.icon}`);
const uniqueIconCount = new Set(iconUrls).size;

function laneLoader(msPerIcon) {
  let lane = Promise.resolve();
  return (_url) => {
    const p = lane.then(() => new Promise(r => setTimeout(r, msPerIcon)));
    lane = p.catch(() => {});
    return p;
  };
}

function viewportCold(top) {
  const [f, l] = visibleRange(offsets, top, VIEW_H, 0);
  let cold = 0;
  for (let i = f * COLS; i < Math.min(index.length, (l + 1) * COLS); i++) {
    if (!isIconReady(iconUrls[i])) cold++;
  }
  return cold;
}

function warmAroundRange(prevTop, loader) {
  const [f, l] = visibleRange(offsets, prevTop, VIEW_H, afterBuffer);
  const firstItem = f * COLS;
  const lastItem = Math.min(index.length, (l + 1) * COLS) - 1;
  const span = lastItem - firstItem + 1;
  prioritizeIcons(
    iconUrls.slice(Math.max(0, firstItem - span), Math.min(iconUrls.length, lastItem + span + 1)),
    loader);
}

async function drainFully() {
  const deadline = Date.now() + 30000;
  while (retainedIconCount() < uniqueIconCount && Date.now() < deadline) {
    await new Promise(r => setTimeout(r, 10));
  }
}

async function flingRun(usePrioritize) {
  resetIconCache();
  await new Promise(r => setTimeout(r, 5));
  const loader = laneLoader(6);
  preloadIcons(iconUrls, loader);
  let coldTiles = 0;
  let prevTop = positions[0];
  for (let k = 1; k < positions.length; k++) {
    const top = positions[k];
    if (usePrioritize) warmAroundRange(prevTop, loader);
    coldTiles += viewportCold(top);
    prevTop = top;
    await new Promise(r => setTimeout(r, 8));
  }
  // Settle: how long until the landed viewport is fully warm.
  const finalTop = positions[positions.length - 1];
  const t0 = Date.now();
  while (viewportCold(finalTop) > 0 && Date.now() - t0 < 30000) {
    await new Promise(r => setTimeout(r, 5));
  }
  const settleMs = Date.now() - t0;
  const settledCold = viewportCold(finalTop);
  await drainFully();
  return { coldTiles, settleMs, settledCold };
}

async function jumpScrollRun(usePrioritize) {
  resetIconCache();
  await new Promise(r => setTimeout(r, 5));
  const loader = laneLoader(6);
  preloadIcons(iconUrls, loader);
  // Jump to item ~600 (row 150), then scroll slowly downward.
  let top = offsets[150];
  let coldTiles = 0;
  let lastCold = 0;
  for (let k = 0; k < 90; k++) {
    if (usePrioritize) warmAroundRange(top, loader);
    lastCold = viewportCold(top);
    coldTiles += lastCold;
    top = Math.min(total - VIEW_H, top + 20);
    await new Promise(r => setTimeout(r, 8));
  }
  await drainFully();
  return { coldTiles, lastCold };
}

const beforeIcons = await flingRun(false);
const afterIcons = await flingRun(true);
console.log(`icons FLING BEFORE (linear preload only): cold tiles ${beforeIcons.coldTiles} (saturated, see header), `
  + `settle ${beforeIcons.settleMs} ms, settled cold ${beforeIcons.settledCold}`);
console.log(`icons FLING AFTER  (scroll-following + retained): cold tiles ${afterIcons.coldTiles} (saturated, see header), `
  + `settle ${afterIcons.settleMs} ms, settled cold ${afterIcons.settledCold}`);
const beforeJump = await jumpScrollRun(false);
const afterJump = await jumpScrollRun(true);
console.log(`icons JUMP+SCROLL BEFORE: cold tiles ${beforeJump.coldTiles}, last frame cold ${beforeJump.lastCold}`);
console.log(`icons JUMP+SCROLL AFTER:  cold tiles ${afterJump.coldTiles}, last frame cold ${afterJump.lastCold}`);
if (afterIcons.settledCold !== 0) {
  throw new Error(`after the fling settles, ${afterIcons.settledCold} mounted tiles still have no decoded icon`);
}
if (!(afterIcons.settleMs < beforeIcons.settleMs)) {
  throw new Error('scroll-following preload did not shorten the post-fling settle');
}
if (!(afterJump.coldTiles < beforeJump.coldTiles) || afterJump.lastCold !== 0) {
  throw new Error('jump + slow scroll did not warm the viewport under scroll-following preload');
}
console.log('icons: mounted tiles end with decoded icons in both scenarios — OK');

// Icon atlas (v1.0.3): the two scenarios above still leave
// the fling itself saturated — during the flight every newly
// mounted tile is a fresh <img> decode, which no ordering can
// beat at 260 px/frame. The atlas takes decode OFF the scroll
// path entirely: the Finder warms the whole index in the
// background, composites the decoded icons into ONE sheet,
// and tiles paint slices of that sheet (paint-only). Model:
// the same lane loader warms the set (the sheet's one-time
// cost, paid while the user is looking at the Finder, never
// during a scroll); the layout uses the REAL PNG sizes from
// disk; then the same fling trajectory runs and a tile counts
// cold only if its icon is missing from the sheet.
function pngDims(file) {
  const buf = readFileSync(new URL(`../frontend/public/data/guide-assets/${file}`, import.meta.url));
  return { w: buf.readUInt32BE(16), h: buf.readUInt32BE(20) };
}

async function atlasRun() {
  resetIconCache();
  await new Promise(r => setTimeout(r, 5));
  const loader = laneLoader(6);
  const t0 = Date.now();
  preloadIcons(iconUrls, loader);
  await drainFully();
  const warmMs = Date.now() - t0;
  const layout = layoutAtlas([...iconFiles].map(f => ({
    url: `data/guide-assets/${f}`, ...pngDims(f),
  })));
  let coldTiles = 0;
  for (let k = 1; k < positions.length; k++) {
    const [f, l] = visibleRange(offsets, positions[k], VIEW_H, 0);
    for (let i = f * COLS; i < Math.min(index.length, (l + 1) * COLS); i++) {
      if (!layout.rects.has(iconUrls[i])) coldTiles++;
    }
  }
  return { warmMs, coldTiles, layout };
}

const atlas = await atlasRun();
console.log(`icons ATLAS (v1.0.3): one-time warm ${atlas.warmMs} ms (single-lane model, off the scroll path), `
  + `sheet ${atlas.layout.width}x${atlas.layout.height}px, cell ${atlas.layout.cell}px, `
  + `${atlas.layout.rects.size} icons composited, fling cold tiles ${atlas.coldTiles} `
  + `(vs ${afterIcons.coldTiles} cold under the shipped per-img model)`);
if (atlas.layout.rects.size !== uniqueIconCount) {
  throw new Error(`atlas covers ${atlas.layout.rects.size} of ${uniqueIconCount} icons`);
}
if (atlas.coldTiles !== 0) {
  throw new Error(`atlas fling still showed ${atlas.coldTiles} cold tiles`);
}
console.log('icons ATLAS: the fling paints every tile from the one decoded sheet — OK');
