// Session chart presentation helpers: fixed-cadence sampling
// of the rate stream, rolling-window resampling, spline
// smoothing and animation easing. Pure maths only — the
// SessionChart component owns the canvas and the rAF loop.
// The rates themselves keep their existing meaning (they come
// from the live snapshot / Session stats untouched); this
// module only decides WHEN a value is recorded for the chart
// and HOW the recorded series is drawn.

/** One sample of the two charted rates: (active_s, exp_hr, meso_hr). */
export type ChartSample = [number, number, number];

/** A resampled, draw-ready frame: one value per slot, per
 *  series, plus EACH series' own scale. The scales used to
 *  be shared (one ymax for both), which pressed the smaller
 *  series flat along the floor whenever the two diverged —
 *  Bruno's screenshot, Jan 1, 2027: Mesos/hr spiked into the
 *  millions and the EXP/hr line vanished into the baseline.
 *  Each series now scales to its own maximum; the legend
 *  carries each series' current value in its colour so the
 *  two scales stay readable without axis clutter. */
export interface ChartFrame {
  exp: number[];
  meso: number[];
  expMax: number;
  mesoMax: number;
}

/** Sample cadence: a new chart sample at most every 3 s of
 *  wall time (the old history only moved every 20 s, and only
 *  when a poll happened to land). */
export const CHART_SAMPLE_MS = 3000;
/** Rolling window: the chart shows the newest 15 minutes. */
export const CHART_WINDOW_S = 900;
/** Resample resolution: fixed slot count, so successive
 *  frames always align index-for-index and can be lerped. */
export const CHART_SLOTS = 120;
/** Glide time for a new sample / rescale to settle. */
export const CHART_ANIM_MS = 450;

const cleanRate = (v: number) => (Number.isFinite(v) ? Math.max(0, v) : 0);

export type FeedResult = 'accepted' | 'snapped' | 'skipped';

/**
 * Fixed-interval sampler over the live/manual rate stream.
 * Unlike SessionHistory (the parity-pinned session record),
 * this is chart-only: it takes a sample every CHART_SAMPLE_MS
 * of wall time whether or not the values moved, so a quiet
 * stretch still advances the line (the rates decay on their
 * own as their windows slide). A source switch or a clock
 * regression (a new session) restarts the series and reports
 * 'snapped' so the component can jump instead of gliding
 * between unrelated sessions.
 */
export class ChartSampler {
  samples: ChartSample[] = [];
  source: string | null = null;
  private lastFeedMs = Number.NEGATIVE_INFINITY;

  reset(): void {
    this.samples = [];
    this.source = null;
    this.lastFeedMs = Number.NEGATIVE_INFINITY;
  }

  feed(source: string, activeS: number, expHr: number, mesoHr: number, nowMs: number): FeedResult {
    let snapped = false;
    if (source !== this.source) {
      this.samples = [];
      this.source = source;
      this.lastFeedMs = Number.NEGATIVE_INFINITY;
      snapped = true;
    }
    const t = Number.isFinite(activeS) ? Math.max(0, activeS) : 0;
    const last = this.samples[this.samples.length - 1];
    if (last && t < last[0] - 1) {
      // Session clock went backwards: a new session started.
      this.samples = [];
      this.lastFeedMs = Number.NEGATIVE_INFINITY;
      snapped = true;
    }
    if (nowMs - this.lastFeedMs < CHART_SAMPLE_MS) return 'skipped';
    this.lastFeedMs = nowMs;
    this.samples.push([t, cleanRate(expHr), cleanRate(mesoHr)]);
    // Prune to the rolling window, keeping the newest sample
    // at-or-before the window edge as the interpolation anchor.
    const edge = t - CHART_WINDOW_S;
    while (this.samples.length > 2 && this.samples[1][0] <= edge) this.samples.shift();
    return snapped ? 'snapped' : 'accepted';
  }
}

/**
 * Resample the recorded series onto CHART_SLOTS evenly spaced
 * slots over [startS, endS], where startS is the window edge
 * or the first sample, whichever is later (a young session
 * stretches across the box like the old chart did; once the
 * session outgrows the window the window rolls). Values hold
 * flat outside the sampled range and lerp between samples.
 * Each series reports its OWN maximum (expMax / mesoMax) —
 * the two scales are independent, so neither line can be
 * flattened by the other series' spike.
 */
export function resampleSeries(
  samples: Array<readonly number[]>,
  endS: number,
  windowS = CHART_WINDOW_S,
  slots = CHART_SLOTS,
): ChartFrame {
  const exp = new Array<number>(slots).fill(0);
  const meso = new Array<number>(slots).fill(0);
  const clean = (samples || []).filter(s => s.length >= 3 && Number.isFinite(s[0]));
  if (!clean.length) return { exp, meso, expMax: 1, mesoMax: 1 };
  const end = Number.isFinite(endS) ? endS : clean[clean.length - 1][0];
  const start = Math.max(clean[0][0], end - windowS);
  const span = Math.max(1, end - start);
  const valueAt = (index: number, t: number): number => {
    const first = clean[0];
    const lastS = clean[clean.length - 1];
    if (t <= first[0]) return cleanRate(first[index]);
    if (t >= lastS[0]) return cleanRate(lastS[index]);
    let lo = 0, hi = clean.length - 1;
    while (hi - lo > 1) {
      const mid = (lo + hi) >> 1;
      if (clean[mid][0] <= t) lo = mid; else hi = mid;
    }
    const a = clean[lo], b = clean[hi];
    const dt = b[0] - a[0];
    if (dt <= 0) return cleanRate(b[index]);
    const f = (t - a[0]) / dt;
    return cleanRate(a[index]) + (cleanRate(b[index]) - cleanRate(a[index])) * f;
  };
  let expMax = 0, mesoMax = 0;
  for (let i = 0; i < slots; i++) {
    const t = start + (span * i) / (slots - 1);
    const e = valueAt(1, t), m = valueAt(2, t);
    exp[i] = e; meso[i] = m;
    if (e > expMax) expMax = e;
    if (m > mesoMax) mesoMax = m;
  }
  return { exp, meso, expMax: expMax || 1, mesoMax: mesoMax || 1 };
}

export interface BezierSeg {
  c1: [number, number];
  c2: [number, number];
  to: [number, number];
}

/**
 * Catmull-Rom spline through `points`, expressed as cubic
 * Bézier segments (one per point pair). Control-point y is
 * clamped into the segment's endpoint band, so the curve can
 * round a corner but never overshoot past either endpoint —
 * a rate dropping to zero hugs the floor instead of dipping
 * under it.
 */
export function catmullRomSegments(points: Array<readonly [number, number]>): BezierSeg[] {
  if (points.length < 2) return [];
  const segs: BezierSeg[] = [];
  const at = (i: number) => points[Math.min(points.length - 1, Math.max(0, i))];
  for (let i = 0; i < points.length - 1; i++) {
    const p0 = at(i - 1), p1 = at(i), p2 = at(i + 1), p3 = at(i + 2);
    const lo = Math.min(p1[1], p2[1]), hi = Math.max(p1[1], p2[1]);
    const clampY = (y: number) => Math.min(hi, Math.max(lo, y));
    segs.push({
      c1: [p1[0] + (p2[0] - p0[0]) / 6, clampY(p1[1] + (p2[1] - p0[1]) / 6)],
      c2: [p2[0] - (p3[0] - p1[0]) / 6, clampY(p2[1] - (p3[1] - p1[1]) / 6)],
      to: [p2[0], p2[1]],
    });
  }
  return segs;
}

export function easeOutCubic(t: number): number {
  const c = Math.min(1, Math.max(0, t));
  return 1 - Math.pow(1 - c, 3);
}

/** Index-aligned lerp between two resampled frames (slots are
 *  fixed-count, so exp[i]/meso[i] always mean the same x).
 *  Each series' scale lerps with its own series, so a rescale
 *  breathes per-series instead of dragging both lines. */
export function lerpFrame(a: ChartFrame, b: ChartFrame, t: number): ChartFrame {
  const mix = (x: number[], y: number[]) => x.map((v, i) => v + ((y[i] ?? v) - v) * t);
  return {
    exp: mix(a.exp, b.exp), meso: mix(a.meso, b.meso),
    expMax: a.expMax + (b.expMax - a.expMax) * t,
    mesoMax: a.mesoMax + (b.mesoMax - a.mesoMax) * t,
  };
}
