<script lang="ts">
  // Stats box visual (Python _stat_visual, v0.9.25–v0.9.28,
  // with Bruno's Dec 30, 2026 change note 2): proportion bar
  // for the final milestone with EVERY segment labelled the
  // same way — above the bar, in the segment colour, centred
  // over its own segment on one shared baseline row (Python
  // put wide segments' labels inside the bar in dark text;
  // Bruno asked for INT to match LUK's above-bar coloured
  // treatment, so all labels moved above; the centring rule
  // itself lives in statVisual.ts), "@ Lv N" at the right,
  // then a milestone timeline with dots evenly spaced across
  // the full width, value labels on alternating rows above
  // and "Lv N" below. Every number is parsed from the build's
  // own stat_plan text (parseStatPlan). Builds whose plan
  // states its stats WITHOUT levels (a held base range, a
  // total-stat target, a fixed value) render the standing
  // visual instead: one scale bar per stat, the held range as
  // a band, the target as a tick, the fixed value as a fill
  // (v1.0.4; Assassin Low-DEX, STR-less Crossbowman). Only a
  // plan with no stat numbers at all (Beginner) falls back to
  // the plan text. Rendered as one SVG that fills the card
  // width and redraws on resize.
  import { parseStatPlan, STAT_NAMES, type StandingFact, type StatName } from './guide';
  import { barSegmentLabels } from './statVisual';
  import type { Build } from './data';

  let { build }: { build: Build } = $props();

  const parsed = $derived(parseStatPlan(build.stat_plan));
  const points = $derived(parsed.points);
  const order = $derived<StatName[]>([
    ...(parsed.main ? [parsed.main] : []),
    ...STAT_NAMES.filter(n => n !== parsed.main),
  ]);
  const finalPoint = $derived(points.length ? points[points.length - 1] : null);
  const stats = $derived(
    finalPoint
      ? order.filter(n => n in finalPoint[1]).map(n => ({ name: n, value: finalPoint[1][n] as number }))
      : []);
  const total = $derived(stats.reduce((s, x) => s + x.value, 0) || 1);

  const COLOURS = ['var(--accent)', '#7aa2f7', 'var(--green)', 'var(--muted)'];
  const PX = 13; // body text size the layout derives from

  let width = $state(560);
  let wrapEl: HTMLDivElement | undefined = $state();

  $effect(() => {
    if (!wrapEl) return;
    if (typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(() => {
      const w = wrapEl?.clientWidth ?? 0;
      if (w > 40) width = w;
    });
    ro.observe(wrapEl);
    return () => ro.disconnect();
  });

  const measureCtx = typeof document !== 'undefined'
    ? document.createElement('canvas').getContext('2d') : null;
  function measure(text: string, bold = false): number {
    if (!measureCtx) return text.length * 7;
    measureCtx.font = `${bold ? '700 ' : ''}${PX}px sans-serif`;
    return measureCtx.measureText(text).width;
  }

  interface Seg { x: number; w: number; label: string; colour: string }
  const layout = $derived.by(() => {
    const w = width;
    const barW = w - 4;
    const segments: Seg[] = [];
    let x = 2;
    stats.forEach((s, i) => {
      let sw = Math.max(6, (barW * s.value) / total);
      if (i === stats.length - 1) sw = w - 2 - x;
      const label = `${s.name} ${s.value}`;
      segments.push({ x, w: sw, label, colour: COLOURS[i % COLOURS.length] });
      x += sw;
    });
    // Every segment label sits above the bar in its colour
    // (change note 2), centred over its own segment on ONE
    // shared baseline row (statVisual.ts; Dec 30, 2026
    // follow-up — the old alternating rows + edge clamping
    // made INT read as centred and LUK as right-aligned).
    const overflow = segments;
    const overRowH = PX + 16;
    const overRows = overflow.length ? 1 : 0;
    const barY = 2 + overRows * overRowH;
    const barH = PX + 6;
    const atY = barY + barH + Math.floor(PX / 2) + 4;
    const rowA = atY + PX + 8;
    const rowB = rowA + PX + 5;
    const lineY = rowB + PX + 5;
    const lvY = lineY + Math.floor(PX / 2) + 6;
    const height = lvY + Math.floor(PX / 2) + 4;
    const pad = 16;
    const n = points.length;
    const dots = points.map(([level, values], i) => {
      const cx = n === 1 ? w / 2 : pad + (i * (w - 2 * pad)) / (n - 1);
      const label = order.filter(nm => nm in values).map(nm => `${nm} ${values[nm]}`).join(' · ');
      const half = measure(label) / 2;
      const lx = Math.min(Math.max(cx, half + 2), w - half - 2);
      const lvText = `Lv ${level}`;
      const lvHalf = measure(lvText, true) / 2;
      const lvx = Math.min(Math.max(cx, lvHalf + 2), w - lvHalf - 2);
      return { cx, label, lx, labelY: i % 2 === 0 ? rowB : rowA, lvText, lvx };
    });
    const overflowLabels = barSegmentLabels(overflow, 2 + overRowH / 2);
    return { segments, overflowLabels, barY, barH, atY, lineY, lvY, height, dots, pad };
  });

  // ---- standing facts (no levels stated): one scale bar per
  // stat on a shared scale, so a held range and a total target
  // for the same stat sit on the same bar.
  const standing = $derived(parsed.standing);
  const standingRows = $derived.by(() => {
    const byStat = new Map<StatName, StandingFact[]>();
    for (const f of standing) {
      const list = byStat.get(f.stat) ?? [];
      list.push(f);
      byStat.set(f.stat, list);
    }
    return order
      .filter(n => byStat.has(n))
      .map((n, i) => ({ name: n, facts: byStat.get(n) as StandingFact[], colour: COLOURS[i % COLOURS.length] }));
  });
  const standingMax = $derived(
    Math.max(1, ...standing.map(f => f.value ?? f.range?.[1] ?? 0)));
  const mainCaption = $derived(
    parsed.main && !standingRows.some(r => r.name === parsed.main)
      ? `${parsed.main} main` : null);

  function factText(f: StandingFact): string {
    if (f.kind === 'fixed') return `${f.value}`;
    if (f.kind === 'hold') return `base ~${f.range?.[0]}–${f.range?.[1]}`;
    return `total ${f.value}${f.note ? ` (${f.note})` : ''}`;
  }

  const standingLayout = $derived.by(() => {
    const w = width;
    const barW = w - 4;
    const labelH = PX + 8;
    const barH = PX + 6;
    const rowH = labelH + barH + 12;
    const rows = standingRows.map((r, ri) => {
      const y0 = 2 + ri * rowH;
      const marks = r.facts.map(f => {
        if (f.kind === 'hold') {
          const [lo, hi] = f.range as [number, number];
          return { kind: 'band' as const, x: 2 + (barW * lo) / standingMax, w: (barW * (hi - lo)) / standingMax };
        }
        if (f.kind === 'target') {
          return { kind: 'tick' as const, x: 2 + (barW * (f.value as number)) / standingMax, w: 0 };
        }
        return { kind: 'fill' as const, x: 2, w: (barW * (f.value as number)) / standingMax };
      });
      return {
        ...r, marks,
        label: `${r.name} ${r.facts.map(factText).join(' · ')}`,
        labelY: y0 + PX / 2 + 2,
        barY: y0 + labelH,
      };
    });
    return { rows, barW, barH, height: 2 + rows.length * rowH };
  });
</script>

{#if points.length}
  <div class="statvisual" bind:this={wrapEl}>
    <svg width="100%" height={layout.height} viewBox="0 0 {width} {layout.height}" role="img"
      aria-label="Stat plan at level {finalPoint?.[0]}">
      {#each layout.overflowLabels as o}
        <text x={o.x} y={o.y} text-anchor="middle" dominant-baseline="central"
          fill={o.colour} font-size={PX} font-weight="700">{o.label}</text>
      {/each}
      {#each layout.segments as seg}
        <rect x={seg.x} y={layout.barY} width={seg.w} height={layout.barH} fill={seg.colour} />
      {/each}
      <text x={width - 2} y={layout.atY} text-anchor="end" fill="var(--muted)"
        font-size={PX}>@ Lv {finalPoint?.[0]}</text>
      <line x1={layout.pad} x2={width - layout.pad} y1={layout.lineY} y2={layout.lineY}
        stroke="var(--edge)" stroke-width="2" />
      {#each layout.dots as d}
        <text x={d.lx} y={d.labelY} text-anchor="middle" dominant-baseline="central"
          fill="var(--muted)" font-size={PX}>{d.label}</text>
        <circle cx={d.cx} cy={layout.lineY} r="3" fill="var(--accent)" />
        <text x={d.lvx} y={layout.lvY} text-anchor="middle" dominant-baseline="central"
          fill="var(--text)" font-size={PX} font-weight="700">{d.lvText}</text>
      {/each}
    </svg>
  </div>
{:else if standingRows.length}
  <div class="statvisual" bind:this={wrapEl}>
    <svg width="100%" height={standingLayout.height} viewBox="0 0 {width} {standingLayout.height}"
      role="img" aria-label="Stat plan">
      {#each standingLayout.rows as row}
        <text x={2} y={row.labelY} dominant-baseline="central"
          fill={row.colour} font-size={PX} font-weight="700">{row.label}</text>
        <rect x={2} y={row.barY} width={standingLayout.barW} height={standingLayout.barH}
          rx="3" fill="var(--field)" />
        {#each row.marks as mark}
          {#if mark.kind === 'fill'}
            <rect x={mark.x} y={row.barY} width={mark.w} height={standingLayout.barH}
              rx="3" fill={row.colour} />
          {:else if mark.kind === 'band'}
            <rect x={mark.x} y={row.barY} width={mark.w} height={standingLayout.barH}
              fill={row.colour} opacity="0.45" />
          {:else}
            <rect x={mark.x - 1.5} y={row.barY - 2} width={3} height={standingLayout.barH + 4}
              fill="var(--text)" />
          {/if}
        {/each}
      {/each}
    </svg>
    {#if mainCaption}<p class="stattext">{mainCaption}</p>{/if}
  </div>
{:else if build.stat_plan}
  <!-- No stat numbers in this build's plan text at all (it
       states a rule instead: Beginner's only number is total
       AP, not a stat value). Show the plan text itself rather
       than an empty Stats card (v1.0.3 audit). -->
  <p class="stattext">{build.stat_plan}</p>
{/if}

<style>
  .statvisual { width: 100%; }
  .stattext { margin: 0; color: var(--muted); font-size: var(--body); }
  svg { display: block; }
  text { font-family: inherit; }
</style>
