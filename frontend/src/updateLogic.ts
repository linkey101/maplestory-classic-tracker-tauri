// Pure updater decisions (Phase 7), split from updater.ts so the
// node test runner can exercise them without the Tauri plugin
// packages or the Svelte rune store. updater.ts wires these to
// the real plugin calls and the ui state.

/** Download progress as a whole percent; an unknown total reads 0
 *  until the plugin reports a content length. */
export function updateProgressPercent(downloaded: number, total: number): number {
  if (!total || total <= 0) return 0;
  return Math.min(100, Math.floor((downloaded / total) * 100));
}

/** Which banner (if any) a ui.update.status maps to. */
export function updateBannerKind(status: string): 'none' | 'available' | 'downloading' | 'ready' | 'error' {
  switch (status) {
    case 'available': return 'available';
    case 'downloading': return 'downloading';
    case 'ready': return 'ready';
    case 'error': return 'error';
    default: return 'none';
  }
}

/** Launch-check gate: the launch check runs only in the installed
 *  app and only when the update_notifications setting is on. The
 *  menu check ignores the toggle. There is no periodic/background
 *  check at all (trimmed Dec 29, 2026). */
export function shouldCheckOnLaunch(inApp: boolean, notificationsOn: boolean): boolean {
  return inApp && notificationsOn;
}

/** Human-readable text for anything a Tauri plugin call can
 *  reject with (Dec 30, 2026 follow-up: the banner showed
 *  "Update check failed: undefined"). tauri-plugin-updater
 *  serializes its Rust errors as PLAIN STRINGS, so the rejection
 *  is usually a string, not an Error — reading `.message` off it
 *  gives undefined. Handle strings, Errors, plugin error objects
 *  with or without a `message`, and anything else; the result is
 *  never empty and never the literal "undefined". */
export function formatUpdateError(e: unknown): string {
  if (typeof e === 'string') return e.trim() || 'unknown error';
  if (e instanceof Error) return e.message.trim() || e.name || 'unknown error';
  if (e && typeof e === 'object') {
    const m = (e as { message?: unknown }).message;
    if (typeof m === 'string' && m.trim()) return m;
    try {
      const s = JSON.stringify(e);
      if (s && s !== '{}') return s;
    } catch { /* unserializable object: fall through */ }
    return 'unknown error';
  }
  if (e === null || e === undefined) return 'unknown error';
  return String(e);
}

/** What a failed update check means. `not-published` is the
 *  expected state until the first signed Tauri release exists:
 *  the endpoint (the releases repo's latest.json) answers 404,
 *  and the plugin reports that as ReleaseNotFound — "Could not
 *  fetch a valid release JSON from the remote". That is a calm
 *  "no updates yet", not a failure. A manifest that exists but
 *  lacks this platform is a real defect, so platform/response
 *  wording is NOT classified as not-published. Everything else is
 *  a genuine failure and keeps its formatted reason. */
export type UpdateCheckError =
  | { kind: 'not-published' }
  | { kind: 'failed'; message: string };

export function classifyUpdateCheckError(e: unknown): UpdateCheckError {
  const text = formatUpdateError(e);
  if (/could not fetch a valid release json/i.test(text)) {
    return { kind: 'not-published' };
  }
  if (!/platform|response/i.test(text)
    && (/\b404\b/.test(text) || /not found/i.test(text))) {
    return { kind: 'not-published' };
  }
  return { kind: 'failed', message: text };
}
