// Pure tracker logic, ported from the Python app (exp_needed_table,
// parse_pickup_line headline shapes, session rates). No DOM, no game
// access. The Rust tracker-core crate mirrors this; keep both in step.
// TypeScript port of the old frontend/core.js (Phase 2); behaviour is
// unchanged and the ported test suite proves it.

export function expNeeded(level: number): number | null {
  if (!Number.isInteger(level) || level < 1 || level > 99) return null;
  if (level <= 5) return Math.floor(level * level / 2 + 15) * level;
  if (level <= 50) { const q = Math.floor(level * level / 3); return (q + 19) * q; }
  let needed = expNeeded(50) as number;
  for (let cur = 51; cur <= level; cur++) needed = Math.floor(needed * (cur >= 90 ? 2.1 : 1.0548));
  return needed;
}

export interface LevelHit { level: number; required: number; ratio: number }

export function levelFromExpPercent(exp: number, percent: number): LevelHit | null {
  if (!(exp > 0) || !(percent > 0 && percent <= 100)) return null;
  const implied = exp * 100 / percent;
  let best: LevelHit | null = null;
  for (let lv = 1; lv <= 99; lv++) {
    const req = expNeeded(lv) as number;
    const ratio = Math.max(implied / req, req / implied);
    if (!best || ratio < best.ratio) best = { level: lv, required: req, ratio };
  }
  return best && best.ratio <= 1.25 ? best : null;
}

export interface Pickup { kind: 'item' | 'meso' | 'exp'; name?: string; qty: number }

// Headline pickup shapes only; the Python parser's OCR-garble fuzzy
// matching stays in Python until the Rust reader lands (see ARCHITECTURE.md).
export function parsePickupLine(line: string): Pickup | null {
  const raw = (line || '').trim();
  if (!raw || raw.includes(':')) return null; // colon = chat, never a pickup
  let m = raw.match(/^(.+?)\s*[x×]\s*(\d{1,3})\s+earned\.?\s*\((Etc|Use|Equip|Quest|Setup)\)/i);
  if (m) return { kind: 'item', name: m[1].trim(), qty: +m[2] };
  m = raw.match(/^(.+?)\s+earned\.?\s*\((Etc|Use|Equip|Quest|Setup)\)/i);
  if (m && !/mesos|exp/i.test(m[1])) return { kind: 'item', name: m[1].trim(), qty: 1 };
  const hasMeso = /mesos/i.test(raw), hasExp = /\bexp\b|experience/i.test(raw);
  if (hasMeso && hasExp) return null;
  m = raw.match(/\(\+([\d,]+)\)/);
  if (!m) return null;
  const amount = +m[1].replace(/,/g, '');
  if (amount >= 10_000_000) return null;
  if (hasMeso) return { kind: 'meso', qty: amount };
  if (hasExp) return { kind: 'exp', qty: amount };
  return null;
}

export interface ReadResult { accepted: boolean; level?: number; reason?: string }

export interface SessionStats {
  elapsedMs: number; gained: number; expPerHour: number;
  mesos: number; mesosPerHour: number;
  kills: number | null; killsPerHour: number | null;
  remaining: number | null; etaHours: number | null; killsToLevel: number | null;
  // Rolling RateWindow rates (Phase 6): last 5 / 15 minutes.
  expPerHour5: number; expPerHour15: number;
  mesosPerHour5: number; mesosPerHour15: number;
}

export class Session {
  running = false;
  activeMs = 0;
  startedAt: number | null = null;
  startExp: number | null = null;
  currentExp: number | null = null;
  level: number | null = null;
  mesos = 0;
  pickupExp = 0;
  drops = new Map<string, number>();
  rateWindow = new RateWindow();

  constructor() { this.reset(); }
  reset(): void {
    this.running = false; this.activeMs = 0; this.startedAt = null;
    this.startExp = null; this.currentExp = null; this.level = null;
    this.mesos = 0; this.pickupExp = 0; this.drops = new Map();
    this.rateWindow.reset();
  }
  start(now = Date.now()): void { if (!this.running) { this.running = true; this.startedAt = now; } }
  pause(now = Date.now()): void {
    if (this.running && this.startedAt !== null) {
      this.activeMs += now - this.startedAt; this.running = false; this.startedAt = null;
    }
  }
  elapsedMs(now = Date.now()): number {
    return this.activeMs + (this.running && this.startedAt !== null ? now - this.startedAt : 0);
  }
  // One validated EXP reading through the same gate the live
  // reader uses. Rejects EXP over the level requirement, like
  // the Python gate.
  readExp(exp: number, percent: number): ReadResult {
    const hit = levelFromExpPercent(exp, percent);
    if (!hit || exp > hit.required) return { accepted: false, reason: 'percent/requirement mismatch' };
    // A decimal-shift misread implies a far-off level; the last proven
    // level vetoes it (Python level-jump guard).
    if (this.level !== null && Math.abs(hit.level - this.level) > 1)
      return { accepted: false, reason: `level jump ${this.level} -> ${hit.level}` };
    if (this.startExp === null) this.startExp = exp;
    // Same-level gains feed the rolling RateWindow; a level-up
    // resets the bar, so its delta is not a plain subtraction
    // (the Rust live engine handles that case exactly).
    if (this.currentExp !== null && hit.level === this.level && exp > this.currentExp)
      this.rateWindow.add(Date.now() / 1000, exp - this.currentExp, 0, 0);
    this.currentExp = exp; this.level = hit.level;
    return { accepted: true, level: hit.level };
  }
  addPickup(ev: Pickup | null): void {
    if (!ev) return;
    if (ev.kind === 'meso') { this.mesos += ev.qty; this.rateWindow.add(Date.now() / 1000, 0, ev.qty, 0); }
    else if (ev.kind === 'exp') this.pickupExp += ev.qty;
    else if (ev.name) this.drops.set(ev.name, (this.drops.get(ev.name) || 0) + ev.qty);
  }
  stats(now = Date.now(), monsterExp = 0): SessionStats {
    const hours = this.elapsedMs(now) / 3_600_000;
    const gained = this.startExp === null || this.currentExp === null
      ? 0 : Math.max(0, this.currentExp - this.startExp);
    const perHour = (v: number) => hours > 0 ? v / hours : 0;
    const required = this.level ? expNeeded(this.level) : null;
    const remaining = required !== null && this.currentExp !== null ? required - this.currentExp : null;
    const expPerHour = perHour(gained);
    const [exp5, meso5] = this.rateWindow.ratesPerHour(now / 1000, 300);
    const [exp15, meso15] = this.rateWindow.ratesPerHour(now / 1000, 900);
    return {
      elapsedMs: this.elapsedMs(now), gained, expPerHour,
      mesos: this.mesos, mesosPerHour: perHour(this.mesos),
      expPerHour5: exp5, expPerHour15: exp15,
      mesosPerHour5: meso5, mesosPerHour15: meso15,
      kills: monsterExp > 0 ? Math.round(gained / monsterExp) : null,
      killsPerHour: monsterExp > 0 ? perHour(gained / monsterExp) : null,
      remaining,
      etaHours: remaining !== null && expPerHour > 0 ? remaining / expPerHour : null,
      killsToLevel: remaining !== null && monsterExp > 0 ? Math.ceil(remaining / monsterExp) : null,
    };
  }
}

// Map box cap (v1.0.3, Bruno: "the maps dont enlargen as the
// screen grows"): a MapView box never exceeds this width, however
// wide the window gets. 720 px is the world map's rendered width
// at the app's default 1180 px window, so the standard-size
// rendering IS the cap; wider windows just centre the box in the
// extra space. Heights derive from the capped width, so the box
// size is identical at every window width above the cap.
export const MAP_MAX_WIDTH = 720;

/** Box height for an image of imgW x imgH in a container of
 *  containerWidth, with the width capped at MAP_MAX_WIDTH. */
export function mapBoxHeight(containerWidth: number, imgW: number, imgH: number): number {
  return Math.round(Math.min(containerWidth, MAP_MAX_WIDTH) * imgH / imgW);
}

// Map pan/zoom transform: scale 0.5..4 for quest maps (v0.9.20 allows
// zooming out to fit), zoom anchored at cursor, pan clamped so the map
// always covers the viewport when zoomed in; at fit scale the map is
// centred. Transform math only — the DOM writer lives in MapView.svelte.
export class MapView {
  scale = 1; x = 0; y = 0;
  minScale = 0.5; maxScale = 4;
  constructor(minScale = 0.5, maxScale = 4) { this.minScale = minScale; this.maxScale = maxScale; }
  reset(): void { this.scale = 1; this.x = 0; this.y = 0; }
  zoomAt(cx: number, cy: number, factor: number, vw: number, vh: number): void {
    const next = Math.min(this.maxScale, Math.max(this.minScale, this.scale * factor));
    const k = next / this.scale;
    this.x = cx - (cx - this.x) * k;
    this.y = cy - (cy - this.y) * k;
    this.scale = next;
    this.clamp(vw, vh);
  }
  pan(dx: number, dy: number, vw: number, vh: number): void {
    this.x += dx; this.y += dy; this.clamp(vw, vh);
  }
  clamp(vw: number, vh: number): void {
    // Below 1x the map is smaller than the viewport: centre it.
    // At/above 1x it must always cover the viewport.
    this.x = this.scale >= 1
      ? Math.min(0, Math.max(vw - vw * this.scale, this.x))
      : (vw - vw * this.scale) / 2;
    this.y = this.scale >= 1
      ? Math.min(0, Math.max(vh - vh * this.scale, this.y))
      : (vh - vh * this.scale) / 2;
  }
  // Pin at fractional map coords -> viewport px.
  pin(fx: number, fy: number, vw: number, vh: number): { x: number; y: number } {
    return { x: this.x + fx * vw * this.scale, y: this.y + fy * vh * this.scale };
  }
}

// Rolling totals for the last 5 and 15 minutes (Python RateWindow,
// Phase 6). Times are seconds. Events older than an hour prune.
export class RateWindow {
  events: Array<[number, number, number, number]> = []; // (t, exp, meso, kills)

  reset(): void { this.events = []; }

  add(now: number, exp = 0, meso = 0, kills = 0): void {
    const clean = (v: number) => (Number.isFinite(v) ? v : 0);
    now = clean(now); exp = clean(exp); meso = clean(meso); kills = clean(kills);
    if (exp || meso || kills) this.events.push([now, exp, meso, kills]);
    this.prune(now);
  }

  private prune(now: number): void {
    while (this.events.length && now - this.events[0][0] > 3600) this.events.shift();
  }

  totals(now: number, windowSeconds: number): [number, number, number] {
    this.prune(now);
    let exp = 0, meso = 0, kills = 0;
    for (const [when, e, m, k] of this.events) {
      if (now - when <= windowSeconds) { exp += e; meso += m; kills += k; }
    }
    return [exp, meso, kills];
  }

  ratesPerHour(now: number, windowSeconds: number): [number, number, number] {
    const [exp, meso, kills] = this.totals(now, windowSeconds);
    // Do not annualise a few seconds of data into a wild rate.
    const span = this.events.length
      ? Math.min(windowSeconds, Math.max(60, now - this.events[0][0]))
      : windowSeconds;
    const per = (v: number) => Math.max(0, span > 0 ? (v * 3600) / span : 0);
    return [per(exp), per(meso), per(kills)];
  }
}

// Rate samples over active time for the session chart (Python
// SessionHistory, Phase 6).
export class SessionHistory {
  samples: Array<[number, number, number]> = []; // (active_s, exp_hr, meso_hr)
  minGap = 20;
  cap = 720;

  reset(): void { this.samples = []; }

  add(activeS: number, expHr: number, mesoHr: number, force = false): boolean {
    const clean = (v: number) => (Number.isFinite(v) ? v : 0);
    activeS = clean(activeS);
    expHr = Math.max(0, clean(expHr));
    mesoHr = Math.max(0, clean(mesoHr));
    if (activeS < 30 && !force) return false;
    const last = this.samples[this.samples.length - 1];
    if (last && activeS - last[0] < this.minGap && !force) return false;
    this.samples.push([activeS, expHr, mesoHr]);
    if (this.samples.length > this.cap) this.samples.splice(0, this.samples.length - this.cap);
    return true;
  }
}

// Normalised (x, y) points for one series (Python chart_series);
// [] under 2 samples. `ymax` shares one scale across series.
export function chartSeries(
  samples: Array<readonly number[]>, index: number,
  width: number, height: number, pad = 6, ymax?: number | null,
): Array<[number, number]> {
  const clean = (samples || []).filter(s => s.length > index && Number.isFinite(s[0]));
  if (clean.length < 2) return [];
  const xs = clean.map(s => (Number.isFinite(s[0]) ? s[0] : 0));
  const ys = clean.map(s => Math.max(0, Number.isFinite(s[index]) ? s[index] : 0));
  const x0 = Math.min(...xs), x1 = Math.max(...xs);
  let y1 = ymax && Number.isFinite(ymax) ? ymax : (Math.max(...ys) || 1);
  y1 = y1 || 1;
  const span = (x1 - x0) || 1;
  return clean.map((_, i) => [
    pad + ((xs[i] - x0) / span) * (width - 2 * pad),
    height - pad - (ys[i] / y1) * (height - 2 * pad),
  ] as [number, number]);
}

// NPC sell value of a drop counter (Python drop_value, Phase 6).
// Returns [value, pricedCount, unknownCount]; prices come from
// data/npc-prices.json, extracted verbatim from Python.
export interface NpcPrices { prices: Record<string, number>; aliases: Record<string, string> }

export function dropValue(
  items: Map<string, number> | Record<string, number>,
  npc: NpcPrices,
): [number, number, number] {
  let value = 0, priced = 0, unknown = 0;
  const entries = items instanceof Map ? items.entries() : Object.entries(items);
  for (const [name, rawCount] of entries) {
    const count = Number.isFinite(rawCount)
      ? Math.min(1_000_000, Math.max(0, Math.trunc(rawCount))) : 0;
    const price = npc.prices[npc.aliases[name] ?? name];
    if (price === undefined) unknown += count;
    else { value += price * count; priced += count; }
  }
  return [value, priced, unknown];
}

export function fmt(n: number | null | undefined): string {
  return n === null || n === undefined ? '—' : Math.round(n).toLocaleString('en-CA');
}
export function fmtDuration(ms: number): string {
  const s = Math.floor(ms / 1000);
  return [s / 3600, s / 60 % 60, s % 60].map(v => String(Math.floor(v)).padStart(2, '0')).join(':');
}

// Shadow-mode agreement bookkeeping, mirroring Rust ShadowStats.
// The shadow reader never feeds the session; promotion needs
// >= 98% agreement over >= 200 looks.
export interface ShadowExp { exp: number; percent: number }
export interface ShadowReadingLike { exp?: ShadowExp | null; pickups?: Pickup[] }

export class ShadowCompare {
  looks = 0; expAgree = 0; expDisagree = 0; expNoRead = 0;
  pickupAgree = 0; pickupDisagree = 0; pickupNoRead = 0;
  last: ShadowReadingLike | null = null;

  constructor() { this.reset(); }
  reset(): void {
    this.looks = 0; this.expAgree = 0; this.expDisagree = 0; this.expNoRead = 0;
    this.pickupAgree = 0; this.pickupDisagree = 0; this.pickupNoRead = 0;
    this.last = null;
  }
  noteShadow(reading: ShadowReadingLike): void { this.last = reading; }
  compareExp(exp: number, percent: number): string {
    this.looks++;
    const s = this.last?.exp;
    if (!s) { this.expNoRead++; return 'no-read'; }
    if (s.exp === exp && Math.abs(s.percent - percent) <= 0.05) { this.expAgree++; return 'agree'; }
    this.expDisagree++; return 'disagree';
  }
  comparePickup(ev: Pickup): string {
    this.looks++;
    const shadow = this.last?.pickups || [];
    if (!shadow.length) { this.pickupNoRead++; return 'no-read'; }
    const hit = shadow.some(p => p.kind === ev.kind && p.qty === ev.qty &&
      (ev.kind !== 'item' || p.name === ev.name));
    if (hit) { this.pickupAgree++; return 'agree'; }
    this.pickupDisagree++; return 'disagree';
  }
  agreementRate(): number | null {
    const scored = this.expAgree + this.expDisagree + this.pickupAgree + this.pickupDisagree;
    return scored ? (this.expAgree + this.pickupAgree) / scored : null;
  }
  promotionReady(): boolean { return this.looks >= 200 && (this.agreementRate() ?? 0) >= 0.98; }
}
