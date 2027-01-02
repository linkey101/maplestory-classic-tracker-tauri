// Gear hover tips (Bruno, Jan 1, 2027): hovering a piece of
// gear in the Build tab (slot grid, weapon progression row)
// or the Finder tab (item tiles in both grids, drop cells)
// shows the detailed stats card the Finder renders for its
// selected item. These tests pin the shared resolution path
// (geartip.ts): a Build gear piece resolves through the
// Finder index to the SAME tooltip model buildItemTooltip
// produces for the Finder detail — never a second
// implementation, never an invented stat. The DOM behaviour
// (popup appears on hover, hides on leave) is asserted in
// the stress harness.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  buildItemIndex, buildItemTooltip, type EquipStatsFile,
} from '../frontend/src/items.ts';
import {
  gearTipForEntry, gearTipForGearItem, gearTipForName,
  gearTipForProgression, placeTip, GEAR_TIP_DELAY_MS,
} from '../frontend/src/geartip.ts';
import type { Build, GearItem, GuideData, Monster } from '../frontend/src/data.ts';

const here = dirname(fileURLToPath(import.meta.url));
const dataDir = join(here, '..', 'frontend', 'public', 'data');
const read = (rel: string) => readFileSync(join(here, rel), 'utf8');
const monsters = (JSON.parse(readFileSync(join(dataDir, 'monsters.json'), 'utf8')) as { monsters: Monster[] }).monsters;
const guide = JSON.parse(readFileSync(join(dataDir, 'guide-data.json'), 'utf8')) as GuideData;
const equipStats = JSON.parse(
  readFileSync(join(dataDir, 'equip-stats.json'), 'utf8')) as EquipStatsFile;
const index = buildItemIndex(monsters, guide, equipStats);
const byName = new Map(index.map(e => [e.name, e]));

// Bruno's own build (Magician Ice/Lightning Standard) and
// the Blue Plain Robe slot item its bands carry — the robe
// is his reference item (the v1.0.5 in-game tooltip
// screenshot).
const ilStandard = guide.builds.find(b => b.id === 'il-standard') as Build;
assert.ok(ilStandard, 'il-standard build missing from the guide data');
let robeSlot: GearItem | null = null;
for (const band of ilStandard.gear_bands ?? []) {
  for (const slot of Object.values(band.slots ?? {})) {
    if (slot?.name === 'Blue Plain Robe') robeSlot = slot;
  }
}
assert.ok(robeSlot, 'Blue Plain Robe slot missing from il-standard');

// ---- 1. A Build gear piece resolves to the Finder's model.

test('geartip: a Build slot item resolves to the same tooltip the Finder produces', () => {
  const tip = gearTipForGearItem(robeSlot, index, ilStandard);
  assert.ok(tip);
  assert.equal(tip.name, 'Blue Plain Robe');
  // The whole model is the Finder's own object for the same
  // entry + build — deep equality, not a lookalike.
  assert.deepEqual(tip.tooltip, buildItemTooltip(byName.get('Blue Plain Robe'), ilStandard));
  assert.equal(tip.statsLine, null);
  assert.equal(tip.basic, null);
  // Spot-check the enriched fields (Bruno's screenshot
  // values, pinned in release-106): Req Lv 15, Req INT 20,
  // INT +3, both defence lines, 10 slots.
  assert.ok(tip.tooltip);
  assert.equal(tip.tooltip.classLabel, 'Magician');
  assert.equal(tip.tooltip.reqLevel, 15);
  assert.deepEqual(tip.tooltip.reqStats, [{ stat: 'INT', value: 20 }]);
  assert.deepEqual(tip.tooltip.lines, [
    { label: 'INT', value: '+3' },
    { label: 'Weapon Def.', value: '+29' },
    { label: 'Magic Def.', value: '+38' },
  ]);
  assert.equal(tip.tooltip.slots, 10);
});

test('geartip: name and entry resolution land on the same model', () => {
  const entry = byName.get('Blue Plain Robe');
  const expected = buildItemTooltip(entry, ilStandard);
  assert.deepEqual(gearTipForEntry(entry, ilStandard)?.tooltip, expected);
  assert.deepEqual(gearTipForName('Blue Plain Robe', index, ilStandard)?.tooltip, expected);
});

// ---- 2. Progression cells: shortened names resolve through
// the build's own band weapons.

test('geartip: progression names resolve to their full items', () => {
  const hardwood = gearTipForProgression(
    { name: 'Hardwood', level: 10, icon: 'item-hardwood-wand.png' }, ilStandard, index);
  assert.equal(hardwood?.name, 'Hardwood Wand');
  assert.ok(hardwood?.tooltip);
  assert.deepEqual(hardwood.tooltip, buildItemTooltip(byName.get('Hardwood Wand'), ilStandard));

  const assassin = guide.builds.find(b => b.id === 'assassin-standard') as Build;
  const titans = gearTipForProgression(
    { name: 'Titans', level: 30, icon: null }, assassin, index);
  assert.equal(titans?.name, 'Steel Titans');
  assert.ok(titans?.tooltip || titans?.statsLine,
    'Steel Titans resolved without any stated record');
});

// ---- 3. The fallbacks mirror the Finder detail exactly.

test('geartip: an unparsable record falls back to the single line, like the Finder', () => {
  // On the prose-only index (no client file — the
  // release-105 setup), Wooden Buckler's stats state no
  // field with a value, so buildItemTooltip is null and the
  // Finder shows the single line; the hover model must
  // carry that same line. (With the client file loaded the
  // buckler has a real record and takes the detailed path —
  // asserted implicitly by the deep-equality tests above.)
  const proseIndex = buildItemIndex(monsters, guide);
  const tip = gearTipForName('Wooden Buckler', proseIndex, ilStandard);
  assert.ok(tip);
  assert.equal(tip.tooltip, null);
  assert.ok(tip.statsLine?.includes('Shield Guard'),
    'buckler fallback line lost its record: ' + tip.statsLine);
  assert.equal(tip.basic, null);
});

test('geartip: the known OSMS-unmatched equips keep their prose, gaining nothing', () => {
  // The five names the client dataset does not carry stay
  // prose-only (release-106): the hover model is whatever
  // buildItemTooltip yields from the guide record — equal
  // to the Finder's, with no client-only fields appearing.
  for (const name of ['Calaf', 'Moonlight', 'Doros Robe', 'Starlight']) {
    const entry = byName.get(name);
    assert.equal(entry?.equip, null, `${name} unexpectedly matched a client record`);
    const tip = gearTipForName(name, index, ilStandard);
    assert.deepEqual(tip?.tooltip, buildItemTooltip(entry, ilStandard),
      `${name}: hover model differs from the Finder model`);
    assert.ok(tip?.tooltip, `${name}: prose tooltip missing`);
    assert.ok(!tip.tooltip.lines.some(l => l.label.includes('Def.')),
      `${name} gained a defence line its prose does not state`);
  }
});

test('geartip: a piece with no stats anywhere gets the basic name/type model only', () => {
  const potion = gearTipForName('Blue Potion', index, ilStandard);
  assert.deepEqual(potion, {
    name: 'Blue Potion', tooltip: null, statsLine: null, basic: 'Use · Potions & food',
  });
  // A name nothing resolves to: name only, no stats, and an
  // empty name yields no tip at all.
  const unknown = gearTipForName('Zqx Wkv Jjj', index, ilStandard);
  assert.deepEqual(unknown, {
    name: 'Zqx Wkv Jjj', tooltip: null, statsLine: null, basic: null,
  });
  assert.equal(gearTipForName('', index, ilStandard), null);
  assert.equal(gearTipForGearItem(null, index, ilStandard), null);
  assert.equal(gearTipForGearItem({ empty_note: 'None' }, index, ilStandard), null);
});

// ---- 4. Placement: beside the anchor, flipped and clamped
// at the window edges.

test('geartip: placeTip prefers the right side, centred on the anchor', () => {
  const pos = placeTip(
    { top: 100, left: 100, width: 50, height: 20 }, { w: 200, h: 100 }, { w: 1000, h: 800 });
  assert.deepEqual(pos, { x: 160, y: 60 });
});

test('geartip: placeTip flips left at the right edge and clamps vertically', () => {
  const flipped = placeTip(
    { top: 100, left: 900, width: 50, height: 20 }, { w: 200, h: 100 }, { w: 1000, h: 800 });
  assert.equal(flipped.x, 690);
  const bottom = placeTip(
    { top: 780, left: 100, width: 50, height: 20 }, { w: 200, h: 100 }, { w: 1000, h: 800 });
  assert.equal(bottom.y, 694);
  const top = placeTip(
    { top: 0, left: 100, width: 50, height: 20 }, { w: 200, h: 100 }, { w: 1000, h: 800 });
  assert.equal(top.y, 6);
  // A popup larger than the view still lands at the margin,
  // never at a negative coordinate.
  const huge = placeTip(
    { top: 5, left: 5, width: 10, height: 10 }, { w: 1200, h: 900 }, { w: 1000, h: 800 });
  assert.ok(huge.x >= 6 && huge.y >= 6, 'oversized popup escaped the margin: ' + JSON.stringify(huge));
});

test('geartip: the hover delay is a settle, not a flash', () => {
  assert.ok(GEAR_TIP_DELAY_MS >= 200 && GEAR_TIP_DELAY_MS <= 500,
    'delay outside the civilised band: ' + GEAR_TIP_DELAY_MS);
});

// ---- 5. Wiring pins: both tabs use the one shared path.

test('geartip wiring: Build tab slots and progression carry the shared action', () => {
  const build = read('../frontend/src/BuildTab.svelte');
  assert.ok(build.includes('buildItemIndex(monsters, guide, equipStatsData.value)'),
    'Build tab does not build the Finder index from the same inputs');
  assert.ok(build.includes('use:gearTip={() => (shown ? gearTipForGearItem(shown, itemIndex, build) : null)}'),
    'slot buttons do not carry the gear hover');
  assert.ok(build.includes('<GearVisual {build} {guide} {itemIndex} />'),
    'Build tab does not pass the index to the gear visual');
  const visual = read('../frontend/src/GearVisual.svelte');
  assert.ok(visual.includes('use:gearTip={() => gearTipForProgression(e, build, itemIndex)}'),
    'progression cells do not carry the gear hover');
  const guideShell = read('../frontend/src/Guide.svelte');
  assert.ok(guideShell.includes('<BuildTab {build} {guide} {monsters} />'),
    'Guide does not pass monsters to the Build tab');
});

test('geartip wiring: Finder tiles and drop cells carry the same action', () => {
  const finder = read('../frontend/src/FinderTab.svelte');
  const tileHovers = finder.split('use:gearTip={() => gearTipForEntry(e, build)}').length - 1;
  assert.equal(tileHovers, 2,
    'expected the hover on both the collapsed and expanded item tiles, got ' + tileHovers);
  assert.ok(finder.includes('use:gearTip={() => gearTipForName(d.name, itemIndex, build)}'),
    'drop cells do not carry the gear hover');
  // Click behaviours are still wired exactly as before.
  assert.ok(finder.includes('onclick={() => (selectedItem = e)}'), 'collapsed tile click changed');
  assert.ok(finder.includes('onclick={() => goToItem(d.name)}'), 'drop cell click changed');
  assert.ok(finder.includes('onclick={() => goToMonster(mob.name)}'), 'dropper monster click changed');
});

test('geartip wiring: one host at the app root renders the shared card', () => {
  const app = read('../frontend/src/App.svelte');
  assert.ok(app.includes('<GearTipHost />'), 'App does not mount the gear tip host');
  const host = read('../frontend/src/GearTipHost.svelte');
  assert.ok(host.includes('<ItemStatsCard tooltip={model.tooltip} />'),
    'host does not render the shared stats card');
  assert.ok(host.includes('placeTip('), 'host does not place the popup with placeTip');
  assert.ok(host.includes('pointer-events: none'), 'popup can intercept the pointer');
  assert.ok(host.includes('position: fixed'), 'popup is not viewport-fixed (a scroller could clip it)');
});
