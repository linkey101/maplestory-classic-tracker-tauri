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
  // own stat_plan text (parseStatPlan); builds with no
  // milestones get no visual. Rendered as one SVG that fills
  // the card width and redraws on resize.
  import { parseStatPlan, STAT_NAMES, type StatName } from './guide';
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
{:else if build.stat_plan}
  <!-- No levelled milestones in this build's plan text (it
       states a rule instead: Beginner, STR-less Crossbowman,
       low-DEX Assassin). Show the plan text itself rather than
       an empty Stats card (v1.0.3 audit). -->
  <p class="stattext">{build.stat_plan}</p>
{/if}

<style>
  .statvisual { width: 100%; }
  .stattext { margin: 0; color: var(--muted); font-size: var(--body); }
  svg { display: block; }
  text { font-family: inherit; }
</style>
