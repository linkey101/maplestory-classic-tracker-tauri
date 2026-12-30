// Copy guide/monster data + assets from the Python app (source of truth)
// into the prototype frontend. Run after any Python data update.
//   node scripts/sync-data.mjs [path-to-python-app]
// With no argument, a missing Python source is not an error when bundled
// data already exists under frontend/public/data (the shipped package
// case): the bundled data is used as-is and this exits 0. An explicitly
// given path that lacks guide-data.json is an error and exits 1.
import { cpSync, existsSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const explicit = process.argv[2];
const src = explicit || join(root, '..', '..', '..', 'maplestory-classic-tracker');
const from = join(src, 'data'), to = join(root, 'frontend', 'public', 'data');
if (!existsSync(join(from, 'guide-data.json'))) {
  if (!explicit && existsSync(join(to, 'guide-data.json'))) {
    console.log(`No guide-data.json under ${from} — using bundled data already in ${to}.`);
    process.exit(0);
  }
  console.error(`No guide-data.json under ${from} — pass the Python app path.`);
  process.exit(1);
}
cpSync(from, to, { recursive: true });
console.log(`Synced ${from} -> ${to}`);
