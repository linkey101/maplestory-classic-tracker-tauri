<script lang="ts">
  // Quest Helper tab (Python _guide_quests_tab): two views over
  // the full quest catalog. Status view: sections Recommended
  // now / Upcoming / Missed / Done from quest_sections. All view:
  // every quest in the dataset (questCatalog), nothing hidden for
  // not being recommended. A search box filters both views, a
  // Sort dropdown in the Class/Build selector style orders them
  // (sortQuests; a chip row until Bruno asked for the dropdown
  // to match the Finder's, Jan 1, 2027) and a category chip
  // row filters them (questCategoryMatch). The selected quest's
  // town map (or its OWN location map for off-town givers,
  // v0.9.24) renders directly ABOVE the selected quest's card,
  // in whichever group or view that card sits (Bruno, Jan 1,
  // 2027 — it used to sit in a fixed block at the top of the
  // list); no selected card on screen, no map. Route text sits
  // above the map when the giver has no pin on the shown map;
  // cards are a labelled two-column grid (Quest giver |
  // Location, Objective spanning, Reward | Needs/Next);
  // check-off persists to the config file and animates into
  // Done (flash, fade, collapse). Selecting a card or a
  // Victoria town pin swaps the map.
  import { untrack } from 'svelte';
  import { bump, cfg, questDoneSet, session, setQuestDone, ui } from './state.svelte';
  import type { Build, GuideData, Quest } from './data';
  import {
    defaultQuestId, matchQuest, QUEST_CATEGORIES, QUEST_SORTS, questCatalog,
    questCategoryMatch, questMapPins, questNpcRoute, questProgress,
    questSections, questTownMap, sortQuests,
  } from './guide';
  import QuestMap from './QuestMap.svelte';
  import Icon from './Icon.svelte';

  let { guide, build }: { guide: GuideData; build: Build } = $props();

  const character = $derived(guide.character);
  const level = $derived(session.level || cfg.value.settings.last_known_level || 17);
  const done = $derived.by(() => { void ui.tick; return questDoneSet(character); });
  const sections = $derived(questSections(guide.quests, level, build.family, done));
  const [doneCount, totalCount] = $derived(questProgress(guide.quests, build.family, done));

  let selectedId = $state<string | null>(null);
  let animating = $state<string | null>(null);

  // Rebuilds (build switch) reset the selection to the first
  // recommended quest, like Python's fresh tab build. sections
  // is read untracked: a check-off must not reset the selection.
  $effect(() => {
    void build.id;
    selectedId = defaultQuestId(untrack(() => sections));
  });

  const selected = $derived<Quest | null>(
    guide.quests.find(q => q.id === selectedId) ?? sections.recommended[0] ?? null);
  const mapInfo = $derived(selected ? questTownMap(selected) : null);
  const route = $derived(selected ? questNpcRoute(selected, mapInfo) : '');
  const mapTitle = $derived(
    selected
      ? mapInfo
        ? `${mapInfo.town} · ${selected.npc} · ${selected.location}`
        : `Victoria Island · ${selected.npc} · ${selected.location}`
      : 'Victoria Island');
  const townPins = $derived(questMapPins(sections.recommended, guide.map.towns));
  const cycle = new Map<string, number>();

  function onTownPin(index: number) {
    const pin = townPins[index];
    if (!pin?.quest_ids.length) return;
    const next = cycle.get(pin.town) ?? 0;
    cycle.set(pin.town, next + 1);
    selectedId = pin.quest_ids[next % pin.quest_ids.length];
  }

  function toggle(q: Quest) {
    if (animating) return;
    const target = !done.has(q.id);
    animating = q.id;
    // Python: 26 steps at 16 ms — flash, fade, then collapse —
    // with the text visible throughout; the section change (and
    // the config write) lands only at the end.
    setTimeout(() => {
      setQuestDone(character, q.id, target);
      animating = null;
      bump();
    }, 430);
  }

  const groups = $derived([
    { title: 'Recommended now', list: sections.recommended },
    { title: 'Upcoming', list: sections.upcoming },
    { title: 'Missed', list: sections.missed },
    { title: 'Done', list: sections.done },
  ]);

  let view = $state<'status' | 'all'>('status');
  let query = $state('');
  let shown = $state(60);
  let sort = $state<string>('Level');
  let category = $state<string>('All');

  // The Sort dropdown follows the Guide shell's Class/Build
  // selector shape exactly: value + onchange reading the
  // select, no bind:value.
  function onQuestSort(e: Event) {
    sort = (e.currentTarget as HTMLSelectElement).value;
  }

  // A new search, view or category starts the All list back
  // at one page.
  $effect(() => {
    void query;
    void view;
    void category;
    shown = 60;
  });

  const shownGroups = $derived(
    groups.map(g => ({
      title: g.title,
      list: sortQuests(
        g.list.filter(q => matchQuest(q, query) && questCategoryMatch(q, category)), sort),
    })));
  const catalog = $derived(
    sortQuests(
      questCatalog(guide.quests, query).filter(q => questCategoryMatch(q, category)), sort));
</script>

{#snippet mapBlock()}
  <div class="mapblock">
    <p class="maptitle">{mapTitle}</p>
    {#if route}<p class="route">{route}</p>{/if}
    <QuestMap info={mapInfo} victoriaImage={guide.map.image} victoriaPins={townPins}
      selectedQuestId={selected?.id ?? null} {onTownPin} />
  </div>
{/snippet}

{#snippet questCard(q: Quest)}
  {@const isDone = done.has(q.id)}
  <div class="card quest" class:done={isDone} class:anim={animating === q.id}
    class:sel={selected?.id === q.id} role="button" tabindex="0"
    onclick={() => (selectedId = q.id)}
    onkeydown={(e) => { if (e.key === 'Enter') selectedId = q.id; }}>
    <button class="check" class:on={isDone} aria-label="Mark {q.name} done"
      onclick={(e) => { e.stopPropagation(); toggle(q); }}>
      {#if isDone}<Icon name="check" size={14} />{/if}
    </button>
    <div class="qbody">
      <p class="qtitle">{#if q.level > 0}Lv {q.level} · {/if}{q.name}{#if q.repeatable} · {q.repeatable}{/if}</p>
      <div class="details">
        {#if q.npc}<div class="cell"><span class="cap">Quest giver:</span> <span class="val">{q.npc}</span></div>{/if}
        {#if q.location}<div class="cell"><span class="cap">Location:</span> <span class="val">{q.location}</span></div>{/if}
        {#if q.objective}<div class="cell span2"><span class="cap">Objective:</span> <span class="val">{q.objective}</span></div>{/if}
        {#if q.reward}<div class="cell"><span class="cap">Reward:</span> <span class="val">{q.reward}</span></div>{/if}
        {#if q.prereq}
          <div class="cell"><span class="cap">Needs:</span> <span class="val">{q.prereq}</span></div>
          {#if q.next}<div class="cell"><span class="cap">Next:</span> <span class="val">{q.next}</span></div>{/if}
        {:else if q.next}
          <div class="cell"><span class="cap">Next:</span> <span class="val">{q.next}</span></div>
        {/if}
      </div>
    </div>
  </div>
{/snippet}

<p class="progress">Quest Helper · {doneCount}/{totalCount} done · {build.family} · Lv {level}</p>
<div class="modes" role="tablist" aria-label="Quest view">
  <button class="chip mode" class:on={view === 'status'} onclick={() => (view = 'status')}>Recommended</button>
  <button class="chip mode" class:on={view === 'all'} onclick={() => (view = 'all')}>All</button>
</div>
<div class="searchrow">
  <input class="grow" placeholder="Search quests" bind:value={query} />
</div>
<div class="chips catchips" role="group" aria-label="Quest category">
  {#each QUEST_CATEGORIES as c (c)}
    <button class="chip sm" class:on={category === c} onclick={() => (category = c)}>{c}</button>
  {/each}
</div>
<!-- Sort dropdown (Bruno, Jan 1, 2027): the Class/Build
     selector pattern (small label over a select) in its own
     right-aligned row, directly above the quest list — the
     same control the Item Finder uses. -->
<div class="sortrow">
  <div class="field">
    <label for="questSortSelect">Sort</label>
    <select id="questSortSelect" value={sort} onchange={onQuestSort}>
      {#each QUEST_SORTS as s (s)}<option>{s}</option>{/each}
    </select>
  </div>
</div>
{#if view === 'all'}
  {#each catalog.slice(0, shown) as q (q.id)}
    {#if selected && q.id === selected.id}{@render mapBlock()}{/if}
    {@render questCard(q)}
  {/each}
  {#if catalog.length > shown}
    <button class="more" onclick={() => (shown += 60)}>Show more · {catalog.length - shown} left</button>
  {/if}
{:else}
  {#each shownGroups as group (group.title)}
    {#if group.list.length}
      <h3 class="section">{group.title}</h3>
      {#each group.list as q (q.id)}
        {#if selected && q.id === selected.id}{@render mapBlock()}{/if}
        {@render questCard(q)}
      {/each}
    {/if}
  {/each}
{/if}

<style>
  .progress { margin: 4px 0 0; font-weight: 700; color: var(--accent); font-size: calc(var(--body) + 2px); }
  .modes { display: flex; gap: 6px; justify-content: center; margin: 8px 0; }
  .searchrow { display: flex; margin-bottom: 4px; }
  .searchrow .grow { flex: 1; min-width: 0; }
  /* Chip rows, same shape as the Finder's (.chips in
   * FinderTab; the app.css .chip rule governs the buttons). */
  .chips { display: flex; gap: 6px; flex-wrap: wrap; margin-bottom: 8px; }
  .catchips { margin-top: -2px; }
  /* Sort dropdown row (Bruno, Jan 1, 2027): right-aligned,
   * directly above the quest list; the field mirrors the
   * Guide shell's Class/Build selectors and the Finder's
   * sort row (the global select rule owns the box itself). */
  .sortrow { display: flex; justify-content: flex-end; margin-bottom: 8px; }
  .sortrow .field { display: grid; gap: 3px; }
  .sortrow label { color: var(--muted); font-size: var(--label); }
  .more {
    display: block; margin: 10px auto 2px; padding: 6px 14px;
    background: transparent; color: var(--muted); cursor: pointer;
    border: 1px solid var(--edge); border-radius: var(--radius-pill);
    font-size: var(--btn-font);
  }
  .section { color: var(--accent); font-size: calc(var(--body) + 1px); margin: 12px 0 4px; }
  .mapblock { margin: 4px 0 8px; }
  .maptitle { font-weight: 700; margin: 4px 0 3px; }
  .route { color: var(--muted); font-size: var(--small); margin: 0 0 4px; }
  .quest {
    display: flex; gap: 8px; align-items: flex-start;
    padding: 8px 10px; margin-top: 6px; cursor: pointer;
    transition: opacity .43s ease, background-color .2s ease;
  }
  .quest.sel { border-color: var(--accent); }
  .quest.sel .qtitle { color: var(--accent); }
  .quest.done .qtitle { color: var(--muted); }
  .quest.anim { opacity: .25; background: #234434; }
  .quest.anim .qtitle { color: var(--green); text-decoration: line-through; }
  .check {
    flex: none; width: 26px; height: 26px; margin-top: 2px;
    border-radius: var(--radius-btn); border: 1px solid var(--edge);
    background: var(--field); color: #10231a; cursor: pointer;
    display: grid; place-items: center; padding: 0;
  }
  .check.on { background: var(--green); border-color: var(--green); }
  .qbody { flex: 1; min-width: 0; }
  .qtitle { font-weight: 700; margin: 0 0 4px; }
  .details { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); gap: 2px 14px; }
  .cell { min-width: 0; }
  .cell.span2 { grid-column: span 2; }
  .cap { font-weight: 700; font-size: var(--small); }
  .val { color: var(--muted); font-size: var(--small); }
</style>
