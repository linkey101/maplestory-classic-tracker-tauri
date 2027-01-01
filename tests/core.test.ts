import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { expNeeded, levelFromExpPercent, parsePickupLine, Session, MapView, ShadowCompare } from '../frontend/src/core.ts';

test('EXP table matches Python cross-checks', () => {
  assert.equal(expNeeded(13), 4200);
  assert.equal(expNeeded(14), 5460);
  assert.equal(expNeeded(15), 7050);
  assert.equal(expNeeded(16), 8840);
  assert.equal(expNeeded(30), 95700);
  assert.equal(expNeeded(0), null);
});

test('level from EXP+percent, misreads rejected', () => {
  assert.equal(levelFromExpPercent(2513, 59.83).level, 13);
  assert.equal(levelFromExpPercent(5807, 52.60).level, 17);
  const s = new Session();
  assert.equal(s.readExp(5807, 52.60).accepted, true);
  assert.equal(s.readExp(9141, 0.84).accepted, false); // decimal-shift misread
});

test('pickup lines never cross categories', () => {
  assert.deepEqual(parsePickupLine('You received EXP (+12)'), { kind: 'exp', qty: 12 });
  assert.deepEqual(parsePickupLine('You have gained mesos (+24)'), { kind: 'meso', qty: 24 });
  assert.deepEqual(parsePickupLine('Orange Mushroom Cap x26 earned. (Etc)'),
    { kind: 'item', name: 'Orange Mushroom Cap', qty: 26 });
  assert.equal(parsePickupLine('BadFrog: mesos (+24)'), null);
  assert.equal(parsePickupLine('You gained mesos and EXP (+24)'), null);
});

test('session rates and ETA', () => {
  const s = new Session();
  s.readExp(5807, 52.60); s.readExp(6807, 61.66);
  s.addPickup({ kind: 'meso', qty: 500 });
  s.activeMs = 1_800_000;
  const st = s.stats(Date.now());
  assert.equal(st.gained, 1000);
  assert.equal(st.expPerHour, 2000);
  assert.equal(st.mesosPerHour, 1000);
  assert.equal(st.remaining, expNeeded(17) - 6807);
  // Kill accounting is gone (Jan 1, 2027 removal): the stats
  // carry no kills fields at all.
  assert.ok(!('kills' in st) && !('killsToLevel' in st), 'stats still carry kills');
});

test('map zoom anchors at cursor and clamps 1x-4x', () => {
  const v = new MapView();
  v.zoomAt(200, 150, 2, 800, 600);
  assert.equal(v.scale, 2);
  assert.deepEqual(v.pin(0.25, 0.25, 800, 600), { x: 200, y: 150 }); // anchor stays put
  v.zoomAt(0, 0, 100, 800, 600);
  assert.equal(v.scale, 4);
  v.pan(99999, 99999, 800, 600);
  assert.equal(v.x, 0); assert.equal(v.y, 0);
  v.reset();
  assert.deepEqual([v.scale, v.x, v.y], [1, 0, 0]);
});

test('reused data is complete', () => {
  const guide = JSON.parse(readFileSync(new URL('../frontend/public/data/guide-data.json', import.meta.url)));
  const monsters = JSON.parse(readFileSync(new URL('../frontend/public/data/monsters.json', import.meta.url)));
  assert.equal(guide.builds.length, 25);
  assert.equal(guide.quests.length, 459);
  assert.equal(monsters.monsters.length, 72);
  assert.ok(guide.builds.some(b => b.id === guide.default_build));
});

test('shadow compare scores against manual feed, never counts', () => {
  const sh = new ShadowCompare();
  assert.equal(sh.compareExp(5807, 52.60), 'no-read');
  sh.noteShadow({ exp: { exp: 5807, percent: 52.60 }, pickups: [{ kind: 'meso', qty: 24 }] });
  assert.equal(sh.compareExp(5807, 52.60), 'agree');
  assert.equal(sh.compareExp(5900, 53.45), 'disagree');
  assert.equal(sh.comparePickup({ kind: 'meso', qty: 24 }), 'agree');
  assert.equal(sh.comparePickup({ kind: 'exp', qty: 24 }), 'disagree'); // categories never cross
  assert.equal(sh.agreementRate(), 0.5);
  assert.equal(sh.promotionReady(), false);
});

test('map zoom-out reaches 0.5x fit and centres (quest maps, v0.9.20)', () => {
  const v = new MapView();
  v.zoomAt(400, 300, 0.1, 800, 600);
  assert.equal(v.scale, 0.5);
  assert.deepEqual(v.pin(0.5, 0.5, 800, 600), { x: 400, y: 300 }); // centred at fit
});
