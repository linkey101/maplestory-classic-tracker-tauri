import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import {
  buildLatestJson, nsisAssetName, nsisDownloadUrl, githubAssetName, LATEST_JSON_URL, RELEASES_REPO,
} from '../scripts/latest-json.mjs';
import {
  shouldCheckOnLaunch, updateBannerKind, updateProgressPercent,
} from '../frontend/src/updateLogic.ts';

const read = (rel: string) => readFileSync(new URL(rel, import.meta.url), 'utf8');
const readJson = (rel: string) => JSON.parse(read(rel));

// ---- Version discipline: the Tauri line is strict semver from
// 1.0.0 (the updater plugin requires it), and all four manifests
// must agree or the updater compares the wrong numbers. The
// assertion is agreement-based (package.json is the reference)
// so a version bump only edits the four manifests themselves.
test('version agrees across package.json, Cargo.toml, tauri.conf.json and version.ts', () => {
  const pkg = readJson('../package.json');
  const conf = readJson('../src-tauri/tauri.conf.json');
  const cargo = read('../src-tauri/Cargo.toml');
  assert.match(pkg.version, /^\d+\.\d+\.\d+$/);
  assert.equal(conf.version, pkg.version);
  const cargoVersion = cargo.match(/^version = "([^"]+)"$/m)?.[1];
  assert.equal(cargoVersion, pkg.version);
  // The frontend's APP_VERSION constant (the updater's compare
  // baseline, change note 6) must agree with all three.
  const versionTs = read('../frontend/src/version.ts');
  assert.ok(versionTs.includes(`APP_VERSION = '${pkg.version}'`), 'APP_VERSION drifted from the manifests');
});

// ---- Updater wiring (tauri.conf.json + capabilities).
test('updater config points at the merged Tauri repo latest.json', () => {
  const conf = readJson('../src-tauri/tauri.conf.json');
  assert.deepEqual(conf.plugins.updater.endpoints, [LATEST_JSON_URL]);
  assert.ok(LATEST_JSON_URL.includes(RELEASES_REPO));
  assert.equal(conf.plugins.updater.windows.installMode, 'passive');
  assert.equal(conf.bundle.createUpdaterArtifacts, true);
  // Pubkey: present, base64-shaped, and — once the keypair exists —
  // exactly the generated public key file's contents.
  const pubkey = conf.plugins.updater.pubkey;
  assert.match(pubkey, /^[A-Za-z0-9+/=]+$/);
  const pubFile = new URL('../keys/updater.key.pub', import.meta.url);
  if (existsSync(pubFile)) {
    assert.equal(pubkey, readFileSync(pubFile, 'utf8').trim());
  }
});

test('capabilities grant updater check and process restart only', () => {
  const cap = readJson('../src-tauri/capabilities/default.json');
  assert.ok(cap.permissions.includes('updater:default'));
  assert.ok(cap.permissions.includes('process:allow-restart'));
});

// ---- Installer hardening (RUNTIME-INSTALLER.md §2).
test('NSIS stays currentUser with silent embedded WebView2 bootstrapper', () => {
  const conf = readJson('../src-tauri/tauri.conf.json');
  assert.equal(conf.bundle.windows.nsis.installMode, 'currentUser');
  assert.deepEqual(conf.bundle.windows.webviewInstallMode, { type: 'embedBootstrapper', silent: true });
  assert.equal(conf.bundle.resources['resources/tesseract'], 'tesseract');
});

test('crt-static rustflags are pinned to the windows-msvc target', () => {
  const cfgToml = read('../src-tauri/.cargo/config.toml');
  assert.ok(cfgToml.includes('[target.x86_64-pc-windows-msvc]'));
  assert.ok(cfgToml.includes('target-feature=+crt-static'));
});

// ---- latest.json generator.
test('buildLatestJson produces the updater manifest shape', () => {
  const doc = buildLatestJson({
    version: '1.0.0', notes: 'n', pubDate: new Date('2026-12-29T00:00:00Z'),
    signature: '  abc123\n', url: nsisDownloadUrl('1.0.0'),
  });
  assert.equal(doc.version, '1.0.0');
  assert.equal(doc.pub_date, '2026-12-29T00:00:00.000Z');
  assert.deepEqual(Object.keys(doc.platforms), ['windows-x86_64']);
  assert.equal(doc.platforms['windows-x86_64'].signature, 'abc123');
  assert.ok(doc.platforms['windows-x86_64'].url.includes('/releases/download/v1.0.0/'));
  assert.ok(doc.platforms['windows-x86_64'].url.includes(githubAssetName(nsisAssetName('1.0.0'))));
  assert.throws(() => buildLatestJson({ version: '1.0', signature: 'x', url: 'u' }),
    /strict semver/);
  assert.throws(() => buildLatestJson({ version: '1.0.0', signature: '', url: 'u' }),
    /signature/);
});

// ---- Updater UX logic (pure).
test('update banner mapping and progress maths', () => {
  assert.equal(updateBannerKind('available'), 'available');
  assert.equal(updateBannerKind('downloading'), 'downloading');
  assert.equal(updateBannerKind('ready'), 'ready');
  assert.equal(updateBannerKind('error'), 'error');
  assert.equal(updateBannerKind('idle'), 'none');
  assert.equal(updateBannerKind('checking'), 'none');
  assert.equal(updateBannerKind('dismissed'), 'none');
  assert.equal(updateProgressPercent(0, 0), 0);
  assert.equal(updateProgressPercent(50, 200), 25);
  assert.equal(updateProgressPercent(250, 200), 100);
  assert.equal(shouldCheckOnLaunch(true, true), true);
  assert.equal(shouldCheckOnLaunch(true, false), false);
  assert.equal(shouldCheckOnLaunch(false, true), false);
});

// ---- No background update machinery (trimmed): the updater
// module must not schedule anything periodic.
test('updater never schedules a periodic check', () => {
  const src = read('../frontend/src/updater.ts');
  assert.ok(!src.includes('setInterval'), 'updater.ts grew a periodic timer');
});

// ---- Splash (3.8): a loading cover with no forced wait. Every
// setTimeout literal in App.svelte stays well under a second; the
// only >=1s timer is the 1 s UI tick setInterval, which is not a
// splash delay.
test('splash has no minimum duration', () => {
  const app = read('../frontend/src/App.svelte');
  assert.ok(app.includes('class="splash"'), 'splash cover missing');
  assert.ok(app.includes('splashGone = true'), 'splash dismissal missing');
  for (const m of app.matchAll(/setTimeout\([^,]+,\s*(\d+)\)/g)) {
    assert.ok(Number(m[1]) < 1000, `setTimeout of ${m[1]} ms in App.svelte`);
  }
});

// ---- Font sizes (3.6, superseded by change note 9, Dec 30,
// 2026): the tokens used to derive from a window-driven
// --font-scale; Bruno asked for one fixed text size at every
// window size, so every size token is now a plain pixel value.
test('all font size tokens are fixed pixel values (note 9)', () => {
  const css = read('../frontend/src/tokens.css');
  for (const token of ['--body', '--small', '--label', '--big']) {
    const line = css.split('\n').find(l => l.trim().startsWith(token + ':'));
    assert.ok(line && /:\s*\d+px;/.test(line), `${token} is not a fixed px size`);
    assert.ok(!line.includes('var(--font-scale)'), `${token} still scales`);
  }
});
