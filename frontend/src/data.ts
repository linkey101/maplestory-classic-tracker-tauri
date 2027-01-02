// Guide/monster data shapes, as synced from the Python app
// (frontend/public/data/*.json). Python is the source of truth for
// this data until cutover (PLAN.md).

export interface SkillEntry { name: string; points: string; note: string }
export interface SkillBand { levels: string; title: string; body: string; skills?: SkillEntry[] }
export interface GearSource {
  label: string; type?: string; tag?: string;
  mob?: string; location?: string; icon?: string; confidence?: string;
}
export interface GearItem {
  name?: string; icon?: string; req?: string; stats?: string;
  where?: string; empty_note?: string; sources?: GearSource[];
}
export interface GearBand { levels: string; note?: string; slots?: Record<string, GearItem | null> }
export interface Build {
  id: string; name: string; family: string; class: string;
  tagline: string; popularity: string; suits: string;
  stat_plan: string; gear_notes: string; training_notes: string;
  pros: string[]; cons: string[];
  first_job?: SkillBand[]; second_job?: SkillBand[];
  gear_bands?: GearBand[];
}
export interface Quest {
  id: string; name: string; level: number; until?: number;
  npc: string; location: string; objective: string; reward: string;
  next?: string; prereq?: string; classes?: string[];
  // A string tag in the data ('Daily', 'Weekly', 'Repeatable
  // party', or ''), despite the old boolean typing.
  repeatable?: string;
  worthwhile?: boolean;
}
export interface MapPin { x: number; y: number; name: string; dim?: boolean }
export interface GuideData {
  character: string; class: string; default_build: string;
  builds: Build[]; quests: Quest[];
  training?: TrainingBand[];
  map: {
    image: string; region: string; towns?: MapPin[];
    town_maps?: Record<string, { file: string; map_id: number }>;
  };
}
export interface TrainingSpot { name: string; x: number; y: number; accuracy?: string }
export interface TrainingBand {
  levels: string; title: string; body: string; sprite?: string;
  monsters?: Array<{ name: string; icon?: string }>; spots?: TrainingSpot[];
}
export interface DropItem { name: string; category: string; sub?: string; confidence?: string }
export interface MonsterLocation { name: string; x: number; y: number; note?: string; spot?: string; accuracy?: string }
export interface Monster {
  name: string; level: number; exp: number; hp: number; boss?: boolean;
  locations?: MonsterLocation[]; drop_items?: DropItem[]; drops?: unknown;
}

export const assetUrl = (file: string | undefined | null): string =>
  file ? `data/guide-assets/${file}` : '';

export const slug = (n: string): string =>
  n.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '');

export const iconFile = (kind: string, name: string): string => `${kind}-${slug(name)}.png`;

/** The four guide tabs, current Python structure (v0.9.23);
 *  Quests became the Quest Helper in the Tauri line. */
export const GUIDE_TABS = ['Skills', 'Build', 'Quest Helper', 'Finder'] as const;
export type GuideTab = (typeof GUIDE_TABS)[number];

/** Tab icons, from the Python vector set (v0.9.22). */
export const TAB_ICONS: Record<GuideTab, string> = {
  Skills: 'wand',
  Build: 'hammer',
  'Quest Helper': 'scroll',
  Finder: 'search',
};
