// v1.0.8 (in progress, unreleased): preview counting, scan
// level parity, meso note accuracy, meso display latency,
// the FIXED bottom-right pickup region, and inventory-delta
// meso accounting with feed cross-check (Bruno's design,
// Dec 31, 2026). Behavioural proofs live in the Rust suites
// (preview-mode engine polls, the MesoLedger fixtures, the
// scan integration test on a composed frame, the red-box
// jitter fixture) and in the stress run (preview counting at
// the UI level, meso total moving on the next snapshot).
// This file pins the cross-layer wiring and the wording.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { setupSummary, type ScanItemView } from '../frontend/src/setupSummary.ts';

const read = (rel: string) => readFileSync(new URL(rel, import.meta.url), 'utf8');

const item = (key: string, label: string, found: boolean, verified: boolean,
  value = '', note = ''): ScanItemView => ({ key, label, found, verified, value, note });

// ---- 1. Preview counting: wiring from the Rust poller to
// the idle cards.

test('1.0.8 preview: the Rust preview snapshot carries the counting fields', () => {
  const live = read('../src-tauri/src/live.rs');
  assert.ok(live.includes('pub gained_exp: i64'), 'preview snapshot lacks gained_exp');
  assert.ok(live.includes('pub pickup_mesos: i64'), 'preview snapshot lacks pickup_mesos');
  assert.ok(live.includes('pub recent_gains: Vec<RecentGain>'), 'preview snapshot lacks gain ticks');
  // The preview snapshot is built from the same snapshot
  // builder the session uses, so the numbers can never
  // disagree in method.
  assert.ok(live.includes('snapshot_from_engine(&mut engine, now, outcome.level_up)'),
    'preview does not reuse snapshot_from_engine');
  // Engine setup parity: detector monsters are applied in
  // BOTH workers (session start and preview start).
  const parity = live.split('engine.set_detector_monsters(data.detector_monsters.clone());').length - 1;
  assert.equal(parity, 2, 'detector monsters not applied in both workers');
  assert.ok(live.includes('engine.set_manual_monster(&field_text(&cfg, "monster"), saved_exp);'),
    'manual monster override missing from a worker');
});

test('1.0.8 preview: the frontend renders counting + the state line', () => {
  const state = read('../frontend/src/state.svelte.ts');
  assert.ok(state.includes('pickup_mesos?: number'), 'TS preview snapshot lacks pickup_mesos');
  assert.ok(state.includes('gained_exp?: number'), 'TS preview snapshot lacks gained_exp');
  const column = read('../frontend/src/TrackerColumn.svelte');
  assert.ok(column.includes('preview · counting'), 'the preview state line is missing');
  assert.ok(column.includes('preview.pickup_mesos ?? 0'), 'idle mesos card is not fed by the preview');
  assert.ok(column.includes('preview.gained_exp ?? 0'), 'idle EXP gained card is not fed by the preview');
  assert.ok(column.includes('Counting now; press Start for a timed session.'),
    'the Setup completion wording still implies nothing counts before Start');
  assert.ok(!column.includes('Press Start when you are in game.'),
    'the old Start-trap wording is back');
});

// ---- 2. Scan level parity: one unified read.

test('1.0.8 level: the scan verifies through the live read chain', () => {
  const live = read('../crates/tracker-core/src/live.rs');
  assert.ok(live.includes('pub fn read_level_image'), 'the unified level read is missing');
  const autoscan = read('../crates/tracker-core/src/autoscan.rs');
  assert.ok(autoscan.includes('crate::live::read_level_image'),
    'the scan does not use the unified level read');
  assert.ok(autoscan.includes('"not located · manual kept"'),
    'the scan still claims a read failure for a region it never tried');
});

// ---- 3. Meso scan notes: one plain vocabulary.

test('1.0.8 meso notes: the four outcomes are named in plain language', () => {
  const autoscan = read('../crates/tracker-core/src/autoscan.rs');
  for (const note of [
    'shop or trade window open - close it and run Setup again',
    'amount unreadable · manual kept',
    'only the bottom status strip matched - open your inventory and run Setup again',
    'inventory not open - open your inventory and run Setup again',
  ]) {
    assert.ok(autoscan.includes(note), `meso note missing: ${note}`);
  }
  assert.ok(!autoscan.includes('"inventory closed or unreadable · open your inventory and run Setup again"'),
    'the old conflated meso note is back');
  assert.ok(!autoscan.includes('"status strip rejected · manual kept"'),
    'the old strip note is back');
});

test('1.0.8 meso notes: a located-but-unreadable panel reads as unverified', () => {
  const msg = setupSummary([
    item('exp', 'EXP', true, true, '5,138 · 37.46%'),
    item('level', 'LV badge', true, true, 'Lv 18'),
    item('pickup', 'Pickup feed', true, true, '2 lines'),
    item('meso', 'Mesos', true, false, '', 'amount unreadable · manual kept'),
  ]);
  assert.ok(msg.includes('Mesos located but unverified - amount unreadable · manual kept'), msg);
});

// ---- 4. Meso display latency: the hash must see one new
// feed line.

test('1.0.8 frame hash: fine enough for the pickup crop', () => {
  const reader = read('../crates/tracker-core/src/reader.rs');
  assert.ok(reader.includes('for oy in 0..32u32') && reader.includes('for ox in 0..64u32'),
    'frame_hash is not at 64x32');
  assert.ok(!reader.includes('32x16 box downscale'), 'the coarse hash comment is back');
});

// ---- 5/6/7. Fixed pickup region: the bottom-right box,
// never searched, never stored.

test('1.0.8 pickup: fixed rect, forced in resolve, dropped on load', () => {
  const reader = read('../crates/tracker-core/src/reader.rs');
  assert.ok(reader.includes('pub fn pickup_fixed_rect'), 'fixed pickup rect missing');
  assert.ok(reader.includes('out.insert("pickup".into(), pickup_fixed_rect(win));'),
    'resolve_regions does not force the fixed rect');
  const autoscan = read('../crates/tracker-core/src/autoscan.rs');
  assert.ok(autoscan.includes('crate::reader::pickup_fixed_rect(rect)'),
    'the scan does not verify the fixed rect');
  assert.ok(autoscan.includes('discovered.remove("pickup")'),
    'the scan can still persist a discovered pickup region');
  assert.ok(autoscan.includes('if key == "pickup" {\n            continue;'),
    'repair no longer drops every stored pickup region');
});

test('1.0.8 pickup: the manual region dropdown does not offer pickup', () => {
  const panel = read('../frontend/src/SetupPanel.svelte');
  assert.ok(panel.includes("['exp', 'level', 'meso', 'minimap', 'identity']"),
    'the region dropdown still offers the fixed pickup region for manual set');
});

// ---- 8. Inventory-delta meso accounting with feed
// cross-check (Bruno's design).

test('1.0.8 meso ledger: reconciliation exists and is auditable', () => {
  const pickup = read('../crates/tracker-core/src/pickup.rs');
  assert.ok(pickup.includes('pub struct MesoLedger'), 'the meso ledger is missing');
  assert.ok(pickup.includes('pub struct MesoDiscrepancy'), 'discrepancies are not modelled');
  assert.ok(pickup.includes('fn shares_significant_token'),
    'the item distinctive-token gate is missing');
  const live = read('../crates/tracker-core/src/live.rs');
  assert.ok(live.includes('meso_ledger.on_anchor'), 'the engine never anchors the ledger');
  assert.ok(live.includes('pub fn meso_picked_up'), 'the displayed total does not come from the ledger');
  const shell = read('../src-tauri/src/live.rs');
  assert.ok(shell.includes('pickup_mesos: engine.meso_picked_up()'),
    'the snapshot still sends the raw feed series as pickups');
  assert.ok(shell.includes('"meso_discrepancy"'), 'discrepancies are not written to the diagnostics log');
  assert.ok(shell.includes('mesos_picked_up: engine.meso_picked_up()'),
    'the saved CSV row does not record the ledger total');
});
