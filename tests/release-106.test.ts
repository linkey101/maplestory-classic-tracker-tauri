// v1.0.6: three Bruno items.
//  1. Item stats card corrections — Class line shows ONLY
//     the class the gear belongs to; order Class, Req Lv,
//     Type, Stats; labels hug their values.
//  2. Equip stat enrichment — the card's fields come from
//     the item's OSMS Data Explorer client record (defence
//     and the rest of the stats the guide prose abbreviates),
//     synced by scripts/sync-equip-stats.mjs into
//     data/equip-stats.json. Classic client data only; an
//     item with no record keeps its guide prose fields and
//     gains nothing invented.
//  3. Button text consistency — every button/chip/tab label
//     renders at the one shared --btn-font token.
// Plus the preview-after-Setup wiring pins (the behaviour
// itself is asserted in the stress run, which drives the
// snapshot handlers with fixtures).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  buildItemIndex, buildItemTooltip, itemClassLabel,
  type EquipStatsFile,
} from '../frontend/src/items.ts';
import type { GuideData, Monster } from '../frontend/src/data.ts';

const here = dirname(fileURLToPath(import.meta.url));
const dataDir = join(here, '..', 'frontend', 'public', 'data');
const read = (rel: string) => readFileSync(join(here, rel), 'utf8');
const monsters = (JSON.parse(readFileSync(join(dataDir, 'monsters.json'), 'utf8')) as { monsters: Monster[] }).monsters;
const guide = JSON.parse(readFileSync(join(dataDir, 'guide-data.json'), 'utf8')) as GuideData;
const equipStats = JSON.parse(
  readFileSync(join(dataDir, 'equip-stats.json'), 'utf8')) as EquipStatsFile;
const index = buildItemIndex(monsters, guide, equipStats);
const byName = new Map(index.map(e => [e.name, e]));

// ---- 2a. The dataset records its source and covers the
// Finder equips.

test('1.0.6 equip-stats: the dataset names its source and build', () => {
  assert.equal(equipStats.source, 'OSMS Data Explorer');
  assert.ok(equipStats.source_url.includes('osmsdataexplorer.com'),
    'dataset does not record its source URL');
  assert.ok(equipStats.client_build, 'dataset does not record the client build');
  assert.ok(equipStats.data_updated_at, 'dataset does not record its update date');
});

test('1.0.6 equip-stats: coverage of the Finder equip index', () => {
  const equips = index.filter(e => e.category === 'equip');
  const covered = equips.filter(e => e.equip);
  assert.ok(covered.length >= 610,
    `only ${covered.length}/${equips.length} Finder equips have a client record`);
  // The five known unmatched names are guide shorthand for
  // colour families / items the dataset does not carry under
  // that name; they keep their prose records (below).
  for (const name of ['Doros Robe', 'Moonlight', 'Starlight', 'Calaf']) {
    assert.equal(byName.get(name)?.equip, null, `${name} unexpectedly matched`);
  }
});

// ---- 2b. Spot-checks against the source records (values
// cross-checked Dec 31, 2026 against MeowDB's Classic
// database and Bruno's in-game screenshot).

test('1.0.6 tooltip (enriched): Blue Calas shows its full client stats', () => {
  // Armor spot-check. Bruno's screenshot item class: a
  // Magician overall, Req Lv 50 — the card must name
  // Magician ONLY, then Req Lv, the stat requirements,
  // Type, then INT and BOTH defence lines.
  const tip = buildItemTooltip(byName.get('Blue Calas'));
  assert.ok(tip);
  assert.equal(tip.classLabel, 'Magician');
  assert.equal(tip.reqLevel, 50);
  assert.deepEqual(tip.reqStats, [
    { stat: 'INT', value: 90 },
    { stat: 'LUK', value: 40 },
  ]);
  assert.equal(tip.type, 'Overall');
  assert.deepEqual(tip.lines, [
    { label: 'INT', value: '+10' },
    { label: 'Weapon Def.', value: '+68' },
    { label: 'Magic Def.', value: '+77' },
  ]);
  assert.equal(tip.slots, 10);
});

test('1.0.6 tooltip (enriched): Blue Plain Robe gains the defences its client record states', () => {
  // Bruno's in-game screenshot for this robe: REQ INT 20,
  // Weapon Def. +29, Magic Def. +38 — the enriched card now
  // shows exactly those (the guide prose alone carried only
  // '~Lv 15' and 'INT +3'; see the release-105 prose test).
  const tip = buildItemTooltip(byName.get('Blue Plain Robe'));
  assert.ok(tip);
  assert.equal(tip.classLabel, 'Magician');
  assert.equal(tip.reqLevel, 15);
  assert.deepEqual(tip.reqStats, [{ stat: 'INT', value: 20 }]);
  assert.equal(tip.type, 'Overall');
  assert.deepEqual(tip.lines, [
    { label: 'INT', value: '+3' },
    { label: 'Weapon Def.', value: '+29' },
    { label: 'Magic Def.', value: '+38' },
  ]);
  assert.equal(tip.slots, 10);
});

test('1.0.6 tooltip (enriched): Razor (weapon) keeps its prose note and gains its slots', () => {
  // Weapon spot-check: unrestricted in the client data, so
  // the class line is the single 'All classes' label.
  const tip = buildItemTooltip(byName.get('Razor'));
  assert.ok(tip);
  assert.equal(tip.classLabel, 'All classes');
  assert.equal(tip.reqLevel, 5);
  assert.equal(tip.type, 'Dagger');
  assert.deepEqual(tip.lines, [
    { label: 'Weapon Atk', value: '+23' },
    { label: 'Attack Speed', value: 'Fast (4)' },
  ]);
  assert.equal(tip.slots, 7);
  assert.deepEqual(tip.notes, ['Use Wooden Club (19 W.ATK) Lv 1-4 first']);
});

test('1.0.6 tooltip (enriched): Single Earring (accessory) shows its client record', () => {
  const tip = buildItemTooltip(byName.get('Single Earring'));
  assert.ok(tip);
  assert.equal(tip.classLabel, 'All classes');
  assert.equal(tip.reqLevel, 15);
  assert.equal(tip.type, 'Earring');
  assert.deepEqual(tip.lines, [{ label: 'Magic Def.', value: '+19' }]);
  assert.equal(tip.slots, 5);
});

test('1.0.6 tooltip: an item with no client record shows no invented lines', () => {
  // Doros Robe has no OSMS record under that name; its card
  // is the guide prose record alone ('INT +5') — no defence
  // lines, no slots, nothing the prose does not state.
  const entry = byName.get('Doros Robe');
  assert.ok(entry);
  assert.equal(entry.equip, null);
  const tip = buildItemTooltip(entry);
  assert.ok(tip);
  assert.deepEqual(tip.lines, [{ label: 'INT', value: '+5' }]);
  assert.equal(tip.slots, null);
  const labels = tip.lines.map(l => l.label);
  assert.ok(!labels.includes('Weapon Def.') && !labels.includes('Magic Def.'),
    'unmatched item gained defence lines from nowhere');
});

test('1.0.6 tooltip: the class label names only the gear classes', () => {
  assert.equal(itemClassLabel(byName.get('Blue Calas')!), 'Magician');
  assert.equal(itemClassLabel(byName.get('Razor')!), 'All classes');
  // A record restricted to two classes joins just those two.
  const two = index.find(e => (e.equip?.classes?.length ?? 0) === 2);
  assert.ok(two, 'no two-class equip in the enriched index');
  const label = itemClassLabel(two);
  assert.equal(label.split(' / ').length, 2, `two-class label wrong: ${label}`);
  assert.ok(!label.includes('All classes'));
});

// ---- 1b. Spacing: the label column no longer pushes values
// away (Bruno: "move the text close to the other words").

test('1.0.6 tooltip: card labels hug their values', () => {
  // The rows (and their CSS) live in the shared
  // ItemStatsCard component since the gear hover (Bruno,
  // Jan 1, 2027); the Finder source must not regrow its own
  // copy either.
  const card = read('../frontend/src/ItemStatsCard.svelte');
  assert.ok(!card.includes('175px'), 'the wide 175px label column is still in the card CSS');
  assert.ok(card.includes('.ttlabel { color: var(--muted); flex: none; }'),
    'tooltip label is not a hug-the-value flex item');
  const src = read('../frontend/src/FinderTab.svelte');
  assert.ok(!src.includes('175px') && !src.includes('.ttlabel'),
    'FinderTab regrew its own tooltip row CSS');
});

// ---- 3. Button text consistency: one token everywhere.

test('1.0.6 buttons: tabs, buttons and chips all resolve to --btn-font', () => {
  const tokens = read('../frontend/src/tokens.css');
  assert.ok(tokens.includes('--btn-font: var(--body);'),
    'the shared button-size token is missing');
  const app = read('../frontend/src/app.css');
  const btnRule = app.match(/\.btn \{[^}]*\}/)?.[0] ?? '';
  const chipRule = app.match(/\.chip \{[^}]*\}/)?.[0] ?? '';
  assert.ok(btnRule.includes('font-size: var(--btn-font)'), '.btn does not use the shared token');
  assert.ok(chipRule.includes('font-size: var(--btn-font)'), '.chip does not use the shared token');
  const guide = read('../frontend/src/Guide.svelte');
  const tabRule = guide.match(/\.tabs button \{[^}]*\}/)?.[0] ?? '';
  assert.ok(tabRule.includes('font-size: var(--btn-font)'),
    'the guide tabs do not pin the shared token');
  const finder = read('../frontend/src/FinderTab.svelte');
  const smRule = finder.match(/\.chip\.sm \{[^}]*\}/)?.[0] ?? '';
  assert.ok(smRule && !smRule.includes('font-size'),
    'the Finder .chip.sm override still sets its own font size');
});

// ---- Preview-after-Setup wiring (behaviour asserted in the
// stress run via the snapshot handlers).

test('1.0.6 preview: setup completion starts preview; the column renders it', () => {
  const state = read('../frontend/src/state.svelte.ts');
  assert.ok(state.includes('handlePreviewSnapshot') && state.includes('noteSetupComplete'),
    'preview state wiring missing');
  assert.ok(state.includes("invoke<string>('preview_start')"), 'preview_start is never invoked');
  const column = read('../frontend/src/TrackerColumn.svelte');
  assert.ok(column.includes('ui.preview?.error'), 'preview errors are not surfaced in the column');
  assert.ok(column.includes('Inventory {fmt(preview.inventory_mesos)} mesos'),
    'the idle inventory balance line is missing from the Mesos picked up card');
  const lib = read('../src-tauri/src/lib.rs');
  assert.ok(lib.includes('preview_start') && lib.includes('preview_stop'),
    'preview commands are not registered');
  const live = read('../src-tauri/src/live.rs');
  assert.ok(live.includes('pub struct PreviewSnapshot') && live.includes('preview-snapshot'),
    'the Rust preview poller is missing');
});
