<script lang="ts">
  // Guide shell: Class/Build dropdowns with small labels above
  // (Python rule), the four current tabs with vector icons, and the
  // tab body inside a framed scroll viewport. Tab content is always
  // mounted per selection with a keyed block, and switching re-runs
  // no layout animation — the v0.9.28 bleed-through class is guarded
  // by the Phase 2 stress test (20x switches, content asserted).
  import { GUIDE_TABS, TAB_ICONS, type Build, type GuideData, type Monster } from './data';
  import { selectBuild, ui } from './state.svelte';
  import Icon from './Icon.svelte';
  import SkillsTab from './SkillsTab.svelte';
  import BuildTab from './BuildTab.svelte';
  import QuestsTab from './QuestsTab.svelte';
  import FinderTab from './FinderTab.svelte';

  let { guide, monsters }: { guide: GuideData; monsters: Monster[] } = $props();

  // Settle passes (v0.9.28/v0.9.30, PARITY 3.1): after every tab
  // switch (and on first mount), re-clamp the tab body to its top
  // anchor at rAF + 60 ms + 300 ms — the same schedule Python's
  // refresh_quest_layout used — so a tab never opens mid-scroll or
  // with the previous tab's scroll offset, whatever mounted late.
  let tabBodyEl = $state<HTMLDivElement | null>(null);
  function settleTabBody() {
    if (tabBodyEl) tabBodyEl.scrollTop = 0;
  }
  // Later passes only re-clamp a view still sitting at the top
  // (late-loading content settling); a user who already scrolled
  // is never yanked back.
  function settleTabBodyIfTop() {
    if (tabBodyEl && tabBodyEl.scrollTop <= 0) settleTabBody();
  }
  $effect(() => {
    void ui.tab;
    settleTabBody();
    const raf = requestAnimationFrame(settleTabBody);
    const t60 = setTimeout(settleTabBodyIfTop, 60);
    const t300 = setTimeout(settleTabBodyIfTop, 300);
    return () => { cancelAnimationFrame(raf); clearTimeout(t60); clearTimeout(t300); };
  });

  const families = $derived([...new Set(guide.builds.map(b => b.family))]);
  const buildsForClass = $derived(guide.builds.filter(b => b.family === ui.className));
  const build = $derived<Build | null>(
    guide.builds.find(b => b.id === ui.buildId) ?? buildsForClass[0] ?? null);

  function onClass(e: Event) {
    const family = (e.currentTarget as HTMLSelectElement).value;
    const first = guide.builds.find(b => b.family === family && b.id === guide.default_build)
      ?? guide.builds.find(b => b.family === family);
    selectBuild(first ?? null);
  }
  function onBuild(e: Event) {
    selectBuild(guide.builds.find(b => b.id === (e.currentTarget as HTMLSelectElement).value) ?? null);
  }
</script>

<div class="guide-head">
  <div class="field">
    <label for="classSelect">Class</label>
    <select id="classSelect" value={ui.className} onchange={onClass}>
      {#each families as f (f)}<option>{f}</option>{/each}
    </select>
  </div>
  <div class="field">
    <label for="buildSelect">Build</label>
    <select id="buildSelect" value={ui.buildId} onchange={onBuild}>
      {#each buildsForClass as b (b.id)}<option value={b.id}>{b.name}</option>{/each}
    </select>
  </div>
</div>

<nav class="tabs">
  {#each GUIDE_TABS as t (t)}
    <button class:on={ui.tab === t} onclick={() => (ui.tab = t)}>
      <Icon name={TAB_ICONS[t]} size={16} />{t}
    </button>
  {/each}
</nav>

<div class="framed guide-frame">
  <div class="scroll tab-body" bind:this={tabBodyEl}>
    {#if build}
      {#key ui.tab + ':' + build.id}
        {#if ui.tab === 'Skills'}<SkillsTab {build} />
        {:else if ui.tab === 'Build'}<BuildTab {build} {guide} {monsters} />
        {:else if ui.tab === 'Quest Helper'}<QuestsTab {guide} {build} />
        {:else if ui.tab === 'Finder'}<FinderTab {guide} {monsters} {build} />
        {/if}
      {/key}
    {/if}
  </div>
</div>

<style>
  .guide-head { display: flex; gap: 8px; }
  .guide-head .field { flex: 1; display: grid; gap: 3px; min-width: 0; }
  .guide-head label { color: var(--muted); font-size: var(--label); }
  .guide-head select { width: 100%; }
  .tabs { display: flex; gap: 6px; margin: 12px 0; flex-wrap: wrap; justify-content: center; }
  .tabs button {
    display: inline-flex; align-items: center; gap: 7px;
    background: transparent; color: var(--muted);
    border: 1px solid var(--edge); border-radius: var(--radius-pill);
    padding: 6px 14px; cursor: pointer;
    /* The reference size for every control in the app
     * (v1.0.6): the shared --btn-font token. */
    font-size: var(--btn-font);
  }
  .tabs button.on { background: var(--accent); color: var(--accent-text); font-weight: 700; border-color: var(--accent); }
  .guide-frame { flex: 1; }
  .tab-body { display: block; }
</style>
