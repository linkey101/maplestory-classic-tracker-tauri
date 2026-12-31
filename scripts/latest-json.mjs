// latest.json builder for the Tauri update channel (Phase 7).
//
// The Tauri line updates through tauri-plugin-updater from a
// `latest.json` manifest on its OWN single public repo
// (linkey101/maplestory-classic-tracker-tauri — Bruno first
// split the repos Dec 30, 2026, then the same day merged the
// Tauri line back into one public repo holding both the source
// and the releases, accepting that the source is public; the
// Python channel's repos stay Python-only), at the stable URL
//   https://github.com/linkey101/maplestory-classic-tracker-tauri/releases/latest/download/latest.json
// which is the endpoint configured in tauri.conf.json.
//
// The `signature` field is the verbatim contents of the `.sig`
// file the Tauri bundler emits next to the NSIS installer when
// bundle.createUpdaterArtifacts is on (a base64 minisign
// signature). The updater verifies it against the pubkey in
// tauri.conf.json on every download; a mismatch aborts the
// install. Never hand-edit a signature.

export const RELEASES_REPO = 'linkey101/maplestory-classic-tracker-tauri';
export const LATEST_JSON_URL =
  `https://github.com/${RELEASES_REPO}/releases/latest/download/latest.json`;

/** Asset file name the NSIS build produces for a version (Tauri
 *  bundler naming for this productName). Verified against the
 *  BrunoPC build of Dec 30, 2026, which produced
 *  "MapleStory Classic Tracker_1.0.0_x64-setup.exe" — the name
 *  lost its "(Tauri prototype)" suffix in the Dec 30 rename, and
 *  the GitHub Actions workflow (.github/workflows/
 *  tauri-release.yml) globs for exactly this shape. If the
 *  bundler's naming changes, this is the one place that must
 *  follow. */
export function nsisAssetName(version) {
  return `MapleStory Classic Tracker_${version}_x64-setup.exe`;
}

/** The name GitHub actually stores for an uploaded release
 *  asset: spaces in the file name become dots on upload.
 *  Observed on the real v1.0.1 and v1.0.2 releases
 *  (Dec 30, 2026): the bundler's
 *  "MapleStory Classic Tracker_1.0.2_x64-setup.exe" landed on
 *  the release as "MapleStory.Classic.Tracker_1.0.2_x64-setup.exe",
 *  and only the dotted URL resolves — the spaced one 404s,
 *  which silently breaks the updater's download. Download
 *  URLs must therefore be built from this name, never from
 *  the on-disk file name. */
export function githubAssetName(assetName) {
  return assetName.replace(/ /g, '.');
}

export function nsisDownloadUrl(version, assetName = nsisAssetName(version)) {
  return `https://github.com/${RELEASES_REPO}/releases/download/v${version}/${encodeURIComponent(githubAssetName(assetName))}`;
}

/**
 * Build the latest.json document. `signature` is the .sig file
 * contents (trimmed). Platform key windows-x86_64 is what the
 * updater asks for on 64-bit Windows NSIS installs.
 */
export function buildLatestJson({ version, notes = '', pubDate, signature, url }) {
  if (!/^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/.test(version)) {
    throw new Error(`version must be strict semver, got: ${version}`);
  }
  if (!signature || typeof signature !== 'string') {
    throw new Error('signature (the .sig file contents) is required');
  }
  if (!url) throw new Error('platform download url is required');
  return {
    version,
    notes,
    pub_date: (pubDate instanceof Date ? pubDate : new Date(pubDate ?? Date.now())).toISOString(),
    platforms: {
      'windows-x86_64': {
        signature: signature.trim(),
        url,
      },
    },
  };
}
