import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

// Release 1.0.2 proofs (Bruno's field report on 1.0.1 + change
// notes I and J). Behavioural proofs live in the Rust suites
// (live/migration) and the stress harness (DOM); this file
// pins the wiring those behaviours hang off, so a refactor
// cannot quietly reintroduce the 1.0.1 failure shapes:
// a shadow gate on the display, a migration writing a file
// the app never reads, silent buttons, and the Manual Feed.

const read = (rel: string) => readFileSync(new URL(rel, import.meta.url), 'utf8');
const col = () => read('../frontend/src/TrackerColumn.svelte');
const state = () => read('../frontend/src/state.svelte.ts');

// ---- A. The shadow gate must not gate the UI.

test('A: no promotion language reaches the live status line', () => {
  assert.ok(!state().includes("ui.liveStatus = 'shadow"), 'shadow status still assigned');
  // 1.0.7 rework: the status line is computed by
  // liveStatusText, which still yields the plain reading
  // message for a healthy read but names a failing EXP read
  // (see tests/release-107.test.ts).
  assert.ok(state().includes('ui.liveStatus = liveStatusText(s);'),
    'live status is not routed through liveStatusText');
});

test('A: the Rust snapshot speaks the field names the UI reads', () => {
  const live = read('../src-tauri/src/live.rs');
  // Jan 1, 2027 removal: the Drops/Detection views are gone
  // from the snapshot entirely (session drops, the detector
  // and kill accounting were scrapped); the pin now holds
  // their absence, so a refactor cannot quietly reintroduce
  // them.
  assert.ok(!live.includes('DropsView'), 'DropsView is back in the shell snapshot');
  assert.ok(!live.includes('DetectionView'), 'DetectionView is back in the shell snapshot');
  assert.ok(!live.includes('pub kills'), 'kills are back in the shell snapshot');
});

test('A: the core live engine drives from the render reader', () => {
  const live = read('../crates/tracker-core/src/live.rs');
  assert.ok(live.includes('let promoted = true;'), 'engine no longer starts promoted');
  assert.ok(live.includes('render_reading(&image, level)'), 'render-driven path missing');
});

// ---- B. Migration targets the file the app actually loads.

test('B: migration writes tracker-config.json, the app config name', () => {
  const mig = read('../crates/tracker-core/src/migration.rs');
  assert.ok(mig.includes('pub const APP_CONFIG_NAME: &str = "tracker-config.json"'));
  assert.ok(mig.includes('candidate_python_data_dirs'), 'candidate search missing');
  assert.ok(mig.includes('MapleStory Classic Tracker'), 'Projects path shape missing');
});

test('B: first-run migration is wired into shell startup', () => {
  const lib = read('../src-tauri/src/lib.rs');
  assert.ok(lib.includes('run_first_run_migration'), 'startup migration missing');
  assert.ok(lib.includes('migration_report'), 'migration report command missing');
});

// ---- C. Buttons surface their outcomes.

test('C: region Set reports invalid input instead of returning silently', () => {
  const panel = read('../frontend/src/SetupPanel.svelte');
  assert.ok(panel.includes('Enter all four numbers'), 'region feedback missing');
  assert.ok(panel.includes('regionMsg'), 'region message state missing');
});

test('C: config save failures surface in the UI state', () => {
  assert.ok(state().includes('persistError'), 'persistError missing from ui state');
  assert.ok(state().includes('could not be saved'), 'persistConfig does not record failures');
});

test('C: always-on-top failures surface instead of vanishing', () => {
  const panel = read('../frontend/src/SettingsPanel.svelte');
  assert.ok(panel.includes('setAlwaysOnTop'), 'settings not using the throwing helper');
  assert.ok(!panel.includes('?.getCurrentWindow()'), 'silent optional-chain call remains');
});

// ---- I. Manual Feed replaced by the one-click Setup button.

test('I: the Manual Feed is gone from the tracker column', () => {
  const c = col();
  assert.ok(!c.includes('Manual feed'), 'Manual feed label remains');
  assert.ok(!c.includes('bind:value={expInput}'), 'EXP input remains');
  assert.ok(!c.includes('bind:value={pickupInput}'), 'pickup input remains');
  assert.ok(!c.includes('Read EXP'), 'Read EXP button remains');
  assert.ok(!c.includes('Add line'), 'Add line button remains');
});

test('I: the Setup button runs the one-click setup path', () => {
  const c = col();
  assert.ok(c.includes('runOneClickSetup'), 'one-click setup handler missing');
  assert.ok(c.includes("invoke<ScanResult>('auto_scan')"), 'setup does not run auto scan');
  assert.ok(c.includes('Setting up'), 'setup progress text missing');
  // 1.0.7 rework: the success wording is built by
  // setupSummary (per-region verification) in setupSummary.ts;
  // the blanket 'Setup complete · N regions found' headline
  // is gone by design (see release-107.test.ts).
  const summary = read('../frontend/src/setupSummary.ts');
  assert.ok(summary.includes('Setup complete'), 'setup success text missing');
  assert.ok(c.includes('setupSummary(r.items)'), 'setup does not use the summary builder');
  assert.ok(c.includes('Setup failed'), 'setup failure text missing');
  // The scan writes config on the Rust side; the column must
  // reload it or the next save clobbers the scan's work.
  assert.ok(c.includes('await loadConfig()'), 'setup does not reload config');
});

// ---- J. One Start/Pause, beside Setup, label follows state.

test('J: exactly one main-screen Start/Pause, in the tracker column', () => {
  const app = read('../frontend/src/App.svelte');
  assert.ok(!app.includes('toggleStart'), 'header still carries a Start/Pause');
  const c = col();
  assert.ok(c.includes("{ui.liveOn ? 'Pause' : 'Start'}"), 'label does not follow live state');
  assert.ok(c.includes('void toggleLive()'), 'button not wired to the shared toggle');
});

test('J: the controls row renders outside the live/manual card swap', () => {
  const c = col();
  const controlsAt = c.indexOf('class="card controls"');
  const liveSwapAt = c.indexOf('{#if live}');
  assert.ok(controlsAt > 0 && liveSwapAt > 0 && controlsAt < liveSwapAt,
    'controls are inside the conditional card block, so Pause would vanish while live');
  const row = c.slice(controlsAt, liveSwapAt);
  assert.ok(row.includes('toggleLive') && row.includes('runOneClickSetup'),
    'Start/Pause and Setup are not in the same controls row');
});

test('J: the Setup panel shares the same live toggle', () => {
  const panel = read('../frontend/src/SetupPanel.svelte');
  assert.ok(panel.includes('toggleLive, ui }'), 'panel does not import the shared toggle');
  assert.ok(!panel.includes("invoke<string>('live_start')"), 'panel still hand-rolls live start');
});

// ---- G/H. Fresh-user and share-readiness pins.

test('G: the header never falls back to a hard-coded character', () => {
  const app = read('../frontend/src/App.svelte');
  assert.ok(!app.includes("'BadFrog'"), 'hard-coded sample character remains');
  assert.ok(app.includes("fields.character || 'Character'"), 'neutral fallback missing');
});

test('G: a fresh user can set character and class by hand', () => {
  const panel = read('../frontend/src/SetupPanel.svelte');
  assert.ok(panel.includes("setField('character'"), 'character field missing in Setup');
  assert.ok(panel.includes("setField('job'"), 'class field missing in Setup');
});

test('G1: the workflow takes its title and notes from the notes file', () => {
  const wf = read('../.github/workflows/tauri-release.yml');
  assert.ok(wf.includes('release-notes/v$version.json'), 'workflow does not load the notes file');
  assert.ok(wf.includes('steps.notes.outputs.short'), 'latest.json notes not wired to the notes file');
  assert.ok(wf.includes('body_path: release-body.md'), 'release body not wired to the notes file');
  assert.ok(!wf.includes('(Tauri)'), 'workflow still carries the (Tauri) suffix');
  const pub = read('../scripts/publish-tauri-release.mjs');
  assert.ok(!pub.includes('(Tauri)'), 'manual publish fallback still carries the (Tauri) suffix');
});

test('G1: a notes file exists for the app version, with person-facing text', () => {
  const version = read('../frontend/src/version.ts').match(/APP_VERSION = '([^']+)'/)?.[1];
  assert.ok(version, 'APP_VERSION not found');
  const doc = JSON.parse(read(`../release-notes/v${version}.json`));
  assert.equal(doc.version, version, 'notes file version drifts from the app version');
  assert.ok(doc.short && doc.short.length > 20, 'short note missing or trivial');
  assert.ok(doc.body && doc.body.length > 200, 'full notes missing or trivial');
  assert.ok(!doc.short.includes('(Tauri)') && !doc.body.includes('(Tauri)'),
    'notes still carry the (Tauri) suffix');
});

test('H: no prototype wording in the shipped UI sources', () => {
  for (const rel of [
    '../frontend/src/App.svelte', '../frontend/src/TrackerColumn.svelte',
    '../frontend/src/SettingsPanel.svelte', '../frontend/src/SetupPanel.svelte',
    '../frontend/src/state.svelte.ts', '../frontend/src/core.ts', '../frontend/src/tauri.ts',
  ]) {
    assert.ok(!/prototype/i.test(read(rel)), `prototype wording remains in ${rel}`);
  }
});
