// Item icon atlas (v1.0.3): ONE decoded sprite sheet for the
// whole Item Finder, instead of a per-tile <img> decode on the
// scroll path.
//
// Why (Bruno's field report on v1.0.2, after two earlier
// rounds of preload fixes): the expanded All grid still
// showed tiles without icons while scrolling fast. The
// retained-bitmap cache and scroll-following preload helped
// the SETTLE, but during a fling the virtual list recycles
// rows constantly, and every recycled tile is a fresh <img>
// whose src must go through fetch + decode for that element —
// dozens of decodes per frame landing exactly on the scroll's
// critical path. No preload ordering fixes that; the work
// itself has to leave the scroll path.
//
// The atlas removes it: once the Finder's background preload
// has decoded the icon set (917 item icons, ~631 KiB total),
// the decoded images are drawn ONCE into a single canvas
// sheet (~3.9 MB of bitmap). Tiles then render as a plain
// element whose background is that sheet, positioned on their
// icon's rect: mounting or recycling a tile is a paint-only
// operation — no fetch, no decode, at any scroll speed. A
// tile whose icon is not in the sheet (decode failed, or the
// sheet is still building) keeps the ordinary <img> path.
//
// The sheet is published as a data: URL, NEVER a blob: URL
// (v1.0.5): the app CSP (src-tauri/tauri.conf.json) is
// "img-src 'self' data:" — blob: is not in it, so WebView2
// blocked the blob-backed background-image and every atlas
// tile painted blank in the real app (Bruno's v1.0.4 report:
// expanded Item grid showed names with no icons), while the
// DOM harness — no CSP, and no canvas, so the atlas never
// even built there — showed nothing wrong. data: is allowed
// by the CSP as written; do not "optimize" this back to a
// blob URL without changing the CSP too.
//
// The layout and style maths are pure functions (unit tested,
// and driven by bench/grid-fling.mjs); only buildIconAtlas
// touches the DOM, and it degrades to null anywhere canvas or
// Image is unavailable (tests, the bench, the web preview).

import { retainedHandle, whenIconsSettled } from './iconCache.ts';

export interface AtlasRect { x: number; y: number; w: number; h: number }

export interface AtlasLayout {
  cell: number;
  cols: number;
  rows: number;
  width: number;
  height: number;
  rects: Map<string, AtlasRect>;
}

export interface IconAtlas extends AtlasLayout { url: string }

/** Lay icons out on a square-ish grid of uniform cells (the
 *  largest icon edge), each icon centred in its cell at
 *  native size. Item icons are ~26-32 px sprites, so one cell
 *  size keeps the sheet small and the maths trivial. */
export function layoutAtlas(
  entries: Array<{ url: string; w: number; h: number }>,
): AtlasLayout {
  const usable = entries.filter(e => e.url && e.w > 0 && e.h > 0);
  const cell = Math.max(1, ...usable.map(e => Math.max(e.w, e.h)));
  const cols = Math.max(1, Math.ceil(Math.sqrt(usable.length)));
  const rows = Math.max(1, Math.ceil(usable.length / cols));
  const rects = new Map<string, AtlasRect>();
  usable.forEach((e, i) => {
    const cx = (i % cols) * cell;
    const cy = Math.floor(i / cols) * cell;
    rects.set(e.url, {
      x: cx + (cell - e.w) / 2,
      y: cy + (cell - e.h) / 2,
      w: e.w, h: e.h,
    });
  });
  return { cell, cols, rows, width: cols * cell, height: rows * cell, rects };
}

const px = (v: number) => `${Math.round(v * 100) / 100}px`;

/** Inline style for a tile icon drawn from the sheet: the
 *  sheet is scaled so this icon fits the square `box` exactly
 *  the way object-fit: contain fits the <img> it replaces
 *  (same scale, centred), and positioned so the icon's rect
 *  lands in the box. Null when the icon is not in the sheet —
 *  the caller falls back to <img>. */
export function atlasIconStyle(
  layout: AtlasLayout, sheetUrl: string, iconUrl: string, box: number,
): string | null {
  const r = layout.rects.get(iconUrl);
  if (!r || !sheetUrl) return null;
  const scale = Math.min(box / r.w, box / r.h);
  const bx = box / 2 - (r.x + r.w / 2) * scale;
  const by = box / 2 - (r.y + r.h / 2) * scale;
  return `background-image:url("${sheetUrl}");`
    + `background-size:${px(layout.width * scale)} ${px(layout.height * scale)};`
    + `background-position:${px(bx)} ${px(by)}`;
}

// ---- DOM builder (browser only; null anywhere else) ----

let atlasPromise: Promise<IconAtlas | null> | null = null;
let atlasNow: IconAtlas | null = null;

/** The built sheet, once ensureIconAtlas has resolved one. */
export function currentIconAtlas(): IconAtlas | null {
  return atlasNow;
}

/** Build the sheet once per session (memoized): waits for
 *  the background preload to settle, composites every decoded
 *  icon into one canvas, and publishes it as a data: URL
 *  (see the header note: blob: is blocked by the app CSP). */
export function ensureIconAtlas(urls: string[]): Promise<IconAtlas | null> {
  if (atlasNow) return Promise.resolve(atlasNow);
  if (!atlasPromise) {
    atlasPromise = buildIconAtlas(urls).then((a) => {
      atlasNow = a;
      return a;
    });
  }
  return atlasPromise;
}

export async function buildIconAtlas(urls: string[]): Promise<IconAtlas | null> {
  if (typeof document === 'undefined') return null;
  const unique = [...new Set(urls.filter(Boolean))];
  if (!unique.length) return null;
  await whenIconsSettled(unique);
  const entries: Array<{ url: string; w: number; h: number; img: HTMLImageElement }> = [];
  for (const url of unique) {
    const img = retainedHandle(url) as HTMLImageElement | undefined;
    if (img && typeof img === 'object' && 'naturalWidth' in img && img.naturalWidth > 0) {
      entries.push({ url, w: img.naturalWidth, h: img.naturalHeight, img });
    }
  }
  if (!entries.length) return null;
  const layout = layoutAtlas(entries);
  const canvas = document.createElement('canvas');
  canvas.width = layout.width;
  canvas.height = layout.height;
  const ctx = canvas.getContext('2d');
  if (!ctx) return null;
  for (const e of entries) {
    const r = layout.rects.get(e.url)!;
    ctx.drawImage(e.img, r.x, r.y, e.w, e.h);
  }
  let url: string;
  try {
    url = canvas.toDataURL('image/png');
  } catch {
    return null; // tainted canvas: tiles keep the <img> path
  }
  if (!url.startsWith('data:image/')) return null;
  return { ...layout, url };
}

/** Test hook: forget the built sheet (production never does). */
export function resetIconAtlas(): void {
  atlasPromise = null;
  atlasNow = null;
}
