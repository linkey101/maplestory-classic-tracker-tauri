<script lang="ts">
  // Settings (Phase 6): only the Tracking and App groups from
  // Python's Settings dialog, plus the Advanced disclosure with
  // the idle pause and poll interval. Goal/potion/hotkey/compact
  // settings are trimmed from the Tauri app on purpose (their
  // config keys still round-trip untouched).
  import { cfg, persistConfig, ui } from './state.svelte';
  import { inTauri, invoke, setAlwaysOnTop } from './tauri';
  import {
    recorderStartNote,
    recorderStatusNote,
    recorderStopNote,
    type RecorderStatus,
  } from './recorder';
  import { checkForUpdates } from './updater';
  import { APP_VERSION } from './version';
  import Icon from './Icon.svelte';

  let advancedOpen = $state(false);
  let savedNote = $state('');

  function setBool(key: 'auto_detect' | 'auto_meso' | 'auto_regions' | 'level_sound' | 'update_notifications' | 'always_on_top', value: boolean) {
    cfg.value.settings[key] = value;
    persistConfig();
    if (key === 'always_on_top' && inTauri()) {
      // 1.0.2 audit: this call used to optional-chain through
      // the bridge and swallow rejections, so the toggle could
      // look on while the window never changed. Failures now
      // surface next to the update check line.
      setAlwaysOnTop(value).catch((e) => {
        ui.updateNote = 'Always on top could not be applied: ' + e;
      });
    }
  }

  function setField(key: string, value: string) {
    cfg.value.fields[key] = value;
    persistConfig();
    savedNote = 'Saved';
  }

  // Capture (2027-01-01 programme): backend switch
  // for the WGC-vs-legacy A/B and the frame recorder that
  // collects the evaluation corpus on this PC. New-pipeline only;
  // the default stays on the legacy backend until WGC proves
  // itself against the real game window.
  //
  // v1.0.10 post-mortem: the switch sent `{ backend }` to a
  // command whose parameter was named `name`, so Tauri rejected
  // every call and the selection never applied (the select
  // showed the choice; the shell stayed on legacy), and the
  // recorder notes read fields off string results, rendering
  // "Saved undefined frames to undefined". The switch now
  // applies first and only then updates the select, and the
  // recorder renders the one RecorderStatus shape
  // (./recorder.ts) all three recorder commands return.
  let captureBackend = $state('legacy');
  let recorderNote = $state('');
  let recording = $state(false);

  async function loadCaptureState() {
    if (!inTauri()) return;
    try {
      captureBackend = await invoke<string>('capture_backend_get');
      const status = await invoke<RecorderStatus>('recorder_status');
      recording = status.recording;
      if (status.recording || status.frames > 0) recorderNote = recorderStatusNote(status);
    } catch {
      // Older shell without these commands: stay silent.
    }
  }
  void loadCaptureState();

  async function setCaptureBackend(backend: string) {
    if (!inTauri()) {
      captureBackend = backend;
      return;
    }
    try {
      captureBackend = await invoke<string>('capture_backend_set', { backend });
    } catch (e) {
      recorderNote = 'Backend switch failed: ' + e;
      try {
        captureBackend = await invoke<string>('capture_backend_get');
      } catch {
        // Keep the previous selection if even the read fails.
      }
    }
  }

  async function toggleRecorder() {
    if (!inTauri()) return;
    try {
      if (recording) {
        const done = await invoke<RecorderStatus>('recorder_stop');
        recording = done.recording;
        recorderNote = recorderStopNote(done);
      } else {
        const started = await invoke<RecorderStatus>('recorder_start');
        recording = started.recording;
        recorderNote = recorderStartNote(started);
      }
    } catch (e) {
      recorderNote = 'Recorder: ' + e;
    }
  }
</script>

<div class="panel">
  <div class="panel-head">
    <strong>Settings</strong>
    <button class="btn ghost" onclick={() => (ui.panel = null)}>
      <Icon name="close" size={14} />Close</button>
  </div>

  <div class="group">
    <div class="card-label">Tracking</div>
    <label class="row"><input type="checkbox" checked={cfg.value.settings.auto_detect}
      onchange={e => setBool('auto_detect', e.currentTarget.checked)} /> Auto-detect monster</label>
    <label class="row"><input type="checkbox" checked={cfg.value.settings.auto_meso}
      onchange={e => setBool('auto_meso', e.currentTarget.checked)} /> Track mesos from inventory</label>
    <label class="row"><input type="checkbox" checked={cfg.value.settings.auto_regions}
      onchange={e => setBool('auto_regions', e.currentTarget.checked)} /> Auto-find screen regions</label>
  </div>

  <div class="group">
    <div class="card-label">App</div>
    <label class="row"><input type="checkbox" checked={cfg.value.settings.level_sound}
      onchange={e => setBool('level_sound', e.currentTarget.checked)} /> Level-up sound</label>
    <label class="row"><input type="checkbox" checked={cfg.value.settings.always_on_top}
      onchange={e => setBool('always_on_top', e.currentTarget.checked)} /> Always on top</label>
    <label class="row"><input type="checkbox" checked={cfg.value.settings.update_notifications}
      onchange={e => setBool('update_notifications', e.currentTarget.checked)} /> Update notifications</label>
    <div class="row">
      <button class="btn" onclick={() => void checkForUpdates(true)}>
        <Icon name="download" size={14} />Check for updates</button>
      {#if ui.updateNote}<span class="muted">{ui.updateNote}</span>
      {:else if ui.update.status === 'error'}<span class="muted">{ui.update.message}</span>{/if}
    </div>
    <div class="muted version">Version {APP_VERSION}</div>
  </div>

  <div class="group">
    <div class="card-label">Capture</div>
    <div class="row">
      <label>Backend
        <select value={captureBackend} onchange={e => void setCaptureBackend(e.currentTarget.value)}>
          <option value="legacy">Legacy (PrintWindow)</option>
          <option value="wgc">Windows Graphics Capture</option>
        </select></label>
    </div>
    <div class="row">
      <button class="btn" onclick={() => void toggleRecorder()}>
        {recording ? 'Stop recording' : 'Record frames'}</button>
      {#if recorderNote}<span class="muted">{recorderNote}</span>{/if}
    </div>
  </div>

  <div class="group">
    <button class="btn ghost adv" onclick={() => (advancedOpen = !advancedOpen)}>
      {advancedOpen ? '▾' : '▸'} Advanced</button>
    {#if advancedOpen}
      <div class="fields">
        <label>Idle pause (seconds)
          <input inputmode="numeric" value={cfg.value.fields.idle_timeout ?? '60'}
            onchange={e => setField('idle_timeout', e.currentTarget.value)} /></label>
        <label>Poll interval (ms)
          <input inputmode="numeric" value={cfg.value.fields.poll_ms ?? '300'}
            onchange={e => setField('poll_ms', e.currentTarget.value)} /></label>
        {#if savedNote}<span class="muted">{savedNote}</span>{/if}
      </div>
    {/if}
  </div>

  {#if ui.persistError}<div class="muted">{ui.persistError}</div>{/if}
</div>

<style>
  /* Same no-clipping rules as the Setup panel (v1.0.3): the
   * shared 340 px column leaves 312 px of content; groups and
   * rows shrink (min-width: 0), rows wrap, and long notes
   * (update messages can be whole sentences) wrap inside the
   * row instead of pushing it past the edge. */
  .panel { padding: 14px; display: grid; gap: 14px; align-content: start; min-width: 0; }
  .panel-head { display: flex; justify-content: space-between; align-items: center; gap: 8px; min-width: 0; }
  .group { display: grid; gap: 8px; min-width: 0; }
  .row { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; min-width: 0; }
  .row .muted { flex: 1 1 120px; min-width: 0; }
  .muted { overflow-wrap: break-word; }
  .adv { justify-self: start; padding-left: 0; }
  .fields { display: grid; gap: 8px; min-width: 0; }
  .fields label { display: grid; gap: 4px; color: var(--muted); font-size: var(--small); min-width: 0; }
  .fields input { min-width: 0; }
  .version { margin-top: 4px; }
</style>
