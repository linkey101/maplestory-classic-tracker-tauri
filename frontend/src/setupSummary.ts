// Setup result + live status wording (Dec 31, 2026 rework;
// read-back semantics Jan 1, 2027). Pure functions so the npm
// tests can pin the behaviour: the one-click Setup message is
// built from the scan's per-field read-back results, never
// from a blanket region count, and the live status line names
// a failing EXP read instead of claiming the screen is being
// read.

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

/** Plain-language per-field Setup summary: each core field
 *  is "verified" (the read-back just now proved it: for EXP
 *  the digits, bracket percent and bar fill agreed; for the
 *  level, EXP derived it), "located but unverified" (read or
 *  located, no proof yet - a badge-only level always lands
 *  here), or "not found", with the scan's reason attached. */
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
 *  named in plain language; a sustained anchor miss (the
 *  pipeline fell back to the backup reader) is named too;
 *  only a healthy read may claim the screen is being read. */
export function liveStatusText(s: { error?: string | null; part_status: string }): string {
  if (s.error) return s.error;
  if (s.part_status.includes('exp:')) return 'live · EXP not reading - try Setup again';
  if (s.part_status.includes('anchor:')) return 'live · status bar not found - using the backup reader';
  return 'live · reading the screen';
}
