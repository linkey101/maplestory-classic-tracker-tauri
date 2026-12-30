// Phase 4 bench (build box, node 24): Item Finder index build,
// search+filter keystroke path, and the virtual-window bounds
// for the expanded grids / dropper table. BrunoPC/WebView2
// frame numbers remain pending, as in Phases 2-3.
import { readFileSync } from 'node:fs';
import { buildItemIndex, itemFilterMatch, searchItems } from '../frontend/src/items.ts';
import { computeOffsets, liveRowBound, visibleRange } from '../frontend/src/virt.ts';

const time = (label, fn) => {
  const t = performance.now();
  const r = fn();
  console.log(`${label}: ${(performance.now() - t).toFixed(1)} ms (${r})`);
  return r;
};

const guide = JSON.parse(readFileSync(new URL('../frontend/public/data/guide-data.json', import.meta.url)));
const monsters = JSON.parse(readFileSync(new URL('../frontend/public/data/monsters.json', import.meta.url))).monsters;

let index;
time('buildItemIndex (917 items)', () => {
  index = buildItemIndex(monsters, guide);
  return index.length;
});
time('searchItems("mp pot") + filter', () =>
  searchItems('mp pot', index).filter(e => itemFilterMatch(e, 'All')).length);
time('searchItems("a") + Weapons filter x100', () => {
  let n = 0;
  for (let i = 0; i < 100; i++) {
    n += searchItems('a', index).filter(e => itemFilterMatch(e, 'Weapons', 'Warrior')).length;
  }
  return n;
});
time('searchItems fuzzy ("zzq") x100', () => {
  let n = 0;
  for (let i = 0; i < 100; i++) n += searchItems('zzq', index).length;
  return n;
});

// Virtual bounds: expanded grid at the Python viewport (336 px,
// pitch 150) and at a grown viewport (+45% of an 1189 px window
// is not the grid's height; the grid grows by the window delta,
// recorded here at +363 px for an 820 px window).
for (const viewH of [336, 336 + 363]) {
  const rows = Math.ceil(917 / 4);
  const offsets = computeOffsets(rows, () => 150);
  const [f, l] = visibleRange(offsets, 0, viewH, 150);
  console.log(`expanded grid @${viewH}px: live tiles ${(l - f + 1) * 4} of 917 (bound ${liveRowBound(viewH, 150, 1) * 4})`);
}
const bp = index.find(e => e.name === 'Blue Potion');
console.log(`Blue Potion droppers: ${bp.monsters.length} rows, virtualized (>16)`);
