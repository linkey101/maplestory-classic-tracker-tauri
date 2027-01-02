// Jan 1, 2027, Bruno: "we might as well merge the current
// exp and to level box as they are related, I like the
// progress bar, so include the current exp to it with the
// remaining to the side."
//
// The Current EXP and To level cards are now ONE wide card
// in both the live and the idle/preview branch: the current
// EXP value (with its recent-gain tick) above the level
// progress bar, the remaining EXP to the side of the bar,
// and the percent (plus ETA when there is one) underneath.
// No standalone To level card may come back. Behaviour is
// asserted in the stress run; these pins hold the markup.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const read = (rel: string) => readFileSync(join(here, rel), 'utf8');
const column = read('../frontend/src/TrackerColumn.svelte');

test('exp merge: no standalone To level card in either branch', () => {
  assert.ok(!column.includes('<label>To level</label>'),
    'a standalone To level card is back in the tracker column');
});

test('exp merge: the merged card is wide and labelled Current EXP in both branches', () => {
  const sites = column.split('<div class="card wide"><label>Current EXP</label>').length - 1;
  assert.equal(sites, 2, 'expected the merged wide Current EXP card in the live and idle branches');
});

test('exp merge: the remaining EXP sits to the side of the bar in both branches', () => {
  assert.ok(column.includes('<div class="barrow"><div class="bar"><div class="fill" style="width:{livePct ?? 0}%"></div></div>'),
    'live merged card lacks the bar row');
  assert.ok(column.includes('${fmt(liveRemaining)} to level'),
    'live merged card lacks the remaining EXP beside the bar');
  assert.ok(column.includes('<div class="barrow"><div class="bar"><div class="fill" style="width:{idlePct ?? 0}%"></div></div>'),
    'idle merged card lacks the bar row');
  assert.ok(column.includes('${fmt(idleRemaining)} to level'),
    'idle merged card lacks the remaining EXP beside the bar');
});

test('exp merge: the percent stays visible in both branches', () => {
  assert.ok(column.includes('${livePct.toFixed(2)}% of ${fmt(liveReq)}'),
    'live merged card lost the percent line');
  assert.ok(column.includes('${idlePct.toFixed(2)}% of ${fmt(idleReq)}'),
    'idle merged card lost the percent line');
});
