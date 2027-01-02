// Jan 1, 2027, Bruno: "give every other metric its own
// card, I want exp/hr and mesos/hr."
//
// EXP/hr and Mesos/hr are now their own cards in the
// tracker column — the session rate big, the 5m/15m rates
// on the sub-line — slotted directly after their parent
// metric cards (EXP gained -> EXP/hr, Mesos picked up ->
// Mesos/hr), Session time last, in BOTH the live and the
// idle/preview branch. The totals cards keep their totals
// (and the Mesos card its Inventory line); the "/ hr"
// figures came off their sub-lines, and the "banked"
// artefact of the old accounting is gone entirely.
// Behaviour is asserted in the stress run; these pins hold
// the markup and the order in place.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const read = (rel: string) => readFileSync(join(here, rel), 'utf8');
const column = read('../frontend/src/TrackerColumn.svelte');

const liveBranch = column.slice(column.indexOf('{#if live}'), column.indexOf('{:else}'));
const idleBranch = column.slice(column.indexOf('{:else}'));

const orderIn = (branch: string, labels: string[]) =>
  labels.map(l => branch.indexOf(`<label>${l}</label>`));

test('rate cards: EXP/hr and Mesos/hr cards exist in both branches', () => {
  for (const [name, branch] of [['live', liveBranch], ['idle', idleBranch]] as const) {
    assert.ok(branch.includes('<label>EXP/hr</label>'), `${name} branch lacks the EXP/hr card`);
    assert.ok(branch.includes('<label>Mesos/hr</label>'), `${name} branch lacks the Mesos/hr card`);
  }
});

test('rate cards: order is parent metric, then its rate card, session last', () => {
  const liveOrder = orderIn(liveBranch,
    ['Current EXP', 'EXP gained', 'EXP/hr', 'Mesos picked up', 'Mesos/hr', 'Session time']);
  assert.ok(liveOrder.every(i => i >= 0), 'live branch is missing a card: ' + liveOrder.join(','));
  assert.deepEqual([...liveOrder].sort((a, b) => a - b), liveOrder,
    'live branch card order changed: ' + liveOrder.join(','));
  const idleOrder = orderIn(idleBranch,
    ['Current EXP', 'EXP gained', 'EXP/hr', 'Mesos picked up', 'Mesos/hr', 'Session']);
  assert.ok(idleOrder.every(i => i >= 0), 'idle branch is missing a card: ' + idleOrder.join(','));
  assert.deepEqual([...idleOrder].sort((a, b) => a - b), idleOrder,
    'idle branch card order changed: ' + idleOrder.join(','));
});

test('rate cards: the session rate is the big value, 5m/15m ride beneath', () => {
  assert.ok(liveBranch.includes('<label>EXP/hr</label><div class="big">{fmt(live.exp_per_hour)}</div>'),
    'live EXP/hr card does not show the session rate big');
  assert.ok(liveBranch.includes('5m {fmt(live.rates5.exp)} · 15m {fmt(live.rates15.exp)}'),
    'live EXP/hr card lost its 5m/15m sub-line');
  assert.ok(liveBranch.includes('<label>Mesos/hr</label><div class="big">{fmt(live.meso_per_hour)}</div>'),
    'live Mesos/hr card does not show the session rate big');
  assert.ok(liveBranch.includes('5m {fmt(live.rates5.meso)} · 15m {fmt(live.rates15.meso)}'),
    'live Mesos/hr card lost its 5m/15m sub-line');
  assert.ok(idleBranch.includes('<label>EXP/hr</label><div class="big">{fmt(idleExpHr)}</div>'),
    'idle EXP/hr card does not show the session rate big');
  assert.ok(idleBranch.includes('5m {fmt(idleExpHr5)} · 15m {fmt(idleExpHr15)}'),
    'idle EXP/hr card lost its 5m/15m sub-line');
  assert.ok(idleBranch.includes('<label>Mesos/hr</label><div class="big">{fmt(idleMesoHr)}</div>'),
    'idle Mesos/hr card does not show the session rate big');
  assert.ok(idleBranch.includes('5m {fmt(idleMesoHr5)} · 15m {fmt(idleMesoHr15)}'),
    'idle Mesos/hr card lost its 5m/15m sub-line');
});

test('rate cards: totals cards no longer carry rate sub-lines or the banked figure', () => {
  assert.ok(!column.includes('banked'), 'the banked artefact is back in the column');
  assert.ok(!column.includes('/ hr ·'), 'a "/ hr" figure still rides on a totals card sub-line');
});

test('chart legend: each series carries its current value in its colour', () => {
  const chart = read('../frontend/src/SessionChart.svelte');
  assert.ok(chart.includes('<span class="val exp">{fmt(legendExp)}</span>'),
    'legend lost the EXP/hr current value');
  assert.ok(chart.includes('<span class="val meso">{fmt(legendMeso)}</span>'),
    'legend lost the Mesos/hr current value');
  assert.ok(chart.includes('.legend .val.exp { color: var(--accent); }'),
    'legend EXP value is not in the series colour');
  assert.ok(chart.includes('.legend .val.meso { color: var(--muted); }'),
    'legend Mesos value is not in the series colour');
});
