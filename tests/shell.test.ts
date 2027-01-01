import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { GUIDE_TABS, TAB_ICONS } from '../frontend/src/data.ts';
import { ICONS } from '../frontend/src/icons.ts';

const read = (rel: string) => readFileSync(new URL(rel, import.meta.url), 'utf8');

// Phase 2 structure gates (PLAN.md Phase 2): the guide is exactly
// the four current Python tabs, every tab has a real vector icon,
// and tokens.css carries the Python theme constants verbatim.
test('guide tabs are exactly Skills/Build/Quest Helper/Finder', () => {
  assert.deepEqual([...GUIDE_TABS], ['Skills', 'Build', 'Quest Helper', 'Finder']);
  for (const t of GUIDE_TABS) assert.ok(ICONS[TAB_ICONS[t]], `icon for ${t}`);
});

test('icon set covers the Python vector glyphs used by the shell', () => {
  for (const name of ['gear', 'menu', 'close', 'guide', 'play', 'pause', 'check',
    'chevron-down', 'chevron-up', 'back', 'refresh', 'sliders', 'coin', 'camera',
    'search', 'wand', 'shield', 'scroll', 'target', 'hammer', 'chart', 'scan', 'grid']) {
    assert.ok(ICONS[name], `missing icon ${name}`);
    assert.ok(ICONS[name].prims.length > 0);
  }
});

test('tokens.css carries the Python theme constants', () => {
  const css = read('../frontend/src/tokens.css');
  for (const hex of ['#111418', '#1b2027', '#2c343f', '#232a33', '#f2f4f7',
    '#9aa4b2', '#ffb454', '#1a1206', '#4cc38a', '#e5534b', '#454f5c']) {
    assert.ok(css.includes(hex), `token missing ${hex}`);
  }
});

test('tauri shell points at the Vite build output', () => {
  const conf = JSON.parse(read('../src-tauri/tauri.conf.json'));
  assert.equal(conf.build.frontendDist, '../frontend/dist');
  assert.equal(conf.build.devUrl, 'http://localhost:1420');
  assert.equal(conf.app.withGlobalTauri, true);
});

// The shipped package carries fully synced data, so the Tauri build
// must not gate on sync-data finding the Python app (BrunoPC build
// failure, Dec 30): beforeBuildCommand is the frontend build only.
test('tauri build does not depend on sync-data', () => {
  const conf = JSON.parse(read('../src-tauri/tauri.conf.json'));
  assert.equal(conf.build.beforeBuildCommand, 'npm run build');
});

// Trimmed scope guard (Bruno, Dec 29): the Tauri UI must not grow
// the trimmed features back. Checks component sources for the
// user-facing labels of the trimmed items.
test('trimmed features are absent from the UI sources', () => {
  const sources = [
    '../frontend/src/App.svelte', '../frontend/src/TrackerColumn.svelte',
    '../frontend/src/Guide.svelte', '../frontend/src/SkillsTab.svelte',
    '../frontend/src/BuildTab.svelte', '../frontend/src/QuestsTab.svelte',
    '../frontend/src/FinderTab.svelte',
  ].map(read).join('\n');
  for (const banned of ['Potion', 'Goal tracker', 'Hotkey', 'Compact', 'Learn digits', 'Party']) {
    assert.ok(!sources.includes(banned), `trimmed feature leaked into UI: ${banned}`);
  }
});
