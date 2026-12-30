// Hand-owned config file, mirroring the Python app's config keys 1:1
// (RESEARCH.md §4): NOT localStorage, NOT plugin-store. In the Tauri
// app the file is read/written by Rust (config_load / config_save in
// src-tauri/src/config.rs) as `tracker-config.json` in the app data
// dir, so migration from the Python install is a file copy + key
// check. The web preview uses the same normalize/repair rules against
// a localStorage stand-in so behaviour matches.
//
// The shape mirrors Python's normalize_config: a top-level object
// with `fields` (string map), `settings` (typed, defaulted, repaired
// field by field), plus pass-through region/spot maps. Keys for
// features Bruno trimmed from Tauri (goal, potions, hotkeys, compact)
// still round-trip untouched: the file stays Python-compatible, the
// Tauri UI simply never exposes them.

export interface TrackerConfig {
  fields: Record<string, string>;
  settings: Record<string, unknown> & {
    kill_mode: string;
    guide_build: string;
    auto_meso: boolean;
    auto_detect: boolean;
    level_sound: boolean;
    auto_regions: boolean;
    reader_shadow: boolean;
    shadow_promoted: boolean;
    guide_open: boolean;
    always_on_top: boolean;
    update_notifications: boolean;
    quest_done: Record<string, string[]>;
    last_known_level: number;
  };
  regions: Record<string, unknown>;
  regions_relative: Record<string, number[]>;
  discovered_regions_relative: Record<string, number[]>;
  remembered_spots: Record<string, unknown>;
  [key: string]: unknown;
}

const STRING_SETTINGS: Record<string, string> = {
  kill_mode: 'Estimated from monster EXP',
  guide_build: 'il-standard',
  goal_type: 'Off',
  ui_size_mode: 'Default',
  compact_shape: 'Square',
};

const BOOL_SETTINGS: Record<string, boolean> = {
  auto_meso: false,
  auto_detect: true,
  level_sound: false,
  potion_in_net: false,
  auto_regions: true,
  hotkeys: true,
  reader_shadow: true,
  shadow_promoted: false,
  guide_open: false,
  compact: false,
  always_on_top: false,
  update_notifications: true,
};

function isFiniteNumber(v: unknown): v is number {
  return typeof v === 'number' && Number.isFinite(v);
}

function clampFinite(v: unknown, lo: number, hi: number, fallback: number): number {
  return isFiniteNumber(v) ? Math.min(hi, Math.max(lo, v)) : fallback;
}

function cleanPair(v: unknown, lo: number, hi: number, fb: [number, number]): [number, number] | null {
  if (!Array.isArray(v) || v.length !== 2) return null;
  return [Math.trunc(clampFinite(v[0], lo, hi, fb[0])), Math.trunc(clampFinite(v[1], lo, hi, fb[1]))];
}

function cleanRegions(raw: unknown): Record<string, number[]> {
  const out: Record<string, number[]> = {};
  if (raw && typeof raw === 'object' && !Array.isArray(raw)) {
    for (const [key, value] of Object.entries(raw as Record<string, unknown>)) {
      if (Array.isArray(value) && value.length === 4) {
        const frac = value.map(v => clampFinite(v, -1.0, 2.0, NaN));
        if (frac.every(n => n === n)) out[key] = frac;
      }
    }
  }
  return out;
}

/** Python normalize_config, ported: fill defaults, coerce or drop
 *  corrupt fields one by one, never throw. */
export function normalizeConfig(raw: unknown): TrackerConfig {
  const config: Record<string, unknown> =
    raw && typeof raw === 'object' && !Array.isArray(raw) ? { ...(raw as Record<string, unknown>) } : {};

  const fields: Record<string, string> = {};
  const rawFields = config.fields;
  if (rawFields && typeof rawFields === 'object' && !Array.isArray(rawFields)) {
    for (const [k, v] of Object.entries(rawFields as Record<string, unknown>)) {
      if (typeof v === 'string') fields[k] = v;
      else if (isFiniteNumber(v)) fields[k] = String(v);
    }
  }

  const settings: Record<string, unknown> =
    config.settings && typeof config.settings === 'object' && !Array.isArray(config.settings)
      ? { ...(config.settings as Record<string, unknown>) } : {};

  for (const [key, def] of Object.entries(STRING_SETTINGS)) {
    if (key in settings && typeof settings[key] !== 'string') delete settings[key];
    if (!(key in settings)) settings[key] = def;
  }
  for (const [key, def] of Object.entries(BOOL_SETTINGS)) {
    if (key in settings) settings[key] = typeof settings[key] === 'boolean' || typeof settings[key] === 'number' ? Boolean(settings[key]) : false;
    else settings[key] = def;
  }
  const winSize = cleanPair(settings.window_size, 200, 20_000, [360, 860]);
  if (winSize) settings.window_size = winSize; else delete settings.window_size;
  const winPos = cleanPair(settings.window_pos, -20_000, 20_000, [40, 40]);
  if (winPos) settings.window_pos = winPos; else delete settings.window_pos;
  for (const key of ['update_dismissed_version', 'update_notified_version', 'update_etag']) {
    settings[key] = typeof settings[key] === 'string' ? (settings[key] as string).slice(0, 200) : '';
  }
  const questDone: Record<string, string[]> = {};
  const rawDone = settings.quest_done;
  if (rawDone && typeof rawDone === 'object' && !Array.isArray(rawDone)) {
    for (const [char, ids] of Object.entries(rawDone as Record<string, unknown>)) {
      if (Array.isArray(ids)) {
        questDone[char.slice(0, 40)] = [...new Set(ids.filter(i => typeof i === 'string').map(i => (i as string).slice(0, 60)))].sort().slice(0, 500);
      }
    }
  }
  settings.quest_done = questDone;
  const known = settings.last_known_level;
  settings.last_known_level =
    (typeof known === 'number' || typeof known === 'boolean') && !Number.isNaN(Math.trunc(known as number)) &&
    Math.trunc(known as number) >= 1 && Math.trunc(known as number) <= 200
      ? Math.trunc(known as number) : 0;

  return {
    ...config,
    fields,
    settings: settings as TrackerConfig['settings'],
    regions: (config.regions && typeof config.regions === 'object' ? config.regions : {}) as Record<string, unknown>,
    regions_relative: cleanRegions(config.regions_relative),
    discovered_regions_relative: cleanRegions(config.discovered_regions_relative),
    remembered_spots: (config.remembered_spots && typeof config.remembered_spots === 'object'
      ? config.remembered_spots : {}) as Record<string, unknown>,
  };
}

export function defaultConfig(): TrackerConfig {
  return normalizeConfig({});
}
