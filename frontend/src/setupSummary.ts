// Setup result + live status wording (Dec 31, 2026 rework).
// Pure functions so the npm tests can pin the behaviour: the
// one-click Setup message is built from the scan's per-region
// verification results, never from a blanket region count,
// and the live status line names a failing EXP read instead
// of claiming the screen is being read.

export interface ScanItemView {
  key: string;
  label: string;
  found: boolean;
  verified: boolean;
  value: string;
  note: string;
}

/** Core regions, in report order. */
const CORE_KEYS = ['exp', 'level', 'pickup', 'meso'];

/** Plain-language per-region Setup summary: each core region
 *  is "verified" (a verification read proved it), "located
 *  but unverified" (derived/saved, no proof yet), or "not
 *  found", with the scan's reason attached. */
export function setupSummary(items: ScanItemView[]): string {
  const by = new Map(items.map(i => [i.key, i]));
  const parts: string[] = [];
  for (const key of CORE_KEYS) {
    const it = by.get(key);
    if (!it) continue;
    if (it.verified) {
      parts.push(`${it.label} verified${it.value ? ` (${it.value})` : ''}`);
    } else if (it.found) {
      parts.push(`${it.label} located but unverified${it.note ? ` - ${it.note}` : ''}`);
    } else {
      parts.push(`${it.label} not found${it.note ? ` - ${it.note}` : ''}`);
    }
  }
  const allVerified = CORE_KEYS.every(k => by.get(k)?.verified);
  return (allVerified ? 'Setup complete · ' : 'Setup finished with gaps · ')
    + parts.join(' · ');
}

/** The live status line: an error wins; a failing EXP part
 *  (the engine's part_status carries "exp: <reason>") is
 *  named in plain language; only a healthy read may claim
 *  the screen is being read. */
export function liveStatusText(s: { error?: string | null; part_status: string }): string {
  if (s.error) return s.error;
  if (s.part_status.includes('exp:')) return 'live · EXP not reading - try Setup again';
  return 'live · reading the screen';
}
