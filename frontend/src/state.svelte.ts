// App-wide UI/session state (Svelte runes module store, RESEARCH.md
// §4). Session maths live in core.ts Session (mirrored by Rust
// tracker-core); this module owns the single instance plus UI state
// and config persistence. UI snapshots re-render off `tick`, bumped
// by the 1 s UI timer and by every feed action — the frontend never
// computes rates anywhere else.

import { Session, ShadowCompare, type NpcPrices } from './core';
import type { EquipStatsFile } from './items';
import { normalizeConfig, type TrackerConfig } from './config';
import { inTauri, invoke, listen } from './tauri';
import { liveStatusText } from './setupSummary';
import type { Build, GuideTab } from './data';

const CONFIG_STORAGE_KEY = 'tracker-config';

export const session = new Session();
export const shadow = new ShadowCompare();

export const ui = $state({
  tick: 0,
  guideOpen: false,
  tab: 'Skills' as GuideTab,
  className: '',
  buildId: '',
  shadowOn: false,
  shadowStatus: 'off',
  shadowLast: '',
  liveOn: false,
  liveStatus: 'off',
  liveSnapshot: null as null | LiveSnapshot,
  /** Preview readings (1.0.6): current EXP / inventory mesos
   *  polled after Setup, before Start. Null until the first
   *  preview snapshot lands; previewWanted remembers that a
   *  Setup completed, so preview resumes after a session. */
  preview: null as null | PreviewSnapshot,
  previewWanted: false,
  /** Last config-save failure, shown in the panels instead of
   *  being swallowed (1.0.2 silent-failure audit). */
  persistError: '',
  scanResult: '',
  runtimeProblems: [] as string[],
  runtimeNote: '',
  menuOpen: false,
  panel: null as null | 'settings' | 'setup',
  updateNote: '',
  levelUpAt: 0,
  // Phase 7 updater state (driven by updater.ts; the banner in
  // App.svelte renders from this and nothing else). Statuses:
  // idle | checking | available | uptodate | downloading |
  // ready | error | dismissed.
  update: {
    status: 'idle' as string,
    version: '',
    notes: '',
    percent: 0,
    message: '',
  },
});

/** Phase 5 live reader snapshot, emitted by Rust once per poll. */
export interface LiveSnapshot {
  running: boolean;
  error?: string | null;
  promoted: boolean;
  promoter: {
    looks: number; agreements: number; disagreements: number;
    agreement_rate: number; promoted: boolean; disabled: boolean;
  };
  level?: number | null;
  exp?: number | null;
  percent?: number | null;
  gained_exp: number;
  kills: number;
  pickup_mesos: number;
  /** Latest accepted inventory balance, or null when no
   *  inventory reading has landed yet (never invented). */
  inventory_mesos: number | null;
  inventory_mesos_gained: number;
  exp_per_hour: number;
  meso_per_hour: number;
  active_seconds: number;
  map?: string | null;
  part_status: string;
  bad_exp_warning: boolean;
  level_up: boolean;
  last_exp_raw: string;
  // Phase 6 additions.
  rates5: RatesView;
  rates15: RatesView;
  history_samples: Array<[number, number, number]>;
  drops: DropsView;
  detection: DetectionView;
  recent_gains: Array<{ key: string; text: string; at: number }>;
  session_id: string;
}

/** Preview snapshot (1.0.6; counting since 1.0.8), emitted
 *  by Rust after Setup: the character's current values read
 *  live from the screen, with no session behind them.
 *  `inventory_mesos` is the inventory balance, never a pickup
 *  total. The counting fields mirror LiveSnapshot: while the
 *  preview runs, EXP gained / mesos picked up / kills / drops
 *  accumulate through the same engine machinery a session
 *  uses, so the idle cards move while Bruno farms without
 *  pressing Start. Optional here so older fixtures stay
 *  valid; every real snapshot carries them. */
export interface PreviewSnapshot {
  running: boolean;
  level?: number | null;
  exp?: number | null;
  percent?: number | null;
  inventory_mesos?: number | null;
  gained_exp?: number;
  kills?: number;
  pickup_mesos?: number;
  inventory_mesos_gained?: number;
  exp_per_hour?: number;
  meso_per_hour?: number;
  rates5?: RatesView;
  rates15?: RatesView;
  drops?: DropsView;
  detection?: DetectionView;
  recent_gains?: Array<{ key: string; text: string; at: number }>;
  level_up?: boolean;
  map?: string | null;
  error?: string | null;
}

export interface RatesView { exp: number; meso: number; kills: number }

export interface DropsView {
  items: Array<[string, number]>;
  total_items: number;
  last_drop?: string | null;
}

export interface DetectionView {
  state: string;
  name?: string | null;
  message: string;
  manual: boolean;
}

export const cfg = $state<{ value: TrackerConfig }>({ value: normalizeConfig({}) });

let saveTimer: ReturnType<typeof setTimeout> | null = null;

/** Persist the config through Rust in the app, localStorage in the
 *  web preview (same normalized shape either way). */
export function persistConfig(): void {
  if (saveTimer) clearTimeout(saveTimer);
  saveTimer = setTimeout(() => {
    const snapshot = JSON.parse(JSON.stringify(cfg.value)) as TrackerConfig;
    if (inTauri()) {
      invoke('config_save', { config: snapshot })
        .then(() => { ui.persistError = ''; })
        .catch((e) => { ui.persistError = 'Settings could not be saved: ' + e; });
    } else {
      try {
        localStorage.setItem(CONFIG_STORAGE_KEY, JSON.stringify(snapshot));
        ui.persistError = '';
      } catch {
        ui.persistError = 'Settings could not be saved (storage unavailable)';
      }
    }
  }, 150);
}

export async function loadConfig(): Promise<void> {
  try {
    if (inTauri()) {
      cfg.value = normalizeConfig(await invoke<unknown>('config_load'));
    } else {
      const raw = localStorage.getItem(CONFIG_STORAGE_KEY);
      cfg.value = normalizeConfig(raw ? JSON.parse(raw) : {});
    }
  } catch {
    cfg.value = normalizeConfig({});
  }
  ui.guideOpen = Boolean(cfg.value.settings.guide_open);
  if (typeof cfg.value.settings.guide_build === 'string' && cfg.value.settings.guide_build) {
    pendingBuildId = cfg.value.settings.guide_build;
  }
}

/** Build id restored from config, applied once guide data loads. */
export let pendingBuildId: string | null = null;

export function selectBuild(build: Build | null): void {
  if (!build) return;
  ui.buildId = build.id;
  ui.className = build.family;
  if (cfg.value.settings.guide_build !== build.id) {
    cfg.value.settings.guide_build = build.id;
    persistConfig();
  }
}

export function setGuideOpen(open: boolean): void {
  ui.guideOpen = open;
  if (cfg.value.settings.guide_open !== open) {
    cfg.value.settings.guide_open = open;
    persistConfig();
  }
}

/** Quest check-offs for the current character, from the config file
 *  (settings.quest_done, the Python key). */
export function questDoneSet(character: string): Set<string> {
  return new Set(cfg.value.settings.quest_done[character] ?? []);
}

export function setQuestDone(character: string, id: string, done: boolean): void {
  const current = new Set(cfg.value.settings.quest_done[character] ?? []);
  if (done) current.add(id); else current.delete(id);
  cfg.value.settings.quest_done = {
    ...cfg.value.settings.quest_done,
    [character]: [...current].sort(),
  };
  persistConfig();
}

/** Saved-session rows (sessions-auto.csv shape) for the Finder
 *  Training spot rankings. Phase 6: in the app they come from
 *  the Rust `sessions_load` command (the same CSV the Python
 *  app writes, migrated or live-saved); the web preview can
 *  seed rows via localStorage for development. With no history
 *  Training falls back to labelled estimates, exactly like
 *  Python with an empty sessions file. */
export const sessionData = $state<{ rows: Array<Record<string, string>> }>({ rows: [] });

export async function loadSessionRows(): Promise<void> {
  if (inTauri()) {
    try {
      sessionData.rows = await invoke<Array<Record<string, string>>>('sessions_load');
    } catch { sessionData.rows = []; }
    return;
  }
  try {
    const raw = localStorage.getItem('tracker-session-rows');
    const parsed = raw ? JSON.parse(raw) : [];
    sessionData.rows = Array.isArray(parsed) ? parsed : [];
  } catch {
    sessionData.rows = [];
  }
}

export function sessionRows(): Array<Record<string, string>> {
  if (inTauri()) return sessionData.rows;
  // Web preview seam: read the localStorage seed at call time
  // (the stress harness seeds it after mount).
  try {
    const raw = localStorage.getItem('tracker-session-rows');
    const parsed = raw ? JSON.parse(raw) : [];
    return Array.isArray(parsed) ? parsed : [];
  } catch {
    return [];
  }
}

/** NPC sell prices (data/npc-prices.json), loaded once by App. */
export const npcData = $state<{ value: NpcPrices }>({ value: { prices: {}, aliases: {} } });

/** Enriched equip stats (data/equip-stats.json, OSMS Data
 *  Explorer), loaded once by App like the NPC prices. Null
 *  until loaded (and in shells that predate the file): the
 *  Finder then falls back to the guide records alone. */
export const equipStatsData = $state<{ value: EquipStatsFile | null }>({ value: null });

export function bump(): void { ui.tick++; }

/** Level-up sound: Python beeps 880 Hz for 180 ms (winsound).
 *  WebAudio is the web equivalent; failures stay silent. */
function beepLevelUp(): void {
  try {
    const Ctx = window.AudioContext ?? (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
    if (!Ctx) return;
    const ctx = new Ctx();
    const osc = ctx.createOscillator();
    const gain = ctx.createGain();
    osc.frequency.value = 880;
    gain.gain.setValueAtTime(0.15, ctx.currentTime);
    gain.gain.exponentialRampToValueAtTime(0.001, ctx.currentTime + 0.18);
    osc.connect(gain).connect(ctx.destination);
    osc.start();
    osc.stop(ctx.currentTime + 0.2);
    osc.onended = () => void ctx.close();
  } catch { /* audio unavailable: the banner still shows */ }
}

/** The one live-snapshot handler (Setup registers the Tauri
 *  listener with it): status line, level-up banner + beep.
 *  Since 1.0.2 the reader drives from the first poll, so the
 *  status is a plain "live" (the old "earning promotion" line
 *  described the removed gate; promoter stats remain in the
 *  snapshot for the debug view only). */
export function handleLiveSnapshot(s: LiveSnapshot): void {
  ui.liveSnapshot = s;
  ui.liveStatus = liveStatusText(s);
  if (s.level_up) {
    ui.levelUpAt = Date.now();
    if (cfg.value.settings.level_sound) beepLevelUp();
  }
  bump();
}

// ---- preview readings (1.0.6) ----

export function handlePreviewSnapshot(s: PreviewSnapshot): void {
  ui.preview = s;
  if (s.level_up) {
    ui.levelUpAt = Date.now();
    if (cfg.value.settings.level_sound) beepLevelUp();
  }
  bump();
}

let previewListenerReady = false;

/** Start the preview poller (Rust side). No-op outside the
 *  desktop app or while a session is live — the session
 *  engine owns the screen then. Failures land on the preview
 *  snapshot itself, which the tracker column renders. */
export async function startPreview(): Promise<void> {
  if (!inTauri() || ui.liveOn) return;
  try {
    if (!previewListenerReady) {
      await listen<PreviewSnapshot>('preview-snapshot', handlePreviewSnapshot);
      previewListenerReady = true;
    }
    await invoke<string>('preview_start');
  } catch (e) {
    ui.preview = {
      running: false, level: null, exp: null, percent: null,
      inventory_mesos: null, error: 'preview failed to start: ' + e,
    };
  }
  bump();
}

export async function stopPreview(): Promise<void> {
  ui.preview = null;
  if (!inTauri()) return;
  try { await invoke<string>('preview_stop'); } catch { /* not running */ }
  bump();
}

/** A one-click Setup just completed (either Setup path):
 *  the regions are known, so current values can be read
 *  straight away. Remembered across sessions — when a
 *  session stops, preview resumes on its own. */
export function noteSetupComplete(): void {
  ui.previewWanted = true;
  void startPreview();
}

let liveListenerReady = false;

/** The one live-reader toggle (1.0.2): shared by the main
 *  screen's Start/Pause button and the Setup panel, so both
 *  drive the same state and the snapshot listener registers
 *  exactly once. Every failure lands in ui.liveStatus, which
 *  both places display. */
export async function toggleLive(): Promise<void> {
  if (!inTauri()) {
    ui.liveStatus = 'Live reading needs the desktop app on Windows';
    return;
  }
  try {
    if (!ui.liveOn) {
      // The session engine takes over the screen; the
      // preview stands down (the Rust live_start stops it
      // too, belt and braces).
      await stopPreview();
      if (!liveListenerReady) {
        await listen<LiveSnapshot>('live-snapshot', handleLiveSnapshot);
        liveListenerReady = true;
      }
      ui.liveStatus = await invoke<string>('live_start');
      ui.liveOn = true;
    } else {
      ui.liveStatus = await invoke<string>('live_stop');
      ui.liveOn = false;
      // Back to idle: if a Setup ever completed, current
      // values resume without another Setup click.
      if (ui.previewWanted) void startPreview();
    }
  } catch (e) {
    ui.liveStatus = 'Live error: ' + e;
  }
  bump();
}

export function resetSession(): void {
  session.reset();
  bump();
}
