// Recorder status contract (programme stage 1): the ONE shape
// the shell's recorder_start / recorder_stop / recorder_status
// commands return and the Settings panel renders. It mirrors
// recorder::RecorderStatus in src-tauri/src/recorder.rs field
// for field; tests/recorder.test.ts pins both sides, because
// v1.0.10 shipped three different shapes and the panel read
// fields off a plain string, rendering "Saved undefined frames
// to undefined".

export interface RecorderStatus {
  recording: boolean;
  frames: number;
  session_id: string;
  dir: string;
  backend: string;
  stop_reason: string | null;
}

/** The shell's stop reason when the user ends a recording
 *  (recorder::USER_STOP_REASON). Any other reason means the
 *  recording ended early and the note must say why. */
export const USER_STOP_REASON = 'stopped by user';

export function recorderStartNote(s: RecorderStatus): string {
  return 'Recording to ' + s.dir + ' (' + s.backend + ')';
}

export function recorderStopNote(s: RecorderStatus): string {
  const base = 'Saved ' + s.frames + ' frames to ' + s.dir;
  return s.stop_reason && s.stop_reason !== USER_STOP_REASON
    ? base + ' · stopped early: ' + s.stop_reason
    : base;
}

export function recorderStatusNote(s: RecorderStatus): string {
  if (s.recording) return 'Recording: ' + s.frames + ' frames (' + s.backend + ')';
  return s.dir ? recorderStopNote(s) : '';
}
