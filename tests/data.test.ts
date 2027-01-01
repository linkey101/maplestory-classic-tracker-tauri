import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const dataDir = fileURLToPath(new URL('../frontend/public/data/', import.meta.url));

function countFiles(dir: string): number {
  return readdirSync(dir, { withFileTypes: true })
    .reduce((n, e) => n + (e.isDirectory() ? countFiles(join(dir, e.name)) : 1), 0);
}

// Phase 2 exit data gate: the re-sync from Python v0.9.31 must land
// the full asset manifest — 1,124 guide asset files, 1,127 files in
// total (assets + guide-data.json + monsters.json +
// digit-templates-seed.json). Phase 6 added npc-prices.json
// (Python NPC_DROP_PRICES, extracted verbatim) for a total of
// 1,128. v1.0.6 added equip-stats.json — a Tauri-side dataset
// (OSMS Data Explorer equip stats, scripts/sync-equip-stats.mjs),
// NOT part of the Python manifest — for a total of 1,129. If
// Python's data grows, update these numbers from the Python
// manifest, never silently.
test('synced data matches the Python v0.9.31 manifest', () => {
  assert.equal(countFiles(join(dataDir, 'guide-assets')), 1124);
  assert.equal(countFiles(dataDir), 1129);
  const guide = JSON.parse(readFileSync(join(dataDir, 'guide-data.json'), 'utf8'));
  const monsters = JSON.parse(readFileSync(join(dataDir, 'monsters.json'), 'utf8'));
  assert.equal(guide.builds.length, 25);
  // Quests grew Tauri-side from the curated 48 to the full
  // 459-quest catalog (MS-Classic quest database merge, the
  // Quest Helper); the Python manifest still holds the 48.
  assert.equal(guide.quests.length, 459);
  assert.equal(monsters.monsters.length, 72);
  const drops = monsters.monsters.reduce((n: number, m: { drop_items?: unknown[] }) => n + (m.drop_items?.length ?? 0), 0);
  assert.equal(drops, 1402);
});
