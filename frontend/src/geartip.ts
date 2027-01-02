// Gear hover tooltip models (Bruno, Jan 1, 2027): hovering a
// piece of gear — in the Build tab (equip slot grid, weapon
// progression row) or the Finder tab (item tiles in both
// grids, drop cells) — shows the detailed stats card the Item
// Finder renders for its selected item. This module is the
// ONE resolution path behind every surface: a gear name is
// resolved to the same item index entry the Finder builds
// (resolveItemEntry: exact normalized match, then the
// Finder's own alias/fuzzy search), and the model is built
// by the same functions the Finder detail uses —
// buildItemTooltip for the structured card, and the
// buildSlotStats / itemStatsLine single line as its fallback,
// in the same preference order. A piece with no stated record
// anywhere gets the basic name/type model only: stats are
// never invented, and the five guide names the OSMS dataset
// does not carry (the headband colour family, Calaf, Doros
// Robe, Moonlight, Starlight) stay on their prose records
// here exactly as they do in the Finder.

import type { Build, GearItem } from './data.ts';
import { normalizeName } from './guide.ts';
import type { GearProgressionEntry } from './guide.ts';
import {
  buildItemTooltip, buildSlotStats, formatItemStats, itemStatsLine,
  resolveItemEntry, type ItemEntry, type ItemTooltip,
} from './items.ts';

/** Hover intent delay: long enough that sweeping the cursor
 *  across a grid never flashes tips, short enough to feel
 *  instant once the cursor settles. */
export const GEAR_TIP_DELAY_MS = 300;

export interface GearTipModel {
  /** Header line: the resolved item's own name. */
  name: string;
  /** The detailed stats card model — the exact object
   *  buildItemTooltip returns for the Finder detail. Null
   *  when no record parses into fields. */
  tooltip: ItemTooltip | null;
  /** The Finder's fallback single line (the selected build's
   *  slot record preferred, else the index record), present
   *  only when tooltip is null. */
  statsLine: string | null;
  /** Name/type line for a piece with no stated stats at
   *  all (e.g. a consumable tile): the entry's category and
   *  sub. Null when a stats rendering exists. */
  basic: string | null;
}

function basicLineForEntry(entry: ItemEntry): string {
  const parts = [entry.category_label];
  if (entry.sub && entry.sub !== entry.category_label) parts.push(entry.sub);
  return parts.join(' · ');
}

/** The model for an index entry — the Finder's own detail
 *  logic, verbatim: the structured tooltip when a record
 *  yields one, else the single stats line, else the basic
 *  name/type line. */
export function gearTipForEntry(
  entry: ItemEntry | null | undefined, build?: Build | null,
): GearTipModel | null {
  if (!entry) return null;
  const tooltip = buildItemTooltip(entry, build);
  const statsLine = tooltip ? null
    : formatItemStats(buildSlotStats(build, entry.name)) ?? itemStatsLine(entry);
  return {
    name: entry.name,
    tooltip,
    statsLine,
    basic: tooltip || statsLine ? null : basicLineForEntry(entry),
  };
}

/** The model for a gear NAME (drop cells, and any surface
 *  that carries only a name): resolve through the Finder
 *  index, exactly like the Monster -> Item navigation does.
 *  `fallbackRec` is a guide slot record ({req, stats}) for
 *  the piece when the caller carries one — its stated line
 *  is the fallback when the index has no entry, so a stated
 *  value is never dropped. Null only for an empty name. */
export function gearTipForName(
  name: string | null | undefined, index: ItemEntry[], build?: Build | null,
  fallbackRec?: { req?: string | null; stats?: string | null } | null,
): GearTipModel | null {
  const clean = String(name ?? '').trim();
  if (!clean) return null;
  const entry = resolveItemEntry(clean, index);
  if (entry) return gearTipForEntry(entry, build);
  return { name: clean, tooltip: null, statsLine: formatItemStats(fallbackRec), basic: null };
}

/** The model for a Build tab slot item. Slot names can name
 *  alternatives ("A / B"): the first part that resolves to a
 *  stated record carries the tip, mirroring how the Build
 *  detail card and buildSlotStats treat the parts. When no
 *  part resolves, the slot's own prose line is the fallback —
 *  the same strings the detail card renders — and only a
 *  slot with nothing stated anywhere gets the basic model. */
export function gearTipForGearItem(
  item: GearItem | null | undefined, index: ItemEntry[], build?: Build | null,
): GearTipModel | null {
  if (!item || !item.name) return null;
  let firstEntry: ItemEntry | null = null;
  for (const rawPart of String(item.name).split(' / ')) {
    const part = rawPart.trim();
    if (!part) continue;
    const entry = resolveItemEntry(part, index);
    if (!entry) continue;
    firstEntry ??= entry;
    const tip = gearTipForEntry(entry, build);
    if (tip && (tip.tooltip || tip.statsLine)) return tip;
  }
  const statsLine = formatItemStats(item);
  if (statsLine) return { name: String(item.name), tooltip: null, statsLine, basic: null };
  if (firstEntry) return gearTipForEntry(firstEntry, build);
  return { name: String(item.name), tooltip: null, statsLine: null, basic: null };
}

/** The model for a weapon-progression cell. Progression
 *  names are often shortened in the build notes ("Titans"
 *  for Steel Titans), so when the name itself does not
 *  resolve to a stated record, mirror parseGearProgression's
 *  own matching against THIS build's band weapons — exact
 *  normalized name, else a unique trailing-phrase or
 *  whole-word candidate — and resolve the full name. The
 *  matched slot item rides along as the prose fallback. */
export function gearTipForProgression(
  entry: GearProgressionEntry | null | undefined, build: Build | null | undefined,
  index: ItemEntry[],
): GearTipModel | null {
  if (!entry || !entry.name) return null;
  const direct = gearTipForName(entry.name, index, build);
  if (direct && (direct.tooltip || direct.statsLine)) return direct;
  const key = normalizeName(entry.name);
  const weapons: GearItem[] = [];
  for (const band of build?.gear_bands ?? []) {
    const w = band.slots?.weapon;
    if (w && w.name) weapons.push(w);
  }
  const exact = weapons.filter(w => normalizeName(w.name) === key);
  const trailing = weapons.filter(w => normalizeName(w.name).endsWith(' ' + key));
  const wholeWord = key.includes(' ') ? []
    : weapons.filter(w => normalizeName(w.name).split(/[^a-z']+/).includes(key));
  const candidates = exact.length ? exact : trailing.length ? trailing : wholeWord;
  if (candidates.length === 1) {
    const tip = gearTipForGearItem(candidates[0], index, build);
    if (tip) return tip;
  }
  return direct;
}

// ---------------------------------------------------------------------------
// Popup placement (pure): beside the anchor, flipped and
// clamped at the window edges so the card never clips.
// ---------------------------------------------------------------------------

export interface TipAnchor { top: number; left: number; width: number; height: number }
export interface TipSize { w: number; h: number }
export interface TipView { w: number; h: number }

/** Place the popup to the RIGHT of the anchor, vertically
 *  centred on it; flip to the LEFT when the right side would
 *  overflow, and clamp both axes inside the view with a small
 *  margin. When neither side fits (a popup wider than the
 *  space on both sides), the clamped right-side position
 *  wins — the card is capped at 300 px wide by the host CSS,
 *  so this only bites in a very narrow window. */
export function placeTip(
  anchor: TipAnchor, size: TipSize, view: TipView, gap = 10, margin = 6,
): { x: number; y: number } {
  let x = anchor.left + anchor.width + gap;
  if (x + size.w > view.w - margin) {
    const leftX = anchor.left - gap - size.w;
    x = leftX >= margin
      ? leftX
      : Math.max(margin, Math.min(x, view.w - margin - size.w));
  }
  let y = anchor.top + anchor.height / 2 - size.h / 2;
  y = Math.max(margin, Math.min(y, Math.max(margin, view.h - margin - size.h)));
  return { x: Math.round(x), y: Math.round(y) };
}
