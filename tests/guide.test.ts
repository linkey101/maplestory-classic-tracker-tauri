import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import {
  defaultQuestId, finderDropRows, gearBandForLevel, gearSourceTag,
  groupDropRows, levelRange, matchQuest, monsterFilterMatch, parseGearProgression,
  parseSkillPoints, parseStatPlan, QUEST_CATEGORIES, QUEST_LOCATION_MAPS,
  QUEST_NPC_PINS, QUEST_SORTS, QUEST_TOWN_MAPS, questCatalog, questCategories,
  questCategoryMatch, questMapBoxHeight, questMapImageRect, questMapPinPoint,
  questMapView, questNpcRoute, questRewardExp, questSections, questTownMap,
  searchMonsters, sortQuests, VICTORIA_MAP_H, VICTORIA_MAP_W,
  type QuestMapInfo,
} from '../frontend/src/guide.ts';
import type { GuideData, Monster, Quest } from '../frontend/src/data.ts';

const dataDir = fileURLToPath(new URL('../frontend/public/data/', import.meta.url));
const guide = JSON.parse(readFileSync(dataDir + 'guide-data.json', 'utf8')) as GuideData;
const monsters = (JSON.parse(readFileSync(dataDir + 'monsters.json', 'utf8')) as { monsters: Monster[] }).monsters;
const byId = new Map(guide.quests.map(q => [q.id, q]));
const quest = (id: string): Quest => byId.get(id) as Quest;

// --- Skills (Python parse_skill_points) ---

test('parseSkillPoints matches Python', () => {
  assert.deepEqual(parseSkillPoints('20/20'), [20, 20]);
  assert.deepEqual(parseSkillPoints('1/15'), [1, 15]);
  assert.deepEqual(parseSkillPoints('25/20'), [20, 20]); // clamped like Python
  assert.equal(parseSkillPoints('20'), null);
  assert.equal(parseSkillPoints('1/0'), null);
  assert.equal(parseSkillPoints('1/101'), null);
  assert.equal(parseSkillPoints(''), null);
});

test('levelRange parses band spans', () => {
  assert.deepEqual(levelRange({ levels: '10-17' }), [10, 17]);
  assert.deepEqual(levelRange({ levels: '30' }), [30, 30]);
  assert.equal(levelRange({}), null);
});

// --- Build: stat plan (Python parse_stat_plan, all 25 builds) ---
// Expected values produced by running Python's parse_stat_plan on
// the synced guide-data.json (Dec 29, 2026 cross-check), with
// documented divergences where Python's parser misses phrasing
// that IS in the text (v1.0.3 audit, v1.0.4 completion):
//  - the five standard Warrior builds state their DEX milestones
//    as "27 base at 30" and "~46 base/50 total keeping Lv 50
//    weapon"; the TS parser reads both, as base values:
//    [[30, { DEX: 27 }], [50, { DEX: 46 }]]. Python returns [].
//  - plans stating stats without levels yield `standing` facts
//    (held range / total target / fixed value) so those builds
//    render a visual instead of plain text.

const EXPECTED_STAT_PLANS: Record<string, { main: string | null; points: unknown; standing?: unknown }> = {
  'beginner-standard': { main: null, points: [] },
  'fighter-sword': { main: 'STR', points: [[30, { DEX: 27 }], [50, { DEX: 46 }]] },
  'fighter-axe': { main: 'STR', points: [[30, { DEX: 27 }], [50, { DEX: 46 }]] },
  'page-blunt': { main: 'STR', points: [[30, { DEX: 27 }], [50, { DEX: 46 }]] },
  'page-sword-shield': { main: 'STR', points: [[30, { DEX: 25 }], [50, { DEX: 45 }]] },
  'spearman-polearm': { main: 'STR', points: [[30, { DEX: 27 }], [50, { DEX: 46 }]] },
  'spearman-spear': { main: 'STR', points: [[30, { DEX: 27 }], [50, { DEX: 46 }]] },
  'page-dexless-blunt': {
    main: null, points: [[30, { STR: 157 }], [70, { STR: 357 }]],
    standing: [{ stat: 'DEX', kind: 'fixed', value: 5 }],
  },
  'il-standard': { main: 'INT', points: [[30, { LUK: 20 }], [50, { LUK: 40 }], [70, { LUK: 47, INT: 315 }]] },
  'il-thunder-mobbing': { main: 'INT', points: [[30, { LUK: 20 }], [50, { LUK: 40 }], [70, { LUK: 47, INT: 315 }]] },
  'fp-standard': { main: 'INT', points: [[30, { LUK: 20 }], [50, { LUK: 40 }], [70, { LUK: 47, INT: 315 }]] },
  'cleric-party': { main: 'INT', points: [[30, { LUK: 20 }], [50, { LUK: 40 }], [70, { LUK: 47, INT: 315 }]] },
  'cleric-solo': { main: 'INT', points: [[30, { LUK: 20 }], [50, { LUK: 40 }], [70, { LUK: 47, INT: 315 }]] },
  'lukless': { main: null, points: [[30, { INT: 157 }], [70, { INT: 357 }]] },
  'hunter-standard': { main: 'DEX', points: [[30, { STR: 30, DEX: 134 }], [50, { STR: 50 }], [70, { STR: 48, DEX: 314 }]] },
  'hunter-arrow-bomb-first': { main: 'DEX', points: [[30, { STR: 30, DEX: 134 }], [50, { STR: 50 }], [70, { STR: 48, DEX: 314 }]] },
  'hunter-double-shot': { main: 'DEX', points: [[30, { STR: 30, DEX: 134 }], [50, { STR: 50 }], [70, { STR: 48, DEX: 314 }]] },
  'crossbowman-standard': { main: 'DEX', points: [[30, { STR: 20, DEX: 144 }], [50, { STR: 40 }], [70, { STR: 60, DEX: 314 }]] },
  'crossbowman-iron-arrow-first': { main: 'DEX', points: [[30, { STR: 20, DEX: 144 }], [50, { STR: 40 }], [70, { STR: 60, DEX: 314 }]] },
  'crossbowman-strless': {
    main: null, points: [],
    standing: [{ stat: 'STR', kind: 'fixed', value: 5 }],
  },
  'assassin-standard': { main: 'LUK', points: [[30, { DEX: 30, LUK: 132 }], [70, { LUK: 313 }]] },
  'assassin-low-dex': {
    main: 'LUK', points: [],
    standing: [
      { stat: 'DEX', kind: 'hold', range: [25, 35] },
      { stat: 'DEX', kind: 'target', value: 50, note: 'Slain' },
    ],
  },
  'bandit-sindit': { main: 'LUK', points: [[30, { DEX: 30 }], [40, { DEX: 35 }], [50, { DEX: 45 }], [70, { LUK: 316 }]] },
  'bandit-no-reset': { main: 'LUK', points: [[15, { DEX: 10 }], [30, { DEX: 25, LUK: 137 }], [40, { DEX: 35 }], [50, { DEX: 45 }]] },
  'bandit-str-dagger': { main: 'LUK', points: [[30, { STR: 17, LUK: 144 }], [70, { STR: 65, LUK: 296 }]] },
};

test('parseStatPlan for every build (Python parity + Warrior/standing extensions)', () => {
  for (const build of guide.builds) {
    const expected = EXPECTED_STAT_PLANS[build.id];
    assert.ok(expected, `no expectation for ${build.id}`);
    const parsed = parseStatPlan(build.stat_plan);
    assert.equal(parsed.main, expected.main, `${build.id} main`);
    assert.deepEqual(parsed.points, expected.points, `${build.id} points`);
    assert.deepEqual(parsed.standing, expected.standing ?? [], `${build.id} standing`);
  }
});

// --- Build: gear progression + bands + source tags ---

test('parseGearProgression matches Python for il-standard', () => {
  const il = guide.builds.find(b => b.id === 'il-standard')!;
  assert.deepEqual(parseGearProgression(il, guide), [
    { name: 'Hardwood', level: 15, icon: 'item-hardwood-wand.png' },
    { name: 'Metal', level: 20, icon: 'item-metal-wand.png' },
    { name: 'Ice', level: 25, icon: 'item-ice-wand.png' },
    { name: 'Mithril', level: 30, icon: 'item-mithril-wand.png' },
    { name: 'Wizard', level: 35, icon: 'item-wizard-wand.png' },
    { name: 'Fairy', level: 40, icon: 'item-fairy-wand.png' },
    { name: 'Cromi', level: 50, icon: 'item-cromi.png' },
  ]);
});

test('gearBandForLevel and gearSourceTag match Python rules', () => {
  const il = guide.builds.find(b => b.id === 'il-standard')!;
  const bands = il.gear_bands ?? [];
  assert.equal(gearBandForLevel(bands, null)?.levels, bands[0].levels);
  assert.equal(gearBandForLevel(bands, 17)?.levels, '15-19');
  const bandana = bands[0].slots?.hat;
  assert.equal(gearSourceTag(bandana), 'Shop');
  assert.equal(gearSourceTag(null), '');
  assert.equal(gearSourceTag({ name: 'x' }), '');
});

// --- Quests: sections (Python quest_sections) ---
// Counts re-pinned when the dataset grew from the curated 48 to
// the full 459-quest catalog (MS-Classic quest database merge):
// database entries carry no `until`, so they take the Python
// fallback window (level + 15) in the status sections.

test('questSections at Lv 17 Magician over the full catalog', () => {
  const s = questSections(guide.quests, 17, 'Magician', new Set());
  assert.deepEqual(
    [s.recommended.length, s.upcoming.length, s.missed.length, s.done.length],
    [175, 10, 18, 0]);
  assert.equal(defaultQuestId(s), 'letter-for-lucas');
  const withDone = questSections(guide.quests, 17, 'Magician', new Set(['betty-research']));
  assert.equal(withDone.done.length, 1);
  assert.equal(withDone.recommended.length, 174);
});

// --- Quest Helper: All view + catalog search ---

test('questCatalog holds every quest, sorted, nothing hidden', () => {
  const all = questCatalog(guide.quests);
  assert.equal(all.length, guide.quests.length);
  assert.equal(all.length, 459);
  // Sorted by level then name.
  for (let i = 1; i < all.length; i++) {
    const a = all[i - 1], b = all[i];
    assert.ok(
      a.level < b.level || (a.level === b.level && a.name.localeCompare(b.name) <= 0),
      `catalog out of order at ${i}: ${a.name} -> ${b.name}`);
  }
  // Other classes' quests are present (the status sections filter
  // them out; the All view must not).
  assert.ok(all.some(q => q.id === 'the-warrior-s-next-journey'));
  assert.ok(all.some(q => q.id === 'job-1-warrior'));
  // Not-worthwhile / past-window quests are present too.
  assert.ok(all.some(q => q.id === 'midnight-rest-quest'));
});

test('questCatalog search matches name, giver and location', () => {
  assert.equal(questCatalog(guide.quests, 'pia').length, 12);
  assert.ok(questCatalog(guide.quests, 'pia').every(q => matchQuest(q, 'pia')));
  assert.ok(questCatalog(guide.quests, 'henesys').length > 40);
  assert.equal(questCatalog(guide.quests, 'zzz-no-such-quest').length, 0);
  assert.equal(questCatalog(guide.quests, '  ').length, 459);
  const betty = quest('betty-research');
  assert.ok(matchQuest(betty, 'BETTY'));
  assert.ok(matchQuest(betty, 'ellinia'));
  assert.ok(!matchQuest(betty, 'perion'));
});

// --- Quests: town/location maps + pins (Python v0.9.20/v0.9.24 tests) ---

test('Betty pin is the audited Ellinia fraction', () => {
  assert.deepEqual(QUEST_NPC_PINS['betty'], [0.23, 0.71]);
  const info = questTownMap({ npc: 'Betty', location: 'Ellinia' } as Quest);
  assert.equal(info?.town, 'Ellinia');
  assert.deepEqual([info?.x, info?.y], [0.23, 0.71]);
  assert.ok(!info?.location_map);
});

test('pin tip fraction is invariant under zoom and pan (v0.9.20)', () => {
  for (const [cw, ch, iw, ih] of [[720, 340, 174, 324], [580, 220, 564, 138], [720, 340, 704, 121]] as const) {
    for (const zoom of [1.0, 1.44, 2.0, 3.7, 4.0]) {
      for (const [px, py] of [[0, 0], [-120, -40], [200, 90], [-9999, 9999]] as const) {
        const view = questMapView(cw, ch, iw, ih, zoom, px, py);
        const [rx, ry, rw, rh] = questMapImageRect(view);
        const [qx, qy] = questMapPinPoint(view, 0.23, 0.71);
        assert.ok(Math.abs((qx - rx) / rw - 0.23) < 1e-9, `x drift ${cw}x${ch} z${zoom} p${px},${py}`);
        assert.ok(Math.abs((qy - ry) / rh - 0.71) < 1e-9, 'y drift');
        assert.ok(Math.abs(rw - view.disp_w) <= 0.5, 'rect w');
        assert.ok(Math.abs(rh - view.disp_h) <= 0.5, 'rect h');
      }
    }
  }
});

test('location maps for the 8 off-town givers (v0.9.24)', () => {
  const cases: Record<string, [string, [number, number]]> = {
    'winston-fossil': ['East Rocky Mountain II', [0.70, 0.69]],
    'pia-blue-mushroom': ['Henesys Park', [0.60, 0.67]],
    'maya-medicine': ['Henesys Townstreet', [0.39, 0.55]],
    'luke-security': ['Henesys Dungeon Entrance', [0.89, 0.65]],
    'citizenship-henesys': ['Henesys Town Hall', [0.64, 0.78]],
    'citizenship-kerning': ['Kerning City Civic Center', [0.90, 0.60]],
    'job-1-magician': ['Magic Library', [0.50, 0.55]],
    'caretakers-ledger': ['The Circulation Desk', [0.50, 0.50]],
  };
  for (const [id, [name, pin]] of Object.entries(cases)) {
    const info = questTownMap(quest(id));
    assert.ok(info?.location_map, `${id} should use a location map`);
    assert.equal(info?.town, name, id);
    assert.deepEqual([info?.x, info?.y], pin, id);
    assert.ok(questNpcRoute(quest(id), info), `${id} keeps route text`);
  }
  // Combined giver resolves to the first named location.
  assert.equal(questTownMap(quest('citizen-earrings'))?.town, 'Henesys Town Hall');
});

test('no-minimap givers keep town map + route, never a fake map (v0.9.24)', () => {
  const cases: Record<string, string> = {
    'job-1-bowman': 'Henesys',
    'job-1-thief': 'Kerning City',
    'job-1-warrior': 'Perion',
    'niora-hospital': 'Kerning City',
    'sleepless-sleepywood': 'Sleepywood',
    'wetbottom-book': 'Sleepywood',
  };
  for (const [id, town] of Object.entries(cases)) {
    const info = questTownMap(quest(id));
    assert.ok(!info?.location_map, id);
    assert.equal(info?.town, town, id);
    assert.equal(info?.x, null, id);
    assert.ok(questNpcRoute(quest(id), info), `${id} route`);
  }
  // A giver WITH a town pin shows no route text.
  assert.equal(questNpcRoute(quest('betty-research'), questTownMap(quest('betty-research'))), '');
});

test('quest map box height is the width-driven height at the map aspect', () => {
  const ellinia = questTownMap(quest('betty-research'));
  // Ellinia is 171x318: at width 1000 the box is 1000*318/171.
  // (Was HALF this under the v0.9.31 rule, which squashed the
  // Victoria map; Bruno reversed it Jan 1, 2027.)
  assert.equal(questMapBoxHeight(1000, ellinia), 1860);
  assert.equal(questMapBoxHeight(100, ellinia), 186);
  assert.equal(questMapBoxHeight(50, ellinia), 110); // floor
  // Victoria fallback: the bundled world map is 986x726.
  assert.equal(questMapBoxHeight(986, null), 726);
});

function pngSize(rel: string): [number, number] {
  const buf = readFileSync(dataDir + rel);
  assert.equal(buf.subarray(1, 4).toString('latin1'), 'PNG', rel);
  return [buf.readUInt32BE(16), buf.readUInt32BE(20)];
}

test('quest map assets: recorded sizes are the PNG sizes, boxes take the image aspect', () => {
  const assets: Array<[string, number, number]> = [
    ['map-victoria-island.png', VICTORIA_MAP_W, VICTORIA_MAP_H],
    ...Object.values(QUEST_TOWN_MAPS).map(([file, w, h]): [string, number, number] => [file, w, h]),
    ...Object.values(QUEST_LOCATION_MAPS).map(([, file, w, h]): [string, number, number] => [file, w, h]),
  ];
  assert.equal(assets.length, 19); // 1 world map + 10 towns + 8 locations
  for (const [file, w, h] of assets) {
    assert.deepEqual(pngSize('guide-assets/' + file), [w, h], file);
    const info = file === 'map-victoria-island.png' ? null : ({ w, h } as QuestMapInfo);
    // At the standard capped width the rendered box aspect is
    // the image's own aspect (within rounding).
    const boxH = questMapBoxHeight(700, info);
    assert.ok(Math.abs(700 / boxH - w / h) / (w / h) < 0.015,
      `${file}: box aspect ${700 / boxH} vs image ${w / h}`);
    // And the fitted image rect is never stretched at any
    // width: replicate QuestMap's aspect fit, then run the
    // shared view/rect maths.
    for (const width of [400, 580, 700]) {
      const bh = questMapBoxHeight(width, info);
      const scale = Math.min((width - 16) / w, (bh - 16) / h);
      const view = questMapView(width, bh, w * scale, h * scale, 1, 0, 0);
      const [, , rw, rh] = questMapImageRect(view);
      assert.ok(Math.abs(rw / rh - w / h) / (w / h) < 0.01,
        `${file} @${width}: rect ${rw}x${rh} vs image ${w}x${h}`);
    }
  }
});

test('questNpcRoute fallback has no doubled "the"', () => {
  assert.equal(questNpcRoute(quest('chrishrama-in-need-of-an-apprentice')),
    'Chrishrama is not on the nearest town map: head to Crafting.');
  for (const q of guide.quests) {
    assert.ok(!questNpcRoute(q).includes('the the'), q.id);
  }
});

test('questRewardExp parses the EXP figure out of reward text', () => {
  assert.equal(questRewardExp(quest('mai-training')), 200); // '200 EXP · 150 mesos'
  const comma = guide.quests.find(q => q.reward === '5,850 EXP');
  assert.ok(comma, 'dataset has a thousands-separated EXP reward');
  assert.equal(questRewardExp(comma), 5850);
  assert.equal(questRewardExp(quest('job-1-magician')), null); // item reward, no EXP
  assert.equal(questRewardExp(quest('kpq')), null); // 'EXP · ...' with no figure
  assert.equal(questRewardExp(quest('event-halloween-candies')), null); // no reward
});

test('sortQuests: Level default, Name A-Z, Reward EXP desc, unrewarded last', () => {
  assert.deepEqual([...QUEST_SORTS], ['Level', 'Name', 'Reward']);
  const all = guide.quests;
  // 'Level' reproduces the catalog's own order exactly.
  assert.deepEqual(sortQuests(all, 'Level').map(q => q.id), questCatalog(all).map(q => q.id));
  const byName = sortQuests(all, 'Name');
  for (let i = 1; i < byName.length; i++) {
    assert.ok(byName[i - 1].name.localeCompare(byName[i].name) <= 0, 'Name order');
  }
  const byReward = sortQuests(all, 'Reward');
  const exps = byReward.map(q => questRewardExp(q));
  const maxExp = Math.max(...all.map(q => questRewardExp(q) ?? -1));
  assert.equal(exps[0], maxExp);
  let seenNull = false;
  for (let i = 0; i < byReward.length; i++) {
    if (exps[i] === null) seenNull = true;
    else assert.ok(!seenNull, 'a rewarded quest sorts after an unrewarded one');
    if (i && exps[i] !== null && exps[i - 1] !== null) {
      assert.ok((exps[i - 1] as number) >= (exps[i] as number), 'Reward order');
    }
  }
  // Ties break by name, and the input list is never mutated.
  const tied = [quest('reawakening-the-gladius'), quest('hero-s-gladius')]; // both 12,900 EXP
  assert.deepEqual(sortQuests(tied, 'Reward').map(q => q.id),
    ['hero-s-gladius', 'reawakening-the-gladius']);
  const before = all.map(q => q.id);
  sortQuests(all, 'Name');
  assert.deepEqual(all.map(q => q.id), before, 'sortQuests mutated its input');
});

test('quest categories come only from what the quest data carries', () => {
  assert.deepEqual([...QUEST_CATEGORIES],
    ['All', 'Job', 'Event', 'Community Board', 'Daily', 'Weekly', 'Normal']);
  assert.deepEqual(questCategories(quest('job-1-magician')), ['Job']); // classes: ['Magician']
  assert.deepEqual(questCategories(quest('event-halloween-candies')), ['Event']); // event- id
  const board = guide.quests.find(q => q.npc === 'Community Board');
  assert.ok(board && questCategories(board).includes('Community Board'));
  const boardDaily = guide.quests.find(q => q.npc === 'Community Board' && q.repeatable === 'Daily');
  assert.ok(boardDaily, 'dataset has a Daily community board quest');
  assert.deepEqual(questCategories(boardDaily), ['Community Board', 'Daily']);
  // KPQ's tag is 'Repeatable party', which is neither Daily nor
  // Weekly: it lands in Normal and nowhere else.
  assert.deepEqual(questCategories(quest('kpq')), []);
  assert.ok(questCategoryMatch(quest('kpq'), 'Normal'));
  assert.ok(!questCategoryMatch(quest('kpq'), 'Daily'));
  assert.ok(questCategoryMatch(quest('kpq'), 'All'));
});

test('quest category sweep: pinned counts, no quest uncategorised', () => {
  const counts: Record<string, number> = {};
  for (const c of QUEST_CATEGORIES) {
    counts[c] = guide.quests.filter(q => questCategoryMatch(q, c)).length;
  }
  assert.deepEqual(counts,
    { All: 459, Job: 24, Event: 35, 'Community Board': 72, Daily: 26, Weekly: 43, Normal: 321 });
  for (const q of guide.quests) {
    assert.ok(questCategories(q).length > 0 || questCategoryMatch(q, 'Normal'),
      `${q.id} is in no category`);
  }
});

// --- Finder: search, chips, drops (Python search_monsters etc.) ---

test('searchMonsters matches Python ranking incl. fuzzy', () => {
  assert.deepEqual(searchMonsters('mushrom', monsters).slice(0, 3).map(m => m.name),
    ['Mushmom', 'Shroom', 'Blue Mushroom']);
  assert.deepEqual(searchMonsters('', monsters).slice(0, 3).map(m => m.name),
    ['Snail', 'Blue Snail', 'Shroom']);
  assert.deepEqual(searchMonsters('slime', monsters)[0].name, 'Slime');
});

test('monsterFilterMatch keeps the legacy All/boss rule', () => {
  const mano = monsters.find(m => m.name === 'Mano')!;
  const slime = monsters.find(m => m.name === 'Slime')!;
  assert.equal(mano.boss, true);
  assert.equal(monsterFilterMatch(mano, 'All', false), false);
  assert.equal(monsterFilterMatch(mano, 'All', true), true);
  assert.equal(monsterFilterMatch(mano, 'Bosses'), true);
  assert.equal(monsterFilterMatch(slime, 'Bosses'), false);
  assert.equal(monsterFilterMatch(slime, 'Lv 1-10'), true);
  assert.equal(monsterFilterMatch(slime, 'Lv 11-20'), false);
});

test('finderDropRows segments and sorts like Python', () => {
  const slime = monsters.find(m => m.name === 'Slime')!;
  const rows = finderDropRows(slime);
  assert.equal(rows.length, 19);
  assert.equal(rows[0].category, 'etc');
  const groups = groupDropRows(rows);
  assert.equal(groups[0].category, 'etc');
  assert.ok(groups.every(g => g.rows.length > 0));
  assert.equal(groups.reduce((n, g) => n + g.rows.length, 0), 19);
  assert.deepEqual(finderDropRows(null), []);
});
