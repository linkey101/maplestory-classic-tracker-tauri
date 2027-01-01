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
  import {
    SessionHistory, chartSeries, dropValue, expNeeded, fmt, fmtDuration,
  } from './core';
  import { loadConfig, loadSessionRows, noteSetupComplete, npcData, session, toggleLive, ui } from './state.svelte';
  import { inTauri, invoke } from './tauri';
  import { setupSummary, type ScanItemView } from './setupSummary';
  import Icon from './Icon.svelte';
  import type { Monster } from './data';

  let { monsters }: { monsters: Monster[] } = $props();

  let monsterName = $state('Green Mushroom');

  const monsterExp = $derived(monsters.find(m => m.name === monsterName)?.exp ?? 0);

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
  const stats = $derived.by(() => { void ui.tick; return session.stats(Date.now(), monsterExp); });
  const req = $derived(session.level ? expNeeded(session.level) : null);
  const pct = $derived(req && session.currentExp !== null ? (session.currentExp / req) * 100 : null);

  const live = $derived(ui.liveSnapshot && (ui.liveOn || ui.liveSnapshot.running) ? ui.liveSnapshot : null);

  // ---- preview values (1.0.6; counting since 1.0.8):
  // before Start, the idle cards show the preview's readings
  // — current EXP (with its read percent and the level's
  // requirement), the To level remainder, and the inventory
  // balance, which rides in the Current EXP card's sub-line
  // labelled "Inventory", exactly where the live card puts
  // it. Since 1.0.8 the preview also COUNTS: EXP gained,
  // mesos picked up, kills and drops accumulate through the
  // same engine a session uses, so these cards move while
  // Bruno farms without pressing Start. The Session clock
  // stays 00:00:00 (preview time is never session time) and
  // preview activity is never saved. An inventory balance is
  // still never presented as pickups: the Mesos card shows
  // the ledger's pickup total as its number, and the balance
  // rides as a separate labelled "Inventory" line — in the
  // Current EXP card's sub-line and, since Jan 1, 2027 at
  // Bruno's word ("I want it to be with the mesos picked up
  // box"), in the Mesos picked up card itself, in both the
  // live and preview branches. The line appears only when a
  // reading exists; nothing is invented when none does.
  const preview = $derived(!live ? ui.preview : null);
  const previewReq = $derived(preview?.level ? expNeeded(preview.level) : null);
  const idleExp = $derived(preview?.exp ?? session.currentExp);
  const idlePct = $derived(preview?.exp != null ? (preview.percent ?? null) : pct);
  const idleReq = $derived(preview?.exp != null ? previewReq : req);
  const idleRemaining = $derived(preview?.exp != null && previewReq !== null
    ? Math.max(0, previewReq - preview.exp) : stats.remaining);
  const idleGained = $derived(preview ? (preview.gained_exp ?? 0) : stats.gained);
  const idleMesos = $derived(preview ? (preview.pickup_mesos ?? 0) : stats.mesos);
  const idleKills = $derived(preview ? (preview.kills ?? 0) : stats.kills);
  const idleKillRate = $derived(preview
    ? (preview.rates15?.kills || preview.rates5?.kills || 0) : stats.killsPerHour);
  const previewDropsValue = $derived.by(() => {
    if (!preview?.drops) return null;
    const items = new Map<string, number>(preview.drops.items);
    const [value, priced, unknown] = dropValue(items, npcData.value);
    return { value, priced, unknown };
  });

  // ---- session chart (Python _draw_main_chart)
  const manualHistory = new SessionHistory();
  let manualSamples = $state<Array<[number, number, number]>>([]);
  $effect(() => {
    void ui.tick;
    if (live) return;
    if (session.startExp === null) {
      if (manualSamples.length) { manualHistory.reset(); manualSamples = []; }
      return;
    }
    const activeS = session.elapsedMs() / 1000;
    const rate = stats.expPerHour15 || stats.expPerHour;
    const mesoRate = stats.mesosPerHour15 || stats.mesosPerHour;
    if (manualHistory.add(activeS, rate, mesoRate)) manualSamples = [...manualHistory.samples];
  });

  const samples = $derived(live ? live.history_samples : manualSamples);
  const chart = $derived.by(() => {
    if (samples.length < 2) return null;
    const ymax = Math.max(...samples.map(s => Math.max(s[1], s[2]))) || 1;
    const toPoints = (pts: Array<[number, number]>) => pts.map(p => `${p[0]},${p[1]}`).join(' ');
    return {
      exp: toPoints(chartSeries(samples, 1, 400, 110, 6, ymax)),
      meso: toPoints(chartSeries(samples, 2, 400, 110, 6, ymax)),
    };
  });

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
  const liveDropsValue = $derived.by(() => {
    if (!live) return null;
    const items = new Map<string, number>(live.drops.items);
    const [value, priced, unknown] = dropValue(items, npcData.value);
    return { value, priced, unknown };
  });

  const manualDropsValue = $derived.by(() => {
    const [value, priced, unknown] = dropValue(session.drops, npcData.value);
    return { value, priced, unknown };
  });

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
  {#if chart}
    <svg viewBox="0 0 400 110" preserveAspectRatio="none" class="chart" aria-label="Session rates chart">
      <polyline points={chart.meso} class="line meso" />
      <polyline points={chart.exp} class="line exp" />
    </svg>
    <div class="muted legend"><span class="sw exp"></span>EXP/hr <span class="sw meso"></span>Mesos/hr</div>
  {:else}
    <div class="muted chart-empty">Grind a few minutes for the session chart</div>
  {/if}
</div>

{#if live}
  <div class="cards">
    <div class="card"><label>Current EXP</label><div class="big">{fmt(live.exp)}</div>
      <div class="muted">{livePct !== null ? `${livePct.toFixed(2)}% of ${fmt(liveReq)}` : ''}
        · Inventory {fmt(live.inventory_mesos)} mesos</div></div>
    <div class="card"><label>EXP gained</label><div class="big">{fmt(live.gained_exp)}
        {#if gainTick('exp')}<span class="tick" class:dim={gainTick('exp')?.dim}>{gainTick('exp')?.text}</span>{/if}</div>
      <div class="muted">{fmt(live.exp_per_hour)} / hr · 5m {fmt(live.rates5.exp)} · 15m {fmt(live.rates15.exp)}</div></div>
    <div class="card"><label>Mesos picked up</label><div class="big">{fmt(live.pickup_mesos)}
        {#if gainTick('meso')}<span class="tick" class:dim={gainTick('meso')?.dim}>{gainTick('meso')?.text}</span>{/if}</div>
      <div class="muted">{fmt(live.meso_per_hour)} / hr · {fmt(live.inventory_mesos_gained)} banked</div>
      {#if live.inventory_mesos != null}<div class="muted">Inventory {fmt(live.inventory_mesos)} mesos</div>{/if}</div>
    <div class="card"><label>Kills</label><div class="big">~{fmt(Math.floor(live.kills))}
        {#if gainTick('kills')}<span class="tick" class:dim={gainTick('kills')?.dim}>{gainTick('kills')?.text}</span>{/if}</div>
      <div class="muted">{live.detection.name
        ? `${live.detection.name}${live.detection.manual ? ' · manual' : ' · detected'}`
        : live.detection.message}</div></div>
    <div class="card wide"><label>To level</label>
      <div class="big">{liveRemaining === null ? '—' : `${fmt(liveRemaining)} EXP`}</div>
      <div class="muted">{liveEta === null ? '' : `~${liveEta.toFixed(1)} hr at rolling rate`}</div>
      <div class="bar"><div class="fill" style="width:{livePct ?? 0}%"></div></div></div>
    <div class="card wide"><label>Drops</label>
      <ul class="drops">
        {#if live.drops.items.length}
          {#each live.drops.items as [n, q] (n)}<li>{n} ×{q}</li>{/each}
        {:else}<li class="muted">None yet</li>{/if}
      </ul>
      {#if liveDropsValue && live.drops.items.length}
        <div class="muted">NPC value ≈ {fmt(liveDropsValue.value)} mesos
          · {liveDropsValue.priced} priced{#if liveDropsValue.unknown} · {liveDropsValue.unknown} unknown{/if}
          {#if live.drops.last_drop} · last: {live.drops.last_drop}{/if}</div>
      {/if}
    </div>
    <div class="card wide"><label>Session time</label>
      <div class="big">{fmtDuration(live.active_seconds * 1000)}</div>
      <div class="muted">{live.map ?? ''}</div></div>
  </div>
{:else}
  <div class="cards">
    <div class="card"><label>Current EXP</label><div class="big">{fmt(idleExp)}</div>
      <div class="muted">{idlePct !== null ? `${idlePct.toFixed(2)}% of ${fmt(idleReq)}` : ''}
        {#if preview?.exp != null && preview?.inventory_mesos != null}
          · Inventory {fmt(preview.inventory_mesos)} mesos{/if}</div></div>
    <div class="card"><label>EXP gained</label><div class="big">{fmt(idleGained)}
        {#if gainTick('exp')}<span class="tick" class:dim={gainTick('exp')?.dim}>{gainTick('exp')?.text}</span>{/if}</div>
      <div class="muted">{#if preview}{fmt(preview.exp_per_hour ?? 0)} / hr · 5m {fmt(preview.rates5?.exp ?? 0)} · 15m {fmt(preview.rates15?.exp ?? 0)}
        {:else}{fmt(stats.expPerHour)} / hr · 5m {fmt(stats.expPerHour5)} · 15m {fmt(stats.expPerHour15)}{/if}</div></div>
    <div class="card"><label>Mesos picked up</label><div class="big">{fmt(idleMesos)}
        {#if gainTick('meso')}<span class="tick" class:dim={gainTick('meso')?.dim}>{gainTick('meso')?.text}</span>{/if}</div>
      <div class="muted">{#if preview}{fmt(preview.meso_per_hour ?? 0)} / hr · {fmt(preview.inventory_mesos_gained ?? 0)} banked
        {:else}{fmt(stats.mesosPerHour)} / hr · 5m {fmt(stats.mesosPerHour5)} · 15m {fmt(stats.mesosPerHour15)}{/if}</div>
      {#if preview?.inventory_mesos != null}<div class="muted">Inventory {fmt(preview.inventory_mesos)} mesos</div>{/if}</div>
    <div class="card"><label>Session</label><div class="big">{fmtDuration(stats.elapsedMs)}</div>
      <div class="muted">{#if preview}~{fmt(Math.floor(idleKills ?? 0))} kills · {fmt(Math.floor(idleKillRate ?? 0))} / hr
        {:else}{stats.kills === null ? 'kills —' : `~${fmt(stats.kills)} kills · ${fmt(stats.killsPerHour)} / hr`}{/if}</div></div>
    <div class="card wide"><label>To level</label>
      <div class="big">{idleRemaining === null ? '—' : `${fmt(idleRemaining)} EXP`}</div>
      <div class="muted">{preview?.exp != null ? '' : (stats.etaHours === null ? '' :
        `~${stats.etaHours.toFixed(1)} hr at current rate${stats.killsToLevel ? ` · ~${fmt(stats.killsToLevel)} kills` : ''}`)}</div>
      <div class="bar"><div class="fill" style="width:{idlePct ?? 0}%"></div></div></div>
    <div class="card wide"><label>Drops</label>
      <ul class="drops">
        {#if preview?.drops?.items.length}
          {#each preview.drops.items as [n, q] (n)}<li>{n} ×{q}</li>{/each}
        {:else if session.drops.size}
          {#each [...session.drops] as [n, q] (n)}<li>{n} ×{q}</li>{/each}
        {:else}<li class="muted">None yet</li>{/if}
      </ul>
      {#if preview?.drops?.items.length && previewDropsValue}
        <div class="muted">NPC value ≈ {fmt(previewDropsValue.value)} mesos
          · {previewDropsValue.priced} priced{#if previewDropsValue.unknown} · {previewDropsValue.unknown} unknown{/if}
          {#if preview.drops.last_drop} · last: {preview.drops.last_drop}{/if}</div>
      {:else if session.drops.size}
        <div class="muted">NPC value ≈ {fmt(manualDropsValue.value)} mesos
          · {manualDropsValue.priced} priced{#if manualDropsValue.unknown} · {manualDropsValue.unknown} unknown{/if}</div>
      {/if}
    </div>
  </div>

{/if}

<style>
  .banner {
    background: var(--accent); color: var(--accent-text); font-weight: 700;
    border-radius: var(--radius-btn); padding: 8px 12px; margin-bottom: var(--gap);
    text-align: center;
  }
  .chart-card { margin-bottom: var(--gap); }
  .chart { width: 100%; height: 110px; display: block; }
  .chart .line { fill: none; stroke-width: 2; }
  .chart .line.exp { stroke: var(--accent); }
  .chart .line.meso { stroke: var(--muted); }
  .chart-empty { padding: 24px 0; text-align: center; }
  .legend { display: flex; gap: 6px; align-items: center; }
  .legend .sw { width: 10px; height: 3px; display: inline-block; }
  .legend .sw.exp { background: var(--accent); }
  .legend .sw.meso { background: var(--muted); }
  .cards { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); gap: var(--gap); }
  .wide { grid-column: 1 / -1; }
  .bar { height: 8px; background: var(--field); border-radius: 4px; margin-top: 10px; overflow: hidden; }
  .bar .fill { height: 100%; background: var(--accent); transition: width .3s; }
  .tick { color: var(--green); font-size: var(--small); margin-left: 6px; }
  .tick.dim { opacity: 0.45; }
  .drops { list-style: none; margin: 6px 0 0; padding: 0; display: flex; flex-wrap: wrap; gap: 6px; }
  .drops li { background: var(--field); border-radius: var(--radius-pill); padding: 3px 10px; font-size: var(--small); }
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
