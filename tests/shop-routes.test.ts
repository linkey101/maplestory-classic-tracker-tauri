import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import {
  buildItemIndex, shopRoutesForLabel, SHOP_ROUTES,
  type EquipStatsFile,
} from '../frontend/src/items.ts';
import type { GuideData, Monster } from '../frontend/src/data.ts';

const read = (rel: string) => readFileSync(new URL(rel, import.meta.url), 'utf8');
const dataDir = fileURLToPath(new URL('../frontend/public/data/', import.meta.url));
const guide = JSON.parse(readFileSync(dataDir + 'guide-data.json', 'utf8')) as GuideData;
const monsters = (JSON.parse(readFileSync(dataDir + 'monsters.json', 'utf8')) as { monsters: Monster[] }).monsters;
const equipStats = JSON.parse(readFileSync(dataDir + 'equip-stats.json', 'utf8')) as EquipStatsFile;
const index = buildItemIndex(monsters, guide, equipStats);
const byName = new Map(index.map(e => [e.name, e]));
const shopLabelsOf = (name: string) =>
  (byName.get(name)?.sources ?? []).filter(s => s.toLowerCase().startsWith('shop'));

// --- Shop routes (Bruno, Jan 1, 2027): the Item Finder's
// Shop sources show the map-by-map sequence to reach the
// shop, in the Finder's existing route step style. There is
// no map adjacency graph in the app's data — the existing
// route machinery (HIDDEN_STREET_ACCESS, QUEST_NPC_ROUTES,
// locationAccess) is curated verified prose chains — so
// SHOP_ROUTES is curated the same way, from names the app's
// Classic data already carries, and a shop with no verified
// chain in the data gets no route rather than an invented
// one. Origin convention matches the existing routes: the
// shop's town; a shop right in town is a one-step sequence.

/** Every step a route may use: the Victoria towns the data
 *  names, the buildings the quest routes name, and the
 *  weapon stores the shop labels themselves name. */
const ATTESTED_STEPS = new Set([
  'Lith Harbor', 'Henesys', 'Ellinia', 'Perion', 'Kerning City',
  'Sleepywood', 'Florina Beach', 'Forgotten Hollow',
  'Henesys Weapon Store', 'Perion Weapon Store', 'Ellinia Weapon Store',
  'Henesys Town Hall', 'Sleepywood Hotel', 'VIP Sauna',
  // Bruno-supplied Ant Tunnel chain (Jan 1, 2027), attested
  // by the 24 Hr Mobile Store entry itself.
  'Ant Tunnel I', 'Ant Tunnel II', 'Ant Tunnel III', 'Ant Tunnel IV',
  'Dark Cave', 'Dangerous Steam',
  'Deep Ant Tunnel I', 'Deep Ant Tunnel II', 'Ant Tunnel Park',
]);

test('shop routes: every curated step is a name the app data carries', () => {
  for (const [npc, steps] of Object.entries(SHOP_ROUTES)) {
    assert.ok(steps.length >= 1, `${npc} has an empty route`);
    for (const step of steps) {
      assert.ok(ATTESTED_STEPS.has(step), `${npc} route uses unattested step ${step}`);
    }
  }
});

test('shop routes: Blue Potion shows a sequence ending at the shop town, all five towns', () => {
  const labels = shopLabelsOf('Blue Potion');
  assert.equal(labels.length, 5);
  const ends = labels.map(l => {
    const routes = shopRoutesForLabel(l);
    assert.equal(routes.length, 1, `${l} did not resolve to exactly one route`);
    return routes[0][routes[0].length - 1];
  });
  assert.deepEqual(ends,
    ['Lith Harbor', 'Henesys', 'Ellinia', 'Perion', 'Kerning City']);
});

test('shop routes: Red Potion shops end at Lith Harbor and Henesys', () => {
  const labels = shopLabelsOf('Red Potion');
  assert.equal(labels.length, 2);
  assert.deepEqual(labels.map(l => shopRoutesForLabel(l)),
    [[['Lith Harbor']], [['Henesys']]]);
});

test('shop routes: in-town building shops walk town -> building', () => {
  // Raymond in the Henesys Town Hall (QUEST_NPC_ROUTES'
  // arthur chain names the same building portal).
  assert.deepEqual(shopRoutesForLabel(shopLabelsOf('Elixir')[0]),
    [['Henesys', 'Henesys Town Hall']]);
  // Weapon stores the labels themselves name.
  assert.deepEqual(
    shopRoutesForLabel('Shop: Harry, Perion Weapon Store · 1,200 mesos'),
    [['Perion', 'Perion Weapon Store']]);
  assert.deepEqual(
    shopRoutesForLabel('Shop: Serabi the Fairy, Ellinia Weapon Store · 9,000 mesos'),
    [['Ellinia', 'Ellinia Weapon Store']]);
  assert.deepEqual(
    shopRoutesForLabel('Shop: Sam, Henesys Weapon Store · 1,200 mesos'),
    [['Henesys', 'Henesys Weapon Store']]);
});

test('shop routes: the Sleepywood sauna follows the quest route chain', () => {
  // QUEST_NPC_ROUTES (wetbottom): Sleepywood -> Sleepywood
  // Hotel -> ride to the VIP Sauna.
  const labels = shopLabelsOf('Pure Water');
  assert.deepEqual(shopRoutesForLabel(labels[0]),
    [['Sleepywood', 'Sleepywood Hotel', 'VIP Sauna']]);
});

test('shop routes: the 24 Hr Mobile Store follows Bruno\'s Ant Tunnel chain', () => {
  // Bruno-supplied route (Jan 1, 2027, source: henesys.gg):
  // 9 portals from Sleepywood to Ant Tunnel Park, 10 steps exactly.
  assert.deepEqual(
    shopRoutesForLabel('Shop: 24 Hr Mobile Store (Ant Tunnel Park)'),
    [[
      'Sleepywood', 'Ant Tunnel I', 'Ant Tunnel II', 'Ant Tunnel III',
      'Ant Tunnel IV', 'Dark Cave', 'Dangerous Steam',
      'Deep Ant Tunnel I', 'Deep Ant Tunnel II', 'Ant Tunnel Park',
    ]]);
});

test('shop routes: a shop with no verified chain degrades to no route', () => {
  // Pan and Sid: no location recorded anywhere in the data.
  assert.deepEqual(shopRoutesForLabel('Shop: Pan · 50 mesos'), []);
  assert.deepEqual(shopRoutesForLabel('Shop: Sid · 500 mesos'), []);
  // Generic label, no NPC and no town.
  assert.deepEqual(
    shopRoutesForLabel('Shop: Common armor shops (price unconfirmed)'), []);
});

test('shop routes: a label naming two shops yields both sequences, in label order', () => {
  assert.deepEqual(
    shopRoutesForLabel('Shop: Natasha (Lith Harbor) / Don Hwang (Kerning City) · 1,200 mesos'),
    [['Lith Harbor'], ['Kerning City']]);
});

test('shop routes: NPC evidence crosses labels, punctuation never blocks a match', () => {
  // This Karl label names no town; Karl's other labels in
  // the same dataset put him in the Henesys Weapon Store.
  assert.deepEqual(shopRoutesForLabel('Shop: Karl (Plunger, 1H alt) · 13,500 mesos'),
    [['Henesys', 'Henesys Weapon Store']]);
  // A variant-prefixed label still finds its shop.
  assert.deepEqual(
    shopRoutesForLabel('Shop: Triangular Zamadar 28 W.ATK · Cutthroat Manny, Kerning City · 3,000 mesos'),
    [['Kerning City']]);
  // Whole-word matching only: 'sam' must not fire on 'shops'.
  assert.deepEqual(shopRoutesForLabel('Shop: Common armor shops (price unconfirmed)'), []);
});

test('shop routes: non-shop labels never resolve', () => {
  assert.deepEqual(shopRoutesForLabel('Drop: Slime'), []);
  assert.deepEqual(shopRoutesForLabel('Quest: Henesys'), []);
  assert.deepEqual(shopRoutesForLabel(''), []);
  assert.deepEqual(shopRoutesForLabel(null), []);
  assert.deepEqual(shopRoutesForLabel(undefined), []);
});

test('shop routes: whole index — steps stay attested, only the known shops lack a route', () => {
  const labels = new Set<string>();
  for (const e of index) {
    for (const s of e.sources) {
      if (s.toLowerCase().startsWith('shop')) labels.add(s);
    }
  }
  assert.ok(labels.size >= 90, `expected the full shop label set, got ${labels.size}`);
  const unresolved: string[] = [];
  for (const label of labels) {
    const routes = shopRoutesForLabel(label);
    if (!routes.length) { unresolved.push(label); continue; }
    for (const steps of routes) {
      assert.ok(steps.length >= 1, `${label} resolved to an empty sequence`);
      for (const step of steps) {
        assert.ok(ATTESTED_STEPS.has(step), `${label} route uses unattested step ${step}`);
      }
    }
  }
  assert.deepEqual(unresolved.sort(), [
    'Shop: Common armor shops (price unconfirmed)',
    'Shop: Pan · 50 mesos',
    'Shop: Sid · 500 mesos',
  ]);
});

test('shop routes: FinderTab renders the sequence under Shop sources only', () => {
  const src = read('../frontend/src/FinderTab.svelte');
  assert.ok(src.includes('shopRoutesForLabel'), 'FinderTab does not call shopRoutesForLabel');
  assert.ok(src.includes("seg === 'Shop'"), 'route lines are not gated to the Shop segment');
  assert.ok(src.includes("steps.join(' → ')"), 'route line is not the step sequence');
  assert.ok(src.includes('class="srcroute"'), 'route line has no styling hook');
  // The muted small treatment matches the dropper table's
  // route notes (.access): no own font size beyond --small.
  const rule = src.match(/\.srcroute \{[^}]*\}/)?.[0] ?? '';
  assert.ok(rule.includes('color: var(--muted)'), 'route line is not muted');
  assert.ok(rule.includes('font-size: var(--small)'), 'route line bypasses the shared small size');
});
