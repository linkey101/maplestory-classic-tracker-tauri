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

// --- Item sort (Bruno, Jan 1, 2027): the sort options —
// Default / Name / Req Lv / Value — over the searched +
// filtered list, in the collapsed grid and the Expand view
// alike. A chip row beside the filter chips at first; Bruno
// then asked for a Sort dropdown in the Class/Build style,
// right-aligned above the grid, and the Quest Helper's sort
// was changed to match.

test('item sort: the option set is Default / Name / Req Lv / Value', () => {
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

test('item sort: FinderTab wires the sort dropdown into the item list', () => {
  const src = read('../frontend/src/FinderTab.svelte');
  assert.ok(src.includes("let itemSort = $state<string>('Default');"), 'sort state missing or not Default');
  assert.ok(src.includes('sortItems('), 'the item list is not sorted');
  assert.ok(src.includes('itemSort, npcData.value'), 'the sort does not receive the NPC price data');
  // The dropdown (Bruno, Jan 1, 2027): a select in the
  // Class/Build style bound to the sort state, its options
  // rendered from ITEM_SORTS, the chips row gone.
  assert.ok(src.includes('<select id="itemSortSelect" value={itemSort} onchange={onItemSort}>'),
    'sort dropdown missing or not wired like the Class/Build selectors');
  assert.ok(src.includes('{#each ITEM_SORTS as s (s)}<option>{s}</option>{/each}'),
    'sort options are not rendered from ITEM_SORTS');
  assert.ok(src.includes('<label for="itemSortSelect">Sort</label>'), 'sort dropdown has no Sort label');
  assert.ok(!src.includes('sortchips'), 'the sort chips row survives');
  assert.ok(src.includes('itemSort}'), 'expanded grid reset key ignores the sort');
  // Right-aligned row directly above the grid: the .sortrow
  // rule pushes its field to the right edge, and the row
  // renders after the filter chips, before the grid markup
  // (which serves both the collapsed and expanded views).
  const rowRule = src.match(/\.sortrow \{[^}]*\}/)?.[0] ?? '';
  assert.ok(rowRule.includes('justify-content: flex-end'), 'sort row is not right-aligned');
  const rowAt = src.indexOf('class="sortrow"');
  assert.ok(rowAt > src.indexOf('ITEM_FILTERS') && rowAt < src.indexOf('{#if expanded}'),
    'sort dropdown is not between the filter chips and the grid');
  // The label uses the shared label size (the Class/Build
  // rule) — no own text size anywhere on the control.
  const labelRule = src.match(/\.sortrow label \{[^}]*\}/)?.[0] ?? '';
  assert.ok(labelRule.includes('font-size: var(--label)'), 'sort label does not use the shared label size');
});

test('quest sort: QuestsTab wires the matching sort dropdown into the quest list', () => {
  const src = read('../frontend/src/QuestsTab.svelte');
  assert.ok(src.includes("let sort = $state<string>('Level');"), 'quest sort state missing or not Level');
  assert.ok(src.includes('sortQuests('), 'the quest lists are not sorted');
  // Same control as the Finder's (Bruno, Jan 1, 2027): a
  // select bound to the sort state, options from QUEST_SORTS,
  // the chips row gone.
  assert.ok(src.includes('<select id="questSortSelect" value={sort} onchange={onQuestSort}>'),
    'quest sort dropdown missing or not wired like the Class/Build selectors');
  assert.ok(src.includes('{#each QUEST_SORTS as s (s)}<option>{s}</option>{/each}'),
    'quest sort options are not rendered from QUEST_SORTS');
  assert.ok(src.includes('<label for="questSortSelect">Sort</label>'), 'quest sort dropdown has no Sort label');
  assert.ok(!src.includes('sortchips'), 'the quest sort chips row survives');
  // Right-aligned row directly above the quest list: after
  // the category chips, before the list markup.
  const rowRule = src.match(/\.sortrow \{[^}]*\}/)?.[0] ?? '';
  assert.ok(rowRule.includes('justify-content: flex-end'), 'quest sort row is not right-aligned');
  const rowAt = src.indexOf('class="sortrow"');
  assert.ok(rowAt > src.indexOf('class="chips catchips"') && rowAt < src.indexOf("{#if view === 'all'}"),
    'quest sort dropdown is not between the category chips and the quest list');
  const labelRule = src.match(/\.sortrow label \{[^}]*\}/)?.[0] ?? '';
  assert.ok(labelRule.includes('font-size: var(--label)'), 'quest sort label does not use the shared label size');
});

export type { ItemEntry };
