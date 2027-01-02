import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { atlasIconStyle, layoutAtlas } from '../frontend/src/iconAtlas.ts';
import {
  buildItemIndex, buildItemTooltip, formatItemStats, itemInList,
  itemUsableClasses, resolveItemEntry, TOOLTIP_CLASS_ORDER,
  type ItemEntry,
} from '../frontend/src/items.ts';
import type { GuideData, Monster } from '../frontend/src/data.ts';

// Release 1.0.5 proofs (Bruno's field notes on v1.0.4):
//  1. The expanded Item grid (Gear + search 'lo') showed
//     tiles with names but NO icons, and clicks no longer
//     selected. Two independent real-app-only causes:
//     a. Icons: the v1.0.3 sprite atlas published its sheet
//        as a blob: URL, but the app CSP is
//        "img-src 'self' data:" — WebView2 blocked the
//        background-image, so every atlas tile painted blank.
//        The sheet is now a data: URL, which the CSP allows.
//        (The DOM harness has no CSP; this file pins the
//        contract between the atlas URL scheme and the CSP.)
//     b. Clicks: the selection-keep effect tested membership
//        with Array.includes on the OBJECT — but the
//        selection is read back through Svelte's $state
//        proxy, whose identity never matches the raw list
//        entries, so the check was always false in the
//        expanded grid; the effect kept "resetting" a valid
//        selection until Svelte aborted the flush
//        (effect_update_depth_exceeded) and clicks stopped
//        landing. Membership is by name now (itemInList).
//     The DOM-level proofs (expanded grid under a search
//     filter, painted icons, click-to-select, zero window
//     errors) live in the stress harness, which since this
//     release stubs Image/canvas so the atlas path is live
//     there too.
//  2. Monster -> Item navigation: clicking a drop in Monster
//     mode opens the item in Item mode. Resolution from a
//     drop's display name to the index entry is
//     resolveItemEntry: exact normalized match, then the
//     Finder's own alias/fuzzy search.
//  3. The item-stats card follows the in-game tooltip layout
//     (requirements, class row, one stat per line), parsed by
//     buildItemTooltip from the same guide record as the
//     single-line rendering — only fields the record states;
//     unparsable records keep the single-line fallback.

const read = (rel: string) => readFileSync(new URL(rel, import.meta.url), 'utf8');

const dataDir = fileURLToPath(new URL('../frontend/public/data/', import.meta.url));
const guide = JSON.parse(readFileSync(dataDir + 'guide-data.json', 'utf8')) as GuideData;
const monsters = (JSON.parse(readFileSync(dataDir + 'monsters.json', 'utf8')) as { monsters: Monster[] }).monsters;
const index = buildItemIndex(monsters, guide);

// ---- 1a. The atlas sheet URL must be a scheme the app CSP
// allows for images. ----

test('1.0.5 atlas: CSP img-src allows data: and not blob:', () => {
  const conf = JSON.parse(read('../src-tauri/tauri.conf.json')) as {
    app: { security: { csp: string } };
  };
  const csp = conf.app.security.csp;
  const imgSrc = csp.split(';').map(d => d.trim()).find(d => d.startsWith('img-src')) ?? '';
  assert.ok(imgSrc.includes('data:'), `img-src does not allow data: (${imgSrc})`);
  assert.ok(!imgSrc.includes('blob:'), `img-src unexpectedly allows blob: (${imgSrc})`);
});

test('1.0.5 atlas: the sheet is published as a data: URL, never a blob:', () => {
  const src = read('../frontend/src/iconAtlas.ts');
  assert.ok(src.includes('toDataURL'), 'atlas does not publish via toDataURL');
  assert.ok(!src.includes('createObjectURL'),
    'atlas uses URL.createObjectURL — a blob: sheet is blocked by the app CSP');
  const layout = layoutAtlas([{ url: 'a.png', w: 30, h: 30 }]);
  const style = atlasIconStyle(layout, 'data:image/png;base64,AAAA', 'a.png', 64)!;
  assert.ok(style.includes('background-image:url("data:image/png;base64,AAAA")'),
    'tile style does not carry the data: sheet URL');
});

// ---- 1b. Selection membership is by name, so a proxied (or
// otherwise re-wrapped) selection object still matches the
// raw entry in the list. ----

test('1.0.5 selection: itemInList matches by name across object identities', () => {
  const red = index.find(e => e.name === 'Red Loosecap')!;
  assert.ok(red, 'Red Loosecap missing from the index');
  // A structured clone stands in for the $state proxy: same
  // name, different identity — Array.includes fails on it,
  // itemInList must not.
  const rewrapped = structuredClone(red);
  assert.notEqual(rewrapped, red);
  assert.ok(!index.includes(rewrapped), 'premise broken: includes matched a clone');
  assert.ok(itemInList(rewrapped, index), 'itemInList lost a same-name selection');
  assert.ok(itemInList(red, index));
  assert.ok(!itemInList(null, index));
  assert.ok(!itemInList(undefined, index));
  assert.ok(!itemInList({ ...red, name: 'No Such Item' }, index));
});

test('1.0.5 selection: names are unique in both finder lists', () => {
  // Membership-by-name is only sound while names are keys.
  assert.equal(new Set(index.map(e => e.name)).size, index.length, 'item names not unique');
  assert.equal(new Set(monsters.map(m => m.name)).size, monsters.length, 'monster names not unique');
});

test('1.0.5 selection: FinderTab guards membership by name, not identity', () => {
  const src = read('../frontend/src/FinderTab.svelte');
  assert.ok(!src.includes('allItems.includes(selectedItem)'),
    'item selection effect is back to identity membership (the loop bug)');
  assert.ok(!src.includes('allMonsters.includes(selectedMonster)'),
    'monster selection effect is back to identity membership');
  assert.ok(src.includes('itemInList(selectedItem, allItems)'),
    'item selection effect does not use itemInList');
});

// ---- 2. Drop-name resolution for Monster -> Item navigation.

test('1.0.5 nav: exact drop names resolve to their entry', () => {
  const red = resolveItemEntry('Red Loosecap', index);
  assert.ok(red);
  assert.equal(red.name, 'Red Loosecap');
  assert.ok(red.monsters.some(m => m.name === 'Octopus'),
    'Red Loosecap does not list its dropper Octopus');
  const shirt = resolveItemEntry('Blue Training Shirt', index);
  assert.ok(shirt);
  assert.deepEqual(shirt.monsters.map(m => m.name).sort(), ['Horny Mushroom', 'Slime']);
});

test('1.0.5 nav: alias and fuzzy names resolve like the Finder search', () => {
  // 'mp pot' is an ITEM_SEARCH_ALIASES key, not an item name:
  // only the search path can resolve it, to the first alias.
  assert.equal(resolveItemEntry('mp pot', index)?.name, 'Blue Potion');
  // A typo with no exact/substring match goes through the
  // fuzzy pass, like typing it into the Item search box.
  assert.equal(resolveItemEntry('Blue Poton', index)?.name, 'Blue Potion');
  assert.equal(resolveItemEntry('', index), null);
  // Below the fuzzy pass's own 0.55 floor against every name
  // in the index, resolution is null (a letter-soup query
  // with more overlap would resolve, exactly as the Finder
  // search would — that is the inherited semantics).
  assert.equal(resolveItemEntry('Zzz Qqq Xxx', index), null);
});

test('1.0.5 nav: every drop of every monster resolves to an entry listing that monster', () => {
  let drops = 0;
  for (const m of monsters) {
    for (const item of m.drop_items ?? []) {
      drops++;
      const entry = resolveItemEntry(item.name, index);
      assert.ok(entry, `${item.name} (drop of ${m.name}) did not resolve`);
      assert.ok(entry.monsters.some(x => x.name === m.name),
        `${item.name} resolved to an entry that does not list ${m.name}`);
    }
  }
  assert.ok(drops > 1000, `drop sweep only covered ${drops} drops`);
});

test('1.0.5 nav: drop cells are buttons wired to goToItem', () => {
  const src = read('../frontend/src/FinderTab.svelte');
  // Since the gear hover (Bruno, Jan 1, 2027) the button also
  // carries the shared gearTip action; the click wiring to
  // goToItem is unchanged.
  assert.ok(src.includes('<button class="dropcell" onclick={() => goToItem(d.name)}'),
    'drop cells are not clickable buttons');
  assert.ok(src.includes('use:gearTip={() => gearTipForName(d.name, itemIndex, build)}'),
    'drop cells do not carry the gear hover tip');
  assert.ok(src.includes('function goToItem(name: string)'),
    'goToItem is missing');
});

// ---- 3. Item tooltip layout (v1.0.5; order, class line and
// spacing corrected in v1.0.6 at Bruno's word): Class first
// (only the class the gear belongs to), then Req Lv, then
// Type, then one stat per line. These tests build the index
// WITHOUT the OSMS equip-stats file, so they pin the guide
// prose path; tests/release-106.test.ts pins the enriched
// path against the synced client data.

const byName = new Map(index.map(e => [e.name, e]));

test('1.0.5/1.0.6 tooltip (prose): Blue Plain Robe shows only what its guide record states', () => {
  // The Classic guide record carries only '~Lv 15' and
  // 'INT +3', so the prose path shows exactly that and no
  // more — the defence lines arrive only via the enriched
  // client record (release-106 tests), never invented here.
  const tip = buildItemTooltip(byName.get('Blue Plain Robe'));
  assert.ok(tip);
  assert.equal(tip.reqLevel, 15);
  assert.deepEqual(tip.reqStats, []);
  assert.equal(tip.classLabel, 'Magician');
  // The prose path has no Type for the robe (its drop record
  // carries no type word); the enriched path supplies
  // 'Overall' from the client record (release-106 tests).
  assert.equal(tip.type, null);
  assert.deepEqual(tip.lines, [{ label: 'INT', value: '+3' }]);
  assert.equal(tip.slots, null);
  assert.deepEqual(tip.notes, []);
  const labels = tip.lines.map(l => l.label);
  assert.ok(!labels.includes('Weapon Def.') && !labels.includes('Magic Def.'),
    'robe gained def lines its guide record does not state');
});

test('1.0.5/1.0.6 tooltip (prose): Razor renders type, attack, speed, and keeps its advice as a note', () => {
  const tip = buildItemTooltip(byName.get('Razor'));
  assert.ok(tip);
  assert.equal(tip.reqLevel, 5);
  assert.equal(tip.classLabel, 'Thief');
  assert.equal(tip.type, 'Dagger');
  assert.deepEqual(tip.lines, [
    { label: 'Weapon Atk', value: '+23' },
    { label: 'Attack Speed', value: 'Fast (4)' },
  ]);
  assert.deepEqual(tip.notes, ['Use Wooden Club (19 W.ATK) Lv 1-4 first']);
  assert.equal(tip.slots, null);
});

test('1.0.5/1.0.6 tooltip (prose): Cromi renders its full requirement set in game order', () => {
  const tip = buildItemTooltip(byName.get('Cromi'));
  assert.ok(tip);
  assert.equal(tip.reqLevel, 50);
  assert.deepEqual(tip.reqStats, [
    { stat: 'INT', value: 100 },
    { stat: 'LUK', value: 40 },
  ]);
  assert.equal(tip.classLabel, 'Magician');
  assert.equal(tip.type, 'Wand');
  assert.deepEqual(tip.lines, [
    { label: 'Magic Atk', value: '83' },
  ]);
});

test('1.0.5/1.0.6 tooltip (prose): requirement rows use the game order, not the source order', () => {
  const fake: ItemEntry = {
    name: 'Order Probe', norm: 'order probe', words: ['order', 'probe'],
    category: 'equip', category_label: 'Equip', sub: 'Gear',
    icon: 'item-order-probe.png', monsters: [], sources: [],
    item_class: 'Warrior',
    reqClasses: new Set(), weaponFamilies: new Set(), bandFamilies: new Set(),
    req: 'Lv 30 · 20 LUK, 90 STR', stats: 'INT +5',
    equip: null,
  };
  const tip = buildItemTooltip(fake);
  assert.ok(tip);
  assert.deepEqual(tip.reqStats, [
    { stat: 'STR', value: 90 },
    { stat: 'LUK', value: 20 },
  ]);
});

test('1.0.5/1.0.6 tooltip (prose): stated scroll slots become the enhancement count', () => {
  const earring = buildItemTooltip(byName.get('Single Earring'));
  assert.ok(earring);
  assert.equal(earring.type, 'Earrings');
  assert.deepEqual(earring.lines, [
    { label: 'Magic Def.', value: '+19' },
  ]);
  assert.equal(earring.slots, 5);
  const fence = buildItemTooltip(byName.get('Stolen Fence'));
  assert.ok(fence);
  assert.equal(fence.type, 'Shield');
  assert.deepEqual(fence.lines, [
    { label: 'Weapon Def.', value: '+40' },
  ]);
  assert.equal(fence.slots, 7);
  assert.deepEqual(fence.notes, ['any job', 'can block a hit entirely']);
});

test('1.0.5 tooltip: an unparsable record falls back to the single line', () => {
  // Wooden Buckler's stats ('W.DEF · Shield Guard scales
  // with shield W.DEF') state no field with a value: no
  // tooltip, and the single-line rendering still shows the
  // record verbatim — nothing dropped either way.
  const buckler = byName.get('Wooden Buckler');
  assert.equal(buildItemTooltip(buckler), null);
  assert.ok(formatItemStats(buckler)?.includes('Shield Guard'),
    'fallback line lost the buckler record');
  // Non-equips and record-less items never get a tooltip.
  assert.equal(buildItemTooltip(byName.get('Blue Potion')), null);
});

test('1.0.5 tooltip: usable classes follow the chip classification data', () => {
  assert.deepEqual(itemUsableClasses(byName.get('Blue Potion')), []);
  assert.deepEqual(itemUsableClasses(byName.get('Blue Plain Robe')), ['Magician']);
  const common = index.find(e => e.category === 'equip' && e.item_class === 'Common');
  assert.ok(common, 'no Common equip in the index');
  assert.deepEqual(itemUsableClasses(common), [...TOOLTIP_CLASS_ORDER]);
});

test('1.0.6 tooltip: the card renders class, then Req Lv, then type, then stats, then enhancements', () => {
  // Since the gear hover (Bruno, Jan 1, 2027) the rows live
  // in the shared ItemStatsCard component — the one rendering
  // the Finder detail card and the hover popup share — so
  // the order pin reads that file; the Finder still builds
  // the model from the selected item + build and mounts the
  // component inside its stats card.
  const card = read('../frontend/src/ItemStatsCard.svelte');
  // Search inside the row markup only (the same words appear
  // in the component's header comment above it).
  const cardAt = card.indexOf('<p class="ttrow">');
  const classAt = card.indexOf('ttclass', cardAt);
  const reqAt = card.indexOf('Req Lv', cardAt);
  const typeAt = card.indexOf('Type:', cardAt);
  const linesAt = card.indexOf('tooltip.lines', cardAt);
  const slotsAt = card.indexOf('Remaining Enhancements', cardAt);
  assert.ok(classAt > 0 && reqAt > classAt && typeAt > reqAt && linesAt > typeAt && slotsAt > linesAt,
    'tooltip card section order changed');
  assert.ok(!card.includes('ttclasses') && !card.includes('REQ LEV'),
    'the five-class row or the old REQ LEV label is still rendered');
  const src = read('../frontend/src/FinderTab.svelte');
  assert.ok(src.includes('buildItemTooltip(selectedItem, build)'),
    'Finder does not build the tooltip from the selected item + build');
  assert.ok(src.includes('<ItemStatsCard {tooltip} />'),
    'Finder detail card does not render the shared stats component');
});
