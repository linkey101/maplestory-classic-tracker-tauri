// Build frontend/public/data/equip-stats.json: full equip
// stats for the Finder item index, from the OSMS Data
// Explorer public dataset (MapleStory Classic World client
// data, https://osmsdataexplorer.com/data/api/v1/, dataset
// CC BY 4.0; game content (c) Nexon).
//   node scripts/sync-equip-stats.mjs <path-to-osms-items.json>
// Download items.json (and meta.json, read when it sits next
// to it) from the dataset URL above. With no argument and no
// download, an existing bundled equip-stats.json is kept and
// this exits 0 (the shipped-package case, like sync-data.mjs);
// an explicitly given path that does not exist is an error.
//
// Matching rules (deterministic; a name only ever receives
// stats a Classic source states for THAT name):
//  - Finder equip names are recomputed from the bundled
//    monsters.json + guide-data.json exactly as the app's
//    buildItemIndex builds them (drop equips + guide slots).
//  - OSMS Equipment records group by normalized name.
//    1 candidate  -> its record.
//    >1 candidates, identical type/classes/stats -> one
//      record (gender kept only when all copies agree).
//    >1 candidates, same type, same classes, differing stats
//      (gender variants) -> merged record keeping only the
//      fields every copy states identically; gender dropped.
//    >1 candidates, different types -> the Finder entry's own
//      slot type (from its drop/guide subs) picks the record
//      when exactly one candidate matches it; else no record.
//  - No candidate -> no record. Guide shorthand entries that
//    name a colour family ('Black/Green/Yellow Headband',
//    'Doros Robe', 'Starlight', 'Moonlight', 'Calaf') match
//    nothing exactly and stay on their guide prose records.
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const dataDir = join(root, 'frontend', 'public', 'data');
const outPath = join(dataDir, 'equip-stats.json');
const explicit = process.argv[2];

if (!explicit && existsSync(outPath)) {
  console.log(`No OSMS items.json given — keeping bundled ${outPath}.`);
  process.exit(0);
}
if (!explicit || !existsSync(explicit)) {
  console.error('Pass the path to a downloaded OSMS items.json (see header).');
  process.exit(1);
}

const norm = (s) => String(s ?? '').toLowerCase().replace(/[^a-z0-9]+/g, ' ').trim();
const readJson = (p) => JSON.parse(readFileSync(p, 'utf8'));

// ---- Finder equip names + slot subs (buildItemIndex mirror)
const monsters = readJson(join(dataDir, 'monsters.json')).monsters;
const guide = readJson(join(dataDir, 'guide-data.json'));
const finderSubs = new Map(); // display name -> Set<sub>
const addSub = (name, sub) => {
  if (!finderSubs.has(name)) finderSubs.set(name, new Set());
  finderSubs.get(name).add(sub);
};
for (const m of monsters ?? []) {
  for (const it of m.drop_items ?? []) {
    if (it.category === 'equip') addSub(it.name, it.sub ?? '');
  }
}
for (const b of guide.builds ?? []) {
  for (const band of b.gear_bands ?? []) {
    for (const [slotKey, slot] of Object.entries(band.slots ?? {})) {
      if (!slot || typeof slot !== 'object' || !slot.name) continue;
      for (const part of String(slot.name).split(' / ')) {
        const name = part.trim();
        if (name) addSub(name, slotKey === 'weapon' ? 'Weapons' : 'Gear');
      }
    }
  }
}

// ---- OSMS equipment records, grouped by normalized name
const osms = readJson(explicit);
const groups = new Map();
for (const rec of osms) {
  if (rec.category !== 'Equipment') continue;
  const key = norm(rec.name);
  if (!groups.has(key)) groups.set(key, []);
  groups.get(key).push(rec);
}

const STAT_KEYS = [
  'reqLevel', 'reqSTR', 'reqDEX', 'reqINT', 'reqLUK', 'reqPOP',
  'incSTR', 'incDEX', 'incINT', 'incLUK', 'incWAT', 'incMAD',
  'incPDD', 'incMDD', 'incACC', 'incEVA', 'incMHP', 'incMMP',
  'incSpeed', 'incJump', 'incCRT', 'incCRD', 'knockback',
  'tuc', 'attackSpeed',
];
const recType = (rec) => rec.weapon?.type ?? rec.sub_category ?? '';
const sigOf = (rec) => JSON.stringify([
  recType(rec), rec.req_classes ?? null,
  STAT_KEYS.map(k => (rec.stats ?? {})[k] ?? null),
]);

/** One output record from one OSMS record. */
function toRecord(rec, via) {
  const st = rec.stats ?? {};
  const out = { type: recType(rec), classes: rec.req_classes ?? null };
  if (rec.gender) out.gender = rec.gender;
  if (st.reqLevel != null) out.reqLevel = st.reqLevel;
  const reqStats = {};
  for (const s of ['STR', 'DEX', 'INT', 'LUK']) {
    if (st[`req${s}`] != null) reqStats[s] = st[`req${s}`];
  }
  if (st.reqPOP != null) reqStats.POP = st.reqPOP;
  if (Object.keys(reqStats).length) out.reqStats = reqStats;
  const inc = {};
  for (const k of STAT_KEYS) {
    if (k.startsWith('inc') && st[k] != null) inc[k.slice(3)] = st[k];
  }
  if (st.knockback != null) inc.Knockback = st.knockback;
  if (Object.keys(inc).length) out.inc = inc;
  if (st.tuc != null) out.slots = st.tuc;
  if (st.attackSpeed != null) out.attackSpeed = st.attackSpeed;
  if (via) out.via = via;
  return out;
}

/** Merged record for same-type gender variants: only the
 *  fields every copy states identically survive. */
function mergedRecord(cands) {
  const first = cands[0];
  const keep = {};
  for (const k of STAT_KEYS) {
    const vals = new Set(cands.map(c => (c.stats ?? {})[k] ?? null));
    if (vals.size === 1 && !vals.has(null)) keep[k] = [...vals][0];
  }
  return toRecord({ ...first, gender: undefined, stats: keep }, 'merged-variants');
}

const SUBMAP = {
  Hat: 'Helmet', Top: 'Top', Bottom: 'Bottom', Overall: 'Overall',
  Shoes: 'Shoes', Glove: 'Gloves', Earring: 'Earrings',
  Shield: 'Shield', Cape: 'Cape', Weapon: 'Weapons',
};
const subMatches = (finderSub, rec) => {
  const os = SUBMAP[rec.sub_category] ?? rec.sub_category;
  return finderSub.startsWith('Weapons') ? os === 'Weapons' : finderSub === os;
};

const records = {};
const skipped = [];
let direct = 0, merged = 0, disambiguated = 0;
for (const name of [...finderSubs.keys()].sort()) {
  const cands = groups.get(norm(name)) ?? [];
  if (!cands.length) { skipped.push(name); continue; }
  if (cands.length === 1) { records[norm(name)] = toRecord(cands[0]); direct++; continue; }
  if (new Set(cands.map(sigOf)).size === 1) {
    const rec = { ...cands[0] };
    if (new Set(cands.map(c => c.gender ?? null)).size > 1) delete rec.gender;
    records[norm(name)] = toRecord(rec);
    direct++;
    continue;
  }
  const types = new Set(cands.map(c => c.sub_category));
  if (types.size === 1) {
    const classSets = new Set(cands.map(c => JSON.stringify(c.req_classes ?? null)));
    if (classSets.size > 1) { skipped.push(name); continue; }
    records[norm(name)] = mergedRecord(cands);
    merged++;
    continue;
  }
  const hits = cands.filter(c => [...finderSubs.get(name)].some(fs => subMatches(fs, c)));
  if (hits.length === 1) {
    records[norm(name)] = toRecord(hits[0], 'sub-disambiguated');
    disambiguated++;
    continue;
  }
  skipped.push(name);
}

let meta = {};
const metaPath = join(dirname(explicit), 'meta.json');
if (existsSync(metaPath)) {
  try { meta = readJson(metaPath); } catch { meta = {}; }
}
const out = {
  source: 'OSMS Data Explorer',
  source_url: 'https://osmsdataexplorer.com/data/api/v1/items.json',
  dataset: 'MapleStory Classic World client data (WZ), published by OSMS Data Explorer',
  license: 'Dataset CC BY 4.0 (credit: Data from OSMS Data Explorer (https://osmsdataexplorer.com), CC BY 4.0). Game content (c) Nexon, not covered by the dataset license.',
  client_build: meta.client_build ?? null,
  data_updated_at: meta.data_updated_at ?? null,
  generated_at: new Date().toISOString(),
  note: 'Full equip stats per Finder item name, matched by the rules in scripts/sync-equip-stats.mjs. Items with no record here keep their guide prose stats; nothing is estimated.',
  records,
};
writeFileSync(outPath, JSON.stringify(out, null, 1) + '\n');
console.log(
  `equip-stats.json: ${Object.keys(records).length} records `
  + `(${direct} direct, ${merged} merged variants, ${disambiguated} sub-disambiguated), `
  + `${skipped.length} Finder equips unmatched: ${skipped.join(' · ')}`,
);
