<script lang="ts">
  // DOM map with pan/zoom (RESEARCH.md §3): ONE transformed layer,
  // pins are % children of that layer, so pin and image can never
  // drift apart (the Python v0.9.20 rule). The transform lives in a
  // plain MapView object and is written straight to the layer style
  // inside requestAnimationFrame — never through Svelte reactivity,
  // so gestures cost no re-render.
  import { MapView, MAP_MAX_WIDTH } from './core';
  import { assetUrl, type MapPin } from './data';
  import Icon from './Icon.svelte';

  let {
    image,
    pins = [],
    height = 340,
    minScale = 0.5,
    maxScale = 4,
    onpinpick = undefined,
  }: {
    image: string;
    pins?: MapPin[];
    height?: number;
    minScale?: number;
    maxScale?: number;
    onpinpick?: (pin: MapPin) => void;
  } = $props();

  const view = new MapView(0.5, 4);
  view.minScale = minScale;
  view.maxScale = maxScale;
  let wrapEl: HTMLDivElement | undefined = $state();
  let innerEl: HTMLDivElement | undefined = $state();
  let raf = 0;

  function apply() {
    cancelAnimationFrame(raf);
    raf = requestAnimationFrame(() => {
      if (innerEl) innerEl.style.transform = `translate(${view.x}px,${view.y}px) scale(${view.scale})`;
    });
  }
  function dims() {
    const r = wrapEl?.getBoundingClientRect();
    return { w: r?.width ?? 0, h: r?.height ?? 0 };
  }
  function onWheel(e: WheelEvent) {
    // Plain wheel belongs to the surrounding column's scroll
    // (v1.0.3): a map on screen must never swallow the page
    // scroll. Only Ctrl+wheel zooms (which is also what a
    // trackpad pinch sends), and only then is the gesture
    // claimed. Drag pan and double-click reset are unchanged.
    if (!e.ctrlKey) return;
    e.preventDefault();
    const r = wrapEl!.getBoundingClientRect();
    view.zoomAt(e.clientX - r.left, e.clientY - r.top, e.deltaY < 0 ? 1.15 : 1 / 1.15, r.width, r.height);
    apply();
  }
  let drag: [number, number] | null = null;
  function onPointerDown(e: PointerEvent) {
    drag = [e.clientX, e.clientY];
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }
  function onPointerMove(e: PointerEvent) {
    if (!drag) return;
    const { w, h } = dims();
    view.pan(e.clientX - drag[0], e.clientY - drag[1], w, h);
    drag = [e.clientX, e.clientY];
    apply();
  }
  function zoomBtn(factor: number) {
    const { w, h } = dims();
    view.zoomAt(w / 2, h / 2, factor, w, h);
    apply();
  }
  function reset() { view.reset(); apply(); }
</script>

<div class="mapwrap" style="height:{height}px;max-width:{MAP_MAX_WIDTH}px" bind:this={wrapEl}
  onwheel={onWheel} onpointerdown={onPointerDown} onpointermove={onPointerMove}
  onpointerup={() => (drag = null)} ondblclick={reset} role="application"
  aria-label="Map, drag to pan, Ctrl+wheel to zoom">
  <div class="maptools">
    <button class="btn icon-only" onclick={() => zoomBtn(1.3)} aria-label="Zoom in"><Icon name="expand" size={14} /></button>
    <button class="btn icon-only" onclick={() => zoomBtn(1 / 1.3)} aria-label="Zoom out"><Icon name="close" size={12} /></button>
    <button class="btn" onclick={reset}>Reset</button>
  </div>
  <div class="mapinner" bind:this={innerEl}>
    <img class="map" src={assetUrl(image)} alt="" draggable="false" />
    {#each pins as p, i (p.name + '|' + p.x + '|' + p.y + '|' + i)}
      <div class="pin" class:dim={p.dim} style="left:{p.x * 100}%;top:{p.y * 100}%"
        onpointerdown={onpinpick ? (e: PointerEvent) => e.stopPropagation() : undefined}
        onclick={onpinpick ? () => onpinpick(p) : undefined}><span>{p.name}</span></div>
    {/each}
  </div>
</div>

<style>
  .mapwrap {
    position: relative; overflow: hidden; border-radius: var(--radius-card);
    border: 1px solid var(--edge); background: var(--map-bg);
    cursor: grab; touch-action: none;
    /* Capped box (v1.0.3): the max-width rides the inline
     * style (MAP_MAX_WIDTH); the box centres in any extra
     * width instead of growing with the window. */
    margin-inline: auto;
  }
  .mapwrap:active { cursor: grabbing; }
  .mapinner { position: absolute; inset: 0; transform-origin: 0 0; }
  .mapinner img.map {
    width: 100%; height: 100%; object-fit: fill; display: block;
    user-select: none; -webkit-user-drag: none;
  }
  .pin {
    position: absolute; width: 12px; height: 12px; margin: -6px;
    border-radius: 50%; background: var(--accent);
    border: 2px solid var(--accent-text);
    box-shadow: 0 0 0 3px color-mix(in srgb, var(--accent) 35%, transparent);
    animation: pinpulse 1.35s ease-out infinite;
  }
  /* Python Finder map pulse (v0.9.4): expanding rings only. */
  @keyframes pinpulse {
    0% { box-shadow: 0 0 0 2px color-mix(in srgb, var(--accent) 45%, transparent); }
    100% { box-shadow: 0 0 0 12px transparent; }
  }
  /* Dim pins: other training bands' spots (Python draw with
   * dim_spots); clicking one selects that band. */
  .pin.dim {
    background: var(--muted); border-color: var(--bg);
    box-shadow: none; animation: none; opacity: .75; cursor: pointer;
  }
  .pin.dim span { display: none; }
  .pin.dim:hover { opacity: 1; }
  .pin.dim:hover span { display: block; }
  .pin span {
    position: absolute; left: 14px; top: -4px; white-space: nowrap;
    background: color-mix(in srgb, var(--bg) 85%, transparent);
    padding: 2px 7px; border-radius: 6px; font-size: var(--label);
  }
  .maptools { position: absolute; right: 8px; top: 8px; display: flex; gap: 6px; z-index: 2; }
  .maptools .btn { padding: 4px 9px; }
</style>
