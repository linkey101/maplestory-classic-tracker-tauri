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
import type { NpcPrices } from './core.ts';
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
  /** Full structured equip stats (v1.0.6) from the OSMS Data
   *  Explorer record for this exact item name, when one was
   *  matched (data/equip-stats.json). The client data states
   *  the defence and requirement fields the guide prose
   *  abbreviates away; the tooltip prefers this record and
   *  keeps the prose for its notes. Null when unmatched. */
  equip: EquipStatRecord | null;
}

/** One equip's full stats as the game client states them
 *  (OSMS Data Explorer items.json, WZ info keys reshaped by
 *  scripts/sync-equip-stats.mjs). `classes: null` means the
 *  source lists no class restriction (any class can equip).
 *  `inc` keys are the WZ inc* suffixes: WAT/MAD attack,
 *  PDD/MDD defence, STR/DEX/INT/LUK, ACC/EVA, MHP/MMP,
 *  Speed/Jump, CRT/CRD (%), Knockback (%). */
export interface EquipStatRecord {
  type: string;
  classes: string[] | null;
  gender?: string;
  reqLevel?: number;
  reqStats?: Record<string, number>;
  inc?: Record<string, number>;
  slots?: number;
  attackSpeed?: number;
  via?: string;
}

/** data/equip-stats.json: provenance header + records keyed
 *  by normalized item name. */
export interface EquipStatsFile {
  source: string;
  source_url: string;
  client_build: string | null;
  data_updated_at: string | null;
  records: Record<string, EquipStatRecord>;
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

/** The job classes an equip belongs to for the class
 *  sub-filters, in game order; empty means no class
 *  restriction (the Beginner/Common chip). THE canonical
 *  classification (class-filter audit, Jan 1, 2027): when
 *  the item carries an OSMS client record, that record's
 *  own class list is the answer — the very field the stats
 *  card renders (itemClassLabel), so the filter and the
 *  card can never disagree again. Bruno's case: Lemona's
 *  card reads Class Magician (Req INT 20) while the old
 *  guide-evidence classifier filed it under Common. Only
 *  the five Finder equips with no client record (Black/
 *  Green/Yellow Headband, Calaf, Doros Robe, Moonlight,
 *  Starlight) fall back to the guide evidence below. */
export function itemFilterClasses(entry: ItemEntry | null | undefined): string[] {
  if (!entry || entry.category !== 'equip') return [];
  if (entry.equip) {
    const classes = entry.equip.classes;
    if (!classes || !classes.length) return [];
    return TOOLTIP_CLASS_ORDER.filter(
      c => (JOB_CLASSES as readonly string[]).includes(c) && classes.includes(c));
  }
  const cls = guideEvidenceClass(entry);
  return cls === 'Common' ? [] : [cls];
}

/** Python item_class_for, kept for single-class callers:
 *  the item's one filter class, or 'Common' when it has
 *  none — or several (a multi-class equip belongs to each
 *  of its classes for filtering; see itemFilterClasses). */
export function itemClassFor(entry: ItemEntry | null | undefined): string {
  if (!entry || entry.category !== 'equip') return 'Common';
  if (entry.equip) {
    const classes = itemFilterClasses(entry);
    return classes.length === 1 ? classes[0] : 'Common';
  }
  return guideEvidenceClass(entry);
}

/** Python item_class_for's original evidence path: class
 *  evidence only from Classic guide data fields (gear-band
 *  required class, weapon type, single build family) —
 *  never guessed from the item's name. Now the fallback
 *  for equips with no OSMS client record. */
function guideEvidenceClass(entry: ItemEntry): string {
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
 *  sub-filter; Common items match Common and All classes
 *  only). Class membership since the Jan 1, 2027 audit
 *  comes from itemFilterClasses: an equip matches each of
 *  its record's classes, and Beginner/Common only when it
 *  has none. */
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
    const classes = itemFilterClasses(entry);
    if (classFilter === 'Beginner/Common') return classes.length === 0;
    return classes.includes(classFilter);
  }
  return true;
}

/** Python build_item_index: 808 monster-drop items plus gear
 *  shop/quest/craft sources and curated consumable shops
 *  (917 entries on the synced data). */
export function buildItemIndex(
  monsters: Monster[], guideData?: GuideData | null, equipStats?: EquipStatsFile | null,
): ItemEntry[] {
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
        equip: equipStats?.records?.[key] ?? null,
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

/** Selection membership by NAME, never object identity. The
 *  Finder's selected entry is read back through Svelte's
 *  $state proxy, whose identity differs from the raw index
 *  entry sitting in the result list, so Array.includes on the
 *  object itself is ALWAYS false for items (v1.0.5 field bug:
 *  the selection-keep effect concluded a valid selection had
 *  fallen out of the list, kept "resetting" it, and the
 *  effect loop hit Svelte's update-depth abort — after which
 *  clicks in the expanded grid never landed). Names are the
 *  stable key: the index holds exactly one entry per name. */
export function itemInList(
  entry: ItemEntry | null | undefined, list: ItemEntry[],
): boolean {
  if (!entry) return false;
  return list.some(e => e.name === entry.name);
}

/** Resolve a drop/source display name to its index entry:
 *  exact normalized match first, then the Finder's own search
 *  (the mp-pot style aliases, then the fuzzy pass) — the same
 *  matching a user typing the name would get. Null when
 *  nothing matches. Used by the Monster -> Item navigation
 *  (v1.0.5): clicking a drop in Monster mode opens the item
 *  in Item mode. */
export function resolveItemEntry(
  name: string, index: ItemEntry[],
): ItemEntry | null {
  const key = normalizeName(name);
  if (!key) return null;
  const exact = index.find(e => (e.norm || normalizeName(e.name)) === key);
  if (exact) return exact;
  return searchItems(name, index)[0] ?? null;
}

// ---------------------------------------------------------------------------
// Item sort (Bruno, Jan 1, 2027): a sort control alongside the
// Item tab's filter chips, applied to the filtered/searched
// result list in both the collapsed grid and the Expand view.
// 'Default' is the Finder's own order (the search ranking, or
// the index order on an empty search); the other three are
// plain data orders. Unknown values sort LAST in both data
// orders (an item whose required level no record states, an
// item the NPC price data does not list), and ties fall back
// to the index's own name order, so every sort is total and
// stable across filter/search changes.
// ---------------------------------------------------------------------------

export const ITEM_SORTS = ['Default', 'Name', 'Req Lv', 'Value'] as const;

/** The item's required level: the OSMS client record's
 *  reqLevel when one was matched, else the level the guide
 *  prose req states ('Lv 15'). Null when neither states one —
 *  most non-equips, and equips no record covers. */
export function itemReqLevel(entry: ItemEntry | null | undefined): number | null {
  if (!entry) return null;
  if (entry.equip?.reqLevel != null) return entry.equip.reqLevel;
  const m = String(entry.req ?? '').match(/Lv\s*(\d+)/);
  return m ? parseInt(m[1], 10) : null;
}

/** The item's NPC sell price from data/npc-prices.json, via
 *  the same alias resolution dropValue uses (core.ts). Null
 *  when the price data does not list the item. */
export function itemNpcPrice(
  entry: ItemEntry | null | undefined, npc: NpcPrices | null | undefined,
): number | null {
  if (!entry || !npc) return null;
  const price = npc.prices[npc.aliases[entry.name] ?? entry.name];
  return price === undefined ? null : price;
}

/** The index's own name order (buildItemIndex's comparator):
 *  lowercase codepoint order. */
function itemNameOrder(a: ItemEntry, b: ItemEntry): number {
  const ka = a.name.toLowerCase();
  const kb = b.name.toLowerCase();
  return ka < kb ? -1 : ka > kb ? 1 : 0;
}

/** Sort a Finder result list by one of ITEM_SORTS. Returns
 *  the input unchanged for 'Default' (and unknown values);
 *  otherwise a NEW array — the caller's list (a search
 *  result) is never mutated. */
export function sortItems(
  items: ItemEntry[], sort: string, npc?: NpcPrices | null,
): ItemEntry[] {
  if (sort === 'Name') return [...items].sort(itemNameOrder);
  if (sort === 'Req Lv') {
    return [...items].sort((a, b) =>
      ((itemReqLevel(a) ?? Number.POSITIVE_INFINITY)
        - (itemReqLevel(b) ?? Number.POSITIVE_INFINITY))
      || itemNameOrder(a, b));
  }
  if (sort === 'Value') {
    return [...items].sort((a, b) =>
      ((itemNpcPrice(b, npc) ?? -1) - (itemNpcPrice(a, npc) ?? -1))
      || itemNameOrder(a, b));
  }
  return items;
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

// ---------------------------------------------------------------------------
// Item tooltip layout (v1.0.5; corrected v1.0.6): the Finder
// item detail follows the in-game item tooltip's layout, in
// Bruno's order — Class (only the class the gear belongs
// to), Req Lv + stat requirements, Type, one stat per line.
// Fields come from the item's OSMS client record when one
// was matched (v1.0.6: it states the full stats, defence
// included); otherwise they are parsed from the guide gear
// record (the selected build's slot, else the index record)
// the single-line rendering uses, so Finder and Build never
// disagree on a stated value. Only fields a record actually
// states become rows: a requirement or stat the data does
// not carry is omitted, never invented (there is no fame
// row, and the enhancement count appears only when a record
// states its scroll slots). Segments that do not parse into
// a field are kept verbatim as notes at the bottom of the
// card; when NOTHING parses into a field, buildItemTooltip
// returns null and the caller falls back to the single-line
// rendering, so no information is dropped either way.
// ---------------------------------------------------------------------------

export interface TooltipReqStat { stat: string; value: number }
export interface TooltipLine { label: string; value: string }
export interface ItemTooltip {
  /** The class line (v1.0.6): ONLY the class(es) the gear
   *  belongs to — 'Magician', 'Warrior / Thief', or
   *  'All classes' when the data lists no restriction.
   *  Bruno: "if its magician gear I want only the magician
   *  to be there" — no five-class row, no dimmed others. */
  classLabel: string;
  reqLevel: number | null;
  reqStats: TooltipReqStat[];
  /** The Type line, rendered between the requirements and
   *  the stat lines (Bruno's order, v1.0.6: Class, Req Lv,
   *  Type, Stats). */
  type: string | null;
  lines: TooltipLine[];
  slots: number | null;
  notes: string[];
}

/** The game's class order for the tooltip class row. */
export const TOOLTIP_CLASS_ORDER = ['Beginner', 'Warrior', 'Magician', 'Bowman', 'Thief'] as const;

const STAT_REQ_ORDER = ['STR', 'DEX', 'INT', 'LUK'];

/** The classes that can use the item, from the same source
 *  the class sub-chips classify with (itemFilterClasses):
 *  an OSMS record's class list when one was matched;
 *  otherwise an explicit required class recorded on a guide
 *  slot wins over the item's computed class; a Common item
 *  (no class evidence anywhere in the data) is usable by
 *  all five. Empty for non-equips, which have no class row. */
export function itemUsableClasses(entry: ItemEntry | null | undefined): string[] {
  if (!entry || entry.category !== 'equip') return [];
  if (entry.equip) {
    const classes = itemFilterClasses(entry);
    return classes.length ? classes : [...TOOLTIP_CLASS_ORDER];
  }
  if (entry.reqClasses.size) {
    return TOOLTIP_CLASS_ORDER.filter(c => entry.reqClasses.has(c));
  }
  const cls = entry.item_class || itemClassFor(entry);
  if (!cls || cls === 'Common') return [...TOOLTIP_CLASS_ORDER];
  return TOOLTIP_CLASS_ORDER.filter(c => c === cls);
}

/** The tooltip's class LABEL (v1.0.6): only the class(es) the
 *  gear belongs to, in game order — never the full five-class
 *  row. An OSMS record's own class list wins (it is the
 *  client's restriction list); null there, like a Common
 *  classification here, means no restriction: 'All classes'. */
export function itemClassLabel(entry: ItemEntry): string {
  if (entry.equip) {
    const classes = entry.equip.classes;
    if (!classes || !classes.length) return 'All classes';
    return TOOLTIP_CLASS_ORDER.filter(c => classes.includes(c)).join(' / ')
      || classes.join(' / ');
  }
  const usable = itemUsableClasses(entry);
  if (usable.length >= TOOLTIP_CLASS_ORDER.length) return 'All classes';
  return usable.join(' / ');
}

/** Split a req/stats string on its own separators (·, comma,
 *  semicolon, sentence stops), with the dotted abbreviations
 *  protected so 'W.ATK' itself never splits. */
function statSegments(text: string): string[] {
  const guarded = text
    .replaceAll('W.ATK', 'W§ATK').replaceAll('M.ATK', 'M§ATK')
    .replaceAll('W.DEF', 'W§DEF').replaceAll('M.DEF', 'M§DEF');
  return guarded.split(/·|,\s|;\s|\.\s/)
    .map(s => s.replaceAll('§', '.').trim().replace(/\.$/, ''))
    .filter(Boolean);
}

type StatPattern = [string, RegExp, (m: RegExpMatchArray) => string];
const plus = (m: RegExpMatchArray) => `+${m[1]}`;
const bare = (m: RegExpMatchArray) => m[1];
const STAT_PATTERNS: StatPattern[] = [
  ['Weapon Atk', /^W\.ATK \+(\d+)$/, plus],
  ['Weapon Atk', /^(\d+) W\.ATK$/, bare],
  ['Magic Atk', /^(?:M\.ATK|Magic Atk) \+(\d+)$/, plus],
  ['Magic Atk', /^(\d+) Magic Atk$/, bare],
  ['Weapon Def.', /^W\.DEF \+(\d+)$/, plus],
  ['Weapon Def.', /^(\d+) W\.DEF$/, bare],
  ['Weapon Def.', /^DEF \+(\d+)$/, plus],
  ['Magic Def.', /^M\.DEF \+(\d+)$/, plus],
  ['Magic Def.', /^\+(\d+) M\.DEF$/, plus],
  ...(['STR', 'DEX', 'INT', 'LUK', 'HP', 'MP'] as const).flatMap<StatPattern>(s => [
    [s, new RegExp(`^${s} \\+(\\d+)$`), plus],
    [s, new RegExp(`^\\+(\\d+) ${s}$`), plus],
  ]),
  ['Accuracy', /^(?:ACC|Accuracy) \+(\d+)$/, plus],
  ['Accuracy', /^\+(\d+) Accuracy$/, plus],
  ['Avoidability', /^Avoid \+(\d+)$/, plus],
  ['Avoidability', /^\+(\d+) Avoid$/, plus],
  ['Critical Rate', /^\+(\d+)% Critical Rate$/, m => `+${m[1]}%`],
  ['Critical Rate', /^Crit \+(\d+)%$/, m => `+${m[1]}%`],
  ['Critical Damage', /^\+(\d+)% Critical Damage$/, m => `+${m[1]}%`],
  ['Critical Damage', /^Crit DMG \+(\d+)$/, plus],
  ['All Stats', /^All stats \+(\d+)$/, plus],
];

function parseStatSegments(stats: string): { lines: TooltipLine[]; slots: number | null; notes: string[] } {
  const lines: TooltipLine[] = [];
  const notes: string[] = [];
  let slots: number | null = null;
  for (const raw of statSegments(stats)) {
    // A trailing parenthetical is a variant qualifier, e.g.
    // 'INT +1 (White)': the stat line is the record's claim
    // for that variant, and the variant prose itself lands
    // in the notes via its own segments.
    const seg = raw.replace(/\s*\([^)]*\)\s*$/, '').trim();
    const slotM = seg.match(/^(\d+) slots(?: to scroll)?$/);
    if (slotM) { slots = parseInt(slotM[1], 10); continue; }
    if (/^(Very Fast|Fast|Normal|Slow|Very Slow) \(\d\)$/.test(raw)) {
      lines.push({ label: 'Attack Speed', value: raw });
      continue;
    }
    let hit: TooltipLine | null = null;
    for (const [label, re, val] of STAT_PATTERNS) {
      const m = seg.match(re);
      if (m) { hit = { label, value: val(m) }; break; }
    }
    if (hit) lines.push(hit);
    else notes.push(raw);
  }
  return { lines, slots, notes };
}

const REQ_DESCRIPTORS = new Set([
  'overall', '(m)', '(f)', 'm/f', 'none', 'low', 'lv',
  'beginner', 'warrior', 'magician', 'bowman', 'thief',
]);

function parseReqSegments(req: string): { level: number | null; stats: TooltipReqStat[]; notes: string[] } {
  let level: number | null = null;
  const byStat = new Map<string, number>();
  const notes: string[] = [];
  for (const raw of statSegments(req)) {
    let seg = raw;
    const lv = seg.match(/~?Lv\s*(\d+)/);
    if (lv) {
      level = parseInt(lv[1], 10);
      seg = seg.replace(/~?Lv\s*\d+/, '').trim();
      if (!seg) continue;
    }
    const named = seg.match(/^(STR|DEX|INT|LUK)\s+(\d+)$/);
    if (named) { byStat.set(named[1], parseInt(named[2], 10)); continue; }
    const valued = seg.match(/^(\d+)\s+(STR|DEX|INT|LUK)$/);
    if (valued) { byStat.set(valued[2], parseInt(valued[1], 10)); continue; }
    // Pure descriptors ('overall (M)', a class name, 'None',
    // 'Low Lv') carry no requirement row of their own — the
    // class name is the class row's data. Anything else is
    // kept verbatim as a note rather than dropped.
    const words = seg.toLowerCase().split(/\s+/).filter(Boolean);
    if (words.length && words.every(w => REQ_DESCRIPTORS.has(w))) continue;
    if (seg) notes.push(raw);
  }
  return {
    level,
    stats: STAT_REQ_ORDER.filter(s => byStat.has(s)).map(s => ({ stat: s, value: byStat.get(s)! })),
    notes,
  };
}

const TYPE_WORDS = new Set([
  'Helmet', 'Top', 'Overall', 'Bottom', 'Gloves', 'Shoes', 'Cape', 'Earrings', 'Shield',
]);

/** The tooltip's Type line, from the item's recorded sub:
 *  the weapon type after '·' for weapons, the slot word for
 *  armor. Null when the sub carries no type word. */
function itemTypeLine(entry: ItemEntry): string | null {
  const sub = String(entry.sub ?? '');
  if (sub.includes('·')) return sub.slice(sub.indexOf('·') + 1).trim() || null;
  return TYPE_WORDS.has(sub) ? sub : null;
}

/** Stat-line order for a structured equip record: attacks,
 *  stat bonuses, defences, then the rest — the game's own
 *  reading order (Bruno's tooltip screenshot: INT, then
 *  Weapon Def., then Magic Def.). Percent stats carry %. */
const INC_LINES: Array<[string, string, boolean?]> = [
  ['WAT', 'Weapon Atk'], ['MAD', 'Magic Atk'],
  ['STR', 'STR'], ['DEX', 'DEX'], ['INT', 'INT'], ['LUK', 'LUK'],
  ['MHP', 'HP'], ['MMP', 'MP'],
  ['PDD', 'Weapon Def.'], ['MDD', 'Magic Def.'],
  ['ACC', 'Accuracy'], ['EVA', 'Avoidability'],
  ['Speed', 'Speed'], ['Jump', 'Jump'],
  ['CRT', 'Critical Rate', true], ['CRD', 'Critical Damage', true],
  ['Knockback', 'Knockback', true],
];

const signedNum = (v: number) => (v >= 0 ? `+${v}` : `${v}`);

/** The client's attack-speed code in the game's words
 *  (OSMS README: 2-3 Faster, 4-5 Fast, 6 Normal, 7-8 Slow,
 *  9 Slower), formatted like the guide prose: 'Fast (4)'. */
function attackSpeedValue(code: number): string {
  const word = code <= 3 ? 'Faster' : code <= 5 ? 'Fast'
    : code === 6 ? 'Normal' : code <= 8 ? 'Slow' : 'Slower';
  return `${word} (${code})`;
}

/** The tooltip from the item's structured OSMS record
 *  (v1.0.6): the full client stats, including the defence
 *  lines the guide prose abbreviates away. */
function equipRecordTooltip(
  entry: ItemEntry, rec: EquipStatRecord, notes: string[],
): ItemTooltip {
  const lines: TooltipLine[] = [];
  const inc = rec.inc ?? {};
  for (const [key, label, pct] of INC_LINES) {
    const v = inc[key];
    if (v == null || v === 0) continue;
    lines.push({ label, value: pct ? `${signedNum(v)}%` : signedNum(v) });
  }
  if (rec.attackSpeed != null) {
    lines.push({ label: 'Attack Speed', value: attackSpeedValue(rec.attackSpeed) });
  }
  const reqStats = STAT_REQ_ORDER
    .filter(s => rec.reqStats?.[s] != null)
    .map(s => ({ stat: s, value: rec.reqStats![s] }));
  if (rec.reqStats?.POP != null) reqStats.push({ stat: 'POP', value: rec.reqStats.POP });
  return {
    classLabel: itemClassLabel(entry),
    reqLevel: rec.reqLevel ?? null,
    reqStats,
    type: rec.type || null,
    lines,
    slots: rec.slots ?? null,
    notes,
  };
}

/** The structured tooltip for the selected item. Field
 *  source, in order: the item's OSMS client record when one
 *  was matched (v1.0.6 — it states the full stats); else the
 *  guide prose record the single-line rendering prefers (the
 *  selected build's slot, else the index record), parsed into
 *  fields. The prose record's NOTES ride along on both paths:
 *  its advice is not in the client stats and must not be
 *  lost. Null when neither source yields a field — the
 *  caller then falls back to the single line. */
export function buildItemTooltip(
  entry: ItemEntry | null | undefined, build?: Build | null,
): ItemTooltip | null {
  if (!entry || entry.category !== 'equip') return null;
  const prose = buildSlotStats(build, entry.name)
    ?? (entry.stats || entry.req ? { req: entry.req, stats: entry.stats } : null);
  const proseStats = prose && String(prose.stats ?? '').trim()
    ? parseStatSegments(String(prose.stats ?? '')) : null;
  const proseReq = prose ? parseReqSegments(String(prose.req ?? '')) : null;
  const notes = [...(proseReq?.notes ?? []), ...(proseStats?.notes ?? [])];
  if (entry.equip) {
    const tip = equipRecordTooltip(entry, entry.equip, notes);
    if (tip.lines.length || tip.slots != null || tip.reqLevel != null || tip.reqStats.length) {
      return tip;
    }
  }
  if (!prose || !proseStats) return null;
  // The gate is the STATS string: when it parses into no
  // field (no stat line, no stated slots), the caller falls
  // back to the single-line rendering for the item.
  if (!proseStats.lines.length && proseStats.slots == null) return null;
  return {
    classLabel: itemClassLabel(entry),
    reqLevel: proseReq?.level ?? null,
    reqStats: proseReq?.stats ?? [],
    type: itemTypeLine(entry),
    lines: proseStats.lines,
    slots: proseStats.slots,
    notes,
  };
}

/** Shop routes (Bruno, Jan 1, 2027): the map-by-map sequence
 *  shown under a Shop source in the Item Finder, in the same
 *  "Town → Map → Map" step style as the Finder's hidden-street
 *  routes (HIDDEN_STREET_ACCESS in guide.ts). There is no map
 *  adjacency graph in the app's data — the existing route
 *  machinery is curated, verified prose chains — so these
 *  sequences are curated the same way and use ONLY names the
 *  app's own Classic data already carries: the Victoria towns
 *  (guide-data map.towns / QUEST_TOWN_MAPS), the buildings the
 *  quest routes name (Henesys Town Hall, Sleepywood Hotel and
 *  its VIP Sauna), and the weapon stores the shop labels
 *  themselves name. Origin convention matches the existing
 *  routes: start at the shop's town. A shop right in town is
 *  a one-step sequence (the town itself); a shop the data
 *  gives no verified chain to gets NO route rather than an
 *  invented one (see shopRoutesForLabel). Keyed by the shop
 *  NPC's normalized name — the same NPC's other labels in the
 *  dataset pin the town when one label omits it (Karl). */
export const SHOP_ROUTES: Record<string, string[]> = {
  'mina': ['Lith Harbor'],
  'natasha': ['Lith Harbor'],
  'silver': ['Lith Harbor'],
  'luna': ['Henesys'],
  'sam': ['Henesys', 'Henesys Weapon Store'],
  'karl': ['Henesys', 'Henesys Weapon Store'],
  'raymond': ['Henesys', 'Henesys Town Hall'],
  'len the fairy': ['Ellinia'],
  'flora': ['Ellinia'],
  'serabi': ['Ellinia', 'Ellinia Weapon Store'],
  'arturo': ['Perion'],
  'harry': ['Perion', 'Perion Weapon Store'],
  'river': ['Perion', 'Perion Weapon Store'],
  'cutthroat manny': ['Kerning City'],
  'don hwang': ['Kerning City'],
  'dr faymus': ['Kerning City'],
  // QUEST_NPC_ROUTES (wetbottom): Sleepywood → Sleepywood
  // Hotel → ride to the VIP Sauna.
  'mr sweatbottom': ['Sleepywood', 'Sleepywood Hotel', 'VIP Sauna'],
  // Bruno-supplied route (Jan 1, 2027, source: henesys.gg):
  // 9 portals from Sleepywood to Ant Tunnel Park.
  '24 hr mobile store': [
    'Sleepywood', 'Ant Tunnel I', 'Ant Tunnel II', 'Ant Tunnel III',
    'Ant Tunnel IV', 'Dark Cave', 'Dangerous Steam',
    'Deep Ant Tunnel I', 'Deep Ant Tunnel II', 'Ant Tunnel Park',
  ],
};

/** The Victoria Island towns the app's data names (guide-data
 *  map.towns): the fallback origin when a shop label names a
 *  town but no NPC in SHOP_ROUTES. */
const SHOP_ROUTE_TOWNS = [
  'Lith Harbor', 'Henesys', 'Ellinia', 'Perion', 'Kerning City',
  'Sleepywood', 'Florina Beach', 'Forgotten Hollow',
];

/** Label text as lowercase word tokens: punctuation is only
 *  a separator here ('Dr. Faymus (Kerning City)' -> dr faymus
 *  kerning city), so NPC keys match on whole words and can
 *  never fire inside another word ('sam' in 'shops'). */
function labelTokens(text: string): string[] {
  return text.toLowerCase().replace(/[^a-z0-9]+/g, ' ').split(' ').filter(Boolean);
}

function tokensContain(haystack: string[], needle: string[]): number {
  outer: for (let i = 0; i + needle.length <= haystack.length; i++) {
    for (let j = 0; j < needle.length; j++) {
      if (haystack[i + j] !== needle[j]) continue outer;
    }
    return i;
  }
  return -1;
}

/** The route sequences for one item source label: one
 *  sequence per shop the label names (a label can name two,
 *  e.g. 'Natasha (Lith Harbor) / Don Hwang (Kerning City)'),
 *  in label order. Empty for non-shop labels and for shops
 *  the app's data gives no verified chain to — the Finder
 *  then shows the shop with no route line. Known no-route
 *  shops in the current data: Pan and Sid (no location
 *  recorded anywhere) and 'Common armor shops' (generic).
 *  The 24 Hr Mobile Store at Ant Tunnel Park route was
 *  supplied by Bruno (Jan 1, 2027, source: henesys.gg). */
export function shopRoutesForLabel(label: string | null | undefined): string[][] {
  const text = String(label ?? '');
  const head = text.split(':', 2)[0].trim().toLowerCase();
  if (head !== 'shop') return [];
  const tokens = labelTokens(text);
  const hits: Array<[number, string[]]> = [];
  // Longest keys first, so 'len the fairy' wins over any
  // shorter key that happens to share its words.
  const keys = Object.keys(SHOP_ROUTES).sort((a, b) => b.split(' ').length - a.split(' ').length);
  for (const key of keys) {
    const at = tokensContain(tokens, key.split(' '));
    if (at >= 0) hits.push([at, SHOP_ROUTES[key]]);
  }
  if (hits.length) {
    hits.sort((a, b) => a[0] - b[0]);
    return hits.map(([, steps]) => [...steps]);
  }
  for (const town of SHOP_ROUTE_TOWNS) {
    if (tokensContain(tokens, labelTokens(town)) >= 0) return [[town]];
  }
  return [];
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
