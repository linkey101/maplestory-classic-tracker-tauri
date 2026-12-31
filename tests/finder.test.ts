import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import {
  bandIndexForLevel, buildItemIndex, buildSlotStats, formatItemStats,
  formatNumber, itemClassFor, itemFilterMatch, itemMonsterRows,
  itemSourceSegments, itemStatsLine, searchItems,
  spotRankings, trainingBandRim, trainingEstimate, trainingKillsPerHour,
  trainingTableRows, visibleTrainingBands, ITEM_CLASS_FILTERS, ITEM_FILTERS,
  type ItemEntry, type SessionCsvRow,
} from '../frontend/src/items.ts';
import {
  bufferedLiveRowBound, computeOffsets, liveRowBound, scrollBufferPx, visibleRange,
} from '../frontend/src/virt.ts';
import {
  isIconReady, preloadIcons, prioritizeIcons, resetIconCache,
  retainedIconCount, warmedIconCount,
} from '../frontend/src/iconCache.ts';
import type { GuideData, Monster } from '../frontend/src/data.ts';

const dataDir = fileURLToPath(new URL('../frontend/public/data/', import.meta.url));
const guide = JSON.parse(readFileSync(dataDir + 'guide-data.json', 'utf8')) as GuideData;
const monsters = (JSON.parse(readFileSync(dataDir + 'monsters.json', 'utf8')) as { monsters: Monster[] }).monsters;
const index = buildItemIndex(monsters, guide);
const byName = new Map(index.map(e => [e.name, e]));
const count = (filter: string, cls?: string) =>
  index.filter(e => itemFilterMatch(e, filter, cls)).length;

// --- Item index: the v0.9.25 chip counts, asserted exactly ---

test('item index has 917 entries with real icons', () => {
  assert.equal(index.length, 917);
  assert.ok(index.every(e => e.icon.startsWith('item-') && e.icon.endsWith('.png')));
  assert.ok(byName.has('Pure Water'));
});

test('category chip counts match Python v0.9.25 exactly', () => {
  const expected: Record<string, number> = {
    All: 917, Weapons: 146, Gear: 474, Usables: 172, Etc: 87, Quest: 33, Setup: 5,
  };
  for (const f of ITEM_FILTERS) assert.equal(count(f), expected[f], f);
  assert.equal(
    ITEM_FILTERS.slice(1).reduce((n, f) => n + count(f), 0), 917);
});

// --- Class sub-filters: the v0.9.29 counts, asserted exactly ---

test('class sub-filter counts match Python v0.9.29 exactly', () => {
  const weapons: Record<string, number> = {
    'All classes': 146, Warrior: 65, Magician: 15, Bowman: 18, Thief: 28, 'Beginner/Common': 20,
  };
  const gear: Record<string, number> = {
    'All classes': 474, Warrior: 45, Magician: 13, Bowman: 37, Thief: 35, 'Beginner/Common': 344,
  };
  for (const c of ITEM_CLASS_FILTERS) {
    assert.equal(count('Weapons', c), weapons[c], `Weapons/${c}`);
    assert.equal(count('Gear', c), gear[c], `Gear/${c}`);
  }
});

test('itemClassFor uses data evidence only (Python asserts)', () => {
  assert.equal(itemClassFor(byName.get('Cromi')), 'Magician');
  assert.equal(itemClassFor(byName.get('Hardwood Wand')), 'Magician');
  assert.equal(itemClassFor(byName.get('Blue Potion')), 'Common');
  // Common items appear under Common and All classes only.
  for (const e of index) {
    if (itemClassFor(e) === 'Common' && itemFilterMatch(e, 'Weapons')) {
      for (const c of ['Warrior', 'Magician', 'Bowman', 'Thief']) {
        assert.equal(itemFilterMatch(e, 'Weapons', c), false, e.name);
      }
    }
  }
  // The class filter never narrows non-equip chips.
  assert.equal(itemFilterMatch(byName.get('Blue Potion'), 'Usables', 'Warrior'), true);
});

// --- Search: aliases and ranking (Python v0.8.7/v0.8.8 asserts) ---

test('searchItems aliases and defaults match Python', () => {
  const mp = searchItems('mp pot', index);
  assert.deepEqual(mp.slice(0, 3).map(e => e.name), ['Blue Potion', 'Magic Potion', 'Pure Water']);
  const hp = searchItems('hp pot', index);
  assert.deepEqual(hp.slice(0, 3).map(e => e.name), ['Red Potion', 'Orange Potion', 'White Potion']);
  assert.equal(searchItems('', index)[0].name, 'Blue Potion');
  assert.equal(searchItems('blue', index)[0].name, 'Blue Potion');
  assert.equal(searchItems('hardwood wand', index)[0].name, 'Hardwood Wand');
  const bp = mp[0];
  assert.ok(bp.monsters.length >= 50, 'Blue Potion droppers');
  assert.ok(bp.sources.some(s => s.includes('220 mesos')));
});

// --- Item detail rows + sources (Python v0.8.7/v0.8.9 asserts) ---

test('itemMonsterRows for Blue Potion match Python', () => {
  const bp = byName.get('Blue Potion')!;
  const rows = itemMonsterRows(bp);
  assert.equal(rows.length, bp.monsters.length);
  assert.equal(rows.length, 52);
  assert.ok(rows.every(r => r.sprite && r.monster.includes('Lv')));
  assert.equal(rows[0].monster, 'Green Mushroom\nLv 14');
  assert.equal(rows[0].exp, '26');
  assert.equal(rows[0].location, 'Victoria Road : West Rocky Mountain III');
  for (const r of rows) {
    const mon = bp.monsters.find(m => `${m.name}\nLv ${m.level}` === r.monster)!;
    assert.equal(r.locations.length, mon.locations?.length ?? 0);
    assert.deepEqual(r.extra_locations, r.locations.slice(1));
  }
  const blue = rows.find(r => r.monster.startsWith('Blue Mushroom'))!;
  assert.equal(blue.locations.length, 2);
  assert.ok(blue.locations.every(l => l.access.includes('Hidden portal')));
  assert.deepEqual(itemMonsterRows(null)[0].location, 'No items found');
});

test('itemSourceSegments groups shop lines first (Python)', () => {
  const bp = byName.get('Blue Potion')!;
  const segments = itemSourceSegments(bp);
  assert.equal(segments[0][0], 'Shop');
  assert.equal(segments[0][1].length, 5);
  assert.ok(segments[0][1][0].includes('220 mesos'));
});

// --- Equip stats (v1.0.3): the Finder shows what a weapon or
// gear piece provides, from the SAME guide gear-slot records
// the Build tab renders (guide-data.json slots' req/stats).
// Spot-checked against the source data: Razor's slot in the
// Beginner bands reads "W.ATK +23, Fast (4)...", White
// Bandana's reads "W.DEF +15, INT +1...".

test('equip stats ride the index from the guide slots (v1.0.3)', () => {
  const razor = byName.get('Razor')!;
  assert.equal(razor.category, 'equip');
  assert.ok(razor.stats.includes('W.ATK +23'), 'Razor lost its guide stats: ' + razor.stats);
  assert.equal(razor.req, 'Lv 5');
  assert.equal(itemStatsLine(razor), `Lv 5 · ${razor.stats}`);

  const bandana = byName.get('White Bandana')!;
  assert.ok(bandana.stats.includes('INT +1'), 'White Bandana lost its INT line: ' + bandana.stats);
  assert.ok(itemStatsLine(bandana)!.includes('INT +1'));

  const wand = byName.get('Hardwood Wand')!;
  assert.equal(itemStatsLine(wand), 'Lv 15 · 34 Magic Atk');
});

test('non-equips and unrecorded equips show no stats line (v1.0.3)', () => {
  // A usable and an etc item render no stats block, ever.
  assert.equal(itemStatsLine(byName.get('Blue Potion')), null);
  assert.equal(itemStatsLine(byName.get('Squishy Liquid')), null);
  assert.equal(itemStatsLine(null), null);
  assert.equal(itemStatsLine(undefined), null);
  // Coverage is exactly the guide-slot records: every equip
  // WITH a line has a verbatim slot string behind it, and the
  // count matches the synced data (248 of 620 equips).
  const equips = index.filter(e => e.category === 'equip');
  const lined = equips.filter(e => itemStatsLine(e) !== null);
  assert.equal(lined.length, 248);
  assert.ok(lined.every(e => e.stats.length > 0));
});

test('buildSlotStats returns the selected build record (v1.0.3)', () => {
  const def = guide.builds.find(b => b.id === guide.default_build)!;
  // The default build's own first weapon band, read back
  // through the helper the Finder uses.
  const weapon = def.gear_bands?.map(b => b.slots?.weapon).find(Boolean);
  assert.ok(weapon?.name && weapon?.stats);
  const name = weapon!.name!.split(' / ')[0].trim();
  const rec = buildSlotStats(def, name);
  assert.ok(rec, 'default build weapon has no slot record');
  assert.equal(rec!.stats, String(weapon!.stats).trim());
  assert.ok(formatItemStats(rec)!.includes(String(weapon!.stats).trim()));
  // A build that does not list the item yields null, so the
  // Finder falls back to the index record.
  assert.equal(buildSlotStats(def, 'Blue Potion'), null);
  assert.equal(buildSlotStats(null, name), null);
});

// --- Training: estimates with Python's exact band maths ---
// Expected values produced by running Python's training_estimate
// on the synced data (Dec 29, 2026 cross-check).

test('training estimates (est. basis) match Python per band', () => {
  const expected: Record<string, [number, number] | null> = {
    '13-20': [11180, 17680],
    '20-30': [11375, 18200],
    '30-40': [12470, 20210],
    '40-50': [15120, 24570],
    '50-70': [21100, 34815],
    'Mesos': null,
  };
  for (const band of guide.training ?? []) {
    const est = trainingEstimate(band, monsters, []);
    const want = expected[band.levels];
    if (want === null) {
      assert.equal(est, null, band.levels);
    } else {
      assert.equal(est?.basis, 'estimate', band.levels);
      assert.deepEqual([Math.round(est!.low!), Math.round(est!.high!)], want, band.levels);
    }
  }
});

test('trainingKillsPerHour and band rims match Python', () => {
  assert.deepEqual(trainingKillsPerHour('13-20'), [430, 680]);
  assert.deepEqual(trainingKillsPerHour('20-30'), [350, 560]);
  assert.deepEqual(trainingKillsPerHour('50-70'), [200, 330]);
  assert.deepEqual(trainingKillsPerHour('Mesos'), [430, 680]); // mid defaults to 15
  assert.equal(trainingBandRim(17, [13, 20]), 'green');
  assert.equal(trainingBandRim(17, [20, 30]), 'red');
  assert.equal(trainingBandRim(17, [1, 10]), 'dim');
  assert.equal(trainingBandRim(17, null), null);
  assert.equal(bandIndexForLevel(guide.training ?? [], 17), 0);
  assert.equal(bandIndexForLevel(guide.training ?? [], 20), 1); // endpoint -> next band
});

const CSV_ROWS: SessionCsvRow[] = [
  { session_id: 's1', active_minutes: '30', exp_per_hour: '9000', mesos_per_hour: '5000', monster: 'Green Mushroom', map: 'Victoria Road : Tree Dungeon, Forest Up North IV' },
  { session_id: 's1', active_minutes: '45', exp_per_hour: '10000', mesos_per_hour: '6000', monster: 'Green Mushroom', map: 'Victoria Road : Tree Dungeon, Forest Up North IV' },
  { session_id: 's2', active_minutes: '20', exp_per_hour: '8000', mesos_per_hour: '4000', monster: 'Bubbling', map: 'Kerning City Subway : Line 1 <Area 1>' },
  { session_id: 's3', active_minutes: '1', exp_per_hour: '99999', mesos_per_hour: '1', monster: 'Slime', map: 'x' },
];

test('spotRankings dedupes autosaves and weights by minutes (Python)', () => {
  const ranked = spotRankings(CSV_ROWS, 50);
  assert.equal(ranked.length, 2); // s3 is under the 2-minute floor
  assert.equal(ranked[0].monster, 'Green Mushroom');
  assert.equal(ranked[0].sessions, 1); // longest snapshot only
  assert.equal(ranked[0].minutes, 45);
  assert.equal(ranked[0].exp_per_hour, 10000);
  assert.equal(ranked[1].monster, 'Bubbling');
  assert.deepEqual(spotRankings([], 50), []);
});

test('trainingEstimate "yours" basis matches Python on the same rows', () => {
  const ranked = spotRankings(CSV_ROWS, 50);
  const bands = guide.training ?? [];
  const first = trainingEstimate(bands[0], monsters, ranked);
  assert.equal(first?.basis, 'sessions');
  assert.equal(Math.round(first!.exp_per_hour!), 9385); // (10000*45 + 8000*20) / 65
  assert.equal(first?.sessions, 2);
  assert.equal(Math.round(first!.minutes!), 65);
  const second = trainingEstimate(bands[1], monsters, ranked);
  assert.equal(second?.basis, 'sessions');
  assert.equal(Math.round(second!.exp_per_hour!), 8000);
});

test('trainingTableRows pairs spots with real database monsters (Python)', () => {
  const rows = trainingTableRows((guide.training ?? [])[0], monsters);
  assert.equal(rows.length, 2);
  assert.equal(rows[0].monster, 'Green Mushroom');
  assert.equal(rows[0].exp, '26');
  assert.equal(rows[0].location, 'Victoria Road : Tree Dungeon, Forest Up North IV');
  assert.equal(rows[1].monster, 'Bubbling');
  assert.ok(rows[1].access.includes('subway entrance'));
});

test('formatNumber matches Python format_number', () => {
  assert.equal(formatNumber(9500), '9,500');
  assert.equal(formatNumber(12345), '12.3k');
  assert.equal(formatNumber(1234567), '1.23m');
  assert.equal(formatNumber(999), '999');
  assert.equal(formatNumber(0), '0');
});

// --- Virtualization bounds (Python v0.9.29 contract) ---

test('virtual window bounds the 917-item grid like Python', () => {
  const rows = Math.ceil(917 / 4); // 230 grid rows
  const offsets = computeOffsets(rows, () => 150);
  assert.equal(offsets[rows], 230 * 150);
  const [first, last] = visibleRange(offsets, 0, 336, 150);
  const liveTiles = (last - first + 1) * 4;
  assert.ok(liveTiles <= 40, `live tiles ${liveTiles}`);
  assert.equal(liveRowBound(336, 150, 1) * 4, 24); // Python's ~24
  // Deep scroll: the last item stays addressable.
  const [f2, l2] = visibleRange(offsets, offsets[rows] - 336, 336, 150);
  assert.equal(l2, rows - 1);
  assert.ok(f2 * 4 <= 917);
  assert.deepEqual(visibleRange([0], 0, 336, 150), [0, -1]);
});

test('virtual window bounds the 52-row dropper table', () => {
  const offsets = computeOffsets(52, r => 54 + (r % 3 === 0 ? 20 : 0));
  const [first, last] = visibleRange(offsets, 0, 520, 5 * 54);
  assert.ok(last - first + 1 < 52, 'not all rows live');
  assert.ok(last - first + 1 <= 30, `live rows ${last - first + 1}`);
});

// --- Expand never resizes the window (change note 4,
// Dec 30, 2026: reverses the Python v0.9.29 window growth for
// the Tauri app). The growth module is gone, no frontend code
// calls a window-size API, and the capability that allowed it
// was revoked.

test('expand leaves window geometry to the user', () => {
  const read = (rel: string) => readFileSync(new URL(rel, import.meta.url), 'utf8');
  const finder = read('../frontend/src/FinderTab.svelte');
  assert.ok(!finder.includes('windowExpand'), 'FinderTab still imports window growth');
  assert.ok(!finder.includes('setSize'), 'FinderTab resizes the window');
  assert.ok(!finder.includes('guideWindow'), 'FinderTab must not use the guide sizer either');
  assert.ok(finder.includes('EXPAND_HEIGHT'), 'expanded grid lost its fixed in-window height');
  // The old growth module is deleted, not just unreferenced.
  assert.throws(() => read('../frontend/src/windowExpand.ts'), /ENOENT/);
  // core:window:allow-set-size exists ONLY for the guide
  // open/close sizer (change note 8, guideWindow.ts).
  const cap = JSON.parse(read('../src-tauri/capabilities/default.json'));
  assert.ok(cap.permissions.includes('core:window:allow-set-size'));
  const sizer = read('../frontend/src/guideWindow.ts');
  assert.ok(sizer.includes('setSize'), 'guide sizer lost its window call');
});

// --- Scroll buffer (change note 5): at least one viewport of
// buffer each side, so a viewport-per-frame fling never lands
// on unrendered spacer.

test('scrollBufferPx is at least one viewport', () => {
  assert.equal(scrollBufferPx(1, 150, 336), 336);  // was 150 before the fix
  assert.equal(scrollBufferPx(2, 150, 336), 336);
  assert.equal(scrollBufferPx(5, 54, 200), 270);   // overscan wins when larger
  assert.equal(scrollBufferPx(1, 150, 0), 150);    // unmeasured viewport: overscan only
  // A full fling across the 917-item grid (230 rows x 150 px)
  // in viewport-sized steps always intersects rendered rows.
  const rows = Math.ceil(917 / 4);
  const offsets = computeOffsets(rows, () => 150);
  const total = offsets[rows];
  for (let top = 0; top <= total - 336; top += 336) {
    const [f, l] = visibleRange(offsets, top, 336, scrollBufferPx(2, 150, 336));
    const [vf, vl] = visibleRange(offsets, top, 336, 0);
    assert.ok(f <= vf && l >= vl, `window at ${top} does not cover the viewport`);
  }
  // Live tiles stay bounded: viewport + 2 buffers at 150 px
  // rows, 4 columns — well under the full 917.
  const live = bufferedLiveRowBound(336, 150, 2) * 4;
  assert.ok(live <= 64, `live tiles ${live}`);
  assert.ok(live < 917);
});

// --- Icon decode warm-up (change note 5): chunked, deduped,
// in order; failures never break the queue.

test('preloadIcons dedupes, chunks and survives failures', async () => {
  resetIconCache();
  const loaded: string[] = [];
  let inFlight = 0;
  let maxInFlight = 0;
  const fake = async (url: string) => {
    inFlight++; maxInFlight = Math.max(maxInFlight, inFlight);
    await new Promise(r => setTimeout(r, 1));
    inFlight--;
    if (url.includes('bad')) throw new Error('decode failed');
    loaded.push(url);
  };
  const urls = Array.from({ length: 60 }, (_, i) => `assets/item-${i}.png`);
  urls.push('assets/item-bad.png');
  assert.equal(preloadIcons(urls, fake), 61);
  assert.equal(preloadIcons(urls, fake), 0); // all already seen
  assert.equal(preloadIcons(['assets/item-0.png', 'assets/item-new.png'], fake), 1);
  // Let the drain finish (62 icons in chunks of 24; the bad one
  // rejects and is skipped, the other 61 load).
  for (let i = 0; i < 200 && loaded.length < 61; i++) {
    await new Promise(r => setTimeout(r, 5));
  }
  assert.equal(loaded.length, 61);
  assert.equal(warmedIconCount(), 62);
  assert.ok(loaded.includes('assets/item-new.png'), 'queue kept draining after a failure');
  assert.ok(!loaded.includes('assets/item-bad.png'));
  assert.ok(maxInFlight <= 24, `chunk bound exceeded: ${maxInFlight}`);
  resetIconCache();
});

// --- Scroll-following decode + retention (Dec 30, 2026
// follow-up): decoded icons are kept for the session, and the
// icons around the scroll position jump the queue — the two
// gaps behind Bruno's "tiles with names but no icons" report.

test('prioritizeIcons pulls scroll-ahead icons to the front of the queue', async () => {
  resetIconCache();
  const loaded: string[] = [];
  const fake = async (url: string) => { loaded.push(url); };
  const urls = Array.from({ length: 60 }, (_, i) => `assets/item-${i}.png`);
  preloadIcons(urls, fake);
  // The first chunk (24) is already in flight synchronously;
  // item-40 waits behind item-24..39 in linear order. A fling
  // landing on item-40 must pull it ahead of them.
  assert.equal(prioritizeIcons(['assets/item-40.png'], fake), 1);
  for (let i = 0; i < 200 && loaded.length < 60; i++) {
    await new Promise(r => setTimeout(r, 5));
  }
  assert.equal(loaded.length, 60);
  assert.ok(
    loaded.indexOf('assets/item-40.png') < loaded.indexOf('assets/item-24.png'),
    'prioritized icon did not jump the queue');
  resetIconCache();
});

test('decoded icons are retained and never decoded twice', async () => {
  resetIconCache();
  let calls = 0;
  const fake = async (_url: string) => { calls++; return { bitmap: true }; };
  const urls = ['assets/a.png', 'assets/b.png', 'assets/c.png'];
  assert.equal(preloadIcons(urls, fake), 3);
  for (let i = 0; i < 100 && retainedIconCount() < 3; i++) {
    await new Promise(r => setTimeout(r, 5));
  }
  assert.equal(retainedIconCount(), 3);
  assert.ok(urls.every(u => isIconReady(u)), 'decoded icons not retained');
  // Re-queueing or re-prioritizing a retained icon is a no-op:
  // the bitmap is held, not re-decoded on tile remount.
  assert.equal(preloadIcons(urls, fake), 0);
  assert.equal(prioritizeIcons(urls, fake), 0);
  await new Promise(r => setTimeout(r, 10));
  assert.equal(calls, 3);
  resetIconCache();
  assert.equal(retainedIconCount(), 0);
});

test('prioritizeIcons queues unseen icons at the front', async () => {
  resetIconCache();
  const loaded: string[] = [];
  const fake = async (url: string) => { loaded.push(url); };
  // A fling before any warm-up: the target icon is brand new
  // to the cache and must still decode first.
  assert.equal(prioritizeIcons(['assets/item-late.png'], fake), 1);
  for (let i = 0; i < 100 && !isIconReady('assets/item-late.png'); i++) {
    await new Promise(r => setTimeout(r, 5));
  }
  assert.deepEqual(loaded, ['assets/item-late.png']);
  assert.ok(isIconReady('assets/item-late.png'));
  resetIconCache();
});

test('expanded lists report their range to the icon warmer', () => {
  const vl = readFileSync(new URL('../frontend/src/VirtualList.svelte', import.meta.url), 'utf8');
  assert.ok(vl.includes('onrange'), 'VirtualList has no range callback');
  const finder = readFileSync(new URL('../frontend/src/FinderTab.svelte', import.meta.url), 'utf8');
  assert.ok(finder.includes('onrange={warmAround}'), 'expanded grids do not warm around the scroll');
  assert.ok(finder.includes('prioritizeIcons('), 'Finder does not prioritize icons');
});

// --- "Sell to players / Mesos" tile removed (change note 7).

test('visibleTrainingBands drops the Sell to players meso band', () => {
  const all = guide.training ?? [];
  assert.ok(all.some(b => String(b.levels) === 'Mesos'), 'fixture data lost the meso band');
  const visible = visibleTrainingBands(all);
  assert.equal(visible.length, all.length - 1);
  assert.ok(!visible.some(b => String(b.levels) === 'Mesos'));
  assert.ok(!visible.some(b => b.title === 'Sell to players'));
  assert.deepEqual(visibleTrainingBands(null), []);
  assert.deepEqual(visibleTrainingBands(undefined), []);
});

// Silence unused-import lint for the type-only re-export check.
export type { ItemEntry };
