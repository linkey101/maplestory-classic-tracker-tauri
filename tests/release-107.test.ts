// v1.0.7 (in progress, unreleased): the discovery rework
// from Bruno's Dec 31, 2026 live failure — Setup reported
// "9 screen regions found" while mesos were null, EXP never
// landed, and phantom mesos credited from game-world OCR.
// Behavioural proofs live in the Rust suites (Bruno's real
// crops are fixtures there: EXP 5,138 at 37.46%, mesos 2,026,
// the world-art pickup crop credits nothing, the one-read-
// path test). This file pins the frontend wording and the
// cross-layer wiring.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { liveStatusText, setupSummary, type ScanItemView } from '../frontend/src/setupSummary.ts';

const read = (rel: string) => readFileSync(new URL(rel, import.meta.url), 'utf8');

const item = (key: string, label: string, found: boolean, verified: boolean,
  value = '', note = ''): ScanItemView => ({ key, label, found, verified, value, note });

// ---- Setup honesty: per-region verification, no blanket count.

test('setup summary: all verified reads as complete with values', () => {
  const msg = setupSummary([
    item('exp', 'EXP', true, true, '5,138 · 37.46%'),
    item('level', 'LV badge', true, true, 'Lv 18'),
    item('pickup', 'Pickup feed', true, true, '2 lines'),
    item('meso', 'Mesos', true, true, '2,026'),
  ]);
  assert.ok(msg.startsWith('Setup complete · '), msg);
  assert.ok(msg.includes('EXP verified (5,138 · 37.46%)'), msg);
  assert.ok(msg.includes('Mesos verified (2,026)'), msg);
});

test('setup summary: missing meso is named, not hidden by a count', () => {
  const msg = setupSummary([
    item('exp', 'EXP', true, true, '5,138 · 37.46%'),
    item('level', 'LV badge', true, true, 'Lv 18'),
    item('pickup', 'Pickup feed', true, false, 'fixed feed box',
      'no pickup lines visible yet - unverified'),
    item('meso', 'Mesos', false, false, '',
      'inventory not open - open your inventory and run Setup again'),
  ]);
  assert.ok(msg.startsWith('Setup finished with gaps · '), msg);
  assert.ok(msg.includes('Mesos not found - inventory not open'), msg);
  assert.ok(msg.includes('Pickup feed located but unverified'), msg);
  assert.ok(!msg.includes('regions found'), msg);
});

test('setup summary: the tracker column builds its message from items', () => {
  const col = read('../frontend/src/TrackerColumn.svelte');
  assert.ok(col.includes('setupSummary(r.items)'), 'one-click Setup does not use setupSummary');
  assert.ok(!col.includes('screen regions found'), 'blanket region-count headline is back');
  const shell = read('../src-tauri/src/live.rs');
  assert.ok(shell.includes('"verified": item.verified'), 'scan items do not carry verified');
});

// ---- Status line: read health in plain language.

test('live status: healthy read keeps the plain message', () => {
  assert.equal(liveStatusText({ error: null, part_status: 'exp ok' }),
    'live · reading the screen');
  assert.equal(liveStatusText({ error: null, part_status: '' }),
    'live · reading the screen');
});

test('live status: a badge disagreement in part_status never surfaces', () => {
  // The badge cross-check is diagnostics evidence only while
  // EXP is healthy (the core keeps it out of part_status in
  // that case); even if a part_status string carrying it
  // reached the frontend, the status line stays the plain
  // healthy one and never mentions the badge.
  assert.equal(
    liveStatusText({
      error: null,
      part_status: 'exp ok · level: badge reads Lv 88, EXP says Lv 19',
    }),
    'live · reading the screen');
});

test('live status: failing EXP is named instead of claiming a read', () => {
  assert.equal(
    liveStatusText({ error: null, part_status: 'exp: not reading - try Setup again' }),
    'live · EXP not reading - try Setup again');
  assert.equal(liveStatusText({ error: 'game window not found', part_status: 'exp: x' }),
    'game window not found');
});

test('live status: state routes snapshots through liveStatusText', () => {
  const state = read('../frontend/src/state.svelte.ts');
  assert.ok(state.includes('ui.liveStatus = liveStatusText(s);'));
});

// ---- Cross-layer wiring pins for the Rust rework.

test('one read path: unified reader exists and the anchor search uses it', () => {
  const autoscan = read('../crates/tracker-core/src/autoscan.rs');
  assert.ok(autoscan.includes('pub fn read_exp_unified'), 'unified EXP reader missing');
  assert.ok(autoscan.includes('read_exp_unified(crop_image, templates, level, ocr)'),
    'anchor search does not use the unified reader');
  assert.ok(autoscan.includes('percent_rescue'), 'percent rescue not wired into OCR reads');
});

test('confirmation cannot starve behind the frame-hash cache', () => {
  const live = read('../crates/tracker-core/src/live.rs');
  assert.ok(live.includes('let cached_block = exp_cached && exp.confident;'),
    'cached-frame veto still blocks unconfirmed candidates');
});

test('pickup: fixed bottom-right derivation and full-line meso gate exist', () => {
  // The 1.0.7 chat-window anchor was wrong (Bruno's Dec 31,
  // 2026 screenshot: the feed is the bottom-right red box);
  // 1.0.8 derives the FIXED rect from the window edges.
  const reader = read('../crates/tracker-core/src/reader.rs');
  assert.ok(reader.includes('pub fn pickup_fixed_rect'), 'fixed pickup rect missing');
  assert.ok(!reader.includes('design_rect([110.0, 595.0, 660.0, 720.0], win)'),
    'the retired chat-window derivation is back');
  const pickup = read('../crates/tracker-core/src/pickup.rs');
  assert.ok(pickup.includes('MESO_LINE_START'), 'full-line meso gate missing');
  assert.ok(pickup.includes('is_full_meso_line(raw)'), 'meso credit is not gated on the full line');
});

test('meso: filled-box finder and rolling diagnostics exist', () => {
  const reader = read('../crates/tracker-core/src/reader.rs');
  assert.ok(reader.includes('fn meso_scan_filled'), 'filled-box meso finder missing');
  const shell = read('../src-tauri/src/live.rs');
  assert.ok(shell.includes('reader-diagnostics.jsonl'), 'diagnostics log missing');
  assert.ok(shell.includes('write_debug_dir'), 'automatic debug capture missing');
  assert.ok(shell.includes('ocr_variant_pgm'), 'multi-variant OCR missing');
});
