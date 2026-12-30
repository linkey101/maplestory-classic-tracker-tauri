<script lang="ts">
  import { ICONS } from './icons';

  // One icon size app-wide (Python v0.9.22 rule): callers pass the
  // standard 18px unless they are the header cluster (20px).
  let { name, size = 18 }: { name: string; size?: number } = $props();
  const icon = $derived(ICONS[name]);
</script>

{#if icon}
  <svg class="icon" width={size} height={size} viewBox={icon.viewBox} aria-hidden="true" focusable="false">
    {#each icon.prims as p}
      {#if p.t === 'line'}
        <line x1={p.pts[0]} y1={p.pts[1]} x2={p.pts[2]} y2={p.pts[3]}
          stroke="currentColor" stroke-width={p.w ?? 2} stroke-linecap="round" />
      {:else if p.t === 'poly'}
        {#if p.fill}
          <polygon points={p.pts.map(q => q.join(',')).join(' ')} fill="currentColor"
            stroke="currentColor" stroke-width={p.w ?? 2} stroke-linejoin="round" />
        {:else}
          <polyline points={p.pts.map(q => q.join(',')).join(' ')} fill="none"
            stroke="currentColor" stroke-width={p.w ?? 2} stroke-linecap="round" stroke-linejoin="round" />
        {/if}
      {:else if p.t === 'circle'}
        <circle cx={p.cx} cy={p.cy} r={p.r} fill={p.fill ? 'currentColor' : 'none'}
          stroke="currentColor" stroke-width={p.w ?? 2} />
      {:else if p.t === 'rect'}
        <rect x={p.x} y={p.y} width={p.w} height={p.h} fill={p.fill ? 'currentColor' : 'none'}
          stroke={p.fill ? 'none' : 'currentColor'} stroke-width={p.sw ?? 2} />
      {/if}
    {/each}
  </svg>
{/if}

<style>
  .icon { flex: none; display: block; }
</style>
