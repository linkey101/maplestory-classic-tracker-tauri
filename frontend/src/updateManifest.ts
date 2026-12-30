// Update manifest decisions (change note 6, Dec 30, 2026):
// the Python tracker's update flow, as pure logic.
//
// Python's flow: fetch the release manifest, parse it, compare
// its version against the running app, and only then offer the
// download. tauri-plugin-updater does the same steps internally
// (and adds the mandatory minisign signature verification this
// module deliberately does NOT reimplement), against the
// latest.json document that scripts/latest-json.mjs generates
// and scripts/publish-tauri-release.mjs uploads.
//
// This module is the app's own copy of the parse + compare
// steps: updater.ts runs every plugin result through
// isNewerVersion as a sanity gate, and the whole path is unit
// tested against a fixture latest.json (tests/fixtures/
// latest.json) so the check/parse behaviour is proven without
// a published release. End-to-end download/apply still needs a
// real SIGNED release from the publish pipeline — the signing
// private key never ships with the app or this repo's working
// files (see README, "Updates").

export interface LatestJsonPlatform {
  signature: string;
  url: string;
}

export interface LatestJson {
  version: string;
  notes: string;
  pub_date: string;
  platforms: Record<string, LatestJsonPlatform>;
}

export type UpdateEvaluation =
  | { kind: 'available'; version: string; notes: string; url: string }
  | { kind: 'current' }
  | { kind: 'error'; message: string };

const SEMVER_RE = /^(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?$/;

/** Parse strict semver (the Tauri line is strict semver from
 *  1.0.0). Returns null for anything else. */
export function parseSemver(v: string): [number, number, number, string] | null {
  const m = SEMVER_RE.exec(String(v ?? '').trim());
  if (!m) return null;
  return [Number(m[1]), Number(m[2]), Number(m[3]), m[4] ?? ''];
}

/** Semver ordering: -1 / 0 / 1. A prerelease sorts before its
 *  release (1.1.0-beta < 1.1.0); unparseable inputs sort equal
 *  to everything (callers validate first). */
export function compareSemver(a: string, b: string): number {
  const pa = parseSemver(a);
  const pb = parseSemver(b);
  if (!pa || !pb) return 0;
  for (let i = 0; i < 3; i++) {
    if (pa[i] !== pb[i]) return (pa[i] as number) < (pb[i] as number) ? -1 : 1;
  }
  if (pa[3] === pb[3]) return 0;
  if (pa[3] === '') return 1; // release > prerelease
  if (pb[3] === '') return -1;
  return pa[3] < pb[3] ? -1 : 1;
}

export function isNewerVersion(candidate: string, current: string): boolean {
  return compareSemver(candidate, current) > 0;
}

/** Parse + validate a latest.json document (the shape
 *  buildLatestJson emits and the updater plugin consumes).
 *  Throws Error with a readable reason on any defect. */
export function parseLatestJson(text: string): LatestJson {
  let doc: unknown;
  try {
    doc = JSON.parse(text);
  } catch {
    throw new Error('update manifest is not valid JSON');
  }
  if (!doc || typeof doc !== 'object') {
    throw new Error('update manifest is not an object');
  }
  const d = doc as Record<string, unknown>;
  if (typeof d.version !== 'string' || !parseSemver(d.version)) {
    throw new Error('update manifest has no valid semver version');
  }
  if (!d.platforms || typeof d.platforms !== 'object') {
    throw new Error('update manifest has no platforms');
  }
  const platforms: Record<string, LatestJsonPlatform> = {};
  for (const [key, value] of Object.entries(d.platforms as Record<string, unknown>)) {
    const p = value as Record<string, unknown> | null;
    if (!p || typeof p.signature !== 'string' || !p.signature
      || typeof p.url !== 'string' || !p.url) {
      throw new Error(`update manifest platform ${key} is missing signature or url`);
    }
    platforms[key] = { signature: p.signature, url: p.url };
  }
  if (!Object.keys(platforms).length) {
    throw new Error('update manifest has no platforms');
  }
  return {
    version: d.version,
    notes: typeof d.notes === 'string' ? d.notes : '',
    pub_date: typeof d.pub_date === 'string' ? d.pub_date : '',
    platforms,
  };
}

/** The full check decision, Python-style: parse the manifest,
 *  compare versions, select this platform's artifact. */
export function evaluateLatestJson(
  currentVersion: string,
  text: string,
  platformKey = 'windows-x86_64',
): UpdateEvaluation {
  let manifest: LatestJson;
  try {
    manifest = parseLatestJson(text);
  } catch (e) {
    return { kind: 'error', message: (e as Error).message };
  }
  if (!isNewerVersion(manifest.version, currentVersion)) {
    return { kind: 'current' };
  }
  const platform = manifest.platforms[platformKey];
  if (!platform) {
    return { kind: 'error', message: `update ${manifest.version} has no ${platformKey} artifact` };
  }
  return {
    kind: 'available',
    version: manifest.version,
    notes: manifest.notes,
    url: platform.url,
  };
}
