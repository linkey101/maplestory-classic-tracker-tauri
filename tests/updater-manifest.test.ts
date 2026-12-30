import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import {
  compareSemver, evaluateLatestJson, isNewerVersion, parseLatestJson, parseSemver,
} from '../frontend/src/updateManifest.ts';
import { buildLatestJson, nsisDownloadUrl } from '../scripts/latest-json.mjs';
import { APP_VERSION } from '../frontend/src/version.ts';

// Change note 6 (Dec 30, 2026): the update system works like
// the Python version — check on launch + manual check, parse
// the release manifest, compare versions, offer the download,
// install, restart. The parse/compare path is proven here
// against a local fixture latest.json; the download/apply half
// runs through tauri-plugin-updater and needs a real SIGNED
// release from the publish pipeline (no key material in tests).

const read = (rel: string) => readFileSync(new URL(rel, import.meta.url), 'utf8');
const fixture = read('./fixtures/latest.json');

test('fixture latest.json parses and offers the update', () => {
  const doc = parseLatestJson(fixture);
  assert.equal(doc.version, '1.1.0');
  assert.ok(doc.platforms['windows-x86_64'].url.includes('/v1.1.0/'));
  const ev = evaluateLatestJson('1.0.0', fixture);
  assert.equal(ev.kind, 'available');
  if (ev.kind === 'available') {
    assert.equal(ev.version, '1.1.0');
    assert.ok(ev.notes.includes('Fixture release'));
    assert.ok(ev.url.endsWith('_x64-setup.exe'));
  }
});

test('same or older manifest versions are "current"', () => {
  const same = JSON.stringify({
    version: '1.0.0', notes: '', pub_date: '',
    platforms: { 'windows-x86_64': { signature: 'x', url: 'u' } },
  });
  assert.deepEqual(evaluateLatestJson('1.0.0', same), { kind: 'current' });
  assert.deepEqual(evaluateLatestJson('1.2.0', fixture), { kind: 'current' });
});

test('generated manifests round-trip through the evaluator', () => {
  // A version far above APP_VERSION, so the offer logic is
  // exercised whatever the current app version is.
  const doc = buildLatestJson({
    version: '9.9.9', notes: 'bugfix', pubDate: new Date('2026-12-30T00:00:00Z'),
    signature: 'c2ln', url: nsisDownloadUrl('9.9.9'),
  });
  const ev = evaluateLatestJson(APP_VERSION, JSON.stringify(doc));
  assert.equal(ev.kind, 'available');
  if (ev.kind === 'available') assert.equal(ev.version, '9.9.9');
});

test('malformed manifests are errors, never offers', () => {
  assert.equal(evaluateLatestJson('1.0.0', 'not json').kind, 'error');
  assert.equal(evaluateLatestJson('1.0.0', '{"version":"1.0"}').kind, 'error');
  assert.equal(evaluateLatestJson('1.0.0',
    '{"version":"2.0.0","platforms":{"linux-x86_64":{"signature":"x","url":"u"}}}').kind,
    'error'); // newer, but no windows artifact
  assert.throws(() => parseLatestJson('{"version":"2.0.0","platforms":{"windows-x86_64":{"signature":"","url":"u"}}}'),
    /signature or url/);
});

test('semver comparison follows the rules the updater needs', () => {
  assert.ok(parseSemver('1.0.0'));
  assert.equal(parseSemver('1.0'), null);
  assert.equal(parseSemver('v1.0.0'), null);
  assert.equal(compareSemver('1.0.0', '1.0.0'), 0);
  assert.equal(compareSemver('1.0.1', '1.0.0'), 1);
  assert.equal(compareSemver('1.10.0', '1.9.0'), 1); // numeric, not lexical
  assert.equal(compareSemver('2.0.0', '1.99.99'), 1);
  assert.equal(compareSemver('1.1.0-beta', '1.1.0'), -1);
  assert.equal(isNewerVersion('1.1.0', '1.0.0'), true);
  assert.equal(isNewerVersion('1.0.0', '1.0.0'), false);
});

test('Actions-generated latest.json shape passes the sanity gate', () => {
  // tests/fixtures/latest-actions.json is byte-for-byte the
  // shape scripts/generate-latest-json.mjs emits for the
  // GitHub Actions workflow: strict semver, pub_date ISO,
  // windows-x86_64 {signature, url} with the download URL
  // pointing at the v<version> release of the releases repo and
  // the post-rename NSIS asset name.
  const actionsFixture = read('./fixtures/latest-actions.json');
  const ev = evaluateLatestJson('1.0.0', actionsFixture);
  assert.equal(ev.kind, 'available');
  if (ev.kind === 'available') {
    assert.equal(ev.version, '1.0.1');
    assert.ok(ev.url.includes('/releases/download/v1.0.1/'));
    assert.ok(ev.url.endsWith('MapleStory%20Classic%20Tracker_1.0.1_x64-setup.exe'));
  }
  // The generator and the fixture must agree on the asset name:
  // if the bundler naming drifts, one of these two breaks.
  assert.equal(
    nsisDownloadUrl('1.0.1'),
    JSON.parse(actionsFixture).platforms['windows-x86_64'].url,
  );
});

test('the release workflow and docs are present and consistent', () => {
  const workflow = read('../.github/workflows/tauri-release.yml');
  assert.ok(workflow.includes("tags:\n      - 'tauri-v*'"), 'workflow is not tag-triggered');
  assert.ok(workflow.includes('windows-latest'), 'workflow does not build on Windows');
  assert.ok(workflow.includes('secrets.TAURI_SIGNING_PRIVATE_KEY'), 'signing secret not wired');
  // Merged layout (Dec 30, 2026): source and releases live in
  // ONE public repo, so publishing uses the built-in
  // GITHUB_TOKEN with contents: write — no cross-repo token.
  assert.ok(workflow.includes('contents: write'), 'job cannot publish without contents: write');
  assert.ok(workflow.includes('secrets.GITHUB_TOKEN'), 'publishing must use the built-in token');
  assert.ok(!workflow.includes('maplestory-classic-tracker-tauri-releases'),
    'workflow still points at the retired separate releases repo');
  assert.ok(!workflow.includes('linkey101/maplestory-classic-tracker-releases'),
    'workflow must not publish to the Python releases repo');
  assert.ok(workflow.includes('generate-latest-json.mjs'), 'latest.json generation step missing');
  // Local builds stay unsigned: the workflow must never adopt
  // the local-build override that turns updater artifacts off.
  assert.ok(!workflow.includes('tauri.local-build.json'),
    'workflow must not use the local-build config override');
  const releases = read('../RELEASES.md');
  assert.ok(releases.includes('TAURI_SIGNING_PRIVATE_KEY'), 'RELEASES.md does not document the signing secret');
  assert.ok(!releases.includes('BEGIN') && !releases.includes('untrusted comment: minisign'),
    'RELEASES.md must never carry key material');
  // The cross-repo releases token was retired by the merge:
  // no live file may reference it again.
  for (const rel of [
    '../.github/workflows/tauri-release.yml', '../RELEASES.md', '../README.md',
    '../scripts/latest-json.mjs', '../scripts/generate-latest-json.mjs',
    '../scripts/publish-tauri-release.mjs', '../src-tauri/tauri.conf.json',
    '../frontend/src/updater.ts', './fixtures/latest.json',
    './fixtures/latest-actions.json',
  ]) {
    assert.ok(!read(rel).includes('RELEASES_TOKEN'),
      `${rel} still references the retired cross-repo releases token`);
  }
});

test('the shipped flow is wired: gate, banner notes, Settings check', () => {
  const updater = read('../frontend/src/updater.ts');
  assert.ok(updater.includes('isNewerVersion(update.version, APP_VERSION)'),
    'plugin results are not re-gated through the manifest logic');
  assert.ok(updater.includes('notes: update.body'), 'release notes not carried to the banner');
  const app = read('../frontend/src/App.svelte');
  assert.ok(app.includes('ui.update.notes'), 'banner does not show release notes');
  assert.ok(app.includes("onclick={checkUpdates}"), 'menu check missing');
  const settings = read('../frontend/src/SettingsPanel.svelte');
  assert.ok(settings.includes('Check for updates'), 'Settings has no manual check');
  assert.ok(settings.includes('checkForUpdates(true)'), 'Settings check is not wired');
  assert.ok(settings.includes('Version {APP_VERSION}'), 'Settings version is not the shared constant');
});
