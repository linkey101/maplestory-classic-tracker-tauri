// Pure label layout for the Stats proportion bar, split from
// StatVisual.svelte so the node test runner can pin the rule
// numerically (same pattern as updateLogic.ts / guideWindow.ts).
//
// The rule (Bruno, Dec 30, 2026 follow-up): EVERY segment's
// value label is centred over its own segment — label x is the
// segment centre, no edge clamping — and all labels share ONE
// baseline row above the bar. The previous layout alternated
// labels between two rows and clamped each label inside the
// card edges, so a wide segment's label (INT 315) read as
// centred while the last segment's label (LUK 47) sat flush
// against the right edge: two different alignment rules.

export interface BarSegment {
  x: number;
  w: number;
  label: string;
  colour: string;
}

export interface BarLabel {
  label: string;
  colour: string;
  /** Label centre x: exactly the segment centre. */
  x: number;
  /** Shared baseline row centre y, identical for every label. */
  y: number;
}

export function barSegmentLabels(segments: BarSegment[], baselineY: number): BarLabel[] {
  return segments.map(seg => ({
    label: seg.label,
    colour: seg.colour,
    x: seg.x + seg.w / 2,
    y: baselineY,
  }));
}
