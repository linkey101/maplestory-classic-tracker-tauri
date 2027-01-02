// Jan 1, 2027, Bruno's three engine/display items — the
// display half (item 3): "the mesos are still not being
// displayed on the tracker, I want it to be with the mesos
// picked up box."
//
// The Mesos picked up card now carries the current INVENTORY
// balance as its own clearly labelled line ("Inventory N
// mesos"), in both the live and the preview branch, shown
// only when a reading exists (the snapshot field is null
// until an inventory reading lands — nothing is invented).
// The pickup total itself stays the ledger's pickup number;
// the balance is never presented as pickups. Behaviour is
// asserted in the stress run (preview + start-path snapshot
// fixtures); these pins hold the markup in place.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const read = (rel: string) => readFileSync(join(here, rel), 'utf8');

test('mesos card: live branch shows the labelled inventory line, null-guarded', () => {
  const column = read('../frontend/src/TrackerColumn.svelte');
  assert.ok(
    column.includes('{#if live.inventory_mesos != null}<div class="muted">Inventory {fmt(live.inventory_mesos)} mesos</div>{/if}'),
    'live Mesos picked up card lacks the labelled inventory line');
});

test('mesos card: preview branch shows the labelled inventory line, null-guarded', () => {
  const column = read('../frontend/src/TrackerColumn.svelte');
  assert.ok(
    column.includes('{#if preview?.inventory_mesos != null}<div class="muted">Inventory {fmt(preview.inventory_mesos)} mesos</div>{/if}'),
    'preview Mesos picked up card lacks the labelled inventory line');
});

test('mesos card: the inventory balance appears ONLY in the Mesos picked up card', () => {
  // Bruno, Jan 1, 2027 (later the same day): "the mesos
  // inventory should only be in the mesos picked up box."
  // The stray copies in the Current EXP card (both branches)
  // came out with the EXP / To level merge; exactly two
  // display sites may remain — the live and preview Mesos
  // picked up lines pinned above.
  const column = read('../frontend/src/TrackerColumn.svelte');
  const sites = column.split('Inventory {fmt(').length - 1;
  assert.equal(sites, 2,
    'the inventory balance is displayed somewhere other than the two Mesos picked up lines');
});

test('mesos card: the snapshot types carry a nullable inventory balance', () => {
  const state = read('../frontend/src/state.svelte.ts');
  assert.ok(state.includes('inventory_mesos: number | null'),
    'LiveSnapshot.inventory_mesos must be nullable (null until a reading lands)');
  assert.ok(state.includes('inventory_mesos?: number | null'),
    'PreviewSnapshot.inventory_mesos must stay nullable');
});

test('mesos card: the shell snapshot fills the balance from the meso tracker', () => {
  const live = read('../src-tauri/src/live.rs');
  assert.ok(live.includes('inventory_mesos: engine.meso_tracker.last'),
    'live snapshot no longer carries the latest accepted inventory reading');
});
