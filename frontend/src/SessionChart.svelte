<script lang="ts">
  // Session rates chart (EXP/hr + Mesos/hr), canvas-drawn.
  // Replaces the old SVG polyline pair: samples now land on a
  // fixed 3 s cadence from the live snapshot / session stats
  // stream (not only when a 20 s history sample happens to
  // arrive), the series is resampled onto fixed slots over a
  // rolling 15-minute window, drawn as a clamped Catmull-Rom
  // spline with an area fill under EXP/hr, and each new sample
  // glides in over 450 ms of rAF easing (lines + their own
  // scales together) before settling — no perpetual motion.
  // Each series scales to its OWN maximum (Jan 1, 2027: a
  // Mesos/hr spike used to press the EXP/hr line flat under
  // the old shared scale); the legend carries each series'
  // current value in its colour as the scale cue. Display
  // state lives in plain objects and is painted straight to
  // the canvas (the QuestMap rule), so a chart tick never
  // re-renders the tracker column. The rates' meaning is
  // untouched: live rates keep the snapshot's 15m → 5m →
  // session precedence, manual rates the Session stats one.
  import {
    ChartSampler, catmullRomSegments, easeOutCubic, lerpFrame, resampleSeries,
    CHART_ANIM_MS, type ChartFrame,
  } from './chart';
  import { fmt } from './core';
  import { session, ui } from './state.svelte';

  const sampler = new ChartSampler();
  let canvasEl: HTMLCanvasElement | undefined = $state();
  let hasData = $state(false);
  // Legend scale cues: each series' current value (the
  // newest sample), shown in the series colour — with two
  // independent scales this is what makes each line's height
  // readable without axis labels.
  let legendExp = $state(0);
  let legendMeso = $state(0);

  // ---- display state (plain, painted imperatively)
  let disp: ChartFrame | null = null;
  let anim: { from: ChartFrame; to: ChartFrame; start: number } | null = null;
  let raf = 0;
  let cssW = 0;
  const cssH = 110;
  const PAD = 6;
  let colours = { accent: '#ffb454', muted: '#9aa4b2' };

  const live = $derived(ui.liveSnapshot && (ui.liveOn || ui.liveSnapshot.running)
    ? ui.liveSnapshot : null);

  // ---- sampling: the App's 1 s tick is the heartbeat; the
  // sampler itself gates to the 3 s cadence, quiet stretches
  // included (same values re-recorded, rates decay on their
  // own), so the time axis never freezes while a session runs.
  $effect(() => {
    void ui.tick;
    const now = Date.now();
    if (live) {
      const expRate = live.rates15.exp || live.rates5.exp || live.exp_per_hour;
      const mesoRate = live.rates15.meso || live.rates5.meso || live.meso_per_hour;
      const r = sampler.feed('live', live.active_seconds, expRate, mesoRate, now);
      if (r !== 'skipped') retarget(r === 'snapped');
    } else if (session.startExp !== null) {
      const st = session.stats(now);
      const expRate = st.expPerHour15 || st.expPerHour;
      const mesoRate = st.mesosPerHour15 || st.mesosPerHour;
      const r = sampler.feed('manual', session.elapsedMs(now) / 1000, expRate, mesoRate, now);
      if (r !== 'skipped') retarget(r === 'snapped');
    } else if (sampler.source !== null) {
      sampler.reset();
      disp = null; anim = null;
      cancelAnimationFrame(raf);
    }
    const newest = sampler.samples[sampler.samples.length - 1];
    if (newest) { legendExp = newest[1]; legendMeso = newest[2]; }
    hasData = sampler.samples.length >= 2;
  });

  function retarget(snap: boolean) {
    const last = sampler.samples[sampler.samples.length - 1];
    if (!last) return;
    const target = resampleSeries(sampler.samples, last[0]);
    if (snap || !disp) {
      disp = target; anim = null;
      cancelAnimationFrame(raf);
      draw();
      return;
    }
    anim = { from: disp, to: target, start: performance.now() };
    cancelAnimationFrame(raf);
    raf = requestAnimationFrame(stepAnim);
  }

  function stepAnim(now: number) {
    if (!anim) return;
    const p = Math.min(1, (now - anim.start) / CHART_ANIM_MS);
    disp = lerpFrame(anim.from, anim.to, easeOutCubic(p));
    draw();
    if (p < 1) raf = requestAnimationFrame(stepAnim);
    else anim = null;
  }

  // ---- sizing: DPR-aware backing store, redrawn on resize
  // (QuestMap's ResizeObserver pattern, guarded for shells
  // without it). A resize repaints the settled frame as-is;
  // it never starts an animation.
  $effect(() => {
    if (!canvasEl) return;
    const measure = () => {
      const w = canvasEl?.clientWidth ?? 0;
      if (!w) return;
      if (Math.abs(w - cssW) > 0.5) { cssW = w; sizeCanvas(); }
      draw();
    };
    measure();
    if (typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(measure);
    ro.observe(canvasEl);
    return () => ro.disconnect();
  });

  $effect(() => () => cancelAnimationFrame(raf));

  function sizeCanvas() {
    if (!canvasEl || !cssW) return;
    const dpr = Math.min(2, window.devicePixelRatio || 1);
    canvasEl.width = Math.round(cssW * dpr);
    canvasEl.height = Math.round(cssH * dpr);
    const ctx = canvasEl.getContext('2d');
    ctx?.setTransform(dpr, 0, 0, dpr, 0, 0);
    const cs = getComputedStyle(canvasEl);
    colours = {
      accent: cs.getPropertyValue('--accent').trim() || colours.accent,
      muted: cs.getPropertyValue('--muted').trim() || colours.muted,
    };
  }

  function withAlpha(hex: string, alpha: number): string {
    const m = /^#([0-9a-f]{6})$/i.exec(hex.trim());
    if (!m) return hex;
    const n = parseInt(m[1], 16);
    return `rgba(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255}, ${alpha})`;
  }

  function draw() {
    const canvas = canvasEl;
    if (!canvas || !disp || !cssW) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;
    const w = cssW, h = cssH;
    // Per-series mapping: each line is scaled by its OWN
    // maximum, so a spike in one series can never flatten
    // the other against the floor.
    const pts = (vals: number[], max: number) => vals.map((v, i) => [
      PAD + (i / (vals.length - 1)) * (w - 2 * PAD),
      h - PAD - (v / max) * (h - 2 * PAD),
    ] as [number, number]);
    const trace = (points: Array<[number, number]>) => {
      ctx.beginPath();
      ctx.moveTo(points[0][0], points[0][1]);
      for (const s of catmullRomSegments(points)) {
        ctx.bezierCurveTo(s.c1[0], s.c1[1], s.c2[0], s.c2[1], s.to[0], s.to[1]);
      }
    };
    ctx.clearRect(0, 0, w, h);
    ctx.lineJoin = 'round';
    ctx.lineCap = 'round';
    ctx.lineWidth = 2;
    // Mesos first (muted, underneath), then the EXP area
    // fill, then the EXP line on top.
    trace(pts(disp.meso, disp.mesoMax));
    ctx.strokeStyle = colours.muted;
    ctx.stroke();
    const expPts = pts(disp.exp, disp.expMax);
    trace(expPts);
    ctx.lineTo(expPts[expPts.length - 1][0], h - PAD);
    ctx.lineTo(expPts[0][0], h - PAD);
    ctx.closePath();
    const grad = ctx.createLinearGradient(0, 0, 0, h);
    grad.addColorStop(0, withAlpha(colours.accent, 0.28));
    grad.addColorStop(1, withAlpha(colours.accent, 0));
    ctx.fillStyle = grad;
    ctx.fill();
    trace(expPts);
    ctx.strokeStyle = colours.accent;
    ctx.stroke();
  }
</script>

{#if hasData}
  <canvas bind:this={canvasEl} class="chart" aria-label="Session rates chart"></canvas>
  <div class="muted legend"><span class="sw exp"></span>EXP/hr <span class="val exp">{fmt(legendExp)}</span> <span class="sw meso"></span>Mesos/hr <span class="val meso">{fmt(legendMeso)}</span></div>
{:else}
  <div class="muted chart-empty">Grind a few minutes for the session chart</div>
{/if}

<style>
  .chart { width: 100%; height: 110px; display: block; }
  .chart-empty { padding: 24px 0; text-align: center; }
  .legend { display: flex; gap: 6px; align-items: center; }
  .legend .sw { width: 10px; height: 3px; display: inline-block; }
  .legend .sw.exp { background: var(--accent); }
  .legend .sw.meso { background: var(--muted); }
  /* Each series' current value rides in its own colour: the
   * scale cue for the dual-scale chart. */
  .legend .val.exp { color: var(--accent); }
  .legend .val.meso { color: var(--muted); }
</style>
