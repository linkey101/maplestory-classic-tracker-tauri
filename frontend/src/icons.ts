// Inline SVG port of the Python app's unified vector icon set
// (draw_vector_icon, v0.9.22): same glyphs, drawn on the same
// 18-unit grid centred on the origin, stroke width 2 units (heavier
// strokes noted per primitive), round caps/joins. One size for every
// icon (RESEARCH.md §8) — components set the pixel size, the viewBox
// never changes. No icon font, no emoji.

export type IconPrim =
  | { t: 'line'; pts: [number, number, number, number]; w?: number }
  | { t: 'poly'; pts: [number, number][]; w?: number; fill?: boolean }
  | { t: 'circle'; cx: number; cy: number; r: number; w?: number; fill?: boolean }
  | { t: 'rect'; x: number; y: number; w: number; h: number; fill?: boolean; sw?: number };

export interface IconDef { viewBox: string; prims: IconPrim[] }

const VB = '-9.5 -9.5 19 19';
const def = (prims: IconPrim[], viewBox = VB): IconDef => ({ viewBox, prims });
const L = (x1: number, y1: number, x2: number, y2: number, w?: number): IconPrim => ({ t: 'line', pts: [x1, y1, x2, y2], w });
const P = (pts: [number, number][], w?: number, fill?: boolean): IconPrim => ({ t: 'poly', pts, w, fill });
const C = (cx: number, cy: number, r: number, w?: number, fill?: boolean): IconPrim => ({ t: 'circle', cx, cy, r, w, fill });
const R = (x: number, y: number, w: number, h: number, fill?: boolean, sw?: number): IconPrim => ({ t: 'rect', x, y, w, h, fill, sw });

// Gear spokes: 8 lines at 22.5° + k·45°, r 5.2 → 8.2.
const gearSpokes: IconPrim[] = Array.from({ length: 8 }, (_, i) => {
  const a = (i * 45 + 22.5) * Math.PI / 180;
  return L(5.2 * Math.cos(a), 5.2 * Math.sin(a), 8.2 * Math.cos(a), 8.2 * Math.sin(a));
});

export const ICONS: Record<string, IconDef> = {
  gear: def([...gearSpokes, C(0, 0, 5.2), C(0, 0, 1.9)]),
  menu: def([L(-7, -5.5, 7, -5.5), L(-7, 0, 7, 0), L(-7, 5.5, 7, 5.5)]),
  close: def([L(-6, -6, 6, 6), L(6, -6, -6, 6)]),
  guide: def([
    P([[-8.5, -7], [0, -4.5], [0, 7.5], [-8.5, 5]]),
    P([[8.5, -7], [0, -4.5], [0, 7.5], [8.5, 5]]),
    L(0, -4.5, 0, 7.5),
    L(-6, -3.4, -2.6, -2.2, 1.2), L(-6, 0.6, -2.6, 1.8, 1.2),
    L(2.6, -2.2, 6, -3.4, 1.2), L(2.6, 1.8, 6, 0.6, 1.2),
  ]),
  expand: def(([-1, 1] as const).flatMap(s => [
    L(s * 2.6, s * 2.4, s * 8.2, s * 7.6),
    L(s * 8.2, s * 7.6, s * 8.2 - s * 4.6, s * 7.6),
    L(s * 8.2, s * 7.6, s * 8.2, s * 7.6 - s * 4.6),
  ])),
  play: def([P([[-4.5, -7], [7, 0], [-4.5, 7]], 2, true)]),
  pause: def([R(-4.6, -7, 2.8, 14, true), R(1.8, -7, 2.8, 14, true)]),
  check: def([P([[-7, 0.5], [-2.4, 5.4], [7.4, -5.8]], 2.4)]),
  'chevron-down': def([P([[-6, -3.6], [0, 3.6], [6, -3.6]], 2.4)]),
  'chevron-up': def([P([[-6, 3.6], [0, -3.6], [6, 3.6]], 2.4)]),
  'chevron-right': def([P([[-3.6, -6], [3.6, 0], [-3.6, 6]], 2.4)]),
  'chevron-left': def([P([[3.6, -6], [-3.6, 0], [3.6, 6]], 2.4)]),
  back: def([L(6.5, 0, -6, 0), P([[-1.2, -5.4], [-6.5, 0], [-1.2, 5.4]])]),
  refresh: def([
    // Arc r7.6, start 35°, extent 290° (Tk coords, y down) as an SVG arc path is
    // inlined by Icon.svelte via this special poly approximation:
    P([[6.23, 4.36], [3.9, 6.55], [0.66, 7.57], [-2.85, 7.02], [-5.83, 5.31],
       [-7.28, 2.55], [-7.6, -0.66], [-6.83, -3.78], [-5.05, -6.28], [-2.55, -7.28],
       [0.4, -7.48], [3.3, -6.55], [5.6, -4.6], [7.0, -1.9]], 2),
    L(7.4, -4.4, 7.2, 0.8), L(7.4, -4.4, 2.2, -4.8),
  ]),
  download: def([
    L(0, -7.5, 0, 3.4), P([[-4.4, -0.6], [0, 3.8], [4.4, -0.6]]), L(-7, 7.2, 7, 7.2),
  ]),
  sliders: def((([[-5.4, 2.5], [0, -3], [5.4, 4]] as [number, number][]).flatMap(([dy, kx]) => [
    L(-7.5, dy, 7.5, dy), C(kx, dy, 2.3, 2, true),
  ]))),
  coin: def([C(0, 0, 7.8), C(0, 0, 4.2)]),
  camera: def([
    R(-8, -5, 16, 12), P([[-3, -5], [-1.4, -7.6], [3.4, -7.6], [4.6, -5]]), C(0, 1, 3.1),
  ]),
  search: def([C(-2.7, -2.7, 4.9), L(1.2, 1.2, 7.4, 7.4, 2.4)]),
  wand: def([
    L(-6.8, 6.8, 4.6, -4.6, 2.4),
    P([[6.4, -8.4], [7.4, -5.6], [10.2, -4.6], [7.4, -3.6], [6.4, -0.8], [5.4, -3.6], [2.6, -4.6], [5.4, -5.6]], 2, true),
    L(-7.3, -6.2, -3.9, -6.2, 1.3), L(-5.6, -7.9, -5.6, -4.5, 1.3),
    L(6.4, 3.4, 9.2, 3.4, 1.3), L(7.8, 2.0, 7.8, 4.8, 1.3),
  ], '-11 -11 22 22'),
  shield: def([
    P([[0, -8.2], [7.4, -5.6], [7.4, 0.5], [0, 8.4], [-7.4, 0.5], [-7.4, -5.6]]),
    P([[-3.4, 0.2], [-0.8, 3], [3.8, -2.4]]),
  ]),
  scroll: def([
    R(-5.4, -6.4, 10.8, 12.8),
    L(-2.6, -2.4, 2.6, -2.4, 1.2), L(-2.6, 0.8, 2.6, 0.8, 1.2), L(-2.6, 4, 0.8, 4, 1.2),
  ]),
  target: def([C(0, 0, 8), C(0, 0, 4.4), C(0, 0, 1.3, 2, true)]),
  hammer: def([
    P([[-7.8, -3.4], [1.8, -8], [5, -4.8], [-1.4, 0.6]]), L(2.6, -1.6, 7.8, 7.8, 2.8),
  ]),
  chart: def([
    L(-7.6, 7.6, 7.6, 7.6),
    R(-5.6, 2.2, 2.6, 5.4, true), R(-1.4, -2.6, 2.6, 10.2, true), R(2.8, -6, 2.6, 13.6, true),
  ]),
  scan: def((([[-1, -1], [1, -1], [-1, 1], [1, 1]] as [number, number][]).map(([sx, sy]) =>
    P([[sx * 8, sy * 4.6], [sx * 8, sy * 8], [sx * 4.6, sy * 8]]))).concat([L(-6.4, 0, 6.4, 0)])),
  grid: def(([-5.4, 0, 5.4] as const).flatMap(gx => ([-5.4, 0, 5.4] as const).map(gy => C(gx, gy, 1.5, 2, true)))),
};

export const ICON_NAMES = Object.keys(ICONS);
