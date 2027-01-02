// Recorder fix (v1.0.10 post-mortem, 2027-01-01): Bruno set
// the backend to Windows Graphics Capture, pressed Record
// frames, and did not stop it — the recording stopped on its
// own after ~3.5 minutes, its folder was named "-legacy", and
// the Settings note read "Saved undefined frames to undefined".
//
// Root causes pinned here so they cannot come back:
//  1. The recorder worker swallowed every write/capture
//     error, so the first failure silently ended frame
//     production while the app still claimed to be recording,
//     and nothing was ever written to the diagnostics log.
//     The session loop now lives in recorder::run_session and
//     every exit path finalizes with a stop reason + a
//     recorder_start/recorder_stop diagnostics entry
//     (behavioural proofs: the standalone recorder probe).
//  2. recorder_start returned a session-id string and
//     recorder_stop a prose string while the panel read
//     .frames/.dir off them; recorder_status returned
//     `recording` while the panel read `.running`. All three
//     commands now return the one RecorderStatus shape.
//  3. capture_backend_set's parameter was named `name` while
//     the panel sent `{ backend }`; Tauri matches invoke args
//     by name and rejects the call before the body runs, so
//     the switch never applied and the recorder truthfully
//     used/labelled the still-active legacy backend.
//     Resolution (Jan 1, 2027): the legacy capture path and
//     the backend switch were removed entirely — Windows
//     Graphics Capture is the only capture method, so there
//     is no selection left to misapply or mislabel.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import {
  recorderStartNote,
  recorderStatusNote,
  recorderStopNote,
  USER_STOP_REASON,
  type RecorderStatus,
} from '../frontend/src/recorder.ts';

const read = (rel: string) => readFileSync(new URL(rel, import.meta.url), 'utf8');

const status = (over: Partial<RecorderStatus>): RecorderStatus => ({
  recording: false,
  frames: 0,
  session_id: '1798837634009-wgc',
  dir: 'C:\\Users\\bruno\\AppData\\Roaming\\ca.clowdiacreates.maplestory-tracker\\recordings\\1798837634009-wgc',
  backend: 'wgc',
  stop_reason: null,
  ...over,
});

// ---- Note rendering: real values, real reasons.

test('recorder note: user stop renders the plain saved line', () => {
  const note = recorderStopNote(status({ frames: 1042, stop_reason: USER_STOP_REASON }));
  assert.equal(
    note,
    'Saved 1042 frames to C:\\Users\\bruno\\AppData\\Roaming\\ca.clowdiacreates.maplestory-tracker\\recordings\\1798837634009-wgc',
  );
  assert.ok(!note.includes('undefined'), note);
});

test('recorder note: an early stop names its reason', () => {
  const note = recorderStopNote(
    status({ frames: 12, stop_reason: 'frame write failed: recorder: disk full' }),
  );
  assert.ok(note.startsWith('Saved 12 frames to '), note);
  assert.ok(note.includes(' · stopped early: frame write failed: recorder: disk full'), note);
});

test('recorder note: start and live status name the folder and backend', () => {
  const s = status({ recording: true, frames: 30 });
  assert.equal(
    recorderStartNote(s),
    'Recording to C:\\Users\\bruno\\AppData\\Roaming\\ca.clowdiacreates.maplestory-tracker\\recordings\\1798837634009-wgc (wgc)',
  );
  assert.equal(recorderStatusNote(s), 'Recording: 30 frames (wgc)');
  assert.equal(
    recorderStatusNote(status({ dir: '', session_id: '', backend: '', frames: 0 })),
    '',
  );
});

test('recorder note: the user-stop string matches the shell constant', () => {
  const rust = read('../src-tauri/src/recorder.rs');
  assert.ok(
    rust.includes('pub const USER_STOP_REASON: &str = "stopped by user";'),
    'the shell USER_STOP_REASON drifted from the frontend one',
  );
  assert.equal(USER_STOP_REASON, 'stopped by user');
});

// ---- The cross-layer contract: one status shape.

test('recorder contract: the Rust status struct and the TS interface carry the same fields', () => {
  const rust = read('../src-tauri/src/recorder.rs');
  const ts = read('../frontend/src/recorder.ts');
  for (const field of ['recording', 'frames', 'session_id', 'dir', 'backend', 'stop_reason']) {
    assert.ok(rust.includes(`pub ${field}:`), `RecorderStatus lacks ${field}`);
    assert.ok(ts.includes(`${field}:`), `RecorderStatus interface lacks ${field}`);
  }
  assert.ok(rust.includes('pub struct RecorderStatus'), 'the shared status struct is missing');
});

test('recorder contract: all three shell commands return the shared status', () => {
  const lib = read('../src-tauri/src/lib.rs');
  assert.ok(
    lib.includes('fn recorder_start(\n    app: tauri::AppHandle,\n    state: tauri::State<\'_, AppState>,\n) -> Result<recorder::RecorderStatus, String>'),
    'recorder_start does not return RecorderStatus',
  );
  assert.ok(
    lib.includes('fn recorder_stop(state: tauri::State<\'_, AppState>) -> recorder::RecorderStatus'),
    'recorder_stop does not return RecorderStatus',
  );
  assert.ok(
    lib.includes('fn recorder_status(state: tauri::State<\'_, AppState>) -> recorder::RecorderStatus'),
    'recorder_status does not return RecorderStatus',
  );
  assert.ok(!lib.includes('"recorded {} frames to {}"'), 'the prose stop string is back');
});

test('recorder contract: the panel renders the shared status, not ad-hoc fields', () => {
  const panel = read('../frontend/src/SettingsPanel.svelte');
  assert.ok(panel.includes("invoke<RecorderStatus>('recorder_start')"), 'start is not typed');
  assert.ok(panel.includes("invoke<RecorderStatus>('recorder_stop')"), 'stop is not typed');
  assert.ok(panel.includes("invoke<RecorderStatus>('recorder_status')"), 'status is not typed');
  assert.ok(panel.includes('status.recording'), 'the panel does not read .recording');
  assert.ok(!panel.includes('status.running'), 'the panel reads the nonexistent .running again');
  assert.ok(!panel.includes('invoke<{ frames: number; dir: string }>'), 'the ad-hoc stop shape is back');
  assert.ok(!panel.includes("invoke<{ dir: string }>('recorder_start'"), 'the ad-hoc start shape is back');
  assert.ok(!panel.includes("'Saved ' + done.frames"), 'the hand-built saved line is back');
});

// ---- Capture method: exactly one, and it is WGC.

test('capture removal: no backend switch or legacy path survives', () => {
  const lib = read('../src-tauri/src/lib.rs');
  assert.ok(!lib.includes('capture_backend_set'), 'the backend switch command is back');
  assert.ok(!lib.includes('capture_backend_get'), 'the backend read command is back');
  const panel = read('../frontend/src/SettingsPanel.svelte');
  assert.ok(!panel.includes('capture_backend'), 'the panel still talks to a backend switch');
  assert.ok(!panel.includes('Legacy (PrintWindow)'), 'the backend dropdown is back');
  const capture = read('../src-tauri/src/capture.rs');
  // (The module doc names the removed APIs in prose; pin the
  // FFI declarations themselves.)
  assert.ok(!capture.includes('fn PrintWindow'), 'the legacy PrintWindow path is back');
  assert.ok(!capture.includes('fn BitBlt'), 'the legacy BitBlt path is back');
  assert.ok(
    capture.includes('crate::wgc::capture_latest'),
    'capture_window no longer routes to Windows Graphics Capture',
  );
  const config = read('../src-tauri/src/config.rs');
  assert.ok(
    config.includes('settings.remove("capture_backend")'),
    'the dead capture_backend key is persisted again',
  );
});

test('backend truth: the recorder captures WGC and logs the session', () => {
  const lib = read('../src-tauri/src/lib.rs');
  assert.ok(
    lib.includes('capture::CAPTURE_METHOD'),
    'the recorder does not name its captures with the one capture method',
  );
  assert.ok(
    lib.includes('capture::capture_window(&win)'),
    'the recorder worker does not capture through capture_window',
  );
  const rust = read('../src-tauri/src/recorder.rs');
  assert.ok(rust.includes('"recorder_start"'), 'recorder_start diagnostics entry missing');
  assert.ok(rust.includes('"recorder_stop"'), 'recorder_stop diagnostics entry missing');
  assert.ok(
    rust.includes('pub fn run_session'),
    'the session loop is not in recorder.rs where it can be probed',
  );
  assert.ok(
    !rust.includes('Err(_) => {}'),
    'a swallowed error path is back in the recorder',
  );
});

// ---- Frame size: strongest compression, lossless alpha drop.

test('frame png: strongest compression with the opaque-alpha RGB path', () => {
  const rust = read('../src-tauri/src/recorder.rs');
  assert.ok(rust.includes('png::Compression::Best'), 'write_png is not at Compression::Best');
  assert.ok(rust.includes('png::AdaptiveFilterType::Adaptive'), 'write_png does not set the adaptive filter');
  assert.ok(rust.includes('png::ColorType::Rgb'), 'the opaque-frame RGB path is missing');
  assert.ok(rust.includes('px[3] == 255'), 'the opacity check is missing');
});
