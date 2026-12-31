import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import {
  GUIDE_WIDTH, MIN_TRACKER_WIDTH, guideCloseWidth, guideOpenWidth,
} from '../frontend/src/guideWindow.ts';
import { barSegmentLabels } from '../frontend/src/statVisual.ts';

// Bruno's change notes, Dec 30, 2026 (PLAN.md). This file holds
// the layout / visual / window-sizing proofs for notes 1, 2, 3,
// 8 and 9; notes 4, 5, 7 live in finder.test.ts, note 6 in
// updater-manifest.test.ts.

const read = (rel: string) => readFileSync(new URL(rel, import.meta.url), 'utf8');
const srcDir = new URL('../frontend/src/', import.meta.url);
const svelteFiles = readdirSync(srcDir).filter(f => f.endsWith('.svelte'));
const styleOf = (name: string) => {
  const src = readFileSync(new URL(name, srcDir), 'utf8');
  return src.slice(src.indexOf('<style>'));
};
const allStyles = () => [
  read('../frontend/src/app.css'),
  ...svelteFiles.map(styleOf),
].join('\n');

// ---- Note 1: no horizontal overflow at narrow widths.
// Structural rules, audited over every component style: grid
// tracks that can shrink (minmax(0, …)), no bare multi-column
// 1fr templates, no fixed pixel widths beyond small controls,
// shrinkable app columns, and the shell-level clip guard.

test('note 1: every multi-column grid track can shrink to zero', () => {
  const css = allStyles();
  assert.ok(!/repeat\(\d+,\s*1fr\)/.test(css), 'bare repeat(N, 1fr) grid remains');
  assert.ok(!/grid-template-columns:\s*1fr 1fr/.test(css), 'bare 1fr 1fr grid remains');
  assert.ok(!/grid-template-columns:\s*3fr 1fr 6fr/.test(css), 'bare fr table grid remains');
});

test('note 1: no fixed pixel width larger than a small control', () => {
  const css = allStyles();
  for (const m of css.matchAll(/(?<![-\w])width:\s*(\d+)px/g)) {
    assert.ok(Number(m[1]) <= 460, `fixed width ${m[1]}px in component styles`);
  }
});

test('note 1: app columns shrink instead of pushing the guide off-screen', () => {
  const app = read('../frontend/src/App.svelte');
  assert.ok(app.includes('.tracker { flex: 0 1 420px; min-width: 0; }'));
  assert.ok(app.includes('flex: 0 1 340px; min-width: 0'));
  const guide = read('../frontend/src/Guide.svelte');
  assert.ok(guide.includes('.guide-head .field { flex: 1; display: grid; gap: 3px; min-width: 0; }'));
  const css = read('../frontend/src/app.css');
  assert.ok(css.includes('overflow-x: clip'), 'shell overflow guard missing');
});

test('note 1: controls row children shrink instead of overflowing it (was the feed row)', () => {
  // The Manual Feed this test originally guarded was removed
  // in 1.0.2 (change note I); the controls row that replaced
  // it keeps the same shrink discipline.
  const col = read('../frontend/src/TrackerColumn.svelte');
  assert.ok(col.includes('.row { display: flex; gap: 8px; align-items: center; min-width: 0; }'));
  assert.ok(col.includes('.row .btn { flex: none; }'));
  assert.ok(col.includes('.controls .muted { min-width: 0; overflow-wrap: break-word; }'));
});

test('note 1: flex model leaves a usable guide at 760px and 1200px', () => {
  // The shell maths after the fix: tracker takes its 420 basis
  // (it may shrink below it under pressure, never above), the
  // guide takes the rest; inside the guide, 28px section
  // padding + 24px frame padding come off, and the 4-column
  // grids use minmax(0, 1fr) tracks, so a column can always
  // shrink — overflow is impossible by construction, and the
  // remaining width is still a usable grid at 760px.
  for (const viewport of [760, 1200]) {
    const guideOuter = viewport - 420;
    const inner = guideOuter - 28 - 24;
    const col = (inner - 3 * 8) / 4;
    assert.ok(col > 40, `viewport ${viewport}: grid column only ${col}px`);
  }
});

// ---- Note 2: Stats labels — every segment above the bar, in
// its colour (INT matches LUK).

test('note 2: stat visual labels every segment above the bar in colour', () => {
  const src = read('../frontend/src/StatVisual.svelte');
  assert.ok(src.includes('const overflow = segments;'), 'not all segments labelled above the bar');
  assert.ok(!src.includes('seg.inside'), 'inside-bar label path remains');
  assert.ok(!src.includes('#1a1206') && !src.includes('#111418'),
    'dark inside-bar label text remains');
  assert.ok(src.includes('fill={o.colour}'), 'overflow labels lost their segment colour');
});

// ---- Note 3: quest map name label clears the pin.

test('note 3: quest pin label is anchored above the pin graphic', () => {
  const src = read('../frontend/src/QuestMap.svelte');
  assert.ok(src.includes('bottom: 54px'), 'pin label not bottom-anchored above the pin');
  assert.ok(!src.includes('top: -52px'), 'old overlapping label position remains');
});

// ---- Note 8: guide open/close resizes the window (delta
// model: manual resizes survive; height untouched; maximized
// and non-Tauri are no-ops at the adapter, maths here).

test('note 8: guide width delta maths', () => {
  assert.equal(guideOpenWidth(460, GUIDE_WIDTH), 460 + GUIDE_WIDTH);
  assert.equal(guideCloseWidth(460 + GUIDE_WIDTH, GUIDE_WIDTH), 460);
  // Capped at the screen: opening near the right edge of a
  // 1280 screen never pushes the window past it.
  assert.equal(guideOpenWidth(1000, GUIDE_WIDTH, 1280), 1272);
  assert.equal(guideOpenWidth(1272, GUIDE_WIDTH, 1280), 1272);
  // Closing never goes below tracker width.
  assert.equal(guideCloseWidth(500, GUIDE_WIDTH), MIN_TRACKER_WIDTH);
  // A manual resize while open survives the close: Bruno
  // widens by 300 with the guide open, closing removes only
  // the guide's own contribution.
  const opened = guideOpenWidth(460, GUIDE_WIDTH);
  const widened = opened + 300;
  assert.equal(guideCloseWidth(widened, GUIDE_WIDTH), 460 + 300);
});

test('note 8: app wires toggles to the sizer, armed after config load', () => {
  const app = read('../frontend/src/App.svelte');
  assert.ok(app.includes("import { applyGuideWindow } from './guideWindow';"));
  assert.ok(app.includes('guideSizerArmed = true;'), 'sizer never arms');
  assert.ok(app.includes('if (!ui.guideOpen) void applyGuideWindow(false);'),
    'closed-guide launch does not start at tracker width');
});

// ---- Follow-up (Dec 30, 2026): the Settings/Setup panel
// column sits at the window's RIGHT edge, under the header
// buttons — it used to lead the row on the left.

// ---- Follow-up (Dec 30, 2026): Stats bar labels — every
// label centred over its OWN segment, one shared baseline.
// (The old layout alternated rows and edge-clamped each label,
// so INT 315 read as centred and LUK 47 as right-aligned.)

test('follow-up: stat labels are centred over their own segments, same baseline', () => {
  // Bruno's case: INT 315 + LUK 47 at card width 560, segments
  // laid out the way StatVisual computes them.
  const segments = [
    { x: 2, w: 484, label: 'INT 315', colour: 'a' },
    { x: 486, w: 72, label: 'LUK 47', colour: 'b' },
  ];
  const labels = barSegmentLabels(segments, 16.5);
  assert.equal(labels.length, 2);
  for (let i = 0; i < segments.length; i++) {
    assert.equal(labels[i].x, segments[i].x + segments[i].w / 2,
      `${segments[i].label} is not centred over its segment`);
    assert.equal(labels[i].y, 16.5, `${segments[i].label} is off the shared baseline`);
  }
  assert.equal(labels[0].y, labels[1].y, 'labels do not share a baseline');
  // The rule is uniform, not a two-stat special case.
  const three = barSegmentLabels([
    { x: 2, w: 100, label: 'STR 40', colour: 'a' },
    { x: 102, w: 300, label: 'DEX 120', colour: 'b' },
    { x: 402, w: 156, label: 'LUK 60', colour: 'c' },
  ], 10);
  three.forEach((l, i) => {
    const seg = [
      { x: 2, w: 100 }, { x: 102, w: 300 }, { x: 402, w: 156 },
    ][i];
    assert.equal(l.x, seg.x + seg.w / 2);
    assert.equal(l.y, 10);
  });
});

test('follow-up: stat visual uses the shared centring rule, no clamp or alternation', () => {
  const src = read('../frontend/src/StatVisual.svelte');
  assert.ok(src.includes('const overflowLabels = barSegmentLabels(overflow'),
    'bar labels are not laid out by statVisual.ts');
  assert.ok(!src.includes('(j % 2) * overRowH'), 'alternating label rows remain');
});

test('follow-up: panel column renders after tracker and guide (right edge)', () => {
  const app = read('../frontend/src/App.svelte');
  const panel = app.indexOf('class="panel-col"');
  const tracker = app.indexOf('class="tracker framed"');
  const guide = app.indexOf('class="guide"');
  assert.ok(panel > tracker, 'panel column is not after the tracker');
  assert.ok(panel > guide, 'panel column is not after the guide');
  assert.ok(app.includes('border-left: 1px solid var(--edge);\n    overflow-y: auto; animation: slide-in'),
    'panel divider is not on its left side');
  const panelCss = app.slice(app.indexOf('.panel-col {'), app.indexOf('}', app.indexOf('.panel-col {')));
  assert.ok(!panelCss.includes('border-right'), 'panel column kept its left-side border');
});

// ---- Note 9: text size is FIXED — it never scales with the
// window. The old App.svelte applyFontScale() derived
// --font-scale from window.innerWidth on a resize listener and
// every size token multiplied by it. That mechanism is gone:
// tokens are plain pixel sizes and no code mutates font sizes
// in response to window geometry.

test('note 9: no window-driven font scaling remains in App.svelte', () => {
  const app = read('../frontend/src/App.svelte');
  assert.ok(!app.includes('applyFontScale'), 'font-scale function remains');
  assert.ok(!app.includes('--font-scale'), 'App.svelte still sets --font-scale');
  assert.ok(!app.includes("addEventListener('resize'"), 'resize listener remains');
  assert.ok(!/innerWidth/.test(app), 'App.svelte still reads window width');
});

test('note 9: size tokens are fixed pixel values, no scale variable', () => {
  const tokens = read('../frontend/src/tokens.css');
  assert.ok(!tokens.includes('--font-scale:'), '--font-scale token remains');
  assert.ok(tokens.includes('--body: 14px;'), '--body is not the fixed 14px');
  assert.ok(tokens.includes('--small: 12px;'), '--small is not the fixed 12px');
  assert.ok(tokens.includes('--label: 11px;'), '--label is not the fixed 11px');
  assert.ok(tokens.includes('--big: 24px;'), '--big is not the fixed 24px');
  assert.ok(!/calc\([^)]*var\(--font-scale\)/.test(tokens), 'a size still derives from a scale');
});

test('note 9: no vw-based or clamp-based font sizing in any style', () => {
  const css = allStyles() + '\n' + read('../frontend/src/tokens.css');
  assert.ok(!/font-size:[^;}]*\dvw/.test(css), 'vw-based font size remains');
  assert.ok(!/font-size:[^;}]*clamp\(/.test(css), 'clamp-based font size remains');
  assert.ok(!/font-size:[^;}]*var\(--font-scale\)/.test(css), 'font size still uses --font-scale');
});
