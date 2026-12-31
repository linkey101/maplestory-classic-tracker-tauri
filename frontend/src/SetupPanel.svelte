<script lang="ts">
  // Setup (Phase 6): live reader controls, Auto scan with its
  // checklist, the debug snapshot button (Python's View capture
  // panel, trimmed to this), region calibration, character
  // fields, and the migration from a Python install (automatic
  // on first run since 1.0.2; the manual Import below is the
  // retry/override path). The main screen's Setup button runs
  // the same Auto scan as a one-click path (change note I).
  import { onMount } from 'svelte';
  import { cfg, loadConfig, loadSessionRows, noteSetupComplete, persistConfig, toggleLive, ui } from './state.svelte';
  import { inTauri, invoke } from './tauri';
  import Icon from './Icon.svelte';

  interface ScanResult { checklist: string; identity_applied?: string | null }
  interface MigrationReport {
    source_dir: string;
    verified: boolean;
    verify_notes: string[];
    config: { character: string; class_name: string; quest_done_total: number };
    sessions: { rows: number; session_ids: number; total_exp_gained: number };
    templates: { total: number; digits: Array<[string, number]> };
    imported_session_rows: number;
    imported_templates: number;
    config_imported: boolean;
    skipped: string[];
  }

  let sourcePath = $state('C:\\Projects\\MapleStory Classic Tracker\\data');
  let migration = $state<MigrationReport | null>(null);
  let migrationMsg = $state('');
  let autoMigration = $state<MigrationReport | null>(null);
  let regionKey = $state('exp');
  let regionNums = $state(['', '', '', '']);
  let regionMsg = $state('');

  onMount(async () => {
    // Show the automatic first-run migration's report when
    // one ran at startup, so the import is visible, not magic.
    if (!inTauri()) return;
    try {
      autoMigration = await invoke<MigrationReport | null>('migration_report');
    } catch { /* older shell without the command: stay silent */ }
  });

  async function runAutoScan() {
    if (!inTauri()) { ui.scanResult = 'auto scan needs the Tauri app on Windows'; return; }
    ui.scanResult = 'scanning…';
    try {
      const r = await invoke<ScanResult>('auto_scan');
      ui.scanResult = r.checklist
        + (r.identity_applied ? `\nCharacter set to ${r.identity_applied}.` : '');
      await loadConfig();
      // Regions are known now: current EXP / mesos preview
      // starts without waiting for Start (1.0.6).
      noteSetupComplete();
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
    regionMsg = `Region ${name} cleared. Auto scan can find it again.`;
  }

  function setRegionManual() {
    const nums = regionNums.map(v => parseInt(v, 10));
    // 1.0.2 audit: this used to return silently on bad input,
    // so the Set button looked dead. Every outcome is stated.
    if (nums.some(n => !Number.isFinite(n))) {
      regionMsg = 'Enter all four numbers (x, y, width, height) to set a region.';
      return;
    }
    cfg.value.regions = { ...cfg.value.regions, [regionKey]: nums };
    persistConfig();
    regionMsg = `Region ${regionKey} set to ${nums.join(', ')}.`;
  }

  function setField(key: string, value: string) {
    cfg.value.fields[key] = value;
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
      await loadConfig();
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
    <div class="card-label">Character</div>
    <div class="row">
      <input class="grow" placeholder="Character name" value={cfg.value.fields.character ?? ''}
        onchange={e => setField('character', e.currentTarget.value)} />
      <input class="grow" placeholder="Class e.g. Magician" value={cfg.value.fields.job ?? ''}
        onchange={e => setField('job', e.currentTarget.value)} />
    </div>
    <div class="muted">Auto scan detects these from the screen; typing them here works too.</div>
  </div>

  <div class="group">
    <div class="card-label">Live reader</div>
    <div class="row">
      <button class="btn" onclick={() => void toggleLive()}>
        <Icon name={ui.liveOn ? 'pause' : 'play'} size={14} />{ui.liveOn ? 'Stop live' : 'Start live'}</button>
      <button class="btn" onclick={runAutoScan}><Icon name="scan" size={14} />Auto scan</button>
      <button class="btn" onclick={saveDebugSnapshot}><Icon name="camera" size={14} />Debug snapshot</button>
    </div>
    <div class="muted">{ui.liveStatus}</div>
    {#if ui.scanResult}<div class="muted scan">{ui.scanResult}</div>{/if}
    {#if ui.runtimeProblems.length}
      <div class="checklist"><b>Setup check:</b><br />{#each ui.runtimeProblems as p}{p}<br />{/each}</div>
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
    {#if regionMsg}<div class="muted">{regionMsg}</div>{/if}
  </div>

  <div class="group">
    <div class="card-label">Import from the Python tracker</div>
    {#if autoMigration}
      <div class="muted">Imported automatically on first run from {autoMigration.source_dir}:
        {autoMigration.config.character} · {autoMigration.config.class_name} ·
        {autoMigration.config.quest_done_total} quests checked off ·
        {autoMigration.sessions.rows} session rows · {autoMigration.templates.total} digit templates.</div>
    {/if}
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

  {#if ui.persistError}<div class="muted">{ui.persistError}</div>{/if}
</div>

<style>
  /* No-clipping rules (v1.0.3, Bruno's clipped Setup panel):
   * the panel column is 340 px wide (312 px of content), and
   * everything in here must fit it. Groups and rows can shrink
   * (min-width: 0), rows WRAP instead of pushing past the edge
   * (.btn text is nowrap, so an unwrapped row of buttons used
   * to clip mid-label), inputs flex from a small basis, and
   * long status/path text wraps instead of running off. */
  .panel { padding: 14px; display: grid; gap: 14px; align-content: start; min-width: 0; }
  .panel-head { display: flex; justify-content: space-between; align-items: center; gap: 8px; min-width: 0; }
  .group { display: grid; gap: 8px; min-width: 0; }
  .row { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; min-width: 0; }
  .row .grow { flex: 1 1 128px; min-width: 0; }
  .row select { flex: 0 1 auto; min-width: 0; max-width: 100%; }
  .num { width: 52px; flex: 0 1 52px; min-width: 0; }
  .scan { white-space: pre-line; }
  .muted, .scan, .checklist { overflow-wrap: break-word; }
  .regions { list-style: none; margin: 0; padding: 0; display: grid; gap: 4px; }
  .regions li { display: flex; gap: 8px; align-items: center; min-width: 0; }
  .regions li span:first-child { flex: 1; min-width: 0; overflow-wrap: anywhere; }
</style>
