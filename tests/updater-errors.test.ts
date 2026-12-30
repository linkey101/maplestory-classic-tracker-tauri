import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import {
  classifyUpdateCheckError, formatUpdateError,
} from '../frontend/src/updateLogic.ts';

// Dec 30, 2026 follow-up: "Update check failed: undefined".
// tauri-plugin-updater serializes its Rust errors as plain
// strings (error.rs: serialize_str), so the JS rejection is a
// string and `(e as Error).message` was undefined. These tests
// pin the formatting and the 404 classification that replaced
// the raw `.message` read.

const read = (rel: string) => readFileSync(new URL(rel, import.meta.url), 'utf8');

// The plugin's ReleaseNotFound Display text (error.rs, plugin
// 2.14.1): what a 404 from the latest.json endpoint produces.
const RELEASE_NOT_FOUND = 'Could not fetch a valid release JSON from the remote';

test('string errors pass through as the message', () => {
  assert.equal(formatUpdateError('network unreachable'), 'network unreachable');
  assert.equal(formatUpdateError(RELEASE_NOT_FOUND), RELEASE_NOT_FOUND);
  assert.deepEqual(classifyUpdateCheckError('error sending request: dns failure'),
    { kind: 'failed', message: 'error sending request: dns failure' });
});

test('Error objects use their message', () => {
  assert.equal(formatUpdateError(new Error('boom')), 'boom');
  assert.deepEqual(classifyUpdateCheckError(new Error('boom')),
    { kind: 'failed', message: 'boom' });
});

test('objects without a message never produce "undefined"', () => {
  assert.equal(formatUpdateError({}), 'unknown error');
  assert.equal(formatUpdateError({ code: 7 }), '{"code":7}');
  assert.equal(formatUpdateError(undefined), 'unknown error');
  assert.equal(formatUpdateError(null), 'unknown error');
  for (const e of [{}, { code: 7 }, undefined, null, '', 42]) {
    const text = formatUpdateError(e);
    assert.ok(text.length > 0 && !text.includes('undefined'),
      `bad formatted error for ${String(e)}: ${text}`);
    const verdict = classifyUpdateCheckError(e);
    if (verdict.kind === 'failed') {
      assert.ok(!verdict.message.includes('undefined'));
    }
  }
});

test('objects with a message use it', () => {
  assert.equal(formatUpdateError({ message: 'plugin said no' }), 'plugin said no');
});

test('404 / release-not-found is "not published", not a failure', () => {
  assert.deepEqual(classifyUpdateCheckError(RELEASE_NOT_FOUND),
    { kind: 'not-published' });
  assert.deepEqual(classifyUpdateCheckError('404 Not Found'),
    { kind: 'not-published' });
  assert.deepEqual(classifyUpdateCheckError(new Error('Request failed: 404')),
    { kind: 'not-published' });
  assert.deepEqual(classifyUpdateCheckError({ message: 'release not found' }),
    { kind: 'not-published' });
});

test('a manifest missing this platform is a real failure, not "not published"', () => {
  const target = 'the platform `windows-x86_64` was not found in the response `platforms` object';
  const verdict = classifyUpdateCheckError(target);
  assert.equal(verdict.kind, 'failed');
  if (verdict.kind === 'failed') assert.equal(verdict.message, target);
});

test('the success and no-update outcomes stay calm', () => {
  // The check-level outcomes are wired in updater.ts: a null /
  // not-newer plugin result reports "up to date" on a manual
  // check, and the not-published outcome reports the calm
  // note. The version comparison behind them is fixture-tested
  // in updater-manifest.test.ts.
  const updater = read('../frontend/src/updater.ts');
  assert.ok(updater.includes('You are up to date'), 'up-to-date note missing');
  assert.ok(updater.includes('No updates available yet.'), 'not-published note missing');
});

test('updater.ts formats errors, never reads .message off a rejection', () => {
  const updater = read('../frontend/src/updater.ts');
  assert.ok(!updater.includes('(e as Error).message'),
    'raw .message read on a plugin rejection remains');
  assert.ok(updater.includes('classifyUpdateCheckError(e)'),
    'check errors are not classified');
  assert.ok(updater.includes('formatUpdateError(e)'),
    'install errors are not formatted');
});
