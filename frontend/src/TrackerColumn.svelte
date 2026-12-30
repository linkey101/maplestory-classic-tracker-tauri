<script lang="ts">
  // Tracker column (Phase 6): session chart at the top, then the
  // session cards. With the live reader running, the cards are
  // fed by the Rust snapshot (validated reads only); otherwise
  // the manual prototype feed drives the mirrored JS Session.
  // Live controls, Auto scan and the debug snapshot live in the
  // Setup panel now; the shadow reader's manual toggle was
  // trimmed (promotion runs inside the live reader).
  import {
    SessionHistory, chartSeries, dropValue, expNeeded, fmt, fmtDuration, parsePickupLine,
  } from './core';
  import { bump, npcData, session, ui } from './state.svelte';
  import { inTauri, invoke } from './tauri';
  import Icon from './Icon.svelte';
  import type { Monster } from './data';

  let { monsters }: { monsters: Monster[] } = $props();

  let expInput = $state('');
  let pctInput = $state('');
  let pickupInput = $state('');
  let monsterName = $state('Green Mushroom');

  const monsterExp = $derived(monsters.find(m => m.name === monsterName)?.exp ?? 0);
  // ui.tick is read so the derived snapshot refreshes on the 1 s timer.
  const stats = $derived.by(() => { void ui.tick; return session.stats(Date.now(), monsterExp); });
  const req = $derived(session.level ? expNeeded(session.level) : null);
  const pct = $derived(req && session.currentExp !== null ? (session.currentExp / req) * 100 : null);

  const live = $derived(ui.liveSnapshot && (ui.liveOn || ui.liveSnapshot.running) ? ui.liveSnapshot : null);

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

  // ---- recent-gain ticks (dim after ~10 s)
  function gainTick(key: string): { text: string; dim: boolean } | null {
    if (!live) return null;
    const g = live.recent_gains.find(r => r.key === key);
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

  interface RustReading { accepted: boolean; level?: number; reason?: string }

  async function readExp() {
    const exp = parseInt(expInput.replace(/,/g, ''), 10);
    const pctVal = parseFloat(pctInput);
    // In Tauri the reading is validated by Rust tracker-core; web
    // preview uses the mirrored JS gate. Same accept/reject rules.
    const r: RustReading = inTauri()
      ? await invoke<RustReading>('validate_reading_cmd', { exp, percent: pctVal })
      : session.readExp(exp, pctVal);
    const prevLevel = session.level;
    if (inTauri() && r.accepted) session.readExp(exp, pctVal);
    // Manual level-ups raise the same banner (the beep itself
    // is wired to the live path in state.svelte.ts).
    if (r.accepted && r.level !== undefined && prevLevel !== null && r.level > prevLevel)
      ui.levelUpAt = Date.now();
    ui.feedMsg = r.accepted ? `Lv ${r.level} reading accepted` : `Rejected: ${r.reason}`;
    bump();
  }

  function addPickup() {
    const ev = parsePickupLine(pickupInput);
    ui.feedMsg = ev ? `${ev.kind} +${ev.qty}` : 'Not a pickup line';
    session.addPickup(ev);
    bump();
  }

</script>

{#if bannerVisible}
  <div class="banner">Level up!</div>
{/if}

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
      <div class="muted">{fmt(live.meso_per_hour)} / hr · {fmt(live.inventory_mesos_gained)} banked</div></div>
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
    <div class="card"><label>Current EXP</label><div class="big">{fmt(session.currentExp)}</div>
      <div class="muted">{pct !== null ? `${pct.toFixed(2)}% of ${fmt(req)}` : ''}</div></div>
    <div class="card"><label>EXP gained</label><div class="big">{fmt(stats.gained)}</div>
      <div class="muted">{fmt(stats.expPerHour)} / hr · 5m {fmt(stats.expPerHour5)} · 15m {fmt(stats.expPerHour15)}</div></div>
    <div class="card"><label>Mesos picked up</label><div class="big">{fmt(stats.mesos)}</div>
      <div class="muted">{fmt(stats.mesosPerHour)} / hr · 5m {fmt(stats.mesosPerHour5)} · 15m {fmt(stats.mesosPerHour15)}</div></div>
    <div class="card"><label>Session</label><div class="big">{fmtDuration(stats.elapsedMs)}</div>
      <div class="muted">{stats.kills === null ? 'kills —' : `~${fmt(stats.kills)} kills · ${fmt(stats.killsPerHour)} / hr`}</div></div>
    <div class="card wide"><label>To level</label>
      <div class="big">{stats.remaining === null ? '—' : `${fmt(stats.remaining)} EXP`}</div>
      <div class="muted">{stats.etaHours === null ? '' :
        `~${stats.etaHours.toFixed(1)} hr at current rate${stats.killsToLevel ? ` · ~${fmt(stats.killsToLevel)} kills` : ''}`}</div>
      <div class="bar"><div class="fill" style="width:{pct ?? 0}%"></div></div></div>
    <div class="card wide"><label>Drops</label>
      <ul class="drops">
        {#if session.drops.size}
          {#each [...session.drops] as [n, q] (n)}<li>{n} ×{q}</li>{/each}
        {:else}<li class="muted">None yet</li>{/if}
      </ul>
      {#if session.drops.size}
        <div class="muted">NPC value ≈ {fmt(manualDropsValue.value)} mesos
          · {manualDropsValue.priced} priced{#if manualDropsValue.unknown} · {manualDropsValue.unknown} unknown{/if}</div>
      {/if}
    </div>
  </div>

  <div class="card feed">
    <label>Manual feed</label>
    <div class="row">
      <input class="grow" bind:value={expInput} inputmode="numeric" placeholder="EXP e.g. 5807" />
      <input class="grow" bind:value={pctInput} inputmode="decimal" placeholder="% e.g. 52.60" />
      <button class="btn" onclick={readExp}><Icon name="scan" size={14} />Read EXP</button>
    </div>
    <div class="row">
      <input class="grow" bind:value={pickupInput} placeholder="Pickup line e.g. You have gained mesos (+24)" />
      <button class="btn" onclick={addPickup}><Icon name="check" size={14} />Add line</button>
    </div>
    <div class="row">
      <label class="inline" for="monsterSelect">Monster</label>
      <select id="monsterSelect" class="grow" bind:value={monsterName} onchange={bump}>
        {#each monsters as m (m.name)}<option>{m.name}</option>{/each}
      </select>
      <span class="muted">{ui.feedMsg}</span>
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
  .feed { margin-top: var(--gap); display: grid; gap: 8px; min-width: 0; }
  /* Feed rows (change note 1 addendum, Dec 30, 2026): every
   * row child may shrink — the two feed inputs share the row
   * via .grow instead of taking their default ~170 px each,
   * which overflowed the 420 px column and clipped the inputs
   * behind a horizontal scrollbar. */
  .row { display: flex; gap: 8px; align-items: center; min-width: 0; }
  .row .grow { flex: 1; min-width: 0; }
  .row .btn { flex: none; }
  .row .muted { min-width: 0; overflow-wrap: break-word; }
  .cards > .card { min-width: 0; }
  label.inline { color: var(--muted); font-size: var(--small); flex: none; }
</style>
