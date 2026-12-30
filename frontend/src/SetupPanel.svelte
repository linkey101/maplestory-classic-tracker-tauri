<script lang="ts">
  // Setup (Phase 6): live reader controls, Auto scan with its
  // checklist, the debug snapshot button (Python's View capture
  // panel, trimmed to this), region calibration, and the
  // first-run migration from the Python install. The shadow
  // reader's manual toggle is trimmed; promotion runs inside
  // the live reader itself.
  import { cfg, handleLiveSnapshot, loadSessionRows, persistConfig, ui } from './state.svelte';
  import type { LiveSnapshot } from './state.svelte';
  import { inTauri, invoke, listen } from './tauri';
  import Icon from './Icon.svelte';

  interface ScanResult { checklist: string }
  interface MigrationReport {
    verified: boolean;
    verify_notes: string[];
    config: { character: string; class_name: string; quest_done_total: number };
    sessions: { rows: number; session_ids: number; total_exp_gained: number };
    templates: { total: number; digits: Array<[string, number]> };
    imported_session_rows: number;
    imported_templates: number;
    skipped: string[];
  }

  let sourcePath = $state('C:\\Projects\\MapleStory Classic Tracker\\data');
  let migration = $state<MigrationReport | null>(null);
  let migrationMsg = $state('');
  let regionKey = $state('exp');
  let regionNums = $state(['', '', '', '']);

  async function toggleLive() {
    if (!inTauri()) { ui.liveStatus = 'live needs the Tauri app on Windows'; return; }
    try {
      if (!ui.liveOn) {
        await listen<LiveSnapshot>('live-snapshot', handleLiveSnapshot);
        ui.liveStatus = await invoke<string>('live_start');
        ui.liveOn = true;
      } else {
        ui.liveStatus = await invoke<string>('live_stop');
        ui.liveOn = false;
      }
    } catch (e) { ui.liveStatus = 'live error: ' + e; }
  }

  async function runAutoScan() {
    if (!inTauri()) { ui.scanResult = 'auto scan needs the Tauri app on Windows'; return; }
    ui.scanResult = 'scanning…';
    try {
      const r = await invoke<ScanResult>('auto_scan');
      ui.scanResult = r.checklist;
    } catch (e) { ui.scanResult = 'scan error: ' + e; }
  }

  async function saveDebugSnapshot() {
    if (!inTauri()) { ui.scanResult = 'debug snapshot needs the Tauri app on Windows'; return; }
    try {
      const dir = await invoke<string>('live_debug_snapshot');
      ui.scanResult = 'debug snapshot saved to ' + dir;
    } catch (e) { ui.scanResult = 'snapshot error: ' + e; }
  }

  const regionNames = $derived.by(() => {
    const names = new Set<string>([
      ...Object.keys(cfg.value.regions),
      ...Object.keys(cfg.value.regions_relative),
      ...Object.keys(cfg.value.discovered_regions_relative),
    ]);
    return [...names].sort();
  });

  function clearRegion(name: string) {
    delete cfg.value.regions[name];
    delete cfg.value.regions_relative[name];
    cfg.value.regions = { ...cfg.value.regions };
    cfg.value.regions_relative = { ...cfg.value.regions_relative };
    persistConfig();
  }

  function setRegionManual() {
    const nums = regionNums.map(v => parseInt(v, 10));
    if (nums.some(n => !Number.isFinite(n))) return;
    cfg.value.regions = { ...cfg.value.regions, [regionKey]: nums };
    persistConfig();
  }

  async function runMigration() {
    if (!inTauri()) { migrationMsg = 'migration needs the Tauri app on Windows'; return; }
    migrationMsg = 'migrating…';
    try {
      migration = await invoke<MigrationReport>('migrate_python_data_cmd', {
        source: sourcePath || null, force: false,
      });
      migrationMsg = migration.verified ? 'Migration verified.' : 'Migration finished with mismatches, see notes.';
      await loadSessionRows();
    } catch (e) { migrationMsg = 'migration error: ' + e; }
  }
</script>

<div class="panel">
  <div class="panel-head">
    <strong>Setup</strong>
    <button class="btn ghost" onclick={() => (ui.panel = null)}>
      <Icon name="close" size={14} />Close</button>
  </div>

  <div class="group">
    <div class="card-label">Live reader</div>
    <div class="row">
      <button class="btn" onclick={toggleLive}>
        <Icon name={ui.liveOn ? 'pause' : 'play'} size={14} />{ui.liveOn ? 'Stop live' : 'Start live'}</button>
      <button class="btn" onclick={runAutoScan}><Icon name="scan" size={14} />Auto scan</button>
      <button class="btn" onclick={saveDebugSnapshot}><Icon name="camera" size={14} />Debug snapshot</button>
    </div>
    <div class="muted">{ui.liveStatus}</div>
    {#if ui.scanResult}<div class="muted scan">{ui.scanResult}</div>{/if}
    {#if ui.runtimeProblems.length}
      <div><b>Setup check:</b><br />{#each ui.runtimeProblems as p}{p}<br />{/each}</div>
    {:else if ui.runtimeNote}
      <div class="muted">{ui.runtimeNote}</div>
    {/if}
  </div>

  <div class="group">
    <div class="card-label">Regions</div>
    {#if regionNames.length}
      <ul class="regions">
        {#each regionNames as name (name)}
          <li><span>{name}</span>
            <span class="muted">{cfg.value.regions_relative[name] ? 'manual' : 'auto'}</span>
            <button class="btn ghost" onclick={() => clearRegion(name)}>
              <Icon name="close" size={12} />Clear</button></li>
        {/each}
      </ul>
    {:else}<div class="muted">No regions yet. Auto scan finds them.</div>{/if}
    <div class="row">
      <select bind:value={regionKey}>
        {#each ['exp', 'level', 'meso', 'pickup', 'minimap', 'identity'] as k (k)}<option>{k}</option>{/each}
      </select>
      {#each regionNums as _, i (i)}
        <input class="num" bind:value={regionNums[i]} inputmode="numeric"
          placeholder={['x', 'y', 'w', 'h'][i]} />
      {/each}
      <button class="btn" onclick={setRegionManual}><Icon name="check" size={14} />Set</button>
    </div>
    <div class="muted">Manual set takes window-relative pixels, like Python's region fields.</div>
  </div>

  <div class="group">
    <div class="card-label">Import from the Python tracker</div>
    <div class="row">
      <input class="grow" bind:value={sourcePath} />
      <button class="btn" onclick={runMigration}><Icon name="download" size={14} />Import</button>
    </div>
    <div class="muted">Read-only: the Python files are never changed. Sessions and templates merge, so re-running imports nothing twice.</div>
    {#if migrationMsg}<div class="muted">{migrationMsg}</div>{/if}
    {#if migration}
      <div class="muted">
        {migration.config.character} · {migration.config.class_name} ·
        {migration.config.quest_done_total} quests checked off<br />
        Sessions: {migration.sessions.rows} rows · {migration.sessions.session_ids} sessions ·
        {migration.sessions.total_exp_gained.toLocaleString('en-CA')} EXP total<br />
        Templates: {migration.templates.total} across {migration.templates.digits.length} digits ·
        imported {migration.imported_session_rows} rows, {migration.imported_templates} templates<br />
        {#each migration.verify_notes as n}{n}<br />{/each}
        {#each migration.skipped as s2}{s2}<br />{/each}
      </div>
    {/if}
  </div>
</div>

<style>
  .panel { padding: 14px; display: grid; gap: 14px; align-content: start; }
  .panel-head { display: flex; justify-content: space-between; align-items: center; }
  .group { display: grid; gap: 8px; }
  .row { display: flex; gap: 8px; align-items: center; }
  .row .grow { flex: 1; }
  .num { width: 56px; }
  .scan { white-space: pre-line; }
  .regions { list-style: none; margin: 0; padding: 0; display: grid; gap: 4px; }
  .regions li { display: flex; gap: 8px; align-items: center; }
  .regions li span:first-child { flex: 1; }
</style>
