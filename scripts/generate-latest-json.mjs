#!/usr/bin/env node
// CLI wrapper around latest-json.mjs for the GitHub Actions
// release workflow (.github/workflows/tauri-release.yml).
//
//   node scripts/generate-latest-json.mjs \
//     --version 1.0.1 \
//     --installer "src-tauri/target/release/bundle/nsis/MapleStory Classic Tracker_1.0.1_x64-setup.exe" \
//     [--notes "..."] [--out latest.json]
//
// Reads the bundler's "<installer>.sig" file (emitted when the
// build runs with TAURI_SIGNING_PRIVATE_KEY set and
// bundle.createUpdaterArtifacts on), and writes the latest.json
// the app fetches from the releases repo. The download URL is
// derived from the installer file name via nsisDownloadUrl, so
// it always matches the asset the workflow uploads.

import { readFileSync, writeFileSync } from 'node:fs';
import { basename } from 'node:path';
import { buildLatestJson, nsisDownloadUrl } from './latest-json.mjs';

function arg(name, fallback = null) {
  const i = process.argv.indexOf('--' + name);
  return i >= 0 ? process.argv[i + 1] : fallback;
}

const version = arg('version');
const installer = arg('installer');
const notes = arg('notes', '');
const out = arg('out', 'latest.json');
if (!version || !installer) {
  console.error('required: --version <semver> --installer <path to NSIS exe>');
  process.exit(2);
}

const signature = readFileSync(installer + '.sig', 'utf8');
const latest = buildLatestJson({
  version,
  notes,
  signature,
  url: nsisDownloadUrl(version, basename(installer)),
});
writeFileSync(out, JSON.stringify(latest, null, 2) + '\n');
console.log('wrote', out);
console.log(JSON.stringify(latest, null, 2));
