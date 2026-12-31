import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import {
  gearBandProgression, parseGearProgression, parseSkillPoints, parseStatPlan,
} from '../frontend/src/guide.ts';
import type { GuideData } from '../frontend/src/data.ts';

// Build-tab consistency across ALL 25 builds (v1.0.3 audit,
// Bruno: "when the warrior class is selected there is not
// stats… look over all the classes and build and ensure the
// data, gear, and skills are displayed consistently").
//
// Every build must render a non-empty Stats visual, Skills
// rows, Gear progression row, and equip grid. A build may
// only appear in an exception list with a data reason, and
// the exception must stay honest: if the data or parser ever
// starts producing the real thing, the stale exception fails
// here instead of silently masking it.

const dataDir = fileURLToPath(new URL('../frontend/public/data/', import.meta.url));
const guide = JSON.parse(readFileSync(dataDir + 'guide-data.json', 'utf8')) as GuideData;

/** Builds whose stat_plan text states a rule rather than
 *  levelled milestones, so parseStatPlan legitimately yields
 *  no points; StatVisual shows the plan text itself for these
 *  instead of an empty card. */
const STAT_POINT_EXCEPTIONS: Record<string, string> = {
  'beginner-standard':
    'plan sends all AP to a future job stat; the only number (57@10) is total AP, not a stat value',
  'crossbowman-strless':
    'plan is a rule (STR 5 forever, every AP into DEX) with no levelled milestones',
  'assassin-low-dex':
    'plan gives a DEX range/cap (~25-35, total 50 for Slain) with no levelled milestones',
};

test('every build has Stats data, or a documented text-only plan', () => {
  assert.equal(guide.builds.length, 25);
  for (const build of guide.builds) {
    const { points } = parseStatPlan(build.stat_plan);
    if (build.id in STAT_POINT_EXCEPTIONS) {
      assert.equal(points.length, 0,
        `${build.id}: exception is stale, the plan now parses to ${JSON.stringify(points)}; remove the exception`);
      assert.ok(build.stat_plan.trim().length > 0,
        `${build.id}: text-fallback build must carry plan text for StatVisual to show`);
    } else {
      assert.ok(points.length > 0,
        `${build.id}: Stats visual would be empty (stat_plan: ${build.stat_plan})`);
    }
  }
  for (const id of Object.keys(STAT_POINT_EXCEPTIONS)) {
    assert.ok(guide.builds.some(b => b.id === id), `exception names a missing build: ${id}`);
  }
});

test('every build renders Skills rows in both job sections', () => {
  for (const build of guide.builds) {
    for (const key of ['first_job', 'second_job'] as const) {
      const bands = build[key] ?? [];
      assert.ok(bands.length > 0, `${build.id}: ${key} section missing`);
      let rows = 0;
      for (const band of bands) {
        const skills = band.skills ?? [];
        assert.ok(skills.length > 0, `${build.id}: empty skill band ${key} ${band.levels}`);
        for (const s of skills) {
          assert.ok(s.name, `${build.id}: skill without a name in ${key} ${band.levels}`);
          assert.ok(parseSkillPoints(s.points),
            `${build.id}: unparseable points ${JSON.stringify(s.points)} for ${s.name}`);
          rows++;
        }
      }
      assert.ok(rows > 0, `${build.id}: no skill rows in ${key}`);
    }
  }
});

test('every build renders a Gear progression row (notes, else bands)', () => {
  for (const build of guide.builds) {
    // Mirrors GearVisual: icon-bearing notes entries first,
    // the build's own band progression as the fallback.
    const noted = parseGearProgression(build, guide).filter(e => e.icon);
    const shown = noted.length ? noted : gearBandProgression(build);
    assert.ok(shown.length > 0, `${build.id}: Gear box would be empty`);
    for (const e of shown) assert.ok(e.icon, `${build.id}: shown entry ${e.name} has no icon`);
    // The band fallback must exist for every build, so the
    // row can never go empty while the build has gear data.
    assert.ok(gearBandProgression(build).length > 0,
      `${build.id}: no band weapon progression available as fallback`);
  }
});

test('gear icon matching: shortened notes names resolve to the build’s own weapons', () => {
  const byId = new Map(guide.builds.map(b => [b.id, b]));
  // Assassin notes shorten Steel Titans/Igor/Guards/… to their
  // tail words; all seven listed claws must show icons (was 1).
  const assassin = parseGearProgression(byId.get('assassin-standard'), guide);
  assert.equal(assassin.length, 7);
  assert.ok(assassin.every(e => e.icon), JSON.stringify(assassin));
  // Low-DEX Assassin notes carry no standalone list; the band
  // fallback carries the progression (Meba kept, Slain last).
  const lowDex = gearBandProgression(byId.get('assassin-low-dex'));
  assert.deepEqual(lowDex.map(e => e.name), [
    "Beginner's Garnier", 'Steel Titans', 'Steel Igor', 'Meba',
    'Bronze Guardian / Dark Guardian', 'Steel Slain',
  ]);
  // A generic word must not steal another build's item:
  // bandit-sindit's "Claw" stays iconless rather than taking
  // Reef Claw's icon.
  const sindit = parseGearProgression(byId.get('bandit-sindit'), guide);
  assert.equal(sindit.find(e => e.name === 'Claw')?.icon, null);
});

test('every build has a well-formed equip grid and Pros/Cons', () => {
  for (const build of guide.builds) {
    assert.ok(build.pros.length > 0, `${build.id}: empty Pros`);
    assert.ok(build.cons.length > 0, `${build.id}: empty Cons`);
    const bands = build.gear_bands ?? [];
    assert.ok(bands.length > 0, `${build.id}: no gear bands`);
    const seen = new Set<string>();
    for (const band of bands) {
      assert.ok(!seen.has(band.levels), `${build.id}: duplicate band levels ${band.levels}`);
      seen.add(band.levels);
      const weapon = (band.slots ?? {}).weapon;
      assert.ok(weapon && weapon.name,
        `${build.id}: band ${band.levels} has no weapon (grid leads with it)`);
      for (const [slot, item] of Object.entries(band.slots ?? {})) {
        assert.ok(item === null || item.empty_note || item.name,
          `${build.id}: malformed slot ${slot} in band ${band.levels}`);
      }
    }
  }
});
