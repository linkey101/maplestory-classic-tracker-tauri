<script lang="ts">
  // Hand-rolled fixed-height virtualized list/grid (RESEARCH.md
  // §2, Python v0.9.29 _virtual_list contract): a spacer carries
  // the full content height, only the visible rows plus a buffer
  // exist as DOM nodes, recycled on scroll; every item stays
  // addressable through scrollToIndex.
  //
  // Two modes, matching where Python put each list:
  //  - 'box': the list owns a scroll viewport of a fixed height
  //    (the expanded Item/Monster grids — Python's expand area
  //    was its own independently scrolling area).
  //  - 'flow': the list sits in the guide's own scroll flow and
  //    windows against the nearest .scroll ancestor (Python's
  //    dropper table and drops grids windowed against the guide
  //    canvas the same way).
  // Row heights are data-driven (a constant, or a function of
  // the row index), never DOM-measured, so the windowing maths
  // in virt.ts is the whole story and is unit tested.
  import type { Snippet } from 'svelte';
  import { computeOffsets, scrollBufferPx, visibleRange } from './virt';

  let {
    count,
    cols = 1,
    rowHeight,
    heightsKey = null,
    resetKey = null,
    mode = 'box',
    height = 336,
    overscanRows = 1,
    bare = false,
    row,
    labelledBy = undefined,
    onrange = undefined,
  }: {
    count: number;
    cols?: number;
    rowHeight: number | ((row: number) => number);
    heightsKey?: unknown;
    resetKey?: unknown;
    mode?: 'box' | 'flow';
    height?: number;
    overscanRows?: number;
    bare?: boolean;
    row: Snippet<[number, number, number]>;
    labelledBy?: string;
    /** Rendered ITEM range [first, last], reported whenever it
     *  changes (Dec 30, 2026 follow-up: FinderTab uses it to
     *  keep icon decoding ahead of the scroll position). */
    onrange?: (firstItem: number, lastItem: number) => void;
  } = $props();

  const rows = $derived(Math.ceil(count / Math.max(1, cols)));
  const offsets = $derived.by(() => {
    void heightsKey;
    const heightAt = typeof rowHeight === 'function'
      ? (rowHeight as (row: number) => number)
      : () => rowHeight as number;
    return computeOffsets(rows, heightAt);
  });
  const total = $derived(offsets.length ? offsets[offsets.length - 1] : 0);

  let boxEl = $state<HTMLDivElement>();
  let flowEl = $state<HTMLDivElement>();
  let viewTop = $state(0);
  let viewH = $state(800);

  // Buffer (change note 5, Dec 30, 2026): at least one full
  // viewport of rows beyond each edge, not just overscanRows
  // (scrollBufferPx in virt.ts). With a 1-row buffer a fast
  // fling outran the renderer and showed blank spacer; a
  // viewport of buffer absorbs a viewport-per-frame fling,
  // and the rAF-coalesced scroll handler below commits the
  // new window within the same frame.
  const bufferPx = $derived(scrollBufferPx(
    overscanRows, rows > 0 ? offsets[1] - offsets[0] : 40, viewH));
  const [first, last] = $derived(visibleRange(offsets, viewTop, viewH, bufferPx));
  const rendered = $derived.by(() => {
    const out: number[] = [];
    for (let r = first; r <= last && r < rows; r++) out.push(r);
    return out;
  });

  // Scroll commits are rAF-coalesced (change note 5): a fling
  // fires far more scroll events than frames, and each state
  // write re-renders the row window — coalescing caps that at
  // one window change per frame, taken from the LATEST scroll
  // position, so the rendered window is never a frame behind
  // the scrollbar.
  let scrollRaf = 0;
  function onBoxScroll() {
    if (!boxEl) return;
    if (scrollRaf) return;
    scrollRaf = requestAnimationFrame(() => {
      scrollRaf = 0;
      if (boxEl) { viewTop = boxEl.scrollTop; viewH = boxEl.clientHeight || height; }
    });
  }

  /** Immediate commit (scrollToIndex / refresh): cancel any
   *  pending coalesced update and read the position now. */
  function commitBoxScroll() {
    if (scrollRaf) { cancelAnimationFrame(scrollRaf); scrollRaf = 0; }
    if (boxEl) { viewTop = boxEl.scrollTop; viewH = boxEl.clientHeight || height; }
  }

  function scrollAncestor(): HTMLElement | null {
    return (flowEl?.closest('.scroll') as HTMLElement | null) ?? null;
  }

  /** This list's top edge in the ancestor's content coordinates. */
  function flowTop(ancestor: HTMLElement): number {
    if (!flowEl) return 0;
    const fr = flowEl.getBoundingClientRect();
    const ar = ancestor.getBoundingClientRect();
    return (fr.top - ar.top) + ancestor.scrollTop;
  }

  function measureFlow() {
    const ancestor = scrollAncestor();
    if (!ancestor || !flowEl) { viewTop = 0; viewH = 800; return; }
    viewH = ancestor.clientHeight || 800;
    viewTop = ancestor.scrollTop - flowTop(ancestor);
  }

  $effect(() => {
    if (mode !== 'box' || !boxEl) return;
    viewTop = boxEl.scrollTop;
    viewH = boxEl.clientHeight || height;
  });

  $effect(() => {
    if (mode !== 'flow' || !flowEl) return;
    const ancestor = scrollAncestor();
    measureFlow();
    if (!ancestor) return;
    const onScroll = () => measureFlow();
    ancestor.addEventListener('scroll', onScroll, { passive: true });
    const ro = typeof ResizeObserver !== 'undefined'
      ? new ResizeObserver(() => measureFlow()) : null;
    if (ro) { ro.observe(ancestor); ro.observe(flowEl); }
    return () => {
      ancestor.removeEventListener('scroll', onScroll);
      ro?.disconnect();
    };
  });

  // A new result set re-anchors at the top in box mode (Python:
  // expand rebuilds restart at the top, never mid-scroll into a
  // shorter list). Height-only changes (a "+N spots" toggle in
  // the dropper table) must NOT reset the scroll — they only
  // re-measure.
  $effect(() => {
    void resetKey;
    if (mode === 'box' && boxEl) {
      boxEl.scrollTop = 0;
      viewTop = 0;
      viewH = boxEl.clientHeight || height;
    }
  });
  $effect(() => {
    void count; void heightsKey;
    if (mode === 'flow') measureFlow();
    else if (boxEl) { viewH = boxEl.clientHeight || height; }
  });

  // Report the rendered item range whenever it moves, so the
  // consumer can warm resources (icons) around the scroll
  // position instead of in static display order.
  let lastRangeKey = '';
  $effect(() => {
    if (!onrange || !rows || !count) return;
    const f = first * cols;
    const l = Math.min(count, (last + 1) * cols) - 1;
    const key = `${f}:${l}`;
    if (key === lastRangeKey) return;
    lastRangeKey = key;
    onrange(f, l);
  });

  /** Scroll so item `index` is at the top of the window
   *  (Python scroll_to_index, 6 px lead-in). */
  export function scrollToIndex(index: number): void {
    if (!rows) return;
    const r = Math.max(0, Math.min(Math.floor(index / Math.max(1, cols)), rows - 1));
    const target = Math.max(0, offsets[r] - 6);
    if (mode === 'box' && boxEl) {
      boxEl.scrollTop = target;
      commitBoxScroll();
    } else if (mode === 'flow') {
      const ancestor = scrollAncestor();
      if (ancestor && flowEl) {
        ancestor.scrollTop = flowTop(ancestor) + target;
        measureFlow();
      }
    }
  }

  export function refresh(): void {
    if (mode === 'box') commitBoxScroll(); else measureFlow();
  }
</script>

{#if mode === 'box'}
  <div class={['vbox', bare && 'bare']} style="height:{height}px" bind:this={boxEl}
    onscroll={onBoxScroll} role="list" aria-labelledby={labelledBy}>
    <div class="vspacer" style="height:{total}px">
      {#each rendered as r (r)}
        <div class="vrow" style="transform:translateY({offsets[r]}px);height:{offsets[r + 1] - offsets[r]}px">
          {@render row(r, r * cols, Math.min(count, (r + 1) * cols))}
        </div>
      {/each}
    </div>
  </div>
{:else}
  <div class="vflow" style="height:{total}px" bind:this={flowEl} role="list">
    {#each rendered as r (r)}
      <div class="vrow" style="transform:translateY({offsets[r]}px);height:{offsets[r + 1] - offsets[r]}px">
        {@render row(r, r * cols, Math.min(count, (r + 1) * cols))}
      </div>
    {/each}
  </div>
{/if}

<style>
  .vbox {
    overflow-y: auto; display: block; overscroll-behavior: contain;
    border: 1px solid var(--edge); border-radius: var(--radius-card);
    background: var(--bg);
  }
  .vbox.bare { border: 0; border-radius: 0; background: transparent; }
  .vspacer { position: relative; width: 100%; }
  .vflow { position: relative; width: 100%; }
  .vrow { position: absolute; left: 0; right: 0; top: 0; overflow: hidden; }
</style>
