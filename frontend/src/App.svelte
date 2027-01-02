<script lang="ts">
  import { onMount } from 'svelte';
  import { fmt } from './core';
  import type { GuideData, Monster } from './data';
  import { inTauri, invoke } from './tauri';
  import {
    bump, cfg, equipStatsData, loadConfig, loadSessionRows, noteSetupComplete,
    npcData, pendingBuildId,
    resetSession, selectBuild, session, setGuideOpen, ui,
  } from './state.svelte';
  import {
    checkForUpdates, dismissUpdate, installPendingUpdate, launchUpdateCheck,
    restartToUpdatedApp, updateBannerKind,
  } from './updater';
  import { applyGuideWindow } from './guideWindow';
  import Icon from './Icon.svelte';
  import TrackerColumn from './TrackerColumn.svelte';
  import Guide from './Guide.svelte';
  import SettingsPanel from './SettingsPanel.svelte';
  import SetupPanel from './SetupPanel.svelte';
  import GearTipHost from './GearTipHost.svelte';

  let guide = $state<GuideData | null>(null);
  let monsters = $state<Monster[]>([]);
  let loadError = $state('');

  // Splash (PARITY 3.8): a pure loading cover. Content mounts
  // behind it from the first frame, so layout is final before the
  // reveal (the v0.9.22 finalize-before-reveal rule); the cover
  // fades the moment loading finishes — there is NO minimum
  // duration (trimmed Dec 29, 2026) — and a click dismisses it
  // immediately.
  let ready = $state(false);
  let splashGone = $state(false);

  // Window width follows the guide (change note 8): opening
  // widens by the guide's contribution, closing shrinks back to
  // the tracker column. The sizer arms only after the config
  // has loaded — the loaded guide_open value is the baseline
  // (the shipped window size is the with-guide size), so the
  // first effect run never resizes; later toggles do.
  let guideSizerArmed = false;
  $effect(() => {
    const open = ui.guideOpen;
    if (!guideSizerArmed) return;
    void applyGuideWindow(open);
  });

  // Guide reveal (PARITY 3.1): the section mounts hidden for one
  // frame so its layout is final, then the slide transition runs;
  // closing reverses the transition before unmounting.
  let guideMounted = $state(false);
  let guideShown = $state(false);
  let guideUnmountTimer: ReturnType<typeof setTimeout> | null = null;
  $effect(() => {
    if (ui.guideOpen && guide) {
      if (guideUnmountTimer) { clearTimeout(guideUnmountTimer); guideUnmountTimer = null; }
      guideMounted = true;
      const raf = requestAnimationFrame(() =>
        requestAnimationFrame(() => { guideShown = true; }));
      return () => cancelAnimationFrame(raf);
    }
    guideShown = false;
    if (guideMounted && !guideUnmountTimer) {
      guideUnmountTimer = setTimeout(() => {
        guideMounted = false; guideUnmountTimer = null;
      }, 260);
    }
  });

  const bannerKind = $derived(updateBannerKind(ui.update.status));

  interface DataPayload { guide: string; monsters: string }
  interface RuntimeCheck { problems?: string[]; tesseract_bundled?: boolean }

  async function loadData(): Promise<{ guide: GuideData; monsters: Monster[] }> {
    if (inTauri()) {
      // Tauri: Rust serves the bundled JSON, proves the IPC path.
      try {
        const d = await invoke<DataPayload>('load_data');
        return { guide: JSON.parse(d.guide) as GuideData, monsters: (JSON.parse(d.monsters) as { monsters: Monster[] }).monsters };
      } catch { /* fall through to the bundled fetch */ }
    }
    const [g, m] = await Promise.all([
      fetch('data/guide-data.json').then(r => r.json()),
      fetch('data/monsters.json').then(r => r.json()),
    ]);
    return { guide: g as GuideData, monsters: (m as { monsters: Monster[] }).monsters };
  }

  async function runtimeSelfCheck() {
    if (!inTauri()) return; // web preview: nothing to check
    try {
      const r = await invoke<RuntimeCheck>('runtime_check');
      if (r.problems?.length) ui.runtimeProblems = r.problems;
      else ui.runtimeNote = `Setup check ok · WebView2 present · Tesseract ${r.tesseract_bundled ? 'bundled with app' : 'found on system'}`;
    } catch { /* older shell without the command: stay silent */ }
  }

  // Change note 9 (Dec 30, 2026): no window-driven font scaling.
  // Text sizes are fixed tokens (tokens.css); resizing the window
  // reflows layout only and never changes typography.

  onMount(() => {
    const timer = setInterval(() => { if (session.running || ui.liveOn) bump(); }, 1000);
    (async () => {
      await loadConfig();
      loadSessionRows();
      // Arm the guide window sizer (change note 8): if the
      // guide starts closed, the window starts at tracker
      // width instead of the with-guide default size.
      guideSizerArmed = true;
      if (!ui.guideOpen) void applyGuideWindow(false);
      // NPC prices are a plain bundled asset in both shells.
      fetch('data/npc-prices.json').then(r => r.json())
        .then(j => { npcData.value = j; }).catch(() => {});
      // Enriched equip stats ride the same plain-asset path
      // (1.0.6); absent in older shells, the Finder simply
      // keeps the guide records.
      fetch('data/equip-stats.json').then(r => r.json())
        .then(j => { equipStatsData.value = j; }).catch(() => {});
      // Preview readings (1.0.6): a config that already has
      // screen regions means Setup ran in an earlier launch,
      // so current values can be read from the start.
      if (Object.keys(cfg.value.discovered_regions_relative).length
        || Object.keys(cfg.value.regions).length
        || Object.keys(cfg.value.regions_relative).length) {
        noteSetupComplete();
      }
      try {
        ({ guide, monsters } = await loadData());
        const wanted = pendingBuildId ?? guide.default_build;
        selectBuild(guide.builds.find(b => b.id === wanted) ?? guide.builds[0]);
      } catch (e) {
        loadError = 'Data load failed: ' + (e as Error).message;
      }
      runtimeSelfCheck();
      // Loading is done: the splash cover fades with no forced
      // wait, and the launch update check runs (Phase 7; gated by
      // the update_notifications setting inside updater.ts).
      ready = true;
      setTimeout(() => { splashGone = true; }, 320);
      launchUpdateCheck();
    })();
    return () => { clearInterval(timer); };
  });

  const levelLabel = $derived.by(() => {
    void ui.tick;
    const lv = ui.liveSnapshot?.level ?? session.level;
    return lv ? `Lv ${lv}` : 'Lv —';
  });
  // The header identity is the USER's character (config
  // fields, set by Auto scan or in Setup). The guide data's
  // sample character is not a fallback: a fresh install must
  // not greet its owner with someone else's name (1.0.2).
  const characterName = $derived(cfg.value.fields.character || 'Character');
  const className = $derived(cfg.value.fields.job || '');
  const mapName = $derived(ui.liveSnapshot?.map ?? '');

  function openPanel(panel: 'settings' | 'setup') {
    ui.panel = ui.panel === panel ? null : panel;
    ui.menuOpen = false;
  }

  function resetAll() {
    ui.menuOpen = false;
    resetSession();
    if (inTauri()) {
      invoke('live_reset').catch((e) => {
        ui.updateNote = 'Session reset failed on the reader side: ' + e;
      });
    }
  }

  function checkUpdates() {
    ui.menuOpen = false;
    void checkForUpdates(true);
  }
</script>

<header>
  <div class="identity">
    <span class="lv">{levelLabel}</span>
    <div><strong>{characterName}</strong>
      <span class="muted">{className}{mapName ? ` · ${mapName}` : ''}</span></div>
  </div>
  <div class="head-actions">
    {#if ui.updateNote}<span class="muted">{ui.updateNote}</span>{/if}
    <button class="btn ghost" onclick={() => setGuideOpen(!ui.guideOpen)}>
      <Icon name="guide" />Guide</button>
    <!-- No Start/Pause here (1.0.2, change note J): the one
         main-screen Start/Pause sits in the tracker column
         beside the Setup button. -->
    <div class="menu-wrap">
      <button class="btn ghost" aria-label="Menu" onclick={() => (ui.menuOpen = !ui.menuOpen)}>
        <Icon name="menu" /></button>
      {#if ui.menuOpen}
        <div class="menu">
          <button class="btn ghost" onclick={() => openPanel('settings')}>
            <Icon name="gear" size={15} />Settings</button>
          <button class="btn ghost" onclick={() => openPanel('setup')}>
            <Icon name="scan" size={15} />Setup</button>
          <button class="btn ghost" onclick={resetAll}>
            <Icon name="refresh" size={15} />Reset session</button>
          <button class="btn ghost" onclick={checkUpdates}>
            <Icon name="download" size={15} />Check for updates</button>
        </div>
      {/if}
    </div>
  </div>
</header>

{#if bannerKind !== 'none'}
  <div class="update-banner">
    {#if bannerKind === 'available'}
      <span>Version {ui.update.version} available</span>
      {#if ui.update.notes}<span class="muted update-notes">{ui.update.notes}</span>{/if}
      <button class="btn" onclick={() => void installPendingUpdate()}>
        <Icon name="download" size={14} />Download &amp; install</button>
      <button class="btn ghost" onclick={dismissUpdate}>Later</button>
    {:else if bannerKind === 'downloading'}
      <span>Downloading update… {ui.update.percent}%</span>
      <div class="bar"><div class="fill" style="width:{ui.update.percent}%"></div></div>
    {:else if bannerKind === 'ready'}
      <span>Update installed</span>
      <button class="btn" onclick={() => void restartToUpdatedApp()}>
        <Icon name="refresh" size={14} />Restart now</button>
      <button class="btn ghost" onclick={dismissUpdate}>Later</button>
    {:else if bannerKind === 'error'}
      <span>{ui.update.message}</span>
      <button class="btn ghost" onclick={dismissUpdate}>Dismiss</button>
    {/if}
  </div>
{/if}

<main>
  <section class="tracker framed">
    <div class="scroll">
      <TrackerColumn />
      {#if loadError}<p class="muted">{loadError}</p>{/if}
    </div>
  </section>
  {#if guideMounted && guide}
    <section class="guide" class:shown={guideShown}>
      <Guide {guide} {monsters} />
    </section>
  {/if}
  <!-- Panels (Settings / Setup) render LAST so the column sits
       at the window's right edge, under the header buttons that
       open it (Bruno, Dec 30, 2026 follow-up; it used to lead
       the row on the left). -->
  {#if ui.panel === 'settings'}
    <section class="panel-col"><SettingsPanel /></section>
  {:else if ui.panel === 'setup'}
    <section class="panel-col"><SetupPanel /></section>
  {/if}
</main>

<!-- The one gear hover popup (Bruno, Jan 1, 2027): the
     Build and Finder tabs publish to it through the shared
     gearTip action; it renders at the root so no scroll
     container can clip it. -->
<GearTipHost />

{#if !splashGone}
  <div class="splash" class:fading={ready} role="presentation" onclick={() => (splashGone = true)}>
    <div class="splash-inner">
      <Icon name="guide" size={44} />
      <div class="splash-title">MapleStory Classic Tracker</div>
      <div class="splash-bar"><div class="splash-fill"></div></div>
    </div>
  </div>
{/if}

<style>
  header {
    display: flex; justify-content: space-between; align-items: center;
    flex-wrap: wrap; row-gap: 6px;
    padding: 10px 14px; border-bottom: 1px solid var(--edge);
  }
  .identity { display: flex; gap: 10px; align-items: center; min-width: 0; }
  .identity strong { display: block; font-size: 16px; }
  .identity .muted { display: block; }
  .lv {
    background: var(--accent); color: var(--accent-text); font-weight: 700;
    border-radius: var(--radius-btn); padding: 4px 8px; line-height: 1.3;
  }
  .head-actions { display: flex; gap: 8px; align-items: center; min-width: 0; flex-wrap: wrap; }
  .menu-wrap { position: relative; }
  .menu {
    position: absolute; right: 0; top: calc(100% + 6px); z-index: 20;
    display: grid; gap: 2px; padding: 6px; min-width: 190px;
    background: var(--card); border: 1px solid var(--edge);
    border-radius: var(--radius-btn); box-shadow: 0 8px 24px rgba(0,0,0,.35);
  }
  .menu .btn { justify-content: flex-start; }
  .update-banner {
    display: flex; gap: 10px; align-items: center;
    padding: 8px 14px; border-bottom: 1px solid var(--edge);
    background: var(--card);
  }
  .update-banner .bar {
    flex: 0 0 160px; height: 8px; background: var(--field);
    border-radius: 4px; overflow: hidden;
  }
  .update-banner .bar .fill { height: 100%; background: var(--accent); transition: width .2s; }
  .update-banner { flex-wrap: wrap; }
  .update-notes { flex: 1 1 220px; min-width: 0; overflow-wrap: break-word; }
  /* Horizontal-overflow discipline (change note 1, Dec 30,
   * 2026): the columns may SHRINK below their design widths
   * (flex-shrink 1, min-width 0) instead of pushing the guide
   * off the right edge of a narrow window; at the design width
   * nothing changes. The guide keeps min-width: 0 so its own
   * contents wrap/shrink rather than clip. */
  /* Right-edge panel column (Dec 30, 2026 follow-up): same
   * width and slide-in behaviour as the old left column; the
   * divider moves to its left side. */
  .panel-col {
    flex: 0 1 340px; min-width: 0; border-left: 1px solid var(--edge);
    overflow-y: auto; animation: slide-in .25s ease-out;
    overscroll-behavior: contain;
  }
  /* flex: 1 inside the fixed-viewport shell (app.css): main
   * takes exactly the window height left by the header, so
   * the tracker, guide and panel columns each scroll inside
   * themselves and never together (v1.0.3). */
  main { display: flex; flex: 1; align-items: stretch; min-height: 0; width: 100%; min-width: 0; }
  .tracker { flex: 0 1 420px; min-width: 0; }
  .guide {
    flex: 1; min-width: 0; padding: 14px; border-left: 1px solid var(--edge);
    display: flex; flex-direction: column;
    transform: translateX(24px); opacity: 0;
    transition: transform .25s ease-out, opacity .25s ease-out;
  }
  .guide.shown { transform: none; opacity: 1; }
  @keyframes slide-in {
    from { transform: translateX(24px); opacity: 0; }
    to { transform: translateX(0); opacity: 1; }
  }
  .splash {
    position: fixed; inset: 0; z-index: 50; background: var(--bg);
    display: grid; place-items: center; cursor: pointer;
    transition: opacity .3s ease-out;
  }
  .splash.fading { opacity: 0; pointer-events: none; }
  .splash-inner { display: grid; gap: 14px; justify-items: center; color: var(--muted); }
  .splash-title { font-size: var(--big); font-weight: 700; color: var(--text); }
  .splash-bar {
    width: 220px; height: 6px; border-radius: 3px;
    background: var(--field); overflow: hidden;
  }
  .splash-fill {
    width: 40%; height: 100%; border-radius: 3px; background: var(--accent);
    animation: splash-slide 1.1s ease-in-out infinite alternate;
  }
  @keyframes splash-slide {
    from { transform: translateX(-60%); }
    to { transform: translateX(320%); }
  }
  @media (max-width: 900px) {
    main { flex-direction: column; }
    /* Stacked columns split the fixed height and keep their
     * own scroll areas (v1.0.3); neither scrolls the page. */
    .tracker { flex: 1 1 0; min-height: 0; }
    .guide { flex: 1 1 0; min-height: 0; border-left: 0; border-top: 1px solid var(--edge); }
    .panel-col { flex: 1 1 0; min-height: 0; border-left: 0; border-top: 1px solid var(--edge); }
  }
</style>
