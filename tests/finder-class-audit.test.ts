// Class-filter audit (Bruno, Jan 1, 2027): gear was showing
// under the wrong class chip — Lemona, a glove whose stats
// card reads Class Magician / Req INT 20, sat under
// Beginner/Common. Root cause: the class sub-filters
// classified from guide-band evidence only (an item no
// build's gear band claimed fell to Common), while the
// stats card reads the OSMS client record's own class
// list. 348 of the 615 covered equips disagreed.
//
// The fix makes itemFilterClasses the one classification:
// an OSMS record's class list when one was matched (the
// same field itemClassLabel renders, so filter and card
// cannot disagree), guide evidence only for the five
// equips with no record. This suite builds the index the
// way the app does — WITH data/equip-stats.json loaded —
// and sweeps the whole index. (tests/finder.test.ts keeps
// the Python-parity counts for the no-enrichment build,
// where the guide-evidence fallback still applies.)
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  buildItemIndex, itemClassLabel, itemFilterClasses, itemFilterMatch,
  ITEM_CLASS_FILTERS, type EquipStatsFile,
} from '../frontend/src/items.ts';
import type { GuideData, Monster } from '../frontend/src/data.ts';

const here = dirname(fileURLToPath(import.meta.url));
const dataDir = join(here, '..', 'frontend', 'public', 'data');
const monsters = (JSON.parse(readFileSync(join(dataDir, 'monsters.json'), 'utf8')) as { monsters: Monster[] }).monsters;
const guide = JSON.parse(readFileSync(join(dataDir, 'guide-data.json'), 'utf8')) as GuideData;
const equipStats = JSON.parse(readFileSync(join(dataDir, 'equip-stats.json'), 'utf8')) as EquipStatsFile;
const index = buildItemIndex(monsters, guide, equipStats);
const byName = new Map(index.map(e => [e.name, e]));
const equips = index.filter(e => e.category === 'equip');
const JOB = ['Warrior', 'Magician', 'Bowman', 'Thief'];
const GAME_ORDER = ['Beginner', 'Warrior', 'Magician', 'Bowman', 'Thief'];
const count = (filter: string, cls?: string) =>
  index.filter(e => itemFilterMatch(e, filter, cls)).length;

// --- The whole-index sweep: filter class == stats class ---

test('audit sweep: every covered equip filters under exactly its record classes', () => {
  const covered = equips.filter(e => e.equip);
  assert.equal(covered.length, 615);
  for (const e of covered) {
    const record = (e.equip!.classes ?? []).filter(c => JOB.includes(c));
    const want = GAME_ORDER.filter(c => record.includes(c));
    assert.deepEqual(itemFilterClasses(e), want, `${e.name}: filter classes`);
    // Chip by chip: the item appears under each of its
    // classes, under no other class, and under
    // Beginner/Common only when the record lists none.
    const chip = e.sub.startsWith('Weapons') ? 'Weapons' : 'Gear';
    for (const c of JOB) {
      assert.equal(itemFilterMatch(e, chip, c), record.includes(c),
        `${e.name} under ${chip}/${c}`);
    }
    assert.equal(itemFilterMatch(e, chip, 'Beginner/Common'), record.length === 0,
      `${e.name} under ${chip}/Beginner/Common`);
    assert.equal(itemFilterMatch(e, chip, 'All classes'), true, `${e.name} under All classes`);
    // And the stats card says the same thing.
    const label = itemClassLabel(e);
    assert.equal(label, record.length ? want.join(' / ') : 'All classes',
      `${e.name}: card label ${label}`);
  }
});

test('audit sweep: multi-class equips appear under each of their chips, never Common', () => {
  const multi = equips.filter(e => (e.equip?.classes?.length ?? 0) > 1);
  assert.equal(multi.length, 22);
  for (const e of multi) {
    const chip = e.sub.startsWith('Weapons') ? 'Weapons' : 'Gear';
    for (const c of e.equip!.classes!) {
      assert.equal(itemFilterMatch(e, chip, c), true, `${e.name} missing under ${c}`);
    }
    assert.equal(itemFilterMatch(e, chip, 'Beginner/Common'), false, `${e.name} under Common`);
  }
});

// --- Bruno's screenshot case ---

test('audit: Lemona files under Magician, as its card states', () => {
  const lemona = byName.get('Lemona')!;
  assert.deepEqual(lemona.equip?.classes, ['Magician']);
  assert.deepEqual(itemFilterClasses(lemona), ['Magician']);
  assert.equal(itemClassLabel(lemona), 'Magician');
  assert.equal(itemFilterMatch(lemona, 'Gear', 'Magician'), true);
  assert.equal(itemFilterMatch(lemona, 'Gear', 'Beginner/Common'), false);
});

// --- The five equips with no client record keep their
// guide-evidence classification (audit record:
// bench/class-filter-audit-2027-01-01.md) ---

test('audit: the five record-less equips classify from guide evidence', () => {
  const uncovered = equips.filter(e => !e.equip).map(e => e.name).sort();
  assert.deepEqual(uncovered, [
    'Black/Green/Yellow Headband', 'Calaf', 'Doros Robe', 'Moonlight', 'Starlight',
  ]);
  // Beginner build's Lv 1-9 hat, slot req states no class.
  assert.deepEqual(itemFilterClasses(byName.get('Black/Green/Yellow Headband')), []);
  assert.equal(itemFilterMatch(byName.get('Black/Green/Yellow Headband'), 'Gear', 'Beginner/Common'), true);
  // Magician builds' robe slots, INT stats on every record.
  for (const name of ['Calaf', 'Doros Robe', 'Moonlight', 'Starlight']) {
    assert.deepEqual(itemFilterClasses(byName.get(name)), ['Magician'], name);
    assert.equal(itemFilterMatch(byName.get(name), 'Gear', 'Magician'), true, name);
  }
});

// --- Corrected chip counts on the enriched index (class
// chips overlap now: a multi-class equip counts under each
// of its classes, so chip counts sum past the chip total) ---

test('audit: corrected class sub-filter counts', () => {
  const weapons: Record<string, number> = {
    'All classes': 146, Warrior: 68, Magician: 14, Bowman: 26, Thief: 41, 'Beginner/Common': 27,
  };
  const gear: Record<string, number> = {
    'All classes': 474, Warrior: 99, Magician: 83, Bowman: 107, Thief: 116, 'Beginner/Common': 69,
  };
  for (const c of ITEM_CLASS_FILTERS) {
    assert.equal(count('Weapons', c), weapons[c], `Weapons/${c}`);
    assert.equal(count('Gear', c), gear[c], `Gear/${c}`);
  }
});
