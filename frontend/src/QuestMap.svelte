<script lang="ts">
  // Quest town/location map (Python draw_quest_map +
  // resize_quest_map, v0.9.20–v0.9.31). The photo rect and the
  // NPC pin tip both derive from ONE view (questMapView /
  // questMapImageRect / questMapPinPoint in guide.ts), so the
  // pin can never drift off the photo under pan/zoom — the
  // v0.9.20 rule. Box height is the width-driven height at the
  // map's own aspect (questMapBoxHeight), and the fit below
  // preserves that aspect for the Victoria map too — it used
  // to be handed the whole box and squashed into it (Bruno,
  // Jan 1, 2027). View state lives in a plain object and is written
  // straight to element styles inside rAF, never through Svelte
  // reactivity, so gestures cost no re-render.
  import { assetUrl } from './data';
  import {
    cappedQuestMapWidth, questMapBoxHeight, questMapImageRect, questMapPinPoint,
    questMapView, questMapZoomAt, VICTORIA_MAP_H, VICTORIA_MAP_W,
    type QuestMapInfo, type QuestTownPin,
  } from './guide';
  import Icon from './Icon.svelte';

  let {
    info,
    victoriaImage,
    victoriaPins = [],
    selectedQuestId = null,
    onTownPin,
  }: {
    info: QuestMapInfo | null;
    victoriaImage: string;
    victoriaPins?: QuestTownPin[];
    selectedQuestId?: string | null;
    onTownPin?: (index: number) => void;
  } = $props();

  const view = { zoom: 1, panX: 0, panY: 0, drag: null as [number, number] | null };
  let wrapEl: HTMLDivElement | undefined = $state();
  let imgEl: HTMLDivElement | undefined = $state();
  let pinEl: HTMLDivElement | undefined = $state();
  let boxH = $state(220);
  let zoomed = $state(false);
  let raf = 0;

  function fitSize(w: number, h: number): [number, number] {
    // Aspect-preserving fit for EVERY map, the Victoria world
    // map included: it used to get the raw box here and the
    // <img> stretched it to fill (the squashed island Bruno
    // reported, Jan 1, 2027).
    const iw = info ? info.w : VICTORIA_MAP_W;
    const ih = info ? info.h : VICTORIA_MAP_H;
    const scale = Math.min((w - 16) / iw, (h - 16) / ih);
    return [iw * scale, ih * scale];
  }

  // The box width every calculation uses: the element's own
  // width, capped at QUEST_MAP_MAX_WIDTH (v1.0.3) — the CSS
  // max-width already caps the element; this clamp keeps the
  // maths capped even if a future style change forgets it, so
  // the map renders at its standard size at any window width.
  function boxW(): number {
    return cappedQuestMapWidth(wrapEl?.clientWidth || 580);
  }

  function draw() {
    cancelAnimationFrame(raf);
    raf = requestAnimationFrame(() => {
      const w = boxW();
      const h = boxH;
      const [fitW, fitH] = fitSize(w, h);
      const v = questMapView(w, h, fitW, fitH, view.zoom, view.panX, view.panY);
      view.zoom = v.zoom; view.panX = v.pan_x; view.panY = v.pan_y;
      const [rx, ry, rw, rh] = questMapImageRect(v);
      if (imgEl) {
        imgEl.style.left = `${rx}px`;
        imgEl.style.top = `${ry}px`;
        imgEl.style.width = `${rw}px`;
        imgEl.style.height = `${rh}px`;
      }
      if (pinEl && info && info.x !== null && info.y !== null) {
        const [px, py] = questMapPinPoint(v, info.x, info.y);
        pinEl.style.left = `${px}px`;
        pinEl.style.top = `${py}px`;
        pinEl.dataset.pinX = String(px);
        pinEl.dataset.pinY = String(py);
      }
      if (wrapEl) {
        wrapEl.dataset.rect = [rx, ry, rw, rh].map(n => Math.round(n * 100) / 100).join(',');
      }
      zoomed = Math.abs(view.zoom - 1) > 0.001 || Math.abs(view.panX) > 0.5 || Math.abs(view.panY) > 0.5;
    });
  }

  function measure() {
    boxH = questMapBoxHeight(boxW(), info);
    draw();
  }

  function reset() {
    view.zoom = 1; view.panX = 0; view.panY = 0; view.drag = null;
    draw();
  }

  // Selecting a different quest resets the view (Python
  // select_quest) and re-fits the box to the new map's aspect.
  $effect(() => {
    void info?.file;
    view.zoom = 1; view.panX = 0; view.panY = 0; view.drag = null;
    measure();
  });

  // First open + window resizes re-fit the box (Python binds
  // resize_quest_map to the frame Configure event).
  $effect(() => {
    if (!wrapEl) return;
    if (typeof ResizeObserver === 'undefined') { measure(); return; }
    let lastW = 0;
    const ro = new ResizeObserver(() => {
      const w = wrapEl?.clientWidth ?? 0;
      if (w && Math.abs(w - lastW) > 2) { lastW = w; measure(); }
    });
    ro.observe(wrapEl);
    return () => ro.disconnect();
  });

  function onWheel(e: WheelEvent) {
    // Plain wheel scrolls the guide again (v1.0.3); zoom is
    // Ctrl+wheel only, so the map never hijacks the scroll
    // while Bruno reads the quest list. Drag pan and
    // double-click reset are unchanged.
    if (!e.ctrlKey) return;
    e.preventDefault();
    const r = wrapEl!.getBoundingClientRect();
    const w = boxW();
    const [fitW, fitH] = fitSize(w, boxH);
    const factor = e.deltaY < 0 ? 1.2 : 1 / 1.2;
    const [z, px, py] = questMapZoomAt(
      w, boxH, fitW, fitH, view.zoom, view.panX, view.panY,
      e.clientX - r.left, e.clientY - r.top, factor);
    view.zoom = z; view.panX = px; view.panY = py;
    draw();
  }
  function onPointerDown(e: PointerEvent) {
    view.drag = [e.clientX, e.clientY];
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }
  function onPointerMove(e: PointerEvent) {
    if (!view.drag) return;
    view.panX += e.clientX - view.drag[0];
    view.panY += e.clientY - view.drag[1];
    view.drag = [e.clientX, e.clientY];
    draw();
  }
</script>

<div class="questmap" style="height:{boxH}px" bind:this={wrapEl}
  onwheel={onWheel} onpointerdown={onPointerDown} onpointermove={onPointerMove}
  onpointerup={() => (view.drag = null)} ondblclick={reset} role="application"
  aria-label="Quest map, drag to pan, Ctrl+wheel to zoom">
  <div class="mapimg" bind:this={imgEl}>
    <img src={assetUrl(info ? info.file : victoriaImage)} alt="" draggable="false" />
    {#if !info}
      {#each victoriaPins as p, i (p.town)}
        <button class="townpin" class:sel={selectedQuestId !== null && p.quest_ids.includes(selectedQuestId)}
          style="left:{p.x * 100}%;top:{p.y * 100}%"
          onclick={(e) => { e.stopPropagation(); onTownPin?.(i); }}
          onpointerdown={(e) => e.stopPropagation()}>
          <span>{p.name}</span>
        </button>
      {/each}
    {/if}
  </div>
  {#if info && info.x !== null && info.y !== null}
    <div class="npctip" bind:this={pinEl}>
      <div class="pinlabel">{info.npc}</div>
      <svg class="pinmark" width="36" height="48" viewBox="0 0 36 48" aria-hidden="true">
        <path d="M18 47 C10 36 4 28 4 19 A14 14 0 1 1 32 19 C32 28 26 36 18 47 Z"
          fill="var(--red)" stroke="#fff" stroke-width="2" />
        <circle cx="18" cy="18" r="5" fill="#fff" />
      </svg>
    </div>
  {/if}
  {#if zoomed}
    <button class="resetbtn" onclick={reset} onpointerdown={(e) => e.stopPropagation()}>
      <Icon name="refresh" size={12} />Reset
    </button>
  {:else}
    <span class="hint">ctrl + scroll to zoom · drag to pan</span>
  {/if}
</div>

<style>
  .questmap {
    position: relative; overflow: hidden; border-radius: var(--radius-card);
    border: 1px solid var(--edge); background: var(--bg);
    cursor: grab; touch-action: none; width: 100%;
    /* Capped box (v1.0.3): never wider than the standard
     * 700 px rendering (QUEST_MAP_MAX_WIDTH in guide.ts);
     * extra window width just centres the box. */
    max-width: 700px; margin-inline: auto;
  }
  .questmap:active { cursor: grabbing; }
  .mapimg { position: absolute; }
  .mapimg img {
    /* contain, never fill: even if a rect were off, the photo
     * letterboxes instead of stretching. */
    width: 100%; height: 100%; object-fit: contain; display: block;
    user-select: none; -webkit-user-drag: none;
  }
  .npctip { position: absolute; width: 0; height: 0; z-index: 3; }
  /* The SVG's bottom tip sits exactly on the pin point (0,0 of
   * .npctip), the same tip the Python polygon points at. */
  .pinmark { position: absolute; left: -18px; top: -47px; }
  /* The label is anchored by its BOTTOM edge 54 px above the
   * pin point: the pin graphic's top sits at -47 px, so the
   * label always clears it, whatever the label's height
   * (Bruno's Dec 30, 2026 change note 3 — the pin used to
   * cover the giver's name). */
  .pinlabel {
    position: absolute; left: 0; bottom: 54px; transform: translateX(-50%);
    white-space: nowrap; background: #fff3c4; color: #7a1f1a;
    border: 1px solid #e5a83b; border-radius: 6px; padding: 2px 8px;
    font-size: var(--label); font-weight: 700;
  }
  .townpin {
    position: absolute; width: 14px; height: 14px; margin: -7px;
    border-radius: 50%; background: var(--accent); border: 2px solid var(--accent-text);
    cursor: pointer; padding: 0;
  }
  .townpin.sel { background: var(--green); }
  .townpin span {
    position: absolute; left: 16px; top: -5px; white-space: nowrap;
    background: color-mix(in srgb, var(--bg) 85%, transparent);
    color: var(--text); padding: 2px 7px; border-radius: 6px; font-size: var(--label);
  }
  .resetbtn {
    position: absolute; right: 8px; top: 8px; z-index: 4;
    display: inline-flex; align-items: center; gap: 5px;
    background: #fff3c4; color: #7a1f1a; border: 1px solid #e5a83b;
    border-radius: var(--radius-btn); padding: 3px 9px; font-weight: 700; cursor: pointer;
  }
  .hint {
    position: absolute; right: 8px; bottom: 6px; z-index: 4;
    color: var(--muted); font-size: var(--label);
  }
</style>
