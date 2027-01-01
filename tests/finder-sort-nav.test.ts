import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import {
  buildItemIndex, itemFilterMatch, itemNpcPrice, itemReqLevel, searchItems,
  sortItems, ITEM_SORTS,
  type EquipStatsFile, type ItemEntry,
} from '../frontend/src/items.ts';
import { monsterFilterMatch, monsterNavChip } from '../frontend/src/guide.ts';
import type { NpcPrices } from '../frontend/src/core.ts';
import type { GuideData, Monster } from '../frontend/src/data.ts';

const read = (rel: string) => readFileSync(new URL(rel, import.meta.url), 'utf8');
const dataDir = fileURLToPath(new URL('../frontend/public/data/', import.meta.url));
const guide = JSON.parse(readFileSync(dataDir + 'guide-data.json', 'utf8')) as GuideData;
const monsters = (JSON.parse(readFileSync(dataDir + 'monsters.json', 'utf8')) as { monsters: Monster[] }).monsters;
const equipStats = JSON.parse(readFileSync(dataDir + 'equip-stats.json', 'utf8')) as EquipStatsFile;
const npc = JSON.parse(readFileSync(dataDir + 'npc-prices.json', 'utf8')) as NpcPrices;
// The Finder builds its index WITH the equip-stats file, so
// required levels come from the client records there.
const index = buildItemIndex(monsters, guide, equipStats);
const byName = new Map(index.map(e => [e.name, e]));
const pick = (...names: string[]) => names.map(n => byName.get(n)!);

// --- Item sort (Bruno, Jan 1, 2027): a sort chip row beside
// the Item tab's filter chips — Default / Name / Req Lv /
// Value — over the searched + filtered list, in the
// collapsed grid and the Expand view alike.

test('item sort: the chip set is Default / Name / Req Lv / Value', () => {
  assert.deepEqual([...ITEM_SORTS], ['Default', 'Name', 'Req Lv', 'Value']);
});

test('item sort: Default keeps the Finder order untouched', () => {
  const found = searchItems('wand', index);
  assert.deepEqual(sortItems(found, 'Default', npc).map(e => e.name), found.map(e => e.name));
  assert.deepEqual(sortItems(found, 'Bogus', npc).map(e => e.name), found.map(e => e.name));
  assert.deepEqual(sortItems(index, 'Default', npc).map(e => e.name), index.map(e => e.name));
});

test('item sort: Name is the index name order, from any input order', () => {
  // The index itself is built in name order, so sorting the
  // reversed index by Name must restore it exactly.
  const reversed = [...index].reverse();
  assert.deepEqual(sortItems(reversed, 'Name', npc).map(e => e.name), index.map(e => e.name));
});

test('itemReqLevel reads the client record first, then the guide prose', () => {
  assert.equal(itemReqLevel(byName.get('Razor')), 5);            // both state Lv 5
  assert.equal(itemReqLevel(byName.get('Hardwood Wand')), 15);   // both state Lv 15
  assert.equal(itemReqLevel(byName.get('Blue Plain Robe')), 15); // client record only
  // The prose-only index (no equip-stats file) still reads
  // the guide req text.
  const prose = new Map(buildItemIndex(monsters, guide).map(e => [e.name, e]));
  assert.equal(itemReqLevel(prose.get('Razor')), 5);
  // Nothing states a level for a potion: null, never invented.
  assert.equal(itemReqLevel(byName.get('Blue Potion')), null);
  assert.equal(itemReqLevel(null), null);
  assert.equal(itemReqLevel(undefined), null);
});

test('item sort: Req Lv ascending, unstated levels last', () => {
  const sorted = sortItems(pick('Blue Potion', 'Hardwood Wand', 'Razor'), 'Req Lv', npc);
  assert.deepEqual(sorted.map(e => e.name), ['Razor', 'Hardwood Wand', 'Blue Potion']);
  // Whole index: stated levels are non-decreasing and every
  // unstated item sits after every stated one.
  const all = sortItems(index, 'Req Lv', npc);
  const levels = all.map(e => itemReqLevel(e));
  const firstNull = levels.indexOf(null);
  assert.ok(firstNull > 0, 'no item carries a required level');
  assert.ok(levels.slice(firstNull).every(l => l === null), 'an unstated level sorted before a stated one');
  const stated = levels.slice(0, firstNull) as number[];
  assert.ok(stated.every((l, i) => i === 0 || stated[i - 1] <= l), 'stated levels not ascending');
});

test('itemNpcPrice resolves aliases like dropValue and reports unpriced as null', () => {
  assert.equal(itemNpcPrice(byName.get('Blue Mushroom Cap'), npc), 19);
  assert.equal(itemNpcPrice(byName.get('Dragon Skin'), npc), 200);
  assert.equal(itemNpcPrice(byName.get("Fire Boar's Tooth"), npc), 32);
  // The alias path itself (drop-counter names like 'Fire
  // Boar Tooth' carry no apostrophe): the same resolution
  // dropValue applies lands on the canonical price key.
  assert.equal(itemNpcPrice({ name: 'Fire Boar Tooth' } as ItemEntry, npc), 32);
  assert.equal(itemNpcPrice(byName.get('Blue Potion'), npc), null);
  assert.equal(itemNpcPrice(byName.get('Razor'), null), null);
  assert.equal(itemNpcPrice(null, npc), null);
});

test('item sort: Value is NPC price descending, unpriced items last', () => {
  const sorted = sortItems(
    pick('Blue Potion', 'Blue Snail Shell', 'Dragon Skin', 'Blue Mushroom Cap'), 'Value', npc);
  assert.deepEqual(sorted.map(e => e.name),
    ['Dragon Skin', 'Blue Mushroom Cap', 'Blue Snail Shell', 'Blue Potion']);
  // Whole index: the 70 priced items lead, prices
  // non-increasing, then every unpriced item.
  const all = sortItems(index, 'Value', npc);
  const prices = all.map(e => itemNpcPrice(e, npc));
  const pricedCount = prices.filter(p => p !== null).length;
  assert.equal(pricedCount, 70);
  assert.ok(prices.slice(pricedCount).every(p => p === null), 'an unpriced item sorted before a priced one');
  const priced = prices.slice(0, pricedCount) as number[];
  assert.ok(priced.every((p, i) => i === 0 || priced[i - 1] >= p), 'prices not descending');
  assert.equal(all[0].name, 'Rotten Mushmom Cap'); // 600, the top price in the data
});

test('item sort: never mutates the caller list, and composes with search + filters', () => {
  const input = pick('Dragon Skin', 'Blue Snail Shell', 'Blue Mushroom Cap');
  const before = input.map(e => e.name);
  sortItems(input, 'Value', npc);
  assert.deepEqual(input.map(e => e.name), before);
  // The Finder's own pipeline: search, then the chip filter,
  // then the sort — the sort sees exactly the visible list.
  const etc = searchItems('', index).filter(e => itemFilterMatch(e, 'Etc'));
  const byValue = sortItems(etc, 'Value', npc);
  assert.equal(byValue.length, etc.length);
  assert.ok(byValue.every(e => itemFilterMatch(e, 'Etc')), 'sort widened the filtered list');
  const prices = byValue.map(e => itemNpcPrice(e, npc) ?? -1);
  assert.ok(prices.every((p, i) => i === 0 || prices[i - 1] >= p), 'Etc prices not descending');
  const wands = searchItems('wand', index).filter(e => itemFilterMatch(e, 'Weapons', 'Magician'));
  const byLevel = sortItems(wands, 'Req Lv', npc);
  assert.deepEqual(byLevel.map(e => e.name).sort(), wands.map(e => e.name).sort(),
    'sort changed the searched + class-filtered set');
  const wandLevels = byLevel.map(e => itemReqLevel(e) ?? Infinity);
  assert.ok(wandLevels.every((l, i) => i === 0 || wandLevels[i - 1] <= l),
    'class-filtered search results not in Req Lv order');
});

// --- Item -> Monster navigation (Bruno, Jan 1, 2027): the
// dropper table's monster cells are buttons opening that
// monster in Monster mode — the mirror of the v1.0.5
// Monster -> Item drop navigation. The navigation state
// (empty search + monsterNavChip) must keep the target in
// the Monster result list even when the chip Bruno had on
// would have excluded it — including bosses, which the 'All'
// chip hides on an empty search (monster_filter_match's
// legacy exclusion), the case a plain filter-clear misses.

test('monsterNavChip keeps every monster reachable on an empty search', () => {
  for (const m of monsters) {
    assert.equal(monsterFilterMatch(m, monsterNavChip(m), false), true,
      `${m.name} is excluded by its own navigation chip`);
  }
  const mano = monsters.find(m => m.name === 'Mano')!;
  assert.equal(mano.boss, true);
  assert.equal(monsterNavChip(mano), 'Bosses');
  // The trap the helper exists for: clearing to 'All' alone
  // would hide the boss and the selection would reset.
  assert.equal(monsterFilterMatch(mano, 'All', false), false);
  assert.equal(monsterNavChip(monsters.find(m => m.name === 'Slime')), 'All');
  assert.equal(monsterNavChip(null), 'All');
  assert.equal(monsterNavChip(undefined), 'All');
});

test('monsterNavChip overrides a level chip that excludes the target', () => {
  const croco = monsters.find(m => m.name === 'Croco')!;
  assert.ok(croco.level >= 51, 'fixture monster is not high level');
  assert.equal(monsterFilterMatch(croco, 'Lv 1-10', false), false, 'target not excluded by the old chip');
  assert.equal(monsterFilterMatch(croco, monsterNavChip(croco), false), true, 'target excluded after navigation');
});

test('item->monster nav: FinderTab wires droppers to goToMonster like goToItem', () => {
  const src = read('../frontend/src/FinderTab.svelte');
  assert.ok(src.includes('function goToMonster(name: string)'), 'goToMonster is missing');
  const body = src.slice(src.indexOf('function goToMonster'), src.indexOf('\n  }', src.indexOf('function goToMonster')));
  assert.ok(body.includes("query = '';"), 'goToMonster does not clear the search');
  assert.ok(body.includes('chip = monsterNavChip(target);'), 'goToMonster does not pick the keep-visible chip');
  assert.ok(body.includes("mode = 'monster';"), 'goToMonster does not switch to Monster mode');
  assert.ok(body.includes('selectedMonster = target;'), 'goToMonster does not select the monster');
  assert.ok(body.includes('setExpanded(true);'), 'goToMonster does not land expanded like goToItem');
  // The dropper monster cell is a button wired to it, in
  // both the static rows and the virtualized ones (one
  // shared snippet renders both).
  assert.ok(src.includes('<button class="moblink" onclick={() => goToMonster(mob.name)}>'),
    'dropper monster cell is not a navigation button');
  assert.ok(src.includes('selectedItem?.monsters[i]'), 'dropper rows do not resolve their monster by row index');
});

test('item sort: FinderTab wires the sort chips into the item list', () => {
  const src = read('../frontend/src/FinderTab.svelte');
  assert.ok(src.includes("let itemSort = $state<string>('Default');"), 'sort state missing or not Default');
  assert.ok(src.includes('sortItems('), 'the item list is not sorted');
  assert.ok(src.includes('itemSort, npcData.value'), 'the sort does not receive the NPC price data');
  assert.ok(src.includes('{#each ITEM_SORTS as s (s)}'), 'sort chips are not rendered from ITEM_SORTS');
  assert.ok(src.includes('class="chips sortchips"'), 'sort chips are not in their own chips row');
  assert.ok(src.includes('itemSort}'), 'expanded grid reset key ignores the sort');
  // The sort row uses the shared chip classes only — no own
  // font size (the v1.0.6 uniform button text rule).
  const smRule = src.match(/\.chip\.sm \{[^}]*\}/)?.[0] ?? '';
  assert.ok(smRule && !smRule.includes('font-size'), 'sort chips bypass the shared button size');
});

export type { ItemEntry };
