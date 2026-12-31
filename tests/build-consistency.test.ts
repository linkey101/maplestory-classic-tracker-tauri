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

/** The one build whose stat_plan text contains NO stat
 *  numbers at all, so neither the milestone visual nor the
 *  standing-facts visual has anything to draw; StatVisual
 *  shows the plan text itself for it instead of an empty
 *  card. The exception is self-invalidating: if the data or
 *  parser ever starts producing points or standing facts for
 *  it, this fails instead of silently masking it.
 *  (v1.0.3 listed STR-less Crossbowman and low-DEX Assassin
 *  here too; v1.0.4 parses their stated numbers — a fixed
 *  STR 5, a held DEX range and a total-DEX target — as
 *  standing facts, so they render the visual now.) */
const TEXT_ONLY_PLANS: Record<string, string> = {
  'beginner-standard':
    'plan sends all AP to a future job stat; the only number (57@10) is total AP, not a stat value, so there is genuinely nothing to visualise',
};

test('every build renders a Stats visual, or is the documented text-only plan', () => {
  assert.equal(guide.builds.length, 25);
  for (const build of guide.builds) {
    const { points, standing } = parseStatPlan(build.stat_plan);
    if (build.id in TEXT_ONLY_PLANS) {
      assert.equal(points.length, 0,
        `${build.id}: exception is stale, the plan now parses to points ${JSON.stringify(points)}; remove the exception`);
      assert.equal(standing.length, 0,
        `${build.id}: exception is stale, the plan now parses to standing ${JSON.stringify(standing)}; remove the exception`);
      assert.ok(build.stat_plan.trim().length > 0,
        `${build.id}: text-fallback build must carry plan text for StatVisual to show`);
    } else {
      assert.ok(points.length > 0 || standing.length > 0,
        `${build.id}: Stats box would fall back to plain text (stat_plan: ${build.stat_plan})`);
    }
  }
  for (const id of Object.keys(TEXT_ONLY_PLANS)) {
    assert.ok(guide.builds.some(b => b.id === id), `exception names a missing build: ${id}`);
  }
});

test('Warrior builds expose their full stated milestone set (v1.0.4)', () => {
  const byId = new Map(guide.builds.map(b => [b.id, b]));
  // The five standard Warrior builds share one text: "27 base
  // at 30, ~46 base/50 total keeping Lv 50 weapon". BOTH stated
  // milestones must parse (base values, one consistent series);
  // Bruno's v1.0.3 screenshot showed only the first.
  for (const id of ['fighter-sword', 'fighter-axe', 'page-blunt',
    'spearman-polearm', 'spearman-spear']) {
    assert.deepEqual(parseStatPlan(byId.get(id)!.stat_plan).points,
      [[30, { DEX: 27 }], [50, { DEX: 46 }]], `${id}: incomplete Warrior milestones`);
  }
  // The other two Warriors state different numbers entirely;
  // each build's visual must carry its OWN text's figures.
  assert.deepEqual(parseStatPlan(byId.get('page-sword-shield')!.stat_plan).points,
    [[30, { DEX: 25 }], [50, { DEX: 45 }]], 'page-sword-shield milestones');
  assert.deepEqual(parseStatPlan(byId.get('page-dexless-blunt')!.stat_plan).points,
    [[30, { STR: 157 }], [70, { STR: 357 }]], 'page-dexless-blunt milestones');
});

test('Assassin Low-DEX renders the standing visual path, not text (v1.0.4)', () => {
  const build = guide.builds.find(b => b.id === 'assassin-low-dex')!;
  const { points, standing } = parseStatPlan(build.stat_plan);
  assert.equal(points.length, 0, 'low-DEX plan states no levelled milestones');
  // Every number below is written in the build's own text:
  // "base DEX hold ~25-35" and "Slain only at total DEX 50".
  assert.deepEqual(standing, [
    { stat: 'DEX', kind: 'hold', range: [25, 35] },
    { stat: 'DEX', kind: 'target', value: 50, note: 'Slain' },
  ]);
});

test('STR-less Crossbowman renders its stated fixed STR (v1.0.4)', () => {
  const build = guide.builds.find(b => b.id === 'crossbowman-strless')!;
  const { points, standing } = parseStatPlan(build.stat_plan);
  assert.equal(points.length, 0, 'STR-less plan states no levelled milestones');
  assert.deepEqual(standing, [{ stat: 'STR', kind: 'fixed', value: 5 }]);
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
