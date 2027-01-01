import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

// Pipeline live wiring (Jan 1, 2027): the researched reading
// pipeline (anchor -> CNN digits -> panel mesos -> fixed-box
// feed) is the LIVE reader on top of the proven WGC capture.
// These pins keep the wiring from silently reverting to the
// retired strip-reader loop, the failure shape that hid for a
// whole day in v1.0.10 (nothing recorded which path was live).

const read = (rel: string) => readFileSync(new URL(rel, import.meta.url), 'utf8');
const shell = () => read('../src-tauri/src/live.rs');
const core = () => read('../crates/tracker-core/src/live.rs');
const summary = () => read('../frontend/src/setupSummary.ts');

test('both shell workers poll through the pipeline entry point', () => {
  const src = shell();
  const calls = src.match(/poll_with_pipeline\(/g) ?? [];
  assert.ok(calls.length >= 2, `expected session + preview workers, found ${calls.length}`);
  // The retired direct poll call must not survive in the shell.
  assert.ok(!/engine\.poll\(\s*&frame/.test(src), 'a worker still calls engine.poll directly');
});

test('every diagnostics heartbeat records the read path and anchor score', () => {
  const src = shell();
  assert.ok(src.includes('"path": outcome.read_path'), 'heartbeat missing the read path');
  assert.ok(src.includes('"anchor_score": outcome.anchor_score'), 'heartbeat missing the anchor score');
  assert.ok(src.includes('"kind": "read_path"'), 'read-path transition log entry missing');
});

test('Setup runs the anchor check and merges its read-backs', () => {
  const src = shell();
  assert.ok(src.includes('pipeline::anchor_check'), 'run_scan does not run the anchor check');
  assert.ok(src.includes('"Buttons anchor"'), 'anchor checklist item missing');
  assert.ok(src.includes('"anchor": anchor_check'), 'scan log entry missing the anchor result');
});

test('the core engine exposes the pipeline poll with path + score on the outcome', () => {
  const src = core();
  assert.ok(src.includes('pub fn poll_with_pipeline'), 'poll_with_pipeline missing');
  assert.ok(src.includes('pub read_path: String'), 'PollOutcome.read_path missing');
  assert.ok(src.includes('pub anchor_score: Option<f64>'), 'PollOutcome.anchor_score missing');
  assert.ok(src.includes('ANCHOR_MISS_SURFACE'), 'anchor-miss surface threshold missing');
});

test('live status names a sustained anchor miss in plain language', () => {
  const src = summary();
  assert.ok(src.includes("part_status.includes('anchor:')"), 'liveStatusText has no anchor branch');
  assert.ok(
    src.includes('live · status bar not found - using the backup reader'),
    'anchor-miss status wording missing',
  );
  // The anchor branch must come after the EXP branch (an EXP
  // failure is the more specific diagnosis).
  const expAt = src.indexOf("part_status.includes('exp:')");
  const anchorAt = src.indexOf("part_status.includes('anchor:')");
  assert.ok(expAt >= 0 && anchorAt > expAt, 'anchor branch must follow the exp branch');
});
