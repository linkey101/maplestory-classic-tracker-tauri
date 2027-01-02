<script lang="ts">
  // Tracker column: the main controls (Start/Pause +
  // one-click Setup, 1.0.2) at the very top, above the session
  // chart (Bruno, v1.0.3: "top left, just above the session
  // graph"; the buttons centred in v1.0.4 at his word), then
  // the session chart and the session cards. With the live reader running, the cards are
  // fed by the Rust snapshot (validated reads only); before it
  // starts they show the idle session. The old Manual Feed
  // (type-in EXP / pickup lines) was removed in 1.0.2 at
  // Bruno's request: the one-click Setup button replaces it,
  // running Auto scan (region discovery + character/class/
  // level recognition + digit learning) in one click. The
  // Setup panel keeps the deeper diagnostics.
  //
  // Jan 1, 2027 (Bruno's call): the Kills and Drops cards are
  // gone — no monster detector, no monster selector, no drop
  // tracking on the session side. The cards below are what a
  // session still honestly knows: EXP, mesos, rates, to-level
  // and time. (The Finder keeps its drop tables.)
  import {
    expNeeded, fmt, fmtDuration,
  } from './core';
  import SessionChart from './SessionChart.svelte';
  import { loadConfig, loadSessionRows, noteSetupComplete, session, toggleLive, ui } from './state.svelte';
  import { inTauri, invoke } from './tauri';
  import { setupSummary, type ScanItemView } from './setupSummary';
  import Icon from './Icon.svelte';

  // ---- one-click setup (1.0.2, change note I)
  interface ScanResult {
    checklist: string;
    discovered_saved: number;
    items: ScanItemView[];
    identity_applied?: string | null;
  }
  let setupBusy = $state(false);
  let setupMsg = $state('');
  async function runOneClickSetup() {
    if (setupBusy) return;
    if (!inTauri()) { setupMsg = 'Setup needs the desktop app on Windows'; return; }
    setupBusy = true;
    setupMsg = 'Setting up… finding the screen regions and reading your character';
    try {
      const r = await invoke<ScanResult>('auto_scan');
      // The scan writes regions + identity into the config on
      // the Rust side; reload so this side is not stale (and
      // never overwrites the scan's work on the next save).
      await loadConfig();
      await loadSessionRows();
      // Honest per-region verification summary (Dec 31,
      // 2026 rework): the old blanket "N screen regions
      // found" headline declared success while core regions
      // (meso) were missing entirely.
      setupMsg = setupSummary(r.items)
        + (r.identity_applied ? ` · character set to ${r.identity_applied}` : '')
        + '. Counting now; press Start for a timed session.';
      // Preview readings (1.0.6): current EXP and mesos fill
      // in from the screen right away, before Start.
      noteSetupComplete();
    } catch (e) {
      setupMsg = 'Setup failed: ' + e + '. Make sure the game is open and visible, then try again.';
    } finally {
      setupBusy = false;
    }
  }

  // One status line under the controls: the setup message
  // wins while it is fresh; otherwise the live status (the
  // plain 'off' stays hidden so the idle screen stays quiet).
  const controlMsg = $derived(setupMsg || (ui.liveStatus !== 'off' ? ui.liveStatus : ''));
  // ui.tick is read so the derived snapshot refreshes on the 1 s timer.
  const stats = $derived.by(() => { void ui.tick; return session.stats(); });
  const req = $derived(session.level ? expNeeded(session.level) : null);
  const pct = $derived(req && session.currentExp !== null ? (session.currentExp / req) * 100 : null);

  const live = $derived(ui.liveSnapshot && (ui.liveOn || ui.liveSnapshot.running) ? ui.liveSnapshot : null);

  // ---- preview values (1.0.6; counting since 1.0.8):
  // before Start, the idle cards show the preview's readings
  // — current EXP (with its read percent and the level's
  // requirement) and the To level remainder, which since the
  // Jan 1, 2027 merge share one wide card with the level
  // progress bar. Since 1.0.8 the preview also COUNTS: EXP gained and
  // mesos picked up accumulate through the same engine a
  // session uses, so these cards move while Bruno farms
  // without pressing Start. The Session clock
  // stays 00:00:00 (preview time is never session time) and
  // preview activity is never saved. An inventory balance is
  // still never presented as pickups: the Mesos card shows
  // the ledger's pickup total as its number, and the balance
  // rides as a separate labelled "Inventory" line in the
  // Mesos picked up card itself, in both the live and
  // preview branches — and nowhere else (Bruno, Jan 1, 2027:
  // the inventory balance belongs only in the Mesos picked
  // up box; the stray copies in the Current EXP card came
  // out with the EXP / To level merge). The line appears
  // only when a reading exists; nothing is invented when
  // none does.
  const preview = $derived(!live ? ui.preview : null);
  const previewReq = $derived(preview?.level ? expNeeded(preview.level) : null);
  const idleExp = $derived(preview?.exp ?? session.currentExp);
  const idlePct = $derived(preview?.exp != null ? (preview.percent ?? null) : pct);
  const idleReq = $derived(preview?.exp != null ? previewReq : req);
  const idleRemaining = $derived(preview?.exp != null && previewReq !== null
    ? Math.max(0, previewReq - preview.exp) : stats.remaining);
  const idleGained = $derived(preview ? (preview.gained_exp ?? 0) : stats.gained);
  const idleMesos = $derived(preview ? (preview.pickup_mesos ?? 0) : stats.mesos);
  // Rate cards (Bruno, Jan 1, 2027): EXP/hr and Mesos/hr
  // get their own cards — the session rate big, the 5m/15m
  // rates beneath — instead of riding as small subtext on
  // the EXP gained / Mesos picked up cards.
  const idleExpHr = $derived(preview ? (preview.exp_per_hour ?? 0) : stats.expPerHour);
  const idleExpHr5 = $derived(preview ? (preview.rates5?.exp ?? 0) : stats.expPerHour5);
  const idleExpHr15 = $derived(preview ? (preview.rates15?.exp ?? 0) : stats.expPerHour15);
  const idleMesoHr = $derived(preview ? (preview.meso_per_hour ?? 0) : stats.mesosPerHour);
  const idleMesoHr5 = $derived(preview ? (preview.rates5?.meso ?? 0) : stats.mesosPerHour5);
  const idleMesoHr15 = $derived(preview ? (preview.rates15?.meso ?? 0) : stats.mesosPerHour15);

  // ---- session chart: drawn by SessionChart (canvas,
  // fixed-cadence sampling, spline smoothing, glide-in
  // animation). It reads the same live snapshot / session
  // stats stream itself; nothing chart-shaped lives here.

  // ---- level-up banner (3.5 s, Python's banner lifetime)
  const bannerVisible = $derived.by(() => {
    void ui.tick;
    return ui.levelUpAt > 0 && Date.now() - ui.levelUpAt < 3500;
  });

  // ---- recent-gain ticks (dim after ~10 s); the preview
  // carries the same ticks while it counts (1.0.8).
  function gainTick(key: string): { text: string; dim: boolean } | null {
    const gains = live ? live.recent_gains : preview?.recent_gains;
    if (!gains) return null;
    const g = gains.find(r => r.key === key);
    if (!g) return null;
    return { text: g.text, dim: Date.now() / 1000 - g.at > 10 };
  }

  // ---- live view values
  const liveReq = $derived(live?.level ? expNeeded(live.level) : null);
  const livePct = $derived(live && liveReq && live.exp !== null && live.exp !== undefined
    ? (live.exp / liveReq) * 100 : null);
  const liveRemaining = $derived(live && liveReq !== null && live.exp !== null && live.exp !== undefined
    ? Math.max(0, liveReq - live.exp) : null);
  const liveRate = $derived(live ? (live.rates15.exp || live.rates5.exp || live.exp_per_hour) : 0);
  const liveEta = $derived(liveRemaining !== null && liveRate > 0 ? liveRemaining / liveRate : null);

</script>

{#if bannerVisible}
  <div class="banner">Level up!</div>
{/if}

<!-- Main controls (1.0.2, change notes I + J; moved to the
     very top of the column in v1.0.3 at Bruno's word, and
     centred in v1.0.4, superseding the v1.0.3 left alignment
     at his word): exactly one Start/Pause on the main screen,
     beside the one-click Setup button, above the session
     chart so Pause is the first thing in reach. The header's
     old Start button and the Manual Feed are gone. -->
<div class="card controls">
  <div class="row center">
    <button class="btn primary" onclick={() => { setupMsg = ''; void toggleLive(); }}>
      <Icon name={ui.liveOn ? 'pause' : 'play'} size={14} />{ui.liveOn ? 'Pause' : 'Start'}</button>
    <button class="btn" onclick={runOneClickSetup} disabled={setupBusy}>
      <Icon name="scan" size={14} />Setup</button>
  </div>
  {#if controlMsg}<div class="muted">{controlMsg}</div>{/if}
  {#if !live && ui.preview?.error}<div class="muted">{ui.preview.error}</div>
  {:else if !live && ui.preview?.running}<div class="muted">preview · counting</div>{/if}
</div>

<div class="card chart-card">
  <label>Session</label>
  <SessionChart />
</div>

{#if live}
  <div class="cards">
    <!-- Merged Current EXP / To level card (Bruno, Jan 1,
         2027): one wide card — the current EXP value with its
         gain tick, the level progress bar with the remaining
         EXP to the side of it, and the percent (plus the ETA
         when there is one) underneath. -->
    <div class="card wide"><label>Current EXP</label><div class="big">{fmt(live.exp)}
        {#if gainTick('exp')}<span class="tick" class:dim={gainTick('exp')?.dim}>{gainTick('exp')?.text}</span>{/if}</div>
      <div class="barrow"><div class="bar"><div class="fill" style="width:{livePct ?? 0}%"></div></div>
        <div class="remain">{liveRemaining === null ? '—' : `${fmt(liveRemaining)} to level`}</div></div>
      <div class="muted">{livePct !== null ? `${livePct.toFixed(2)}% of ${fmt(liveReq)}` : ''}{liveEta !== null ? ` · ~${liveEta.toFixed(1)} hr at rolling rate` : ''}</div></div>
    <div class="card"><label>EXP gained</label><div class="big">{fmt(live.gained_exp)}
        {#if gainTick('exp')}<span class="tick" class:dim={gainTick('exp')?.dim}>{gainTick('exp')?.text}</span>{/if}</div></div>
    <div class="card"><label>EXP/hr</label><div class="big">{fmt(live.exp_per_hour)}</div>
      <div class="muted">5m {fmt(live.rates5.exp)} · 15m {fmt(live.rates15.exp)}</div></div>
    <div class="card"><label>Mesos picked up</label><div class="big">{fmt(live.pickup_mesos)}
        {#if gainTick('meso')}<span class="tick" class:dim={gainTick('meso')?.dim}>{gainTick('meso')?.text}</span>{/if}</div>
      {#if live.inventory_mesos != null}<div class="muted">Inventory {fmt(live.inventory_mesos)} mesos</div>{/if}</div>
    <div class="card"><label>Mesos/hr</label><div class="big">{fmt(live.meso_per_hour)}</div>
      <div class="muted">5m {fmt(live.rates5.meso)} · 15m {fmt(live.rates15.meso)}</div></div>
    <div class="card wide"><label>Session time</label>
      <div class="big">{fmtDuration(live.active_seconds * 1000)}</div>
      <div class="muted">{live.map ?? ''}</div></div>
  </div>
{:else}
  <div class="cards">
    <!-- Same merged card as the live branch, fed by the
         preview / idle session values. -->
    <div class="card wide"><label>Current EXP</label><div class="big">{fmt(idleExp)}
        {#if gainTick('exp')}<span class="tick" class:dim={gainTick('exp')?.dim}>{gainTick('exp')?.text}</span>{/if}</div>
      <div class="barrow"><div class="bar"><div class="fill" style="width:{idlePct ?? 0}%"></div></div>
        <div class="remain">{idleRemaining === null ? '—' : `${fmt(idleRemaining)} to level`}</div></div>
      <div class="muted">{idlePct !== null ? `${idlePct.toFixed(2)}% of ${fmt(idleReq)}` : ''}{preview?.exp != null ? '' : (stats.etaHours === null ? '' :
        ` · ~${stats.etaHours.toFixed(1)} hr at current rate`)}</div></div>
    <div class="card"><label>EXP gained</label><div class="big">{fmt(idleGained)}
        {#if gainTick('exp')}<span class="tick" class:dim={gainTick('exp')?.dim}>{gainTick('exp')?.text}</span>{/if}</div></div>
    <div class="card"><label>EXP/hr</label><div class="big">{fmt(idleExpHr)}</div>
      <div class="muted">5m {fmt(idleExpHr5)} · 15m {fmt(idleExpHr15)}</div></div>
    <div class="card"><label>Mesos picked up</label><div class="big">{fmt(idleMesos)}
        {#if gainTick('meso')}<span class="tick" class:dim={gainTick('meso')?.dim}>{gainTick('meso')?.text}</span>{/if}</div>
      {#if preview?.inventory_mesos != null}<div class="muted">Inventory {fmt(preview.inventory_mesos)} mesos</div>{/if}</div>
    <div class="card"><label>Mesos/hr</label><div class="big">{fmt(idleMesoHr)}</div>
      <div class="muted">5m {fmt(idleMesoHr5)} · 15m {fmt(idleMesoHr15)}</div></div>
    <div class="card wide"><label>Session</label><div class="big">{fmtDuration(stats.elapsedMs)}</div>
      <div class="muted">{preview?.map ?? ''}</div></div>
  </div>

{/if}

<style>
  .banner {
    background: var(--accent); color: var(--accent-text); font-weight: 700;
    border-radius: var(--radius-btn); padding: 8px 12px; margin-bottom: var(--gap);
    text-align: center;
  }
  .chart-card { margin-bottom: var(--gap); }
  .cards { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); gap: var(--gap); }
  .wide { grid-column: 1 / -1; }
  .bar { height: 8px; background: var(--field); border-radius: 4px; margin-top: 10px; overflow: hidden; }
  .bar .fill { height: 100%; background: var(--accent); transition: width .3s; }
  /* Merged EXP card: the bar takes the row, the remaining
   * EXP sits to its side. */
  .barrow { display: flex; align-items: center; gap: 10px; margin-top: 10px; }
  .barrow .bar { flex: 1; margin-top: 0; }
  .remain { flex: none; color: var(--muted); font-size: var(--small); }
  .tick { color: var(--green); font-size: var(--small); margin-left: 6px; }
  .tick.dim { opacity: 0.45; }
  .controls { margin-bottom: var(--gap); display: grid; gap: 8px; min-width: 0; }
  /* Controls row (change note 1 discipline kept): children
   * may shrink instead of overflowing the 420 px column.
   * Centred since v1.0.4 (Bruno: "please center the buttons
   * start and setup"), superseding the v1.0.3 left alignment. */
  .row { display: flex; gap: 8px; align-items: center; min-width: 0; }
  .row.center { justify-content: center; }
  .row .btn { flex: none; }
  .controls .muted { min-width: 0; overflow-wrap: break-word; }
  .cards > .card { min-width: 0; }
  label.inline { color: var(--muted); font-size: var(--small); flex: none; }
</style>
