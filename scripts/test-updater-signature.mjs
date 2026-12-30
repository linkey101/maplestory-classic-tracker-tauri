#!/usr/bin/env node
// Phase 7 negative test: a tampered updater artifact MUST fail
// signature verification, and the genuine artifact MUST pass.
//
// Flow: sign a dummy artifact with the real updater key via
// tests/updater-verify's keytool (which mirrors `cargo tauri
// signer` on the same minisign crate version the CLI is built
// on; the BrunoPC build signs inside `cargo tauri build`), then
// verify three ways with the verify harness, which replicates
// tauri-plugin-updater's verify step with the same
// minisign-verify version:
//   1. genuine artifact          -> expect VERIFY OK
//   2. one flipped byte          -> expect VERIFY FAILED
//   3. genuine artifact, wrong
//      public key (a second,
//      throwaway keypair)        -> expect VERIFY FAILED
// Exit code 0 only if all three expectations hold.
//
// Usage: node scripts/test-updater-signature.mjs
//   [--key keys/updater.key] [--pub keys/updater.key.pub]
// The project keypair is generated with an empty password (the
// CLI's --ci behaviour): the key file itself is the secret.

import { execFileSync, spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
function arg(name, fallback) {
  const i = process.argv.indexOf('--' + name);
  return i >= 0 ? process.argv[i + 1] : fallback;
}
const keyPath = join(root, arg('key', 'keys/updater.key'));
const pubPath = join(root, arg('pub', 'keys/updater.key.pub'));
const pubkey = readFileSync(pubPath, 'utf8').trim();

const work = mkdtempSync(join(tmpdir(), 'updater-sig-test-'));
const artifact = join(work, 'artifact.bin');
const goodBytes = Buffer.from('MapleStory Classic Tracker — dummy updater artifact for the Phase 7 signature test.\n');
writeFileSync(artifact, goodBytes);

// Build the harness crate once (verify + keytool binaries).
execFileSync('cargo', ['build', '--release', '--quiet', '--manifest-path',
  join(root, 'tests/updater-verify/Cargo.toml')], { stdio: 'inherit', env: process.env });
const harness = join(root, 'tests/updater-verify/target/release/updater-verify');
const keytool = join(root, 'tests/updater-verify/target/release/updater-keytool');

// Sign with the keytool (same output the bundler's
// createUpdaterArtifacts step produces: "<file>.sig").
execFileSync(keytool, ['sign', keyPath, artifact], { stdio: 'inherit', env: process.env });
const sigPath = artifact + '.sig';

function verify(pub, sig, file) {
  const r = spawnSync(harness, [pub, sig, file], { encoding: 'utf8' });
  return { code: r.status, out: (r.stdout || '').trim() };
}

const results = [];
function expect(name, cond, detail) {
  results.push({ name, ok: cond, detail });
  console.log(`${cond ? 'PASS' : 'FAIL'}  ${name}  (${detail})`);
}

// 1. Genuine artifact verifies.
const good = verify(pubkey, sigPath, artifact);
expect('genuine artifact verifies', good.code === 0 && good.out === 'VERIFY OK', good.out);

// 2. Tampered artifact (one byte flipped) must fail.
const tampered = join(work, 'artifact-tampered.bin');
const bytes = Buffer.from(goodBytes);
bytes[10] ^= 0xff;
writeFileSync(tampered, bytes);
const bad = verify(pubkey, sigPath, tampered);
expect('tampered artifact rejected', bad.code !== 0 && bad.out.startsWith('VERIFY FAILED'), bad.out);

// 3. Wrong public key must fail: generate a throwaway keypair in
// the scratch dir and verify the genuine artifact against it.
const wrongKey = join(work, 'wrong.key');
execFileSync(keytool, ['keygen', wrongKey], { stdio: 'pipe', env: process.env });
const wrongPub = readFileSync(wrongKey + '.pub', 'utf8').trim();
const wrong = verify(wrongPub, sigPath, artifact);
expect('wrong public key rejected', wrong.code !== 0 && wrong.out.startsWith('VERIFY FAILED'), wrong.out);

const failed = results.filter(r => !r.ok);
console.log(failed.length === 0
  ? 'SIGNATURE TEST: all 3 expectations held'
  : `SIGNATURE TEST: ${failed.length} expectation(s) FAILED`);
process.exit(failed.length === 0 ? 0 : 1);
