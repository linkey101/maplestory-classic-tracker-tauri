#!/usr/bin/env node
// Publish pipeline for the Tauri line (Phase 7) — PREPARED, and
// only ever run with Bruno's explicit approval for a specific
// version. It extends the existing GitHub API helper (the custom
// github-releases connector used for every Python release) rather
// than replacing it: the helper creates the GitHub release and
// uploads the assets; this script adds the Tauri-specific step of
// generating latest.json from the bundler's .sig file.
//
// NOTE (Dec 30, 2026): the primary publish path is now the
// GitHub Actions workflow (.github/workflows/tauri-release.yml
// in the private source repo, tag tauri-v*), documented in
// RELEASES.md. This script remains as the manual fallback for a
// locally built, locally signed installer.
//
// Usage (on the machine holding the BrunoPC build output):
//   TAURI_SIGNING_PRIVATE_KEY_PASSWORD=... node scripts/publish-tauri-release.mjs \
//     --version 1.0.0 \
//     --installer "src-tauri/target/release/bundle/nsis/MapleStory Classic Tracker_1.0.0_x64-setup.exe" \
//     [--notes "..."] [--dry-run]
//
// Expects the .sig file beside the installer (createUpdaterArtifacts
// emits "<installer>.sig"). Uploads, in order: the NSIS installer,
// the .sig, and latest.json. The release tag is v<version> on
// linkey101/maplestory-classic-tracker-tauri-releases, the Tauri
// line's own dedicated releases repo (repos split Dec 30, 2026;
// the Python repos are Python-only).
//
// Signing happens at BUILD time on BrunoPC (cargo tauri build with
// TAURI_SIGNING_PRIVATE_KEY pointing at the vault-held key), not
// here; this script only reads the resulting .sig.

import { readFileSync, writeFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { basename, dirname, join } from 'node:path';
import { buildLatestJson, nsisDownloadUrl, RELEASES_REPO } from './latest-json.mjs';

const HELPER = process.env.GITHUB_RELEASES_HELPER
  ?? '/home/hatch/workspace/custom-connectors/custom.github-releases/bin/github_releases.py';

function arg(name, fallback = null) {
  const i = process.argv.indexOf('--' + name);
  return i >= 0 ? process.argv[i + 1] : fallback;
}

const version = arg('version');
const installer = arg('installer');
const notes = arg('notes', '');
const dryRun = process.argv.includes('--dry-run');
if (!version || !installer) {
  console.error('required: --version <semver> --installer <path to NSIS exe>');
  process.exit(2);
}

const sigPath = installer + '.sig';
const signature = readFileSync(sigPath, 'utf8');
const assetName = basename(installer);
const latest = buildLatestJson({
  version,
  notes,
  signature,
  url: nsisDownloadUrl(version, assetName),
});
const latestPath = join(dirname(installer), 'latest.json');
writeFileSync(latestPath, JSON.stringify(latest, null, 2) + '\n');
console.log('wrote', latestPath);
console.log(JSON.stringify(latest, null, 2));

if (dryRun) {
  console.log('dry run: not publishing');
  process.exit(0);
}

execFileSync('python3', [
  HELPER, 'create-release',
  '--repo', RELEASES_REPO,
  '--tag', 'v' + version,
  '--title', `MapleStory Classic Tracker v${version} (Tauri)`,
  '--notes', notes,
  '--file', installer,
  '--file', sigPath,
  '--file', latestPath,
], { stdio: 'inherit' });
