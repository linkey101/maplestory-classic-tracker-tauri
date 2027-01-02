<script lang="ts">
  // The one gear hover popup (Bruno, Jan 1, 2027): mounted
  // once at the app root, it renders whatever model the
  // shared gearTip action last published, beside the hovered
  // element. Placement is placeTip (geartip.ts) over the
  // measured popup size, so the card flips and clamps at the
  // window edges instead of clipping. The first frame is
  // rendered hidden off-screen while it is measured, then
  // the popup appears already placed — no layout shift, no
  // jump. pointer-events: none throughout: the popup can
  // never steal the hover or block the click underneath.
  import { gearTipState } from './geartip.svelte';
  import { placeTip } from './geartip';
  import ItemStatsCard from './ItemStatsCard.svelte';

  let el = $state<HTMLDivElement | null>(null);
  let pos = $state<{ x: number; y: number } | null>(null);

  $effect(() => {
    const model = gearTipState.model;
    const anchor = gearTipState.anchor;
    if (!model || !anchor || !el) {
      pos = null;
      return;
    }
    pos = placeTip(
      anchor,
      { w: el.offsetWidth, h: el.offsetHeight },
      { w: window.innerWidth, h: window.innerHeight });
  });
</script>

{#if gearTipState.model}
  {@const model = gearTipState.model}
  <div class="geartip" bind:this={el} role="tooltip"
    style="left: {pos ? pos.x : -9999}px; top: {pos ? pos.y : -9999}px; visibility: {pos ? 'visible' : 'hidden'}">
    <p class="gtname">{model.name}</p>
    {#if model.tooltip}
      <ItemStatsCard tooltip={model.tooltip} />
    {:else if model.statsLine}
      <p class="gtline">{model.statsLine}</p>
    {:else if model.basic}
      <p class="gtline gtmuted">{model.basic}</p>
    {/if}
  </div>
{/if}

<style>
  .geartip {
    position: fixed; z-index: 40; pointer-events: none;
    background: var(--card); border: 1px solid var(--edge);
    border-radius: var(--radius-card); padding: 10px 12px;
    width: max-content; max-width: 300px;
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.45);
  }
  .gtname { font-weight: 700; margin: 0 0 4px; }
  .gtline { margin: 0; }
  .gtmuted { color: var(--muted); }
</style>
