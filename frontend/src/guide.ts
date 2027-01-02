// Guide content logic, ported line-for-line from the Python app
// (MapleStoryClassicAutoTracker.py v0.9.31). Python is the source
// of truth until cutover: every function here names the Python
// function it mirrors, and tests/guide.test.ts ports the Python
// test-suite asserts for the same inputs. Pure logic only — no
// DOM, no game access.

import type { Build, GearItem, GuideData, Monster, Quest } from './data';

// ---------------------------------------------------------------------------
// Skills (Python: parse_skill_points, _guide_level_range)
// ---------------------------------------------------------------------------

/** Python parse_skill_points: "20/20" -> [20, 20], else null. */
export function parseSkillPoints(points: unknown): [number, number] | null {
  const m = String(points ?? '').match(/(\d+)\s*\/\s*(\d+)/);
  if (!m) return null;
  const have = parseInt(m[1], 10);
  const total = parseInt(m[2], 10);
  if (total <= 0 || total > 100) return null;
  return [Math.max(0, Math.min(have, total)), total];
}

/** Python _guide_level_range: span from levels/level_range/level. */
export function levelRange(entry: { levels?: unknown; level_range?: unknown; level?: unknown } | null | undefined): [number, number] | null {
  if (!entry || typeof entry !== 'object') return null;
  for (const key of ['levels', 'level_range', 'level'] as const) {
    const value = entry[key];
    if (Array.isArray(value) && value.length === 2) {
      const a = Number(value[0]);
      const b = Number(value[1]);
      if (Number.isFinite(a) && Number.isFinite(b)) return [Math.trunc(a), Math.trunc(b)];
    }
    if (typeof value === 'number' && Number.isFinite(value)) return [Math.trunc(value), Math.trunc(value)];
    if (typeof value === 'string') {
      const found = value.match(/\d+/g);
      if (found && found.length >= 2) return [parseInt(found[0], 10), parseInt(found[1], 10)];
      if (found && found.length === 1) return [parseInt(found[0], 10), parseInt(found[0], 10)];
    }
  }
  return null;
}

// ---------------------------------------------------------------------------
// Build — Stats visual data (Python: parse_stat_plan)
// ---------------------------------------------------------------------------

export const STAT_NAMES = ['STR', 'DEX', 'INT', 'LUK'] as const;
export type StatName = (typeof STAT_NAMES)[number];
export type StatPoint = [number, Partial<Record<StatName, number>>];

/** A stat fact stated WITHOUT a level: a fixed value held
 *  forever ("STR 5 forever"), a held base range ("base DEX
 *  hold ~25-35"), or a total-stat target ("Slain only at
 *  total DEX 50"). Builds whose plans state only these render
 *  the standing-facts visual in StatVisual instead of the
 *  milestone bar/timeline (v1.0.4). */
export interface StandingFact {
  stat: StatName;
  kind: 'fixed' | 'hold' | 'target';
  value?: number;
  range?: [number, number];
  note?: string;
}

export interface StatPlan {
  main: StatName | null;
  points: StatPoint[];
  standing: StandingFact[];
}

/** Python parse_stat_plan: milestone points parsed from the
 *  build's own stat_plan text. Nothing is invented; builds whose
 *  text carries no @-milestones get no points.
 *  One deliberate extension past Python (v1.0.3 audit): the
 *  Warrior guide texts state their DEX milestone as "27 base
 *  at 30" — a value, a base/total qualifier, then "at Lv".
 *  Python's patterns miss that phrasing, so every standard
 *  Warrior build rendered an empty Stats box even though the
 *  milestone is written in the text. The extra alternative
 *  below parses exactly that phrasing (continuing the last
 *  named stat, like Python's bare "v at Lv"); no other build's
 *  text contains it, and no value is invented.
 *  v1.0.4 extensions, same rule (only what the text states):
 *  the standard Warrior texts state a SECOND milestone as
 *  "~46 base/50 total keeping Lv 50 weapon" — base/total pair
 *  whose level is the weapon's; it parses to the base value
 *  (46) at that level, keeping the series in base values like
 *  the "27 base at 30" milestone before it. And plans that
 *  state their stats without levels (held ranges, total
 *  targets, fixed values) yield `standing` facts so those
 *  builds get a visual too, instead of plain text. */
export function parseStatPlan(text: unknown): StatPlan {
  const src = String(text ?? '');
  let main: StatName | null = null;
  const mm = src.match(/\b(STR|DEX|INT|LUK)\s+main\b/);
  if (mm) main = mm[1] as StatName;
  const points = new Map<number, Partial<Record<StatName, number>>>();
  const add = (level: unknown, stat: unknown, value: unknown) => {
    if ((STAT_NAMES as readonly string[]).includes(String(stat)) && level && value) {
      const lv = Math.trunc(Number(level));
      const entry = points.get(lv) ?? {};
      entry[stat as StatName] = Math.trunc(Number(value));
      points.set(lv, entry);
    }
  };
  const consumed: Array<[number, number]> = [];
  let pairOrder: [unknown, unknown] | null = null;
  const overlaps = (start: number, end: number) => consumed.some(([s, e]) => start < e && s < end);

  for (const m of src.matchAll(/(STR|DEX|INT|LUK)\s+~?(\d+)\s*\/\s*(?:(STR|DEX|INT|LUK)\s+)?~?(\d+)\s*@\s*(\d+)/g)) {
    add(m[5], m[1], m[2]);
    add(m[5], m[3] ?? main, m[4]);
    pairOrder = [m[1], m[3] ?? main];
    consumed.push([m.index, m.index + m[0].length]);
  }
  for (const m of src.matchAll(/~?(\d+)\s+(STR|DEX|INT|LUK)\s*\/\s*~?(\d+)\s+(STR|DEX|INT|LUK)\s*@\s*(\d+)/g)) {
    add(m[5], m[2], m[1]);
    add(m[5], m[4], m[3]);
    pairOrder = [m[2], m[4]];
    consumed.push([m.index, m.index + m[0].length]);
  }
  // Bare slash pairs inherit the last named pair's stat order.
  for (const m of src.matchAll(/~?(\d+)\s*\/\s*~?(\d+)\s*@\s*(\d+)/g)) {
    if (overlaps(m.index, m.index + m[0].length)) continue;
    if (pairOrder) {
      add(m[3], pairOrder[0], m[1]);
      add(m[3], pairOrder[1], m[2]);
      consumed.push([m.index, m.index + m[0].length]);
    }
  }
  // "~46 base/50 total keeping Lv 50 weapon": a base/total
  // pair whose level is the weapon's level. The stat is the
  // last one named before the phrase ("DEX only to next
  // weapon total (…)"); the value is the base figure, so the
  // milestone series stays in base values throughout.
  for (const m of src.matchAll(/~?(\d+)\s+base\s*\/\s*~?(\d+)\s+total\s+keeping\s+Lv\s+(\d+)/g)) {
    let stat: StatName | null = null;
    for (const s of src.slice(0, m.index).matchAll(/\b(STR|DEX|INT|LUK)\b/g)) {
      stat = s[1] as StatName;
    }
    if (stat) {
      add(m[3], stat, m[1]);
      consumed.push([m.index, m.index + m[0].length]);
    }
  }
  let last: StatName | null = null;
  const re = /(STR|DEX|INT|LUK)|~?(\d+)\s*@\s*(\d+)|(\d+)\s+(STR|DEX|INT|LUK)\s+at\s+(\d+)|(\d+)\s+at\s+(\d+)|~?(\d+)\s+(STR|DEX|INT|LUK)\s*@\s*(\d+)|(\d+)\s+(?:base|total)\s+at\s+(\d+)/g;
  for (const m of src.matchAll(re)) {
    if (m[1]) { last = m[1] as StatName; continue; }
    if (overlaps(m.index, m.index + m[0].length)) continue;
    if (m[2]) add(m[3], last, m[2]);
    else if (m[4]) { add(m[6], m[5], m[4]); last = m[5] as StatName; }
    else if (m[7]) add(m[8], last, m[7]);
    else if (m[9]) { add(m[11], m[10], m[9]); last = m[10] as StatName; }
    // "27 base at 30": value + qualifier + at, last stat (above).
    else if (m[12]) add(m[13], last, m[12]);
  }
  const sorted = [...points.entries()].sort((a, b) => a[0] - b[0]) as StatPoint[];

  // Standing facts: stat guidance stated without a level.
  // Collected in text order; only the phrasings above, only
  // the numbers written in the text.
  const found: Array<StandingFact & { at: number }> = [];
  for (const m of src.matchAll(/base\s+(STR|DEX|INT|LUK)\s+hold\s+~?(\d+)\s*[-–]\s*(\d+)/g)) {
    found.push({
      stat: m[1] as StatName, kind: 'hold',
      range: [Math.trunc(Number(m[2])), Math.trunc(Number(m[3]))], at: m.index,
    });
  }
  for (const m of src.matchAll(/(?:(\w+)\s+only\s+at\s+)?total\s+(STR|DEX|INT|LUK)\s+~?(\d+)/g)) {
    const fact: StandingFact & { at: number } = {
      stat: m[2] as StatName, kind: 'target',
      value: Math.trunc(Number(m[3])), at: m.index,
    };
    if (m[1]) fact.note = m[1];
    found.push(fact);
  }
  for (const m of src.matchAll(/(STR|DEX|INT|LUK)\s+~?(\d+)\s+forever\b/g)) {
    found.push({
      stat: m[1] as StatName, kind: 'fixed',
      value: Math.trunc(Number(m[2])), at: m.index,
    });
  }
  const standing = found
    .sort((a, b) => a.at - b.at)
    .map(({ at: _at, ...fact }) => fact);
  return { main, points: sorted, standing };
}

// ---------------------------------------------------------------------------
// Build — Gear visual + section (Python: gear_icon_index,
// parse_gear_progression, gear_sources, gear_source_tag,
// gear_band_for_level, GEAR_SOURCE_TYPES)
// ---------------------------------------------------------------------------

export const GEAR_SOURCE_TYPES = ['shop', 'drop', 'quest', 'craft', 'market'];

/** Python gear_icon_index: item name (lowercase) -> icon file. */
export function gearIconIndex(data: GuideData | null | undefined): Map<string, string> {
  const index = new Map<string, string>();
  for (const build of data?.builds ?? []) {
    for (const band of build.gear_bands ?? []) {
      for (const item of Object.values(band.slots ?? {})) {
        if (item && item.icon && item.name && !index.has(item.name.toLowerCase())) {
          index.set(item.name.toLowerCase(), item.icon);
        }
      }
    }
  }
  return index;
}

export interface GearProgressionEntry { name: string; level: number; icon: string | null }

/** Python parse_gear_progression: weapon progression from the
 *  build's gear_notes text; icons matched from structured gear
 *  data (exact name, else a name-prefix match, this build's own
 *  band weapons first), never invented. */
export function parseGearProgression(build: Build | null | undefined, data: GuideData | null | undefined): GearProgressionEntry[] {
  let notes = String(build?.gear_notes ?? '');
  if (/^[^:0-9]+:/.test(notes)) notes = notes.split(':').slice(1).join(':');
  const entries: GearProgressionEntry[] = [];
  for (const rawChunk of notes.split(/·|→|->/)) {
    const chunk = rawChunk.trim().replace(/^\(+|\)+$/g, '').trim();
    const m = chunk.match(/\d+/);
    if (!m || m.index === undefined) continue;
    let name = chunk.slice(0, m.index).trim().replace(/[·\-–]+$/, '').trim();
    name = name.replace(/\s+(craft|shield|forever|to)$/, '').trim();
    if (!name || name.includes(':') || name.includes(' from ') || /^(keep|reset|same)\b/i.test(name)) continue;
    if (entries.some(e => e.name === name)) continue;
    entries.push({ name, level: parseInt(m[0], 10), icon: null });
  }
  const index = gearIconIndex(data);
  const own = new Map<string, string | undefined>();
  for (const band of build?.gear_bands ?? []) {
    const weapon = (band.slots ?? {}).weapon;
    if (weapon?.name) own.set(weapon.name.toLowerCase(), weapon.icon);
  }
  for (const entry of entries) {
    const key = entry.name.toLowerCase();
    let icon = own.get(key) ?? index.get(key) ?? null;
    if (!icon) {
      for (const source of [own, index]) {
        for (const [full, candidate] of source) {
          if (full.startsWith(key + ' ') && candidate) { icon = candidate; break; }
        }
        if (icon) break;
      }
    }
    if (!icon) {
      // Extension past Python (v1.0.3 audit): the notes often
      // shorten a weapon to its distinguishing tail ("Titans"
      // for Steel Titans, "Nine Dragons" for The Nine Dragons)
      // or a middle word ("War" for Beginner's War Bow), which
      // Python's exact/prefix matching misses, leaving the
      // Assassin row with 1 of 7 icons. Match the entry as a
      // trailing phrase or a whole word of one of THIS build's
      // own band weapons — the weapons the notes describe —
      // and only when exactly one candidate fits, so a generic
      // word ("Claw") can never pick up another build's item.
      const ownKeys = [...own.keys()];
      const trailing = ownKeys.filter(k => k.endsWith(' ' + key));
      const wholeWord = key.includes(' ') ? []
        : ownKeys.filter(k => k.split(/[^a-z']+/).includes(key));
      const candidates = trailing.length ? trailing : wholeWord;
      if (candidates.length === 1) icon = own.get(candidates[0]) ?? null;
    }
    entry.icon = icon;
  }
  return entries;
}

/** Weapon progression from the build's own structured gear
 *  bands (band weapon + band start level + the item's own
 *  icon), consecutive repeats collapsed. Fallback for builds
 *  whose gear_notes carry no standalone item list — the
 *  low-DEX Assassin's notes are written as deltas from the
 *  standard build ("Same claws, delayed: keep Meba 30-34…"),
 *  so the notes parse yields nothing while the bands hold the
 *  full progression. Same data the equip grid renders;
 *  nothing invented. */
export function gearBandProgression(build: Build | null | undefined): GearProgressionEntry[] {
  const entries: GearProgressionEntry[] = [];
  for (const band of build?.gear_bands ?? []) {
    const weapon = (band.slots ?? {}).weapon;
    if (!weapon?.name || !weapon.icon) continue;
    if (entries.some(e => e.name === weapon.name)) continue;
    const span = levelRange(band as { levels?: unknown });
    entries.push({ name: weapon.name, level: span ? span[0] : 0, icon: weapon.icon });
  }
  return entries;
}

export interface GearSourceEntry {
  label: string; type?: string; tag?: string;
  mob?: string; location?: string; icon?: string;
}

/** Python gear_sources: structured entries with a label. */
export function gearSources(item: GearItem | null | undefined): GearSourceEntry[] {
  if (!item || typeof item !== 'object') return [];
  return ((item.sources ?? []) as GearSourceEntry[]).filter(e => e && typeof e === 'object' && e.label);
}

/** Python gear_source_lines. */
export function gearSourceLines(item: GearItem | null | undefined): string[] {
  return gearSources(item).map(e => String(e.label));
}

/** Python gear_source_tag: primary source type tag for the grid. */
export function gearSourceTag(item: GearItem | null | undefined): string {
  const sources = gearSources(item);
  if (!sources.length) return '';
  const first = sources[0];
  if (first.tag) return String(first.tag);
  const kind = String(first.type ?? '').trim().toLowerCase();
  return GEAR_SOURCE_TYPES.includes(kind) ? kind[0].toUpperCase() + kind.slice(1) : '';
}

/** Python gear_band_for_level: band covering level, else nearest. */
export function gearBandForLevel<T extends { levels?: unknown }>(bands: T[] | null | undefined, level: number | null | undefined): T | null {
  const list = (bands ?? []).filter(b => b && typeof b === 'object');
  if (!list.length) return null;
  if (!level) return list[0];
  let chosen = list[0];
  for (const band of list) {
    const span = levelRange(band as { levels?: unknown });
    if (span && span[0] <= level && level <= span[1]) return band;
    if (span && span[0] <= level) chosen = band;
  }
  return chosen;
}

/** The 3x3 slot grid order (Python _guide_gear_tab). */
export const GEAR_SLOTS: Array<[string, string]> = [
  ['hat', 'HAT'], ['ear_acc', 'EAR ACC'], ['cape', 'CAPE'],
  ['top', 'TOP'], ['weapon', 'WEAPON'], ['shield', 'SHIELD'],
  ['gloves', 'GLOVES'], ['bottom', 'BOTTOM'], ['shoes', 'SHOES'],
];

/** Python select_slot empty-bottom rule: an overall/robe top
 *  covers the bottom slot. */
export function bottomCovered(band: { slots?: Record<string, GearItem | null> } | null | undefined): boolean {
  const top = band?.slots?.top;
  const name = (top?.name ?? '').toLowerCase();
  return ['robe', 'overall', 'sauna', 'avenger'].some(w => name.includes(w));
}

// ---------------------------------------------------------------------------
// Quests (Python: QUEST_TOWN_MAPS, QUEST_NPC_PINS,
// QUEST_LOCATION_MAPS, QUEST_NPC_ROUTES, quest_town_map,
// quest_npc_route, quest_sections, quest_progress,
// default_quest_id, quest_map_pins)
// ---------------------------------------------------------------------------

export interface QuestMapInfo {
  town: string; file: string; w: number; h: number;
  npc: string; location: string;
  x: number | null; y: number | null; location_map?: boolean;
}

/** Python QUEST_TOWN_MAPS: town -> [file, source w, source h]. */
export const QUEST_TOWN_MAPS: Record<string, [string, number, number]> = {
  'A Split Road': ['town-a-split-road.png', 239, 68],
  'Southperry': ['town-southperry.png', 295, 138],
  'Amherst': ['town-amherst.png', 228, 65],
  'Lith Harbor': ['town-lith-harbor.png', 413, 126],
  'Henesys': ['town-henesys.png', 431, 74],
  'Ellinia': ['town-ellinia.png', 171, 318],
  'Kerning City': ['town-kerning-city.png', 323, 132],
  'Perion': ['town-perion.png', 204, 192],
  'Sleepywood': ['town-sleepywood.png', 154, 81],
  'Florina Beach': ['town-florina-beach.png', 198, 74],
};

/** Python QUEST_NPC_PINS: audited 2026-12-29 against Classic
 *  minimap coordinates. Only NPCs on that town map get a pin. */
export const QUEST_NPC_PINS: Record<string, [number, number]> = {
  maria: [0.20, 0.55], mai: [0.65, 0.32],
  biggs: [0.34, 0.59], pio: [0.26, 0.82],
  rain: [0.13, 0.82], olaf: [0.79, 0.80],
  teo: [0.65, 0.84], jane: [0.29, 0.76],
  john: [0.49, 0.83], nella: [0.50, 0.65],
  icarus: [0.58, 0.17], alex: [0.68, 0.44],
  lakelis: [0.38, 0.88], shumi: [0.57, 0.88],
  betty: [0.23, 0.71], arwen: [0.13, 0.55],
  rowen: [0.74, 0.57], blackbull: [0.60, 0.92],
  manji: [0.30, 0.37], sabitrama: [0.48, 0.27],
};

/** Python QUEST_LOCATION_MAPS (v0.9.24): givers on their OWN map.
 *  key -> [location name, file, source w, source h, pin, map id].
 *  Grendel/Lyn pins are the sourced centre spot (approximate). */
export const QUEST_LOCATION_MAPS: Record<string, [string, string, number, number, [number, number], number]> = {
  winston: ['East Rocky Mountain II', 'loc-east-rocky-mountain-ii.png', 125, 113, [0.70, 0.69], 10004051],
  pia: ['Henesys Park', 'loc-henesys-park.png', 301, 58, [0.60, 0.67], 10001050],
  maya: ['Henesys Townstreet', 'loc-henesys-townstreet.png', 87, 59, [0.39, 0.55], 10001001],
  luke: ['Henesys Dungeon Entrance', 'loc-henesys-dungeon-entrance.png', 234, 98, [0.89, 0.65], 10001100],
  arthur: ['Henesys Town Hall', 'loc-henesys-town-hall.png', 84, 56, [0.64, 0.78], 10001007],
  roxy: ['Kerning City Civic Center', 'loc-kerning-civic-center.png', 85, 68, [0.90, 0.60], 10003007],
  grendel: ['Magic Library', 'loc-magic-library.png', 100, 102, [0.50, 0.55], 10002003],
  lyn: ['The Circulation Desk', 'loc-circulation-desk.png', 84, 119, [0.50, 0.50], 10002005],
};

/** Python QUEST_NPC_ROUTES (v0.9.20): route shown above the map
 *  when the giver has no pin on the shown map. */
export const QUEST_NPC_ROUTES: Record<string, string> = {
  winston: 'Winston is not in Perion town: Perion \u2192 Perion Street Corner (far-right portal) \u2192 East Rocky Mountain I (top-right) \u2192 East Rocky Mountain II (top-left); Winston stands right of centre there.',
  pia: 'Pia is not on the Henesys town map: Henesys \u2192 Henesys Park (right-side portal); Pia stands in the middle of the park.',
  maya: 'Maya is not on the Henesys town map: Henesys \u2192 Henesys Townstreet (left exit); Maya stands near the middle.',
  luke: 'Luke is not on the Henesys town map: Henesys \u2192 The Road to the Dungeon (far-right portal) \u2192 Henesys Dungeon Entrance (far-right, bottom); Luke stands far right.',
  grendel: 'Grendel is indoors: Ellinia \u2192 Magic Library (portal middle, up top); Grendel is inside.',
  athena: 'Athena Pierce is indoors: Henesys \u2192 Bowman Instructional School (building portal in town); Athena is inside.',
  'dark lord': "The Dark Lord is indoors: Kerning City \u2192 Thieves' Hideout (bar portal in town); he is inside.",
  'dances with balrog': 'Dances with Balrog is indoors: Perion \u2192 Warriors\' Sanctuary (portal up top in town); he is inside.',
  arthur: 'Arthur is indoors: Henesys \u2192 Henesys Town Hall (building portal in town); Arthur is inside.',
  roxy: 'Roxy is indoors: Kerning City \u2192 Kerning City Civic Center (building portal in town); Roxy is inside.',
  'community board': 'The Community Board is indoors: Henesys \u2192 Henesys Town Hall, or Kerning City \u2192 Civic Center; check the board inside.',
  craft: 'Craft masters stand in Ellinia, Sleepywood and Perion town centres (shown town varies); talk to the craft NPC in any of the three.',
  'hotel receptionist': 'The Hotel Receptionist is indoors: Sleepywood \u2192 Sleepywood Hotel (portal middle, up top); she is in the lobby.',
  'jane doe': 'Jane Doe is indoors: Kerning City \u2192 Niora Hospital (left-side portal); Jane Doe is inside.',
  lyn: 'Lyn is in a hidden room: Ellinia \u2192 Magic Library (portal middle, up top) \u2192 climb inside to the upper portal on the big bookshelf \u2192 The Circulation Desk; Lyn is there.',
  wetbottom: 'Mr. Wetbottom is indoors: Sleepywood \u2192 Sleepywood Hotel (portal middle, up top) \u2192 talk to the Hotel Receptionist, ride to the VIP Sauna; he is inside.',
};

/** Python quest_town_map: location map first (v0.9.24), then
 *  the first town named in the location, with the NPC pin. */
export function questTownMap(quest: Quest | null | undefined): QuestMapInfo | null {
  if (!quest || typeof quest !== 'object') return null;
  const location = String(quest.location ?? '');
  const low = location.toLowerCase();
  const npc = String(quest.npc ?? '');
  for (const [key, [locName, filename, w, h, pin]] of Object.entries(QUEST_LOCATION_MAPS)) {
    if (npc.toLowerCase().includes(key) && low.includes(locName.toLowerCase())) {
      return { town: locName, file: filename, w, h, npc, location, x: pin[0], y: pin[1], location_map: true };
    }
  }
  const hits: Array<[number, string]> = [];
  for (const town of Object.keys(QUEST_TOWN_MAPS)) {
    const idx = low.indexOf(town.toLowerCase());
    if (idx >= 0) hits.push([idx, town]);
  }
  if (!hits.length) return null;
  hits.sort((a, b) => a[0] - b[0]);
  const town = hits[0][1];
  const [filename, width, height] = QUEST_TOWN_MAPS[town];
  let pin: [number, number] | null = null;
  for (const [key, xy] of Object.entries(QUEST_NPC_PINS)) {
    if (npc.toLowerCase().includes(key)) {
      // Jane Doe is in Niora Hospital, not on the town map.
      if (key === 'jane' && npc.toLowerCase().includes('doe')) continue;
      pin = xy;
      break;
    }
  }
  return { town, file: filename, w: width, h: height, npc, location, x: pin ? pin[0] : null, y: pin ? pin[1] : null };
}

/** Python quest_npc_route: '' when a town pin is shown. */
export function questNpcRoute(quest: Quest | null | undefined, info?: QuestMapInfo | null): string {
  if (!quest || typeof quest !== 'object') return '';
  const resolved = info === undefined ? questTownMap(quest) : info;
  if (resolved && resolved.x !== null && !resolved.location_map) return '';
  const npc = String(quest.npc ?? '').toLowerCase();
  for (const [key, route] of Object.entries(QUEST_NPC_ROUTES)) {
    if (npc.includes(key)) return route;
  }
  const location = String(quest.location ?? 'the named map');
  // No town resolved: "the nearest town map" — the old shared
  // template produced "the the nearest town town map" here
  // (Bruno, Jan 1, 2027).
  return resolved
    ? `${quest.npc ?? 'The quest giver'} is not on the ${resolved.town} town map: head to ${location}.`
    : `${quest.npc ?? 'The quest giver'} is not on the nearest town map: head to ${location}.`;
}

export interface QuestSections {
  recommended: Quest[]; upcoming: Quest[]; missed: Quest[]; done: Quest[];
}

/** Python quest_sections: (recommended, upcoming, missed, done).
 *  Upcoming is capped at 10, exactly like Python. */
export function questSections(quests: Quest[] | null | undefined, level: number, family: string, doneIds: Set<string> | string[]): QuestSections {
  const lvl = Math.trunc(level || 1);
  const doneSet = doneIds instanceof Set ? doneIds : new Set(doneIds);
  const recommended: Quest[] = [];
  const upcoming: Quest[] = [];
  const missed: Quest[] = [];
  const done: Quest[] = [];
  for (const quest of quests ?? []) {
    const classes = quest.classes ?? [];
    if (classes.length && !classes.includes(family)) continue;
    const start = Math.trunc(quest.level || 1);
    const until = Math.trunc(quest.until || start + 15);
    if (doneSet.has(quest.id)) done.push(quest);
    else if (start <= lvl && lvl <= until) recommended.push(quest);
    else if (lvl < start) upcoming.push(quest);
    else if (quest.worthwhile ?? true) missed.push(quest);
  }
  const byLevelName = (a: Quest, b: Quest) =>
    (Math.trunc(a.level || 1) - Math.trunc(b.level || 1)) || a.name.localeCompare(b.name);
  for (const group of [recommended, upcoming, missed, done]) group.sort(byLevelName);
  return { recommended, upcoming: upcoming.slice(0, 10), missed, done };
}

/** Python quest_progress: (done, total) over class-relevant quests. */
export function questProgress(quests: Quest[] | null | undefined, family: string, doneIds: Set<string> | string[]): [number, number] {
  const doneSet = doneIds instanceof Set ? doneIds : new Set(doneIds);
  const relevant = (quests ?? []).filter(q => !(q.classes?.length) || q.classes.includes(family));
  return [relevant.filter(q => doneSet.has(q.id)).length, relevant.length];
}

/** Python default_quest_id: first recommended, else first visible. */
export function defaultQuestId(sections: QuestSections): string | null {
  for (const group of [sections.recommended, sections.upcoming, sections.missed, sections.done]) {
    if (group.length) return group[0].id;
  }
  return null;
}

/** Quest Helper catalog search: the quest name, giver or location
 *  contains the query (case-insensitive); an empty query matches
 *  every quest. */
export function matchQuest(quest: Quest, query: string): boolean {
  const q = (query ?? '').trim().toLowerCase();
  if (!q) return true;
  return [quest.name, quest.npc, quest.location]
    .some(v => String(v ?? '').toLowerCase().includes(q));
}

/** Quest Helper "All" view: every quest in the dataset — no class
 *  or worthwhile filtering, nothing hidden — sorted by level then
 *  name, with the catalog search applied. */
export function questCatalog(quests: Quest[] | null | undefined, query = ''): Quest[] {
  return (quests ?? [])
    .filter(q => matchQuest(q, query))
    .sort((a, b) =>
      (Math.trunc(a.level || 0) - Math.trunc(b.level || 0)) || a.name.localeCompare(b.name));
}

/** Quest Helper sort orders (Bruno, Jan 1, 2027), mirroring
 *  the Item Finder's ITEM_SORTS/sortItems split. */
export const QUEST_SORTS = ['Level', 'Name', 'Reward'] as const;

/** The quest's EXP reward: the number before "EXP" in the
 *  reward text ('5,850 EXP' -> 5850, '200 EXP · 150 mesos' ->
 *  200). Null when the reward states no EXP — item-only
 *  rewards and the rows with no reward at all. */
export function questRewardExp(quest: Quest | null | undefined): number | null {
  if (!quest) return null;
  const m = String(quest.reward ?? '').replace(/,/g, '').match(/(\d+)\s*EXP/i);
  return m ? parseInt(m[1], 10) : null;
}

/** Sort a quest list by one of QUEST_SORTS. Always a NEW
 *  array — the caller's list (a sections group) is never
 *  mutated. 'Level' (the default) is level ascending, the
 *  catalog's own order; 'Name' is A-Z; 'Reward' is EXP
 *  descending with unrewarded quests last. Every tie breaks
 *  by name. */
export function sortQuests(quests: Quest[], sort: string): Quest[] {
  const byName = (a: Quest, b: Quest) => a.name.localeCompare(b.name);
  if (sort === 'Name') return [...quests].sort(byName);
  if (sort === 'Reward') {
    return [...quests].sort((a, b) =>
      ((questRewardExp(b) ?? -1) - (questRewardExp(a) ?? -1)) || byName(a, b));
  }
  return [...quests].sort((a, b) =>
    (Math.trunc(a.level || 0) - Math.trunc(b.level || 0)) || byName(a, b));
}

/** Quest Helper category chips (Bruno, Jan 1, 2027), built
 *  ONLY from evidence the dataset itself carries — a Jan 1,
 *  2027 inventory of all 459 quests found no type/section
 *  field, so the chips rest on the fields that exist:
 *  Job = the class field is set (the 24 job-section quests);
 *  Event = the 'event-' id prefix the dataset's event quests
 *  carry (35); Community Board = the giver is the Community
 *  Board (72); Daily / Weekly = the repeatable tag (26 / 43).
 *  A quest can sit in several categories at once (most board
 *  quests are also Daily or Weekly). Normal is the complement:
 *  everything in none of them (321). */
export const QUEST_CATEGORIES =
  ['All', 'Job', 'Event', 'Community Board', 'Daily', 'Weekly', 'Normal'] as const;

/** The specific categories a quest's own data supports.
 *  Never lists 'All' or 'Normal': Normal is the complement,
 *  derived in questCategoryMatch. */
export function questCategories(quest: Quest | null | undefined): string[] {
  if (!quest || typeof quest !== 'object') return [];
  const out: string[] = [];
  if ((quest.classes ?? []).length) out.push('Job');
  if (String(quest.id ?? '').startsWith('event-')) out.push('Event');
  if (String(quest.npc ?? '').toLowerCase().includes('community board')) out.push('Community Board');
  if (quest.repeatable === 'Daily') out.push('Daily');
  if (quest.repeatable === 'Weekly') out.push('Weekly');
  return out;
}

/** Category chip filter: 'All' matches everything, 'Normal'
 *  matches exactly the quests in no specific category, and
 *  any other chip matches the quests carrying it. */
export function questCategoryMatch(quest: Quest, category: string): boolean {
  if (!category || category === 'All') return true;
  const cats = questCategories(quest);
  return category === 'Normal' ? cats.length === 0 : cats.includes(category);
}

export interface QuestTownPin { name: string; town: string; x: number; y: number; quest_ids: string[] }

/** Python quest_map_pins: recommended quests grouped into
 *  Victoria town pins (multi-town locations pin each town). */
export function questMapPins(quests: Quest[] | null | undefined, towns: Array<{ name: string; x: number; y: number }> | null | undefined): QuestTownPin[] {
  const townList = (towns ?? []).filter(t => t.name && 'x' in t && 'y' in t);
  const grouped = new Map<string, QuestTownPin>();
  for (const quest of quests ?? []) {
    const location = String(quest.location ?? '');
    for (const town of townList) {
      if (location.toLowerCase().includes(town.name.toLowerCase())) {
        let pin = grouped.get(town.name);
        if (!pin) {
          pin = { name: town.name, town: town.name, x: town.x, y: town.y, quest_ids: [] };
          grouped.set(town.name, pin);
        }
        if (!pin.quest_ids.includes(quest.id)) pin.quest_ids.push(quest.id);
      }
    }
  }
  const pins = [...grouped.values()];
  for (const pin of pins) {
    const count = pin.quest_ids.length;
    pin.name = count > 1 ? `${pin.town} \u00b7 ${count}` : pin.town;
  }
  pins.sort((a, b) => a.town.localeCompare(b.town));
  return pins;
}

// ---------------------------------------------------------------------------
// Quest map view maths (Python: quest_map_view, quest_map_zoom_at,
// quest_map_image_rect, quest_map_pin_point; QUEST_MAP_MIN/MAX_ZOOM)
// ---------------------------------------------------------------------------

export const QUEST_MAP_MIN_ZOOM = 0.5;
export const QUEST_MAP_MAX_ZOOM = 4.0;

export interface QuestMapView {
  zoom: number; pan_x: number; pan_y: number;
  disp_w: number; disp_h: number; x0: number; y0: number;
}

/** Python quest_map_view: clamped pan/zoom view of a fit-sized
 *  map image. pan is the offset from the centred position. */
export function questMapView(canvasW: number, canvasH: number, imgW: number, imgH: number, zoom = 1.0, panX = 0.0, panY = 0.0): QuestMapView {
  const z = Math.max(QUEST_MAP_MIN_ZOOM, Math.min(QUEST_MAP_MAX_ZOOM, zoom || 1.0));
  const dispW = Math.max(1.0, imgW * z);
  const dispH = Math.max(1.0, imgH * z);
  const clampAxis = (canvas: number, disp: number, pan: number): [number, number] => {
    const centre = (canvas - disp) / 2.0;
    if (disp <= canvas) {
      const x0 = Math.max(0.0, Math.min(canvas - disp, centre + (pan || 0.0)));
      return [x0 - centre, x0];
    }
    const low = canvas - disp - centre;
    const high = -centre;
    const p = Math.max(low, Math.min(high, pan || 0.0));
    return [p, centre + p];
  };
  const [px, x0] = clampAxis(canvasW, dispW, panX);
  const [py, y0] = clampAxis(canvasH, dispH, panY);
  return { zoom: z, pan_x: px, pan_y: py, disp_w: dispW, disp_h: dispH, x0, y0 };
}

/** Python quest_map_zoom_at: zoom anchored at the cursor. */
export function questMapZoomAt(canvasW: number, canvasH: number, imgW: number, imgH: number, zoom: number, panX: number, panY: number, cursorX: number, cursorY: number, factor: number): [number, number, number] {
  const before = questMapView(canvasW, canvasH, imgW, imgH, zoom, panX, panY);
  const newZoom = Math.max(QUEST_MAP_MIN_ZOOM, Math.min(QUEST_MAP_MAX_ZOOM, before.zoom * factor));
  if (newZoom === before.zoom) return [before.zoom, before.pan_x, before.pan_y];
  const fracX = (cursorX - before.x0) / before.disp_w;
  const fracY = (cursorY - before.y0) / before.disp_h;
  const dispW = imgW * newZoom;
  const dispH = imgH * newZoom;
  const px = cursorX - fracX * dispW - (canvasW - dispW) / 2.0;
  const py = cursorY - fracY * dispH - (canvasH - dispH) / 2.0;
  const view = questMapView(canvasW, canvasH, imgW, imgH, newZoom, px, py);
  return [view.zoom, view.pan_x, view.pan_y];
}

/** Python quest_map_image_rect: the exact integer rect the photo
 *  occupies; the pin derives from this same rect (v0.9.20). */
export function questMapImageRect(view: QuestMapView): [number, number, number, number] {
  const w = Math.max(1, Math.round(view.disp_w));
  const h = Math.max(1, Math.round(view.disp_h));
  const x = view.x0 + (view.disp_w - w) / 2.0;
  const y = view.y0 + (view.disp_h - h) / 2.0;
  return [x, y, w, h];
}

/** Python quest_map_pin_point: pin tip for a map fraction. */
export function questMapPinPoint(view: QuestMapView, fracX: number, fracY: number): [number, number] {
  const [x, y, w, h] = questMapImageRect(view);
  return [x + fracX * w, y + fracY * h];
}

/** The bundled Victoria Island world map's real pixel size
 *  (map-victoria-island.png; verified against the asset by the
 *  guide tests). */
export const VICTORIA_MAP_W = 986;
export const VICTORIA_MAP_H = 726;

/** Quest map box height: the width-driven height at the map's
 *  OWN aspect, so the box takes the image's aspect and the map
 *  renders unstretched — the same convention as the Finder's
 *  mapBoxHeight (Bruno, Jan 1, 2027: "make sure all the maps
 *  fit properly"). Supersedes the v0.9.31 halved height, which
 *  left the box at half the image's aspect and squashed the
 *  Victoria map into it. Floored at 110 like Python; at the
 *  standard capped width (700) no bundled map reaches the
 *  floor, and where the floor does bind at narrow widths the
 *  image letterboxes inside the box, still unstretched. */
export function questMapBoxHeight(width: number, info: QuestMapInfo | null): number {
  const w = info ? info.w : VICTORIA_MAP_W;
  const h = info ? info.h : VICTORIA_MAP_H;
  return Math.max(110, Math.round(width * h / w));
}

// Quest map box cap (v1.0.3, Bruno: "the maps dont enlargen as
// the screen grows"): the box never exceeds this width, however
// wide the window gets. 700 px is the quest map's rendered width
// at the app's default 1180 px window (guide column minus its
// padding and the detail card's), so the standard-size rendering
// IS the cap; the height follows from the capped width through
// questMapBoxHeight, and wider windows just centre the box.
export const QUEST_MAP_MAX_WIDTH = 700;

/** The width a quest map box actually gets in a container of
 *  containerWidth: the container's width, capped. */
export function cappedQuestMapWidth(containerWidth: number): number {
  return Math.min(containerWidth, QUEST_MAP_MAX_WIDTH);
}

// ---------------------------------------------------------------------------
// Finder — Monster mode (Python: _normalize_name, search_monsters,
// MONSTER_FILTERS/_MONSTER_BANDS/monster_filter_match,
// finder_drop_rows + DROP_CATEGORY_*/DROP_SUB_ORDER,
// location_access/hidden_street_access/clean_access_note,
// monster_table_rows, finder_location_lines)
// ---------------------------------------------------------------------------

/** Python _normalize_name. */
export function normalizeName(text: unknown): string {
  return String(text ?? '').toLowerCase().replace(/[^a-z0-9]+/g, ' ').trim();
}

/** difflib.SequenceMatcher ratio (gestalt pattern matching),
 *  ported so search_monsters ranks exactly like Python. */
export function sequenceRatio(a: string, b: string): number {
  if (a === b) return a.length ? 1 : 1;
  const total = a.length + b.length;
  if (!total) return 1;
  const matches = (x: string, y: string): number => {
    if (!x.length || !y.length) return 0;
    // Longest contiguous matching block.
    let bestI = 0, bestJ = 0, bestSize = 0;
    const b2j = new Map<string, number[]>();
    y.split('').forEach((ch, j) => {
      const arr = b2j.get(ch) ?? [];
      arr.push(j);
      b2j.set(ch, arr);
    });
    const j2len = new Map<number, number>();
    for (let i = 0; i < x.length; i++) {
      const next = new Map<number, number>();
      for (const j of b2j.get(x[i]) ?? []) {
        const len = (j2len.get(j - 1) ?? 0) + 1;
        next.set(j, len);
        if (len > bestSize) { bestSize = len; bestI = i - len + 1; bestJ = j - len + 1; }
      }
      j2len.clear();
      for (const [k, v] of next) j2len.set(k, v);
    }
    if (!bestSize) return 0;
    return bestSize
      + matches(x.slice(0, bestI), y.slice(0, bestJ))
      + matches(x.slice(bestI + bestSize), y.slice(bestJ + bestSize));
  };
  return (2.0 * matches(a, b)) / total;
}

/** Python search_monsters: partial + fuzzy match, best first.
 *  Empty query lists everything by level. */
export function searchMonsters(query: string, monsters: Monster[]): Monster[] {
  const q = normalizeName(query);
  if (!q) return [...monsters].sort((a, b) => (a.level - b.level) || a.name.localeCompare(b.name));
  const scored: Array<[number, number, string, Monster]> = [];
  for (const monster of monsters) {
    const name = normalizeName(monster.name);
    let rank: number;
    if (name === q) rank = 0;
    else if (name.startsWith(q)) rank = 1;
    else if (name.split(' ').some(word => word.startsWith(q))) rank = 2;
    else if (name.includes(q)) rank = 3;
    else {
      const ratio = sequenceRatio(q, name);
      if (ratio < 0.55) continue;
      rank = 4 - ratio;
    }
    scored.push([rank, monster.level, monster.name, monster]);
  }
  scored.sort((a, b) => (a[0] - b[0]) || (a[1] - b[1]) || a[2].localeCompare(b[2]));
  return scored.map(s => s[3]);
}

/** Python MONSTER_FILTERS (v0.9.28). */
export const MONSTER_FILTERS = ['All', 'Bosses', 'Lv 1-10', 'Lv 11-20', 'Lv 21-30', 'Lv 31-50', 'Lv 51+'] as const;
const MONSTER_BANDS: Record<string, [number, number]> = {
  'Lv 1-10': [1, 10], 'Lv 11-20': [11, 20], 'Lv 21-30': [21, 30],
  'Lv 31-50': [31, 50], 'Lv 51+': [51, 9999],
};

/** Python monster_filter_match: 'All' with no query keeps the
 *  legacy boss exclusion; a search includes bosses. */
export function monsterFilterMatch(monster: Monster, filterName: string, hasQuery = false): boolean {
  if (!filterName || filterName === 'All') return hasQuery || !monster.boss;
  if (filterName === 'Bosses') return Boolean(monster.boss);
  const band = MONSTER_BANDS[filterName];
  if (band) return band[0] <= (monster.level || 0) && (monster.level || 0) <= band[1];
  return true;
}

/** The Monster-mode chip that keeps `monster` in the result
 *  list under an empty search: 'All' hides bosses (the legacy
 *  exclusion in monster_filter_match above), so a boss target
 *  needs the Bosses chip. The Item -> Monster navigation
 *  (FinderTab goToMonster) picks its chip through here, so
 *  the target is always actually shown — the same guarantee
 *  the Monster -> Item direction gets from clearing its
 *  filters to 'All', which for items excludes nothing. */
export function monsterNavChip(monster: Monster | null | undefined): string {
  return monster?.boss ? 'Bosses' : 'All';
}

// --- Location access notes (Python: location_access et al.) ---

/** Python clean_access_note (v0.9.7): route only. */
export function cleanAccessNote(note: unknown): string {
  let out = String(note ?? '');
  out = out.replace(/[,;]?\s*no world-map dot \(pin = [^)]*\)/g, '');
  out = out.replace(/; pin = [^.]*\./g, '.');
  out = out.replace(' (pin = Henesys orb)', '');
  out = out.replace(/\s+([:;.])/g, '$1');
  out = out.replace(/\s{2,}/g, ' ').trim();
  return out;
}

/** Python HIDDEN_STREET_ACCESS (routes checked Dec 27, 2026). */
export const HIDDEN_STREET_ACCESS: Record<string, string> = {
  "Hidden Street : The Blue Mushroom Forest": "Hidden portal, no world-map dot (pin = entrance): Henesys \u2192 Hill East \u2192 Rain-Forest East \u2192 Forest East of Henesys; wooden sign top-left, press Up.",
  "Hidden Street : 1st Accompaniment <Last Stage>": "Kerning City \u2192 Kerning Party Quest (Lakelis) \u2192 stages \u2192 1st Accompaniment <Last Stage>; no world-map dot (pin = Kerning City).",
  "Hidden Street : Cabin of the Forsaken": "Hidden, no world-map dot (pin = Kerning City): Kerning City \u2192 Niora Hospital \u2192 Murky Swamp I \u2192 II \u2192 Cabin; press Up at hidden portals.",
  "Hidden Street : Dangerous Valley": "Perion \u2192 dungeon chain \u2192 Deep Valley I \u2192 hidden portal there, press Up; no world-map dot (pin = Deep Valley area).",
  "Hidden Street : Dangerous Valley II": "Perion \u2192 Deep Valley I \u2192 Dangerous Valley \u2192 Dangerous Valley II; no world-map dot (pin = Deep Valley area).",
  "Hidden Street : Hanging Gardens of Rot": "Forgotten Hollow \u2192 Primeval Forest I \u2192 II \u2192 Hanging Gardens; no world-map dot (pin = Sleepywood entrance).",
  "Hidden Street : Land of Wild Boar": "Perion \u2192 Perion Street Corner \u2192 wooden door lower-left, press Up; no world-map dot (pin = entrance).",
  "Hidden Street : The Land of Wild Boar II": "Perion \u2192 East Domain of Perion \u2192 hidden portal top-right, press Up; no world-map dot (pin = entrance).",
  "Hidden Street : Lorang Lorang Lorang": "Florina Beach \u2192 Lorang Lorang \u2192 shell house at top, press Up; no world-map dot (pin = entrance).",
  "Hidden Street : Monkey Forest I": "Hidden portal, no world-map dot (pin = entrance): top-left of The Forest of Wisdom (Ellinia \u2192 Field South \u2192 Forest of Wisdom), press Up.",
  "Hidden Street : Monkey Swamp I": "Kerning City \u2192 swamp chain \u2192 Dangerous Croko II \u2192 top-left portal \u2192 Monkey Swamp I; no world-map dot (pin = Dangerous Croko II entrance).",
  "Hidden Street : Monkey Swamp III": "Monkey Swamp I \u2192 II \u2192 III via Dangerous Croko II; no world-map dot (pin = Dangerous Croko II entrance).",
  "Hidden Street : Mushroom Garden": "Hidden portal, no world-map dot (pin = entrance): Henesys \u2192 A Hill West of Henesys \u2192 hidden portal there, press Up.",
  "Hidden Street : Pig Park": "Hidden portals, no world-map dot (pin = Henesys): Henesys far-left roof \u2192 An Empty House \u2192 Pig Park; press Up.",
  "Hidden Street : Pig Park II": "Hidden portals, no world-map dot (pin = Henesys): Henesys \u2192 An Empty House \u2192 Pig Park \u2192 Pig Park II; press Up.",
  "Hidden Street : Someone Else's House": "Hidden portals, no world-map dot (pin = Henesys): Henesys \u2192 An Empty House \u2192 Pig Park \u2192 Pig Park II \u2192 upper-right portal; press Up.",
  "Hidden Street : The Breathing Rock": "Hidden portal, no world-map dot (pin = entrance): in Henesys Dungeon Entrance (Henesys \u2192 Road to the Dungeon), press Up.",
  "Hidden Street : The Forest of Evil I": "Ellinia \u2192 Field South \u2192 Forest of Wisdom \u2192 hidden portal Monkey Forest I \u2192 Monkey Forest II \u2192 Forest of Evil I; pin = entrance dot.",
  "Hidden Street : The Forest of Evil II": "Ellinia \u2192 Monkey Forest I \u2192 II \u2192 The Forest of Evil I \u2192 top-right hidden portal \u2192 II; no world-map dot (pin = entrance dot).",
  "Hidden Street : The Murky Swamp I": "Kerning City \u2192 Niora Hospital (left-side portal) \u2192 hidden passage inside, press Up \u2192 The Murky Swamp I; no world-map dot (pin = Kerning City).",
};

/** Python hidden_street_access. */
export function hiddenStreetAccess(name: unknown): string {
  return cleanAccessNote(HIDDEN_STREET_ACCESS[String(name ?? '').trim()] ?? '');
}

/** Python location_access: route note for any no-real-dot
 *  location, else ''. */
export function locationAccess(name: unknown, accuracy = 'spot'): string {
  const n = String(name ?? '').trim();
  const note = hiddenStreetAccess(n);
  if (note) return note;
  if (accuracy === 'spot' || !n) return '';
  const short = n.includes(' : ') ? n.split(' : ').slice(1).join(' : ') : n;
  if (n.startsWith('Dungeon : ')) {
    return `Sleepywood \u2192 cave entrance in town \u2192 Ant Tunnel / Sleepy Dungeon chain \u2192 ${short}; pin = Sleepywood entrance.`;
  }
  if (n.startsWith('Deep Passage : ')) {
    return `Ellinia \u2192 Field Up North \u2192 Tree Tunnel \u2192 hollow tree (Forgotten Hollow) \u2192 Deep Passage chain \u2192 ${short}; or via Sleepy Dungeon V.`;
  }
  if (n.includes('Subway') || (n.includes('Construction Site') && n.includes('B1'))) {
    return `Kerning City \u2192 subway entrance in town \u2192 Transfer Area \u2192 ${short}.`;
  }
  if (n.startsWith('Maple Road : ') || n.startsWith('Rainbow Street : ')) {
    return `Maple Island (before the boat): Amherst / Southperry \u2192 ${short}.`;
  }
  if (n.includes("Golem's Temple")) {
    return `Henesys \u2192 The Road to the Dungeon \u2192 Henesys Dungeon Entrance \u2192 hidden portal The Breathing Rock (press Up) \u2192 ${short}.`;
  }
  if (n === 'Victoria Road : Henesys Market') return 'In Henesys town.';
  if (accuracy === 'cluster') {
    return `Nearest town \u2192 walk the road chain to ${short}; dot order approximate, check the map name as you walk.`;
  }
  return `Nearest town \u2192 follow the road portals to ${short}; pin = entrance area.`;
}

export interface MonsterTableRow { monster: string; exp: string; location: string; access: string; sprite?: string }

/** Python monster_table_rows: one row per location. */
export function monsterTableRows(monster: Monster | null | undefined): MonsterTableRow[] {
  if (!monster) return [{ monster: '\u2014', exp: '\u2014', location: 'No monsters found', access: '' }];
  const rows: MonsterTableRow[] = (monster.locations ?? []).map(l => ({
    monster: monster.name,
    exp: monster.exp.toLocaleString('en-US'),
    location: l.name,
    access: locationAccess(l.name, l.accuracy ?? 'spot'),
  }));
  return rows.length ? rows : [{
    monster: monster.name, exp: monster.exp.toLocaleString('en-US'),
    location: 'Location unknown', access: '',
  }];
}

/** Python finder_location_lines. */
export function finderLocationLines(monster: Monster): string[] {
  const lines: string[] = [];
  for (const l of monster.locations ?? []) {
    lines.push(l.name);
    const access = locationAccess(l.name, l.accuracy ?? 'spot');
    if (access) lines.push(access);
  }
  return lines.length ? lines : ['Location unknown'];
}

/** Finder map pin label suffix (Python _pins_uncached):
 *  " (hidden portal)" / " (entrance)" / ''. */
export function pinLabelSuffix(locationName: string, accuracy = 'spot'): string {
  if (hiddenStreetAccess(locationName)) return ' (hidden portal)';
  return accuracy !== 'spot' ? ' (entrance)' : '';
}

// --- Drops accordion (Python: finder_drop_rows) ---

export const DROP_CATEGORY_LABELS: Record<string, string> = {
  etc: 'Etc', equip: 'Equip', use: 'Use', quest: 'Quest', setup: 'Setup',
};
export const DROP_CATEGORY_ORDER = ['etc', 'equip', 'use', 'quest', 'setup'];
export const DROP_SUB_ORDER = [
  'Monster drops', 'Ores', 'Crafting materials',
  'Helmet', 'Top', 'Overall', 'Bottom', 'Gloves',
  'Shoes', 'Cape', 'Earrings', 'Shield',
  'Potions & food', 'Scrolls', 'Arrows & stars',
  'Quest items', 'Furniture & setup',
];

export interface DropRow { name: string; category: string; category_label: string; sub: string; icon: string }

/** Python item_icon_filename. */
export function itemIconFilename(name: unknown): string {
  const slug = String(name ?? '').toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '');
  return `item-${slug}.png`;
}

/** Python finder_drop_rows (v0.8.5): segmented by category /
 *  subcategory, name + photo only (no value, no drop chance). */
export function finderDropRows(monster: Monster | null | undefined): DropRow[] {
  if (!monster) return [];
  const rows: DropRow[] = (monster.drop_items ?? []).map(item => {
    const sub = item.sub || DROP_CATEGORY_LABELS[item.category] || 'Etc';
    return {
      name: item.name, category: item.category,
      category_label: DROP_CATEGORY_LABELS[item.category] ?? 'Etc',
      sub, icon: itemIconFilename(item.name),
    };
  });
  const key = (row: DropRow): [number, number, string, string] => {
    const catI = DROP_CATEGORY_ORDER.includes(row.category) ? DROP_CATEGORY_ORDER.indexOf(row.category) : 9;
    const subI = DROP_SUB_ORDER.includes(row.sub) ? DROP_SUB_ORDER.indexOf(row.sub)
      : (row.sub.startsWith('Weapons') ? 50 : 60);
    return [catI, subI, row.sub, row.name.toLowerCase()];
  };
  rows.sort((a, b) => {
    const ka = key(a); const kb = key(b);
    return (ka[0] - kb[0]) || (ka[1] - kb[1]) || ka[2].localeCompare(kb[2]) || ka[3].localeCompare(kb[3]);
  });
  return rows;
}

export interface DropGroup { category: string; category_label: string; rows: DropRow[] }
export interface DropSubGroup { sub: string; rows: DropRow[] }

/** Group sorted drop rows by category, then subcategory
 *  (Python render_drops grouping). */
export function groupDropRows(rows: DropRow[]): Array<DropGroup & { subs: DropSubGroup[] }> {
  const groups: Array<DropGroup & { subs: DropSubGroup[] }> = [];
  for (const row of rows) {
    if (!groups.length || groups[groups.length - 1].category !== row.category) {
      groups.push({ category: row.category, category_label: row.category_label, rows: [], subs: [] });
    }
    const g = groups[groups.length - 1];
    g.rows.push(row);
    if (!g.subs.length || g.subs[g.subs.length - 1].sub !== row.sub) {
      g.subs.push({ sub: row.sub, rows: [] });
    }
    g.subs[g.subs.length - 1].rows.push(row);
  }
  return groups;
}
