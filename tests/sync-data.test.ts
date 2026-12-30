import { test } from 'node:test';
import assert from 'node:assert/strict';
import { cpSync, mkdirSync, mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';

const here = dirname(fileURLToPath(import.meta.url));
const scriptSrc = join(here, '..', 'scripts', 'sync-data.mjs');

// Copy the real script into a throwaway tree shaped like the prototype
// (scripts/ + frontend/public/data/) so its path maths run unchanged.
function stage(withBundledData: boolean) {
  const root = mkdtempSync(join(tmpdir(), 'sync-data-test-'));
  mkdirSync(join(root, 'scripts'), { recursive: true });
  cpSync(scriptSrc, join(root, 'scripts', 'sync-data.mjs'));
  mkdirSync(join(root, 'frontend', 'public', 'data'), { recursive: true });
  if (withBundledData) {
    writeFileSync(join(root, 'frontend', 'public', 'data', 'guide-data.json'), '{}');
  }
  return join(root, 'scripts', 'sync-data.mjs');
}

function run(script: string, args: string[] = []) {
  return spawnSync(process.execPath, [script, ...args], { encoding: 'utf8' });
}

// Shipped-package case: no Python source reachable, bundled data
// present -> exit 0 with the "using bundled data" message.
test('sync-data exits 0 with bundled data when the Python source is absent', () => {
  const res = run(stage(true));
  assert.equal(res.status, 0, res.stderr);
  assert.match(res.stdout, /using bundled data/);
});

// Nothing to sync and nothing bundled -> loud failure.
test('sync-data exits 1 when neither source nor bundled data exists', () => {
  const res = run(stage(false));
  assert.equal(res.status, 1);
  assert.match(res.stderr, /No guide-data\.json/);
});

// An explicit path is a dev instruction: a wrong one fails loudly
// even when bundled data exists.
test('sync-data exits 1 for an explicitly given wrong path', () => {
  const res = run(stage(true), [join(tmpdir(), 'no-such-python-app')]);
  assert.equal(res.status, 1);
  assert.match(res.stderr, /No guide-data\.json/);
});

// An explicit good path still syncs.
test('sync-data copies from an explicitly given good path', () => {
  const script = stage(false);
  const pyApp = mkdtempSync(join(tmpdir(), 'sync-data-src-'));
  mkdirSync(join(pyApp, 'data'), { recursive: true });
  writeFileSync(join(pyApp, 'data', 'guide-data.json'), '{"ok":true}');
  const res = run(script, [pyApp]);
  assert.equal(res.status, 0, res.stderr);
  assert.match(res.stdout, /Synced /);
});
