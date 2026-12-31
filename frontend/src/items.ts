// Item Finder + Finder Training logic, ported from the Python
// app (MapleStoryClassicAutoTracker.py v0.9.31): build_item_index,
// item_class_for, item_filter_match, search_items,
// item_monster_rows, item_source_segments, training_table_rows,
// training_band_rim, training_kills_per_hour, training_estimate,
// spot_rankings, band_index_for_level, format_number. Python is
// the source of truth until cutover; tests/finder.test.ts carries
// the Python test-suite counts (v0.9.25/v0.9.29) and values
// produced by running Python's own functions on the synced data.

import type { Build, GuideData, Monster, TrainingBand } from './data.ts';
import {
  DROP_CATEGORY_LABELS, itemIconFilename, levelRange, locationAccess,
  cleanAccessNote, normalizeName,
} from './guide.ts';

// ---------------------------------------------------------------------------
// Item index (Python: build_item_index + EXTRA_ITEM_SOURCES)
// ---------------------------------------------------------------------------

export interface ItemEntry {
  name: string;
  norm: string;
  words: string[];
  category: string;
  category_label: string;
  sub: string;
  icon: string;
  monsters: Monster[];
  sources: string[];
  item_class: string;
  reqClasses: Set<string>;
  weaponFamilies: Set<string>;
  bandFamilies: Set<string>;
  /** Equip requirement + provided stats, verbatim from the
   *  guide gear slot that lists the item (v1.0.3) — the same
   *  record the Build tab renders, so Finder and Build can
   *  never disagree. Empty when no guide slot records them. */
  req: string;
  stats: string;
}

/** Curated shop sources (Python EXTRA_ITEM_SOURCES): MS-Classic
 *  NPC shops, recorded pre-launch; only sourced facts. */
export const EXTRA_ITEM_SOURCES: Record<string, [string, string, string[]]> = {
  'Blue Potion': ['use', 'Potions & food', [
    'Shop: Mina (Lith Harbor) · 220 mesos · MP +200',
    'Shop: Luna (Henesys) · 220 mesos',
    'Shop: Len the Fairy (Ellinia) · 220 mesos',
    'Shop: Arturo (Perion) · 220 mesos',
    'Shop: Dr. Faymus (Kerning City) · 220 mesos']],
  'Red Potion': ['use', 'Potions & food', [
    'Shop: Mina (Lith Harbor) · 50 mesos · HP +100',
    'Shop: Luna (Henesys) · 50 mesos']],
  'Orange Potion': ['use', 'Potions & food', [
    'Shop: Mina (Lith Harbor) · 150 mesos · HP +250',
    'Shop: Luna (Henesys) · 150 mesos']],
  'White Potion': ['use', 'Potions & food', [
    'Shop: Mina (Lith Harbor) · 350 mesos · HP +500',
    'Shop: Luna (Henesys) · 350 mesos']],
  'Magic Potion': ['use', 'Potions & food', [
    'Shop: Len the Fairy (Ellinia) · only shop with it']],
  'Pure Water': ['use', 'Potions & food', [
    'Shop: Mr. Sweatbottom (Sleepywood sauna) · MP +800',
    'Shop: 24 Hr Mobile Store (Ant Tunnel Park)']],
  'Lemon': ['use', 'Potions & food', [
    'Shop: Mina (Lith Harbor) · 150 mesos · MP +150',
    'Shop: Luna (Henesys) · 150 mesos']],
  'Orange': ['use', 'Potions & food', [
    'Shop: Mina (Lith Harbor) · 50 mesos',
    'Shop: Luna (Henesys) · 50 mesos']],
  'Elixir': ['use', 'Potions & food', [
    'Shop: Raymond (Henesys Town Hall) · 3,000 mesos · Citizenship grade 10+ · limit 100']],
  'Grape Juice': ['use', 'Potions & food', [
    'Shop: Raymond (Henesys Town Hall) · 1,260 mesos · Citizenship grade 9+']],
  'Unagi': ['use', 'Potions & food', [
    'Shop: Raymond (Henesys Town Hall) · 1,000 mesos · Citizenship grade 8+',
    'Shop: Mr. Sweatbottom (Sleepywood sauna)']],
  'Pizza': ['use', 'Potions & food', [
    'Shop: Raymond (Henesys Town Hall) · 252 mesos · Citizenship grade 4+',
    'Shop: 24 Hr Mobile Store (Ant Tunnel Park)']],
};

/** Python ITEM_SEARCH_ALIASES (hp/mp pot aliases). */
export const ITEM_SEARCH_ALIASES: Record<string, string[]> = {
  'mp pot': ['Blue Potion', 'Magic Potion', 'Pure Water', 'Lemon', 'Elixir', 'Grape Juice'],
  'mp potion': ['Blue Potion', 'Magic Potion', 'Pure Water', 'Lemon', 'Elixir', 'Grape Juice'],
  'mana': ['Blue Potion', 'Magic Potion', 'Pure Water', 'Lemon', 'Elixir'],
  'hp pot': ['Red Potion', 'Orange Potion', 'White Potion', 'Elixir', 'Unagi'],
  'hp potion': ['Red Potion', 'Orange Potion', 'White Potion', 'Elixir', 'Unagi'],
};

export const ITEM_DEFAULT_ORDER = [
  'Blue Potion', 'Red Potion', 'Orange Potion', 'White Potion',
  'Magic Potion', 'Pure Water', 'Elixir', 'Lemon',
];

export const ITEM_FILTERS = ['All', 'Weapons', 'Gear', 'Usables', 'Etc', 'Quest', 'Setup'] as const;

/** Python ITEM_CLASS_FILTERS (v0.9.29 class sub-chips). */
export const ITEM_CLASS_FILTERS = [
  'All classes', 'Warrior', 'Magician', 'Bowman', 'Thief', 'Beginner/Common',
] as const;

export const JOB_CLASSES = ['Warrior', 'Magician', 'Bowman', 'Thief'] as const;

export const WEAPON_TYPE_CLASS: Record<string, string> = {
  'Wand': 'Magician', 'Staff': 'Magician',
  'Bow': 'Bowman', 'Crossbow': 'Bowman',
  'Claw': 'Thief', 'Dagger': 'Thief',
  'One-Handed Sword': 'Warrior', 'Two-Handed Sword': 'Warrior',
  'One-Handed Axe': 'Warrior', 'Two-Handed Axe': 'Warrior',
  'One-Handed Blunt Weapon': 'Warrior',
  'Two-Handed Blunt Weapon': 'Warrior',
  'Spear': 'Warrior', 'Polearm': 'Warrior',
};

const GUIDE_CLASSES = ['Beginner', 'Warrior', 'Magician', 'Bowman', 'Thief'];

/** Python guide_build_family. */
export function guideBuildFamily(build: Build | null | undefined): string {
  const family = build?.family || build?.class;
  return family && GUIDE_CLASSES.includes(family) ? family : 'Magician';
}

/** Python item_class_for: class evidence only from Classic data
 *  fields (gear-band required class, weapon type, single build
 *  family) — never guessed from the item's name. */
export function itemClassFor(entry: ItemEntry | null | undefined): string {
  if (!entry || entry.category !== 'equip') return 'Common';
  const req = new Set([...entry.reqClasses].filter(c => (JOB_CLASSES as readonly string[]).includes(c)));
  if (req.size === 1) return [...req][0];
  const sub = String(entry.sub ?? '');
  if (sub.startsWith('Weapons')) {
    const wtype = sub.includes('·') ? sub.slice(sub.indexOf('·') + 1).trim() : '';
    if (wtype in WEAPON_TYPE_CLASS) return WEAPON_TYPE_CLASS[wtype];
    const fams = new Set([...entry.weaponFamilies].filter(f => (JOB_CLASSES as readonly string[]).includes(f)));
    if (fams.size === 1) return [...fams][0];
    return 'Common';
  }
  const fams = new Set([...entry.bandFamilies].filter(f => (JOB_CLASSES as readonly string[]).includes(f)));
  if (fams.size === 1) return [...fams][0];
  return 'Common';
}

/** Python item_filter_match (v0.9.25 chips + v0.9.29 class
 *  sub-filter; Common items match Common and All classes only). */
export function itemFilterMatch(
  entry: ItemEntry | null | undefined,
  filterName: string,
  classFilter?: string | null,
): boolean {
  if (!filterName || filterName === 'All') return true;
  const cat = entry?.category;
  const sub = String(entry?.sub ?? '');
  let matched: boolean;
  if (filterName === 'Weapons') matched = cat === 'equip' && sub.startsWith('Weapons');
  else if (filterName === 'Gear') matched = cat === 'equip' && !sub.startsWith('Weapons');
  else if (filterName === 'Usables') matched = cat === 'use';
  else if (filterName === 'Etc') matched = cat === 'etc';
  else if (filterName === 'Quest') matched = cat === 'quest';
  else if (filterName === 'Setup') matched = cat === 'setup';
  else matched = true;
  if (!matched) return false;
  if (classFilter && classFilter !== 'All classes' && (filterName === 'Weapons' || filterName === 'Gear')) {
    const cls = entry?.item_class || itemClassFor(entry);
    if (classFilter === 'Beginner/Common') return cls === 'Common';
    return cls === classFilter;
  }
  return true;
}

/** Python build_item_index: 808 monster-drop items plus gear
 *  shop/quest/craft sources and curated consumable shops
 *  (917 entries on the synced data). */
export function buildItemIndex(monsters: Monster[], guideData?: GuideData | null): ItemEntry[] {
  const index = new Map<string, ItemEntry>();
  const entry = (name: string, category = 'etc', sub = ''): ItemEntry => {
    const key = normalizeName(name);
    let e = index.get(key);
    if (!e) {
      e = {
        name, norm: key, words: key.split(' '),
        category,
        category_label: DROP_CATEGORY_LABELS[category] ?? 'Etc',
        sub: sub || DROP_CATEGORY_LABELS[category] || 'Etc',
        icon: itemIconFilename(name),
        monsters: [], sources: [],
        item_class: 'Common',
        reqClasses: new Set(), weaponFamilies: new Set(), bandFamilies: new Set(),
        req: '', stats: '',
      };
      index.set(key, e);
    }
    return e;
  };
  const seenMonsters = new Map<ItemEntry, Set<Monster>>();
  for (const monster of monsters ?? []) {
    for (const item of monster.drop_items ?? []) {
      const e = entry(item.name, item.category, item.sub ?? '');
      let seen = seenMonsters.get(e);
      if (!seen) { seen = new Set(); seenMonsters.set(e, seen); }
      if (!seen.has(monster)) {
        seen.add(monster);
        e.monsters.push(monster);
      }
    }
  }
  for (const build of guideData?.builds ?? []) {
    for (const band of build.gear_bands ?? []) {
      for (const [slotKey, slot] of Object.entries(band.slots ?? {})) {
        if (!slot || typeof slot !== 'object' || !slot.name) continue;
        for (const rawPart of String(slot.name).split(' / ')) {
          const part = rawPart.trim();
          if (!part || part.length > 60) continue;
          const e = entry(part, 'equip', 'Gear');
          // Class evidence (v0.9.29): build family listing the
          // item, weapon-family when it is the build's weapon,
          // and any explicit required class the slot records.
          const fam = build.family || guideBuildFamily(build);
          if (fam) {
            e.bandFamilies.add(fam);
            if (slotKey === 'weapon') e.weaponFamilies.add(fam);
          }
          const req = String(slot.req ?? '').trim();
          if ((JOB_CLASSES as readonly string[]).includes(req)) e.reqClasses.add(req);
          // Band weapons count as Weapons for the chips, even
          // when no monster drops them (v0.9.25).
          if (slotKey === 'weapon' && !String(e.sub ?? '').startsWith('Weapons')) {
            e.sub = 'Weapons';
          }
          for (const src of slot.sources ?? []) {
            const label = String(src?.label ?? '').trim();
            if (label && !e.sources.includes(label)) e.sources.push(label);
          }
          // Equip stats (v1.0.3): the slot's own req/stats
          // text, first record in guide order wins — the same
          // strings the Build tab shows for this item.
          const st = String(slot.stats ?? '').trim();
          if (st && !e.stats) e.stats = st;
          const rq = String(slot.req ?? '').trim();
          if (rq && !e.req) e.req = rq;
        }
      }
    }
  }
  for (const [name, [cat, sub, sources]] of Object.entries(EXTRA_ITEM_SOURCES)) {
    const e = entry(name, cat, sub);
    for (const label of sources) {
      if (!e.sources.includes(label)) e.sources.push(label);
    }
  }
  const items = [...index.values()];
  for (const e of items) {
    e.monsters.sort((a, b) => (a.level - b.level) || (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
    e.item_class = itemClassFor(e);
  }
  // Python sorted(items, key=name.lower()): codepoint order.
  items.sort((a, b) => {
    const ka = a.name.toLowerCase();
    const kb = b.name.toLowerCase();
    return ka < kb ? -1 : ka > kb ? 1 : 0;
  });
  return items;
}

/** difflib SequenceMatcher.quick_ratio: the character-count
 *  upper bound Python's search_items fuzzy pass uses. */
export function quickRatio(a: string, b: string): number {
  const total = a.length + b.length;
  if (!total) return 1;
  const counts = new Map<string, number>();
  for (const ch of b) counts.set(ch, (counts.get(ch) ?? 0) + 1);
  let matches = 0;
  for (const ch of a) {
    const n = counts.get(ch) ?? 0;
    if (n > 0) { matches++; counts.set(ch, n - 1); }
  }
  return (2.0 * matches) / total;
}

/** Python search_items: aliases (mp pot), exact/prefix/
 *  substring/fuzzy; empty query lists the default potions
 *  first, then the whole index in order. */
export function searchItems(query: string, items: ItemEntry[]): ItemEntry[] {
  const q = normalizeName(query);
  const byName = new Map(items.map(e => [e.norm || normalizeName(e.name), e]));
  if (!q) {
    const picked: ItemEntry[] = [];
    for (const n of ITEM_DEFAULT_ORDER) {
      const e = byName.get(normalizeName(n));
      if (e) picked.push(e);
    }
    const pickedSet = new Set(picked);
    return picked.concat(items.filter(e => !pickedSet.has(e)));
  }
  for (const [alias, names] of Object.entries(ITEM_SEARCH_ALIASES)) {
    if (q === alias || alias.includes(q)) {
      const head: ItemEntry[] = [];
      for (const n of names) {
        const e = byName.get(normalizeName(n));
        if (e) head.push(e);
      }
      const headSet = new Set(head);
      const first = q.split(' ')[0];
      const rest = items.filter(e => !headSet.has(e) && (e.norm || normalizeName(e.name)).includes(first));
      return head.concat(rest);
    }
  }
  const scored: Array<[number, number, string, ItemEntry]> = [];
  for (const e of items) {
    const name = e.norm || normalizeName(e.name);
    let rank: number;
    if (name === q) rank = 0;
    else if (name.startsWith(q)) rank = 1;
    else if ((e.words.length ? e.words : name.split(' ')).some(w => w.startsWith(q))) rank = 2;
    else if (name.includes(q)) rank = 3;
    else continue;
    scored.push([rank, -e.monsters.length, e.name, e]);
  }
  if (!scored.length) {
    for (const e of items) {
      const name = e.norm || normalizeName(e.name);
      const ratio = quickRatio(q, name);
      if (ratio < 0.55) continue;
      scored.push([4 - ratio, -e.monsters.length, e.name, e]);
    }
  }
  scored.sort((a, b) =>
    (a[0] - b[0]) || (a[1] - b[1]) || (a[2] < b[2] ? -1 : a[2] > b[2] ? 1 : 0));
  return scored.map(s => s[3]);
}

// ---------------------------------------------------------------------------
// Item detail (Python: item_monster_rows, item_source_segments)
// ---------------------------------------------------------------------------

export interface ItemLocation { location: string; access: string }
export interface ItemMonsterRow {
  monster: string; exp: string; location: string; access: string;
  locations: ItemLocation[]; extra_locations: ItemLocation[]; sprite: string;
}

/** Python short_location_note. */
export function shortLocationNote(note: unknown): string {
  const out = cleanAccessNote(note);
  if (out.startsWith('Dot order approximate')) return '';
  return out;
}

/** Python monster_sprite_filename. */
export function monsterSpriteFilename(name: unknown): string {
  const slug = String(name ?? '').toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '');
  return slug ? `monster-${slug}.png` : '';
}

/** Python item_monster_rows: one row per dropping monster,
 *  with every location and the expandable extra spots. */
export function itemMonsterRows(item: ItemEntry | null | undefined): ItemMonsterRow[] {
  if (!item) {
    return [{ monster: '—', exp: '—', location: 'No items found', access: '', locations: [], extra_locations: [], sprite: '' }];
  }
  const rows: ItemMonsterRow[] = [];
  for (const monster of item.monsters ?? []) {
    const locations: ItemLocation[] = (monster.locations ?? []).map(l => ({
      location: l.name,
      access: shortLocationNote(locationAccess(l.name, l.accuracy ?? 'spot')),
    }));
    const first = locations[0];
    rows.push({
      monster: `${monster.name}\nLv ${monster.level}`,
      exp: monster.exp.toLocaleString('en-US'),
      location: first ? first.location : 'Location unknown',
      access: first ? first.access : '',
      locations,
      extra_locations: locations.slice(1),
      sprite: monsterSpriteFilename(monster.name),
    });
  }
  return rows.length ? rows : [{
    monster: '—', exp: '—', location: 'No drops', access: '',
    locations: [], extra_locations: [], sprite: '',
  }];
}

/** One equip record's display line, in the Build tab's own
 *  format ("Lv 5 · W.ATK +23, Fast (4)"): the requirement and
 *  the stats the item provides, verbatim from the guide data.
 *  Null when the record carries no stats — the Finder then
 *  shows no stats block at all (never an invented one). */
export function formatItemStats(
  rec: { req?: string | null; stats?: string | null } | null | undefined,
): string | null {
  const stats = String(rec?.stats ?? '').trim();
  if (!stats) return null;
  const req = String(rec?.req ?? '').trim();
  return req ? `${req} · ${stats}` : stats;
}

/** The stats line for an index entry (its first guide record
 *  in guide order), or null for non-equips and items no guide
 *  slot records stats for. */
export function itemStatsLine(entry: ItemEntry | null | undefined): string | null {
  if (!entry || entry.category !== 'equip') return null;
  return formatItemStats(entry);
}

/** The stats record for `name` in ONE build's gear bands —
 *  the exact record the Build tab renders while that build is
 *  selected, so the Finder can prefer it over the index-wide
 *  first record and the two surfaces agree. Null when the
 *  build does not list the item (or lists it without stats). */
export function buildSlotStats(
  build: Build | null | undefined, name: string,
): { req: string; stats: string } | null {
  if (!build || !name) return null;
  const key = normalizeName(name);
  for (const band of build.gear_bands ?? []) {
    for (const slot of Object.values(band.slots ?? {})) {
      if (!slot || typeof slot !== 'object' || !slot.name) continue;
      for (const rawPart of String(slot.name).split(' / ')) {
        if (normalizeName(rawPart.trim()) !== key) continue;
        const stats = String(slot.stats ?? '').trim();
        if (!stats) return null;
        return { req: String(slot.req ?? '').trim(), stats };
      }
    }
  }
  return null;
}

/** Python item_source_segments: shop/quest/craft/free/drop
 *  source labels grouped for display, in that order. */
export function itemSourceSegments(item: ItemEntry | null | undefined): Array<[string, string[]]> {
  const segments = new Map<string, string[]>();
  for (const label of item?.sources ?? []) {
    const head = label.split(':', 2)[0].trim().toLowerCase();
    const seg = ({ shop: 'Shop', quest: 'Quest', craft: 'Craft', free: 'Free', drop: 'Drop' } as Record<string, string>)[head] ?? 'Other';
    const list = segments.get(seg) ?? [];
    list.push(label);
    segments.set(seg, list);
  }
  const order = ['Shop', 'Quest', 'Craft', 'Free', 'Drop', 'Other'];
  return order.filter(s => segments.has(s)).map(s => [s, segments.get(s)!] as [string, string[]]);
}

// ---------------------------------------------------------------------------
// Training (Python: training_table_rows, training_band_rim,
// training_kills_per_hour, training_estimate, spot_rankings,
// band_index_for_level, format_number)
// ---------------------------------------------------------------------------

/** The bands the Training grid shows. The synced guide data
 *  still carries the "Sell to players" meso-farming band
 *  (levels "Mesos"); Bruno removed that tile from the Tauri
 *  app (change note 7, Dec 30, 2026), so it is filtered here —
 *  the one place every Training consumer reads bands from —
 *  and the filter survives data re-syncs. Python is untouched. */
export function visibleTrainingBands(bands: TrainingBand[] | null | undefined): TrainingBand[] {
  return (bands ?? []).filter(b => String(b?.levels ?? '') !== 'Mesos');
}

/** Python TRAINING_KILLS_PER_HOUR: a stated assumption (solo
 *  character clearing at a steady pace, by band level), never
 *  sourced data — the UI labels it "est." with the range. */
export const TRAINING_KILLS_PER_HOUR: Array<[number, [number, number]]> = [
  [10, [520, 820]], [20, [430, 680]], [30, [350, 560]],
  [40, [290, 470]], [50, [240, 390]], [70, [200, 330]],
  [100, [170, 280]],
];

/** Python training_kills_per_hour. */
export function trainingKillsPerHour(levelsText: unknown): [number, number] {
  const nums = (String(levelsText ?? '').match(/\d+/g) ?? []).map(n => parseInt(n, 10));
  const mid = nums.length ? (nums[0] + nums[nums.length - 1]) / 2 : 15;
  for (const [cap, rng] of TRAINING_KILLS_PER_HOUR) {
    if (mid <= cap) return rng;
  }
  return TRAINING_KILLS_PER_HOUR[TRAINING_KILLS_PER_HOUR.length - 1][1];
}

/** Python training_band_rim (v0.9.25): green in-band, red above
 *  the character, dim below; null for the Mesos band. */
export function trainingBandRim(level: number | null | undefined, span: [number, number] | null | undefined): 'green' | 'red' | 'dim' | null {
  if (!level || !span) return null;
  if (level < span[0]) return 'red';
  if (level <= span[1]) return 'green';
  return 'dim';
}

/** Python band_index_for_level: an endpoint belongs to the
 *  next band (13-20 then 20-30 means Lv20 is in the second). */
export function bandIndexForLevel(entries: TrainingBand[] | null | undefined, level: number | null | undefined): number | null {
  if (!level) return null;
  let chosen: number | null = null;
  (entries ?? []).forEach((entry, index) => {
    const span = entry && typeof entry === 'object' ? levelRange(entry) : null;
    if (span && span[0] <= level) chosen = index;
  });
  return chosen;
}

/** Python format_number: 9,500 / 12.3k / 1.23m. */
export function formatNumber(value: number): string {
  const v = Number.isFinite(value) ? value : 0;
  const sign = v < 0 ? '-' : '';
  const amount = Math.abs(v);
  if (amount >= 1_000_000) return `${sign}${(amount / 1_000_000).toFixed(2)}m`;
  if (amount >= 10_000) return `${sign}${(amount / 1_000).toFixed(1)}k`;
  return sign + amount.toLocaleString('en-US', { maximumFractionDigits: 0 });
}

/** Python _finite: float(value) when finite, else 0. */
function pyFinite(value: unknown): number {
  if (value === null || value === undefined || value === '') {
    // float(None) raises in Python (caught -> 0); float('') too.
    return 0;
  }
  const n = Number(value);
  return Number.isFinite(n) ? n : 0;
}

export interface SessionCsvRow { [key: string]: string | undefined }

export interface RankedSpot {
  monster: string; map: string; sessions: number; minutes: number;
  exp_per_hour: number; mesos_per_hour: number;
}

/** Python spot_rankings: saved sessions ranked by spot
 *  (monster + map), weighted by active minutes. Autosaves share
 *  a session_id — only the longest snapshot counts; sessions
 *  under 2 active minutes are ignored. */
export function spotRankings(rows: SessionCsvRow[], limit = 6): RankedSpot[] {
  const bySession = new Map<string, [number, SessionCsvRow]>();
  const plain: SessionCsvRow[] = [];
  for (const row of rows ?? []) {
    const sid = String(row?.session_id ?? '').trim();
    if (!sid) { plain.push(row); continue; }
    const minutes = pyFinite(row?.active_minutes);
    const prev = bySession.get(sid);
    if (!prev || minutes >= prev[0]) bySession.set(sid, [minutes, row]);
  }
  const deduped = plain.concat([...bySession.values()].map(([, row]) => row));
  interface Group { monster: string; map: string; minutes: number; exp: number; meso: number; sessions: number }
  const groups = new Map<string, Group>();
  for (const row of deduped) {
    const minutes = pyFinite(row?.active_minutes);
    // Python: float(row.get('exp_per_hour') or 0) — a bad value
    // skips the row entirely.
    const expRaw = row?.exp_per_hour || 0;
    const mesoRaw = row?.mesos_per_hour || 0;
    const expHr = Number(expRaw);
    const mesoHr = Number(mesoRaw);
    if (!Number.isFinite(expHr) || !Number.isFinite(mesoHr)) continue;
    if (minutes < 2) continue;
    const monster = String(row?.monster ?? '').trim() || '?';
    const mapName = String(row?.map ?? '').trim();
    const key = monster + ' ' + mapName;
    let g = groups.get(key);
    if (!g) { g = { monster, map: mapName, minutes: 0, exp: 0, meso: 0, sessions: 0 }; groups.set(key, g); }
    g.minutes += minutes;
    g.exp += expHr * minutes;
    g.meso += mesoHr * minutes;
    g.sessions += 1;
  }
  const ranked: RankedSpot[] = [...groups.values()].map(g => ({
    monster: g.monster, map: g.map,
    sessions: g.sessions, minutes: g.minutes,
    exp_per_hour: g.exp / g.minutes,
    mesos_per_hour: g.meso / g.minutes,
  }));
  ranked.sort((a, b) => b.exp_per_hour - a.exp_per_hour);
  return ranked.slice(0, limit);
}

export interface TrainingEstimate {
  basis: 'sessions' | 'estimate';
  exp_per_hour?: number;
  sessions?: number;
  minutes?: number;
  spots?: RankedSpot[];
  low?: number;
  high?: number;
  avg_exp?: number;
  kills?: [number, number];
  monsters?: string[];
}

/** Python training_estimate: EXP/hr for one band, honestly
 *  labelled — Bruno's saved sessions where they cover the band
 *  ("sessions"), else the band monsters' database EXP times the
 *  assumed kills/hr range ("estimate"). Null for the Mesos band. */
export function trainingEstimate(
  entry: TrainingBand | null | undefined,
  monsters: Monster[],
  rankedSpots?: RankedSpot[] | null,
): TrainingEstimate | null {
  const band = entry ?? ({} as TrainingBand);
  if (!/\d/.test(String(band.levels ?? ''))) return null; // Mesos band
  const byName = new Map((monsters ?? []).map(m => [m.name, m]));
  const names = (band.monsters ?? []).map(e => e?.name ?? '');
  const spotNames = (band.spots ?? []).map(s => s?.name ?? '');
  const matched = (rankedSpots ?? []).filter(s => names.includes(s.monster) || spotNames.includes(s.map));
  if (matched.length) {
    const minutes = matched.reduce((n, s) => n + s.minutes, 0) || 1;
    const rate = matched.reduce((n, s) => n + s.exp_per_hour * s.minutes, 0) / minutes;
    return {
      basis: 'sessions', exp_per_hour: rate,
      sessions: matched.reduce((n, s) => n + s.sessions, 0),
      minutes, spots: matched,
    };
  }
  const exps = names.filter(n => byName.has(n)).map(n => byName.get(n)!.exp);
  if (!exps.length) return null;
  const avg = exps.reduce((a, b) => a + b, 0) / exps.length;
  const [lowK, highK] = trainingKillsPerHour(band.levels ?? '');
  return {
    basis: 'estimate', low: avg * lowK, high: avg * highK,
    avg_exp: avg, kills: [lowK, highK],
    monsters: names.filter(n => byName.has(n)),
  };
}

export interface TrainingTableRow { monster: string; exp: string; location: string; access: string }

/** Python training_table_rows: one row per training spot; the
 *  monsters are the database monsters that actually spawn on
 *  that exact map (never a guessed pairing). */
export function trainingTableRows(entry: TrainingBand | null | undefined, monsters: Monster[]): TrainingTableRow[] {
  const rows: TrainingTableRow[] = [];
  const list = monsters ?? [];
  for (const spot of entry?.spots ?? []) {
    const name = spot?.name ?? '';
    const here = list.filter(m => (m.locations ?? []).some(l => l.name === name));
    rows.push({
      monster: here.map(m => m.name).join(', ') || '—',
      exp: here.map(m => m.exp.toLocaleString('en-US')).join(' · ') || '—',
      location: name,
      access: locationAccess(name, spot?.accuracy ?? 'spot'),
    });
  }
  return rows;
}
