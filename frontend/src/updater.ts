// Updater (Phase 7, PARITY 9.1/9.2): tauri-plugin-updater against
// the Tauri line's own dedicated public releases repo
// (linkey101/maplestory-classic-tracker-tauri-releases; the repos
// were split Dec 30, 2026, so the Python channel's repos stay
// Python-only) — the endpoint in tauri.conf.json points at that
// repo's latest.json, which only the Tauri publish pipeline
// writes (scripts/publish-tauri-release.mjs).
//
// UX rules (Python parity + the Dec 29, 2026 trims): check on
// launch and from the menu only — no background/periodic checks,
// no gear dot, no system balloon. Nothing downloads until Bruno
// clicks the banner button; the banner is passive (never a modal,
// never a mid-session prompt); install ends in a Restart button
// that relaunches through the process plugin. Signature
// verification is the plugin's own minisign check and cannot be
// disabled (RESEARCH.md §5).
//
// Change note 6 (Dec 30, 2026) completed the Python-parity
// surface: the check runs on launch (setting-gated) and manually
// from BOTH the hamburger menu and Settings, the banner carries
// the new version AND its release notes, and every plugin result
// is re-gated through the app's own fixture-tested manifest
// logic (updateManifest.ts). End-to-end download/apply requires
// a real signed release on the repo's latest.json, produced
// only by the publish pipeline (scripts/publish-tauri-release
// .mjs) — local builds are unsigned by design and their checks
// correctly find nothing installable yet.

import { check, type Update } from '@tauri-apps/plugin-updater';
import { relaunch } from '@tauri-apps/plugin-process';
import { inTauri } from './tauri';
import { cfg, ui } from './state.svelte';
import {
  classifyUpdateCheckError, formatUpdateError, shouldCheckOnLaunch,
  updateProgressPercent,
} from './updateLogic';
import { isNewerVersion } from './updateManifest';
import { APP_VERSION } from './version';

export { updateBannerKind } from './updateLogic';

let pending: Update | null = null;

function setUpdate(patch: Partial<typeof ui.update>): void {
  ui.update = { ...ui.update, ...patch };
}

/**
 * Run one update check. `manual` is the menu entry: it reports
 * "up to date" back through ui.updateNote. The launch call is
 * silent unless an update exists (and only runs at all when the
 * update_notifications setting is on — the caller enforces that).
 * Genuine errors land in the banner only for manual checks; a
 * failed launch check just returns to idle. "No release
 * published yet" (endpoint 404) is not an error at all: manual
 * checks report it through ui.updateNote like "up to date".
 */
export async function checkForUpdates(manual: boolean): Promise<void> {
  if (!inTauri()) {
    if (manual) {
      ui.updateNote = 'Update checks run in the installed app.';
      setTimeout(() => { ui.updateNote = ''; }, 4000);
    }
    return;
  }
  if (ui.update.status === 'checking' || ui.update.status === 'downloading') return;
  setUpdate({ status: 'checking', message: '' });
  try {
    const update = await check();
    // Sanity gate (change note 6): the plugin compares against
    // the bundle version internally; re-checking its answer
    // against APP_VERSION with the app's own semver logic
    // (updateManifest.ts, fixture-tested) keeps a malformed or
    // stale manifest from ever surfacing as an "update".
    if (update && isNewerVersion(update.version, APP_VERSION)) {
      pending = update;
      setUpdate({
        status: 'available', version: update.version,
        notes: update.body ?? '', percent: 0,
      });
    } else {
      pending = null;
      setUpdate({ status: 'idle', version: '', notes: '' });
      if (manual) {
        ui.updateNote = `You are up to date (v${APP_VERSION}).`;
        setTimeout(() => { ui.updateNote = ''; }, 4000);
      }
    }
  } catch (e) {
    // Plugin rejections are plain strings, not Errors — never
    // read `.message` off them (the "failed: undefined" bug,
    // Dec 30, 2026). A 404 / ReleaseNotFound means no Tauri
    // release has been published yet: calm, not a failure.
    const verdict = classifyUpdateCheckError(e);
    pending = null;
    if (verdict.kind === 'not-published') {
      setUpdate({ status: 'idle', version: '', notes: '' });
      if (manual) {
        ui.updateNote = 'No updates available yet.';
        setTimeout(() => { ui.updateNote = ''; }, 4000);
      }
    } else {
      setUpdate(manual
        ? { status: 'error', message: 'Update check failed: ' + verdict.message }
        : { status: 'idle' });
    }
  }
}

/** Download + install the pending update (banner button click —
 *  the only path that ever downloads). Ends at status 'ready';
 *  restarting is a separate click so nothing relaunches under
 *  Bruno mid-session. */
export async function installPendingUpdate(): Promise<void> {
  if (!pending) return;
  const update = pending;
  setUpdate({ status: 'downloading', percent: 0 });
  let downloaded = 0;
  let total = 0;
  try {
    await update.downloadAndInstall((event) => {
      if (event.event === 'Started') {
        total = event.data.contentLength ?? 0;
      } else if (event.event === 'Progress') {
        downloaded += event.data.chunkLength;
        setUpdate({ percent: updateProgressPercent(downloaded, total) });
      }
    });
    setUpdate({ status: 'ready', percent: 100 });
  } catch (e) {
    setUpdate({ status: 'error', message: 'Update failed: ' + formatUpdateError(e) });
  }
}

export async function restartToUpdatedApp(): Promise<void> {
  await relaunch();
}

export function dismissUpdate(): void {
  setUpdate({ status: 'dismissed' });
}

export function launchUpdateCheck(): void {
  if (shouldCheckOnLaunch(inTauri(), cfg.value.settings.update_notifications)) {
    void checkForUpdates(false);
  }
}
