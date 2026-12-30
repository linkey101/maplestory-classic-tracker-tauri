// Virtualized-list maths, mirroring the Python v0.9.29
// _virtual_list engine's contract: a spacer carries the full
// content height, only the visible rows plus a buffer exist as
// DOM nodes, and every row is addressable via scroll-to-index.
// Pure functions only — the Svelte component (VirtualList.svelte)
// is a thin shell over these, so the windowing bounds are unit
// testable without a DOM (tests/finder.test.ts).

/** Prefix offsets for `rows` rows: offsets[r] is the top of row
 *  r, offsets[rows] is the total height. */
export function computeOffsets(rows: number, heightAt: (row: number) => number): number[] {
  const offsets = [0];
  for (let r = 0; r < rows; r++) offsets.push(offsets[r] + Math.max(1, heightAt(r)));
  return offsets;
}

function bisectRight(sorted: number[], x: number): number {
  let lo = 0, hi = sorted.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (sorted[mid] <= x) lo = mid + 1; else hi = mid;
  }
  return lo;
}

function bisectLeft(sorted: number[], x: number): number {
  let lo = 0, hi = sorted.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (sorted[mid] < x) lo = mid + 1; else hi = mid;
  }
  return lo;
}

/** Inclusive [first, last] row window intersecting
 *  [viewTop - bufferPx, viewTop + viewH + bufferPx] — the exact
 *  rule Python's refresh() uses. [0, -1] when there are no rows. */
export function visibleRange(offsets: number[], viewTop: number, viewH: number, bufferPx: number): [number, number] {
  const rows = offsets.length - 1;
  if (rows <= 0) return [0, -1];
  const lo = viewTop - bufferPx;
  const hi = viewTop + viewH + bufferPx;
  const first = Math.max(0, bisectRight(offsets, lo) - 1);
  const last = Math.min(rows - 1, bisectLeft(offsets, hi) - 1);
  return [first, Math.max(first - 1, last)];
}

/** Worst-case live row count for a fixed row height: the bound
 *  the expanded grids are held to (Python: ~24 live tiles for
 *  917 items). */
export function liveRowBound(viewH: number, rowH: number, overscanRows: number): number {
  return Math.ceil(viewH / Math.max(1, rowH)) + 1 + 2 * overscanRows;
}

/** Scroll buffer in px, applied on BOTH sides of the viewport
 *  (change note 5, Dec 30, 2026): the larger of the caller's
 *  overscan rows and one full viewport height. The old rule
 *  (overscan rows only — 1 row = 150 px on the expanded grids)
 *  let a fast fling move the viewport past the rendered window
 *  between frames, showing blank spacer; a viewport of buffer
 *  absorbs any fling up to a viewport per frame. */
export function scrollBufferPx(overscanRows: number, firstRowH: number, viewH: number): number {
  return Math.max(overscanRows * Math.max(1, firstRowH), Math.max(0, viewH));
}

/** Live row bound under the scrollBufferPx rule. */
export function bufferedLiveRowBound(viewH: number, rowH: number, overscanRows: number): number {
  const buffer = scrollBufferPx(overscanRows, rowH, viewH);
  return Math.ceil((viewH + 2 * buffer) / Math.max(1, rowH)) + 1;
}
