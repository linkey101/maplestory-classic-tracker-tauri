// Icon decode cache (change note 5, Dec 30, 2026; retained
// bitmaps + scroll-following preload, Dec 30, 2026 follow-up).
//
// The expanded Item grid holds 917 items, each with its own
// PNG icon (952 item icons, ~3.8 MB total, ~1.5 KB average,
// served as bundled web assets at data/guide-assets/<file>).
// The first version of this module decoded icons in display
// order in the background — but Bruno's real-app run still
// showed tiles mounting with names and NO icons, catching up
// slowly while he scrolled. Two gaps caused that:
//
//  1. No retention. The preloader's Image was dropped as soon
//     as decode() resolved, so whether the decoded bitmap
//     survived until a tile mounted was up to the engine's
//     cache eviction; a remounting tile could fetch and decode
//     all over again. Now the decoded image is RETAINED in a
//     session-long Map keyed by URL: while the app holds the
//     Image alive, its bitmap stays in the engine's image
//     cache, and a tile mounting with the same URL paints from
//     it instead of going back to the network/disk path.
//  2. Linear preload order. The queue walked the result set
//     from index 0, so a fling straight to the middle or end
//     of the grid outran it — nothing re-prioritized around
//     the scroll position. Now the virtual list reports its
//     rendered item range and FinderTab calls
//     prioritizeIcons() with that range plus a window of
//     lookahead on both sides; those URLs jump to the FRONT
//     of the queue, so decoding follows the scroll instead of
//     the alphabet.
//
// Loads are best-effort: a failed icon is marked and never
// retried in a hot loop (the tile's own onerror fallback
// handles it at render time). The cache is permanent for the
// session by design — icons are tiny game sprites, and dedupe
// across filter/search changes is what makes repeat visits to
// the grid free.

export type IconLoader = (url: string) => Promise<unknown>;

const CHUNK = 24;

const seen = new Set<string>(); // queued at least once
const queued = new Set<string>(); // waiting in `queue`
const retained = new Map<string, unknown>(); // decoded, kept alive
const failed = new Set<string>();
let queue: string[] = [];
let draining = false;
// Cache generation: resetIconCache() bumps it, and a drain
// from an older generation stops and never writes into the
// new cache — a reset can never be undone by in-flight work
// (production never resets; this keeps the test hook honest).
let generation = 0;

const defaultLoader: IconLoader = (url) => {
  if (typeof Image === 'undefined') return Promise.resolve(null);
  const img = new Image();
  img.src = url;
  // decode() resolves once the bitmap is ready to paint; the
  // resolved value IS the retained handle — holding the Image
  // keeps the decoded bitmap in the engine's image cache.
  if (typeof img.decode === 'function') return img.decode().then(() => img);
  return new Promise<unknown>((resolve, reject) => {
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error(`icon failed to load: ${url}`));
  });
};

async function drain(load: IconLoader): Promise<void> {
  if (draining) return;
  draining = true;
  const gen = generation;
  try {
    while (queue.length && gen === generation) {
      const chunk = queue.splice(0, CHUNK);
      for (const url of chunk) queued.delete(url);
      await Promise.allSettled(chunk.map(async (url) => {
        try {
          const handle = await load(url);
          if (gen === generation) retained.set(url, handle ?? true);
        } catch {
          if (gen === generation) failed.add(url);
        }
      }));
      // Yield between chunks so preloading never starves the
      // scroll/render work it exists to help.
      await new Promise<void>(r => setTimeout(r, 0));
    }
  } finally {
    if (gen === generation) draining = false;
  }
}

/** Queue `urls` for background decode, in order, skipping any
 *  already warmed this session. Returns how many were newly
 *  queued. The loader is injectable for tests. */
export function preloadIcons(urls: string[], load: IconLoader = defaultLoader): number {
  let added = 0;
  for (const url of urls) {
    if (!url || seen.has(url)) continue;
    seen.add(url);
    queued.add(url);
    queue.push(url);
    added++;
  }
  if (added) void drain(load);
  return added;
}

/** Pull `urls` to the FRONT of the decode queue (in the given
 *  order): the scroll-following half of the cache. URLs already
 *  decoded or failed are skipped; URLs queued but not yet
 *  loading are moved up; new URLs are queued at the front.
 *  Returns how many URLs were (re)queued at the front. */
export function prioritizeIcons(urls: string[], load: IconLoader = defaultLoader): number {
  const front: string[] = [];
  for (const url of urls) {
    if (!url || retained.has(url) || failed.has(url)) continue;
    if (queued.has(url)) {
      const i = queue.indexOf(url);
      if (i >= 0) queue.splice(i, 1);
    } else if (!seen.has(url)) {
      seen.add(url);
      queued.add(url);
    } else {
      continue; // seen, not queued, not retained: in flight now
    }
    front.push(url);
  }
  if (front.length) {
    queue = [...front, ...queue];
    void drain(load);
  }
  return front.length;
}

/** True once `url` has decoded and is being retained. */
export function isIconReady(url: string): boolean {
  return retained.has(url);
}

/** True once `url` has failed to decode (never retried). */
export function isIconFailed(url: string): boolean {
  return failed.has(url);
}

/** The retained decode handle for `url` (the HTMLImageElement
 *  in the browser), or undefined while it is still queued or
 *  after a failure. The icon atlas (iconAtlas.ts) draws these
 *  into its single sheet. */
export function retainedHandle(url: string): unknown {
  return retained.get(url);
}

/** Resolve once every URL has either decoded or failed —
 *  or after `timeoutMs`, with whatever settled by then (the
 *  atlas builds from the settled set; stragglers keep their
 *  per-tile <img> path). Polls the cache state; loads are
 *  driven by preloadIcons/prioritizeIcons as before. */
export function whenIconsSettled(urls: string[], timeoutMs = 30000): Promise<void> {
  const wanted = [...new Set(urls.filter(Boolean))];
  if (!wanted.length) return Promise.resolve();
  return new Promise((resolve) => {
    const t0 = Date.now();
    const tick = () => {
      if (wanted.every(u => retained.has(u) || failed.has(u))
        || Date.now() - t0 >= timeoutMs) {
        resolve();
        return;
      }
      setTimeout(tick, 50);
    };
    tick();
  });
}

/** Test hook: how many distinct icons have been warmed/queued. */
export function warmedIconCount(): number {
  return seen.size;
}

/** Test hook: how many decoded icons are currently retained. */
export function retainedIconCount(): number {
  return retained.size;
}

/** Test hook: forget everything (production code never does). */
export function resetIconCache(): void {
  generation++;
  seen.clear();
  queued.clear();
  retained.clear();
  failed.clear();
  queue = [];
  draining = false;
}
