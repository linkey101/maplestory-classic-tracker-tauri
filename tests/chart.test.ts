// Session chart helpers (chart.ts): fixed-cadence sampling,
// rolling-window resampling, Catmull-Rom smoothing, easing.
// Pure maths — the canvas component is exercised by the
// stress harness, these pin the numbers it paints.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  CHART_ANIM_MS, CHART_SAMPLE_MS, CHART_SLOTS, CHART_WINDOW_S,
  ChartSampler, catmullRomSegments, easeOutCubic, lerpFrame, resampleSeries,
} from '../frontend/src/chart.ts';

test('sampler: first feed snaps, then gates to the fixed cadence', () => {
  const s = new ChartSampler();
  assert.equal(s.feed('live', 10, 5000, 2000, 0), 'snapped');
  assert.equal(s.feed('live', 11, 5100, 2000, CHART_SAMPLE_MS - 1), 'skipped');
  assert.equal(s.feed('live', 13, 5200, 2100, CHART_SAMPLE_MS), 'accepted');
  assert.deepEqual(s.samples, [[10, 5000, 2000], [13, 5200, 2100]]);
});

test('sampler: quiet stretches still record (values need not move)', () => {
  const s = new ChartSampler();
  s.feed('live', 100, 4000, 1000, 0);
  assert.equal(s.feed('live', 103, 4000, 1000, CHART_SAMPLE_MS), 'accepted');
  assert.equal(s.feed('live', 106, 4000, 1000, 2 * CHART_SAMPLE_MS), 'accepted');
  assert.equal(s.samples.length, 3);
});

test('sampler: source switch and clock regression restart the series', () => {
  const s = new ChartSampler();
  s.feed('live', 100, 4000, 1000, 0);
  s.feed('live', 103, 4000, 1000, CHART_SAMPLE_MS);
  assert.equal(s.feed('manual', 5, 100, 50, 2 * CHART_SAMPLE_MS), 'snapped');
  assert.deepEqual(s.samples, [[5, 100, 50]]);
  s.feed('manual', 8, 100, 50, 3 * CHART_SAMPLE_MS);
  // A new session restarts its clock: the series must not
  // try to draw a line back through the old one.
  assert.equal(s.feed('manual', 2, 90, 40, 4 * CHART_SAMPLE_MS), 'snapped');
  assert.deepEqual(s.samples, [[2, 90, 40]]);
});

test('sampler: sanitises bad values and prunes to the rolling window', () => {
  const s = new ChartSampler();
  s.feed('live', 0, Number.NaN, -50, 0);
  assert.deepEqual(s.samples, [[0, 0, 0]]);
  let now = 0;
  for (let t = CHART_SAMPLE_MS / 1000; t <= CHART_WINDOW_S + 120; t += CHART_SAMPLE_MS / 1000) {
    now += CHART_SAMPLE_MS;
    s.feed('live', t, 1000, 500, now);
  }
  const first = s.samples[0][0], last = s.samples[s.samples.length - 1][0];
  assert.ok(last - first <= CHART_WINDOW_S + CHART_SAMPLE_MS / 1000,
    `window span ${last - first} exceeds the rolling window`);
  // One anchor sample at-or-before the edge survives for
  // interpolation; nothing older does.
  assert.ok(s.samples[1][0] > last - CHART_WINDOW_S);
});

test('resample: holds flat outside the samples, lerps between them', () => {
  const f = resampleSeries([[100, 1000, 500], [200, 3000, 1500]], 200, CHART_WINDOW_S, 5);
  assert.equal(f.exp.length, 5);
  // Window starts at the first sample (young session), so
  // slots are 100, 125, 150, 175, 200.
  assert.deepEqual(f.exp, [1000, 1500, 2000, 2500, 3000]);
  assert.deepEqual(f.meso, [500, 750, 1000, 1250, 1500]);
  assert.equal(f.expMax, 3000);
  assert.equal(f.mesoMax, 1500);
});

test('resample: rolling window starts at the edge once the session outgrows it', () => {
  const samples: Array<[number, number, number]> = [];
  for (let t = 0; t <= 2000; t += 100) samples.push([t, t, 0]);
  const f = resampleSeries(samples, 2000, 900, CHART_SLOTS);
  assert.equal(f.exp.length, CHART_SLOTS);
  // First slot sits at t=1100 (end 2000 - window 900).
  assert.ok(Math.abs(f.exp[0] - 1100) < 1e-6, `first slot ${f.exp[0]}`);
  assert.ok(Math.abs(f.exp[CHART_SLOTS - 1] - 2000) < 1e-6);
  assert.equal(f.expMax, 2000);
});

test('resample: empty input is a flat zero frame at scale 1', () => {
  const f = resampleSeries([], 0);
  assert.equal(f.exp.length, CHART_SLOTS);
  assert.ok(f.exp.every(v => v === 0));
  assert.equal(f.expMax, 1);
  assert.equal(f.mesoMax, 1);
});

test('resample: each series carries its OWN maximum (dual scale)', () => {
  const f = resampleSeries([[0, 100, 900], [10, 200, 800]], 10, CHART_WINDOW_S, 3);
  assert.equal(f.expMax, 200);
  assert.equal(f.mesoMax, 900);
});

test('dual scale: a 100x divergence flattens NEITHER line', () => {
  // Bruno's screenshot (Jan 1, 2027): Mesos/hr spiked into
  // the millions on the shared scale and the EXP/hr line
  // was pressed flat along the floor. With per-series
  // scales, map both series through the component's own
  // point mapping (SessionChart: y = h - PAD - (v / max) *
  // (h - 2*PAD), h = 110, PAD = 6) and require each
  // polyline's peak to climb a substantial fraction of the
  // plot height — under the old shared scale the smaller
  // series would peak at 1% of it.
  const samples: Array<[number, number, number]> = [
    [0, 20000, 2000000], [30, 24642, 4637548], [60, 22000, 3000000],
  ];
  const f = resampleSeries(samples, 60);
  const H = 110, PAD = 6;
  const peakFraction = (vals: number[], max: number) => {
    const ys = vals.map(v => H - PAD - (v / max) * (H - 2 * PAD));
    return (H - PAD - Math.min(...ys)) / (H - 2 * PAD);
  };
  assert.ok(Math.max(...f.meso) / Math.max(...f.exp) > 100,
    'fixture must really diverge by 100x');
  assert.ok(peakFraction(f.exp, f.expMax) >= 0.8,
    `EXP/hr peak only reaches ${(peakFraction(f.exp, f.expMax) * 100).toFixed(0)}% of the plot height`);
  assert.ok(peakFraction(f.meso, f.mesoMax) >= 0.8,
    `Mesos/hr peak only reaches ${(peakFraction(f.meso, f.mesoMax) * 100).toFixed(0)}% of the plot height`);
  // And the regression this guards: on a shared scale the
  // EXP peak fraction would collapse to ~1/100.
  assert.ok(Math.max(...f.exp) / Math.max(...f.meso) < 0.02);
});

test('spline: passes through every point, one segment per pair', () => {
  const pts: Array<[number, number]> = [[0, 0], [10, 5], [20, 5], [30, 12]];
  const segs = catmullRomSegments(pts);
  assert.equal(segs.length, 3);
  assert.deepEqual(segs[2].to, [30, 12]);
  assert.deepEqual(catmullRomSegments([[1, 2]]), []);
  assert.deepEqual(catmullRomSegments([]), []);
});

test('spline: collinear points stay on the line', () => {
  const pts: Array<[number, number]> = [[0, 0], [10, 10], [20, 20], [30, 30]];
  for (const s of catmullRomSegments(pts)) {
    assert.ok(Math.abs(s.c1[1] - s.c1[0]) < 1e-9);
    assert.ok(Math.abs(s.c2[1] - s.c2[0]) < 1e-9);
  }
});

test('spline: never overshoots the endpoint band (no dip below a zero floor)', () => {
  // A spike then a drop to zero: unclamped Catmull-Rom dips
  // under the axis after the drop.
  const pts: Array<[number, number]> = [[0, 0], [10, 100], [20, 0], [30, 0], [40, 0]];
  const bez = (p0: number, c1: number, c2: number, p1: number, t: number) =>
    Math.pow(1 - t, 3) * p0 + 3 * Math.pow(1 - t, 2) * t * c1
    + 3 * (1 - t) * t * t * c2 + Math.pow(t, 3) * p1;
  catmullRomSegments(pts).forEach((s, i) => {
    for (let t = 0; t <= 1.0001; t += 0.05) {
      const y = bez(pts[i][1], s.c1[1], s.c2[1], s.to[1], t);
      const lo = Math.min(pts[i][1], s.to[1]) - 1e-9;
      const hi = Math.max(pts[i][1], s.to[1]) + 1e-9;
      assert.ok(y >= lo && y <= hi, `segment ${i} t=${t.toFixed(2)} y=${y} outside [${lo}, ${hi}]`);
    }
  });
});

test('easing + lerp: endpoints are exact, midpoint eases out', () => {
  assert.equal(easeOutCubic(0), 0);
  assert.equal(easeOutCubic(1), 1);
  assert.ok(easeOutCubic(0.5) > 0.5, 'easeOut runs ahead of linear mid-way');
  const a = { exp: [0, 100], meso: [50, 50], expMax: 100, mesoMax: 50 };
  const b = { exp: [100, 300], meso: [150, 50], expMax: 300, mesoMax: 150 };
  assert.deepEqual(lerpFrame(a, b, 0), a);
  assert.deepEqual(lerpFrame(a, b, 1), b);
  const mid = lerpFrame(a, b, 0.5);
  assert.deepEqual(mid.exp, [50, 200]);
  assert.equal(mid.expMax, 200);
  assert.equal(mid.mesoMax, 100);
  assert.ok(CHART_ANIM_MS > 0 && CHART_ANIM_MS <= 1000);
});
