<script lang="ts">
  // Finder (Python _guide_finder_tab, v0.9.23–v0.9.31): the
  // Monster | Item | Training mode toggle, centered with icons.
  //
  // Monster mode (Phase 3): fuzzy search, filter chips, top-8
  // tiles, Monster | EXP | Location table, the Victoria map
  // above the drops, drops accordion. (The detail-head banner
  // that sat above the table - sprite + name/Lv/EXP/HP - was
  // removed for all monsters, Bruno, Jan 1, 2027.) Since
  // v1.0.5 a drop cell is a button: clicking it opens the
  // item in Item mode (goToItem).
  //
  // Item mode (Phase 4): the 917-item index (items.ts), category
  // chips with the v0.9.25 counts, class sub-chips under
  // Weapons/Gear (v0.9.29), top-8 tiles, NO selected-item title
  // header (v0.9.28), the dropper table with expandable
  // "+N more spots", and the segmented source lines (shop lines
  // included). No map in Item mode. The sort (Default / Name /
  // Req Lv / Value; a chip row until Bruno asked for a dropdown,
  // Jan 1, 2027) is a select in the Class/Build style, labelled
  // Sort, right-aligned in its own row directly above the grid,
  // and orders the collapsed and expanded grids alike. The
  // dropper table's monster cells are buttons:
  // clicking one opens the monster in Monster mode
  // (goToMonster), the mirror of goToItem.
  //
  // Both modes share the Expand footer (v0.9.26/v0.9.28): the
  // full result grid in its own framed scroll area, fixed 4
  // columns, virtualized (v0.9.29 — ~24 live tiles for 917
  // items). The expanded grid lives entirely inside the app
  // window: expanding NEVER resizes the window (Bruno's
  // Dec 30, 2026 change note 4 reverses the Python v0.9.29
  // window growth for the Tauri app — window geometry changes
  // only when Bruno changes it). Mode switches collapse first.
  // Training mode is TrainingMode.svelte.
  //
  // Gear hover (Bruno, Jan 1, 2027): hovering an item tile
  // (collapsed or expanded grid) or a drop cell shows the
  // detailed stats card as a popup — the shared gearTip
  // action and the same model the selected item's card
  // below renders (ItemStatsCard). The popup never
  // intercepts the pointer, so every click behaviour
  // (selection, Item -> Monster, drop -> item) is untouched.
  import { assetUrl, iconFile, type Build, type GuideData, type Monster } from './data';
  import {
    finderDropRows, groupDropRows, monsterFilterMatch, monsterNavChip, monsterTableRows,
    MONSTER_FILTERS, pinLabelSuffix, searchMonsters,
  } from './guide';
  import {
    buildItemIndex, buildItemTooltip, buildSlotStats, formatItemStats,
    itemFilterMatch, itemInList, itemMonsterRows, itemSourceSegments,
    itemStatsLine, resolveItemEntry, searchItems, shopRoutesForLabel, sortItems,
    ITEM_CLASS_FILTERS, ITEM_FILTERS, ITEM_SORTS, type ItemEntry, type ItemMonsterRow,
  } from './items';
  import { mapBoxHeight } from './core';
  import { cfg, equipStatsData, npcData, session } from './state.svelte';
  import { preloadIcons, prioritizeIcons } from './iconCache';
  import { atlasIconStyle, ensureIconAtlas, type IconAtlas } from './iconAtlas';
  import { gearTipForEntry, gearTipForName } from './geartip';
  import { gearTip } from './geartip.svelte';
  import ItemStatsCard from './ItemStatsCard.svelte';
  import MapView from './MapView.svelte';
  import VirtualList from './VirtualList.svelte';
  import TrainingMode from './TrainingMode.svelte';
  import Icon from './Icon.svelte';

  let { guide, monsters, build = null }: {
    guide: GuideData; monsters: Monster[]; build?: Build | null;
  } = $props();

  type Mode = 'monster' | 'item' | 'training';
  const MODES: Array<[Mode, string, string]> = [
    ['monster', 'Monster', 'search'],
    ['item', 'Item', 'grid'],
    ['training', 'Training', 'target'],
  ];
  let mode = $state<Mode>('monster');
  let query = $state('');

  const level = $derived(session.level || cfg.value.settings.last_known_level || 17);

  // ---- Monster mode state ----
  let chip = $state<string>('All');
  let selectedMonster = $state<Monster | null>(null);
  let dropOpen = $state<Record<string, boolean>>({ etc: true });

  const allMonsters = $derived.by(() => {
    const hasQuery = query.trim().length > 0;
    const pool = hasQuery
      ? searchMonsters(query, monsters)
      : [...monsters].sort((a, b) =>
          (Math.abs(a.level - level) - Math.abs(b.level - level))
          || (a.level - b.level) || a.name.localeCompare(b.name));
    return pool.filter(m => monsterFilterMatch(m, chip, hasQuery));
  });
  const monsterTiles = $derived(allMonsters.slice(0, 8));
  const monsterRows = $derived(monsterTableRows(selectedMonster));
  const dropRows = $derived(finderDropRows(selectedMonster));
  const dropGroups = $derived(groupDropRows(dropRows));
  const mapPins = $derived(
    (selectedMonster?.locations ?? []).map(l => ({
      x: l.x, y: l.y,
      name: l.name + pinLabelSuffix(l.name, l.accuracy ?? 'spot'),
    })));

  function isOpen(category: string, firstCategory: string): boolean {
    if (category in dropOpen) return dropOpen[category];
    return category === firstCategory && !dropGroups.some(g => g.category === 'etc');
  }
  function toggleDrop(category: string, firstCategory: string) {
    dropOpen = { ...dropOpen, [category]: !isOpen(category, firstCategory) };
  }

  // ---- Item mode state ----
  const itemIndex = $derived(buildItemIndex(monsters, guide, equipStatsData.value));
  let itemFilter = $state<string>('All');
  let itemClassFilter = $state<string>('All classes');
  let itemSort = $state<string>('Default');
  let selectedItem = $state<ItemEntry | null>(null);

  // The sort orders the searched + filtered list itself, so
  // it applies identically to the collapsed top-8, the
  // expanded grid, the class sub-filters and search results.
  const allItems = $derived(
    sortItems(
      searchItems(query, itemIndex).filter(e => itemFilterMatch(e, itemFilter, itemClassFilter)),
      itemSort, npcData.value));
  const itemTiles = $derived(allItems.slice(0, 8));
  const itemRows = $derived(itemMonsterRows(selectedItem));
  const itemSegments = $derived(itemSourceSegments(selectedItem));
  const itemVirtual = $derived(itemRows.length > 16);

  // Equip stats (v1.0.3): what the selected weapon/gear
  // provides, in the detail area. The record is the guide
  // gear slot's own req/stats text — preferring the SELECTED
  // build's record (the exact line its Build tab renders),
  // else the item's first guide record. Items with no record
  // in the data show no stats block; nothing is invented.
  const itemStats = $derived(
    formatItemStats(buildSlotStats(build, selectedItem?.name ?? ''))
    ?? itemStatsLine(selectedItem));

  // Tooltip layout (v1.0.5; order + class line corrected in
  // v1.0.6 at Bruno's word): Class first, then Req Lv and the
  // stat requirements, then Type, then one stat per line —
  // from the item's OSMS client record when matched, else
  // the guide prose record (items.ts buildItemTooltip). When
  // neither yields a field, the single-line rendering above
  // stays as the fallback.
  const tooltip = $derived(buildItemTooltip(selectedItem, build));

  // "+N more spots" expansion per dropper row (v0.9.8/v0.8.9).
  let expandedSpots = $state<Set<number>>(new Set());
  $effect(() => { void selectedItem; expandedSpots = new Set(); });
  function toggleSpots(rowIndex: number) {
    const next = new Set(expandedSpots);
    if (next.has(rowIndex)) next.delete(rowIndex); else next.add(rowIndex);
    expandedSpots = next;
  }
  function dropperRowHeight(r: number): number {
    const row = itemRows[r];
    if (!row) return 56;
    let h = 54;
    if (row.access) h += 20;
    if (row.extra_locations.length) h += 22;
    if (expandedSpots.has(r)) h += row.extra_locations.length * 24;
    return h;
  }
  const dropperTotal = $derived(
    itemRows.reduce((n, _r, i) => n + dropperRowHeight(i), 0));

  // ---- Expand (shared, Item + Monster) ----
  // Fixed in-window viewport (Python EXPAND_HOST_HEIGHT); the
  // window itself never resizes (change note 4).
  const EXPAND_HEIGHT = 336;
  const TILE_PITCH = 150;
  let expanded = $state(false);
  let expandVL = $state<VirtualList | null>(null);

  function setExpanded(on: boolean) {
    if (mode === 'training') on = false;
    if (on === expanded) return;
    expanded = on;
    if (on) {
      // Land on the current selection, like Python's expand
      // pick. Items are located by NAME: the selection is a
      // $state proxy, so indexOf on the object never matches
      // the raw list entries (see items.ts itemInList).
      const idx = mode === 'item'
        ? (selectedItem ? allItems.findIndex(e => e.name === selectedItem.name) : -1)
        : (selectedMonster ? allMonsters.findIndex(m => m.name === selectedMonster.name) : -1);
      if (idx > 0) requestAnimationFrame(() => expandVL?.scrollToIndex(idx));
    }
  }

  // Monster -> Item navigation (v1.0.5): clicking a drop in
  // Monster mode opens that item in Item mode, selected, with
  // its dropper table, stats and sources — exactly what
  // selecting it in the Item grid shows. Search and filters
  // are cleared so the item is in the result list, and the
  // grid lands EXPANDED on it: the selection effect only
  // keeps a programmatic selection in expanded mode (in
  // collapsed mode it follows the result list to the first
  // match), and expanding scrolls the item into view.
  function goToItem(name: string) {
    const entry = resolveItemEntry(name, itemIndex);
    if (!entry) return;
    if (expanded) setExpanded(false);
    query = '';
    itemFilter = 'All';
    itemClassFilter = 'All classes';
    mode = 'item';
    selectedItem = entry;
    setExpanded(true);
  }

  // Item -> Monster navigation (Bruno, Jan 1, 2027): clicking
  // a dropper in Item mode opens that monster in Monster
  // mode, selected, with its locations, map and drops — the
  // mirror of goToItem above. Search is cleared and the chip
  // is picked through monsterNavChip, so the monster is in
  // the result list even when the current level chip would
  // have excluded it (and even for a boss, which the 'All'
  // chip hides on an empty search). The grid lands EXPANDED
  // on it, exactly like goToItem: the selection effect only
  // keeps a programmatic selection in expanded mode, and
  // expanding scrolls the monster into view.
  function goToMonster(name: string) {
    const target = monsters.find(m => m.name === name);
    if (!target) return;
    if (expanded) setExpanded(false);
    query = '';
    chip = monsterNavChip(target);
    mode = 'monster';
    selectedMonster = target;
    setExpanded(true);
  }

  // Icon decode warm-up (change note 5): when a result set is on
  // screen, decode its icons in the background, in display
  // order, so tiles scrolled into view later are already decoded
  // instead of decoding on the fling's critical path. Cheap and
  // idempotent — the cache dedupes across filter changes.
  //
  // v1.0.3: Item mode warms the WHOLE index (917 icons,
  // ~631 KiB), not just the current filter's list — switching
  // to All mid-session used to start the warm-up from zero —
  // and once the set has decoded, builds the icon atlas
  // (iconAtlas.ts): one sprite sheet the expanded grid paints
  // from, so a fast scroll never waits on a per-tile decode
  // again. Until the sheet exists (or for an icon missing
  // from it), tiles keep the <img> path below.
  let atlas = $state<IconAtlas | null>(null);
  $effect(() => {
    if (mode === 'item') {
      const all = itemIndex.map(e => assetUrl(e.icon));
      preloadIcons(all);
      void ensureIconAtlas(all).then(a => { if (a) atlas = a; });
    } else if (mode === 'monster') {
      preloadIcons(allMonsters.map(m => assetUrl(iconFile('monster', m.name))));
    }
  });

  // Scroll-following decode (Dec 30, 2026 follow-up): the
  // linear warm-up above was not enough on the real app — a
  // fling outran it and tiles mounted with names but no icons.
  // The expanded list reports its rendered item range; the
  // icons for that range plus one rendered-window of lookahead
  // on BOTH sides jump to the front of the decode queue, and
  // decoded bitmaps are retained for the session (iconCache),
  // so a tile mounts with its icon already decoded.
  function warmAround(firstItem: number, lastItem: number) {
    const urls = mode === 'item'
      ? allItems.map(e => assetUrl(e.icon))
      : allMonsters.map(m => assetUrl(iconFile('monster', m.name)));
    const span = lastItem - firstItem + 1;
    const lo = Math.max(0, firstItem - span);
    const hi = Math.min(urls.length - 1, lastItem + span);
    if (hi >= lo) prioritizeIcons(urls.slice(lo, hi + 1));
  }

  function setMode(next: Mode) {
    if (next === mode) return;
    if (expanded) setExpanded(false);
    mode = next;
  }

  function setItemFilter(name: string) {
    if (itemFilter === name) return;
    itemFilter = name;
    if (name !== 'Weapons' && name !== 'Gear') itemClassFilter = 'All classes';
  }

  // The Sort dropdown follows the Guide shell's Class/Build
  // selector shape exactly: value + onchange reading the
  // select, no bind:value.
  function onItemSort(e: Event) {
    itemSort = (e.currentTarget as HTMLSelectElement).value;
  }

  // Selection follows the result list (Python refresh): keep
  // the selection while it survives a filter change in the
  // expanded grid, otherwise show the first match. Membership
  // is by NAME, never object identity (v1.0.5): the selection
  // is read back through Svelte's $state proxy, whose
  // identity differs from the raw entries in these lists, so
  // Array.includes on the object was always false for items —
  // in the expanded grid (the only place the guard reads the
  // selection) this effect kept "resetting" a valid selection
  // until Svelte aborted the flush
  // (effect_update_depth_exceeded), and tile clicks stopped
  // landing at all. In collapsed mode the guard short-circuits
  // before reading the selection, which is why only the
  // expanded grid was affected.
  $effect(() => {
    void mode; void query; void chip;
    if (mode === 'monster') {
      if (!(expanded && selectedMonster && allMonsters.some(m => m.name === selectedMonster.name))) {
        selectedMonster = allMonsters[0] ?? null;
      }
    }
  });
  $effect(() => {
    void mode; void query; void itemFilter; void itemClassFilter; void itemSort;
    if (mode === 'item') {
      if (!(expanded && selectedItem && itemInList(selectedItem, allItems))) {
        selectedItem = allItems[0] ?? null;
      }
    }
  });

  let mapWrapW = $state(580);
</script>

{#snippet dropperRow(r: ItemMonsterRow, i: number)}
  {@const mob = selectedItem?.monsters[i] ?? null}
  <div class="trow">
    <span class="mcell">
      {#if mob}
        <button class="moblink" onclick={() => goToMonster(mob.name)}>
          {#if r.sprite}<img src={assetUrl(r.sprite)} alt=""
            onerror={(ev) => (ev.currentTarget as HTMLImageElement).remove()} />{/if}
          <strong class="mname">{r.monster}</strong>
        </button>
      {:else}
        {#if r.sprite}<img src={assetUrl(r.sprite)} alt=""
          onerror={(ev) => (ev.currentTarget as HTMLImageElement).remove()} />{/if}
        <strong class="mname">{r.monster}</strong>
      {/if}
    </span>
    <span class="exp">{r.exp}</span>
    <span>
      {r.location}
      {#if r.access}<span class="access">{r.access}</span>{/if}
      {#if r.extra_locations.length}
        <button class="spotstoggle" onclick={() => toggleSpots(i)}>
          {expandedSpots.has(i) ? 'Show fewer spots ▴' : `+${r.extra_locations.length} more spot${r.extra_locations.length > 1 ? 's' : ''} ▾`}
        </button>
        {#if expandedSpots.has(i)}
          {#each r.extra_locations as loc (loc.location)}
            <span class="extraloc">
              {loc.location}
              {#if loc.access}<span class="access">{loc.access}</span>{/if}
            </span>
          {/each}
        {/if}
      {/if}
    </span>
  </div>
{/snippet}

<div class="modes" role="tablist" aria-label="Finder mode">
  {#each MODES as [m, label, icon] (m)}
    <button class="chip mode" class:on={mode === m} onclick={() => setMode(m)}>
      <Icon name={icon} size={13} />{label}
    </button>
  {/each}
</div>

{#if mode === 'training'}
  <TrainingMode {guide} {monsters} />
{:else}
  <div class="row">
    <input class="grow" placeholder={mode === 'item' ? 'Search items' : 'Search monsters'} bind:value={query} />
    {#if query}
      <button class="btn icon-only" aria-label="Clear search" onclick={() => (query = '')}>
        <Icon name="close" size={12} />
      </button>
    {/if}
  </div>

  {#if mode === 'monster'}
    <div class="chips">
      {#each MONSTER_FILTERS as f (f)}
        <button class="chip sm" class:on={chip === f} onclick={() => (chip = f)}>{f}</button>
      {/each}
    </div>
  {:else}
    <div class="chips">
      {#each ITEM_FILTERS as f (f)}
        <button class="chip sm" class:on={itemFilter === f} onclick={() => setItemFilter(f)}>{f}</button>
      {/each}
    </div>
    {#if itemFilter === 'Weapons' || itemFilter === 'Gear'}
      <div class="chips classchips">
        {#each ITEM_CLASS_FILTERS as f (f)}
          <button class="chip sm" class:on={itemClassFilter === f} onclick={() => (itemClassFilter = f)}>{f}</button>
        {/each}
      </div>
    {/if}
  {/if}

  {#if mode === 'item'}
    <!-- Sort dropdown (Bruno, Jan 1, 2027): the Class/Build
         selector pattern (small label over a select) in its
         own right-aligned row, directly above the grid in
         both the collapsed and expanded views. -->
    <div class="sortrow">
      <div class="field">
        <label for="itemSortSelect">Sort</label>
        <select id="itemSortSelect" value={itemSort} onchange={onItemSort}>
          {#each ITEM_SORTS as s (s)}<option>{s}</option>{/each}
        </select>
      </div>
    </div>
  {/if}

  {#if expanded}
    {#if mode === 'item'}
      <VirtualList bind:this={expandVL} count={allItems.length} cols={4}
        rowHeight={TILE_PITCH} height={EXPAND_HEIGHT} overscanRows={2}
        onrange={warmAround}
        resetKey={`${query}|${itemFilter}|${itemClassFilter}|${itemSort}`}>
        {#snippet row(_r: number, first: number, last: number)}
          <div class="xgrid">
            {#each allItems.slice(first, last) as e (e.name)}
              {@const astyle = atlas ? atlasIconStyle(atlas, atlas.url, assetUrl(e.icon), 64) : null}
              <button class="tile xtile" class:on={selectedItem?.name === e.name}
                onclick={() => { selectedItem = e; expandVL?.scrollToIndex(allItems.indexOf(e)); }}
                use:gearTip={() => gearTipForEntry(e, build)}>
                {#if astyle}
                  <span class="tileicon" style={astyle}></span>
                {:else}
                  <img src={assetUrl(e.icon)} alt="" decoding="async"
                    onerror={(ev) => ((ev.currentTarget as HTMLImageElement).src = assetUrl('item-placeholder.png'))} />
                {/if}
                <strong>{e.name}</strong>
                <span class="muted">{e.category_label} · {e.monsters.length} mobs</span>
              </button>
            {/each}
          </div>
        {/snippet}
      </VirtualList>
    {:else}
      <VirtualList bind:this={expandVL} count={allMonsters.length} cols={4}
        rowHeight={TILE_PITCH} height={EXPAND_HEIGHT} overscanRows={2}
        onrange={warmAround}
        resetKey={`${query}|${chip}`}>
        {#snippet row(_r: number, first: number, last: number)}
          <div class="xgrid">
            {#each allMonsters.slice(first, last) as m (m.name)}
              <button class="tile xtile" class:on={selectedMonster?.name === m.name}
                onclick={() => { selectedMonster = m; expandVL?.scrollToIndex(allMonsters.indexOf(m)); }}>
                <img src={assetUrl(iconFile('monster', m.name))} alt="" decoding="async"
                  onerror={(ev) => (ev.currentTarget as HTMLImageElement).remove()} />
                <strong>{m.name}</strong>
                <span class="muted">Lv {m.level} · {m.exp} EXP{#if m.hp}{'\n'}{m.hp.toLocaleString('en-US')} HP{/if}</span>
              </button>
            {/each}
          </div>
        {/snippet}
      </VirtualList>
    {/if}
  {:else if mode === 'item'}
    <div class="grid">
      {#each itemTiles as e (e.name)}
        <button class="tile" class:on={selectedItem?.name === e.name} onclick={() => (selectedItem = e)}
          use:gearTip={() => gearTipForEntry(e, build)}>
          <img src={assetUrl(e.icon)} alt=""
            onerror={(ev) => ((ev.currentTarget as HTMLImageElement).src = assetUrl('item-placeholder.png'))} />
          <strong>{e.name}</strong>
          <span class="muted">{e.category_label} · {e.monsters.length} mobs</span>
        </button>
      {/each}
    </div>
  {:else}
    <div class="grid">
      {#each monsterTiles as m (m.name)}
        <button class="tile" class:on={selectedMonster?.name === m.name} onclick={() => (selectedMonster = m)}>
          <img src={assetUrl(iconFile('monster', m.name))} alt=""
            onerror={(ev) => (ev.currentTarget as HTMLImageElement).remove()} />
          <strong>{m.name}</strong>
          <span class="muted">Lv {m.level} · {m.exp} EXP{#if m.hp}{'\n'}{m.hp.toLocaleString('en-US')} HP{/if}</span>
        </button>
      {/each}
    </div>
  {/if}

  <div class="expandbar">
    <button class="btn expandbtn" onclick={() => setExpanded(!expanded)}>
      <Icon name={expanded ? 'chevron-up' : 'chevron-down'} size={13} />
      {expanded ? 'Collapse' : 'Expand'}
    </button>
  </div>

  {#if mode === 'monster'}
    <div class="card table-card">
      <table>
        <thead><tr><th>Monster</th><th>EXP</th><th>Location</th></tr></thead>
        <tbody>
          {#each monsterRows as r (r.location + r.monster)}
            <tr>
              <td>
                <span class="mcell">
                  {#if selectedMonster}<img src={assetUrl(iconFile('monster', selectedMonster.name))} alt=""
                    onerror={(ev) => (ev.currentTarget as HTMLImageElement).remove()} />{/if}
                  <strong>{r.monster}</strong>
                </span>
              </td>
              <td class="exp">{r.exp}</td>
              <td>
                {r.location}
                {#if r.access}<span class="access">{r.access}</span>{/if}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>

    <div bind:clientWidth={mapWrapW}>
      <MapView image={guide.map.image} height={mapBoxHeight(mapWrapW, 986, 726)} pins={mapPins} />
    </div>

    <h3 class="drops-head">{dropRows.length ? `Drops · ${dropRows.length}` : 'Drops'}</h3>
    {#if !dropRows.length}
      <div class="card"><p class="muted nodrops">No drops</p></div>
    {:else}
      {#each dropGroups as group (group.category)}
        {@const open = isOpen(group.category, dropGroups[0].category)}
        <div class="card dropcard">
          <button class="drophead" onclick={() => toggleDrop(group.category, dropGroups[0].category)}>
            <span>{group.category_label.toUpperCase()} · {group.rows.length}</span>
            <Icon name={open ? 'chevron-down' : 'chevron-right'} size={15} />
          </button>
          {#if open}
            <div class="dropbody">
              {#each group.subs as sub (sub.sub)}
                <p class="subhead">{sub.sub}</p>
                <VirtualList count={sub.rows.length} cols={4} rowHeight={36}
                  mode="flow" overscanRows={2} heightsKey={selectedMonster?.name}>
                  {#snippet row(_r: number, first: number, last: number)}
                    <div class="dropgrid">
                      {#each sub.rows.slice(first, last) as d (d.name)}
                        <button class="dropcell" onclick={() => goToItem(d.name)}
                          use:gearTip={() => gearTipForName(d.name, itemIndex, build)}>
                          <img src={assetUrl(d.icon)} alt=""
                            onerror={(ev) => (ev.currentTarget as HTMLImageElement).remove()} />
                          <span>{d.name}</span>
                        </button>
                      {/each}
                    </div>
                  {/snippet}
                </VirtualList>
              {/each}
            </div>
          {/if}
        </div>
      {/each}
    {/if}
  {:else}
    <!-- Item mode: no selected-item title header (v0.9.28) and
         no map; the dropper table and sources carry the detail. -->
    <div class="card table-card itemtable">
      <div class="trow thead"><span>Monster</span><span class="exp-h">EXP</span><span>Location</span></div>
      {#if itemVirtual}
        <VirtualList count={itemRows.length} rowHeight={dropperRowHeight} bare
          heightsKey={expandedSpots} resetKey={selectedItem?.name}
          height={Math.min(dropperTotal, 520)} overscanRows={5}>
          {#snippet row(r: number)}
            {@render dropperRow(itemRows[r], r)}
          {/snippet}
        </VirtualList>
      {:else}
        {#each itemRows as r, i (r.monster + r.location)}
          {@render dropperRow(r, i)}
        {/each}
      {/if}
    </div>

    {#if tooltip}
      <div class="card statscard">
        <p class="seghead">STATS</p>
        <ItemStatsCard {tooltip} />
      </div>
    {:else if itemStats}
      <div class="card statscard">
        <p class="seghead">STATS</p>
        <p class="srclabel">{itemStats}</p>
      </div>
    {/if}

    <h3 class="drops-head">Sources · {selectedItem ? selectedItem.monsters.length : 0} monster{selectedItem?.monsters.length === 1 ? '' : 's'}</h3>
    {#if !itemSegments.length}
      <div class="card srccard"></div>
    {:else}
      {#each itemSegments as [seg, labels] (seg)}
        <div class="card srccard">
          <p class="seghead">{seg.toUpperCase()}</p>
          {#each labels as label (label)}
            <p class="srclabel">{label}</p>
            {#if seg === 'Shop'}
              <!-- Shop routes (Bruno, Jan 1, 2027): the map
                   sequence to reach the shop, one muted line
                   per shop the label names, in the Finder's
                   route step style. Shops the data gives no
                   verified chain to render no line. -->
              {#each shopRoutesForLabel(label) as steps, ri (ri)}
                <p class="srcroute">{steps.join(' → ')}</p>
              {/each}
            {/if}
          {/each}
        </div>
      {/each}
    {/if}
  {/if}
{/if}

<style>
  .modes { display: flex; gap: 6px; justify-content: center; margin-bottom: var(--gap); }
  .mode { display: inline-flex; align-items: center; gap: 6px; }
  .row { display: flex; gap: 8px; margin-bottom: 8px; }
  .row .grow { flex: 1; min-width: 0; }
  .chips { display: flex; gap: 6px; flex-wrap: wrap; margin-bottom: 8px; }
  .classchips { margin-top: -2px; }
  /* Sort dropdown row (Bruno, Jan 1, 2027): right-aligned,
   * directly above the grid. The field mirrors the Guide
   * shell's Class/Build selectors (small muted label over the
   * select, the global select rule owns the box itself). */
  .sortrow { display: flex; justify-content: flex-end; margin-bottom: 8px; }
  .sortrow .field { display: grid; gap: 3px; }
  .sortrow label { color: var(--muted); font-size: var(--label); }
  /* Chips carry the shared button size (v1.0.6): the .sm
   * class no longer shrinks text — it never did own a size,
   * the app.css .chip rule and --btn-font govern all chips. */
  .chip.sm { padding: 5px 12px; }
  .grid { display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: 8px; }
  .tile {
    display: grid; justify-items: center; gap: 2px; text-align: center;
    padding: 10px 6px; white-space: pre-line; min-width: 0;
  }
  .tile strong, .tile .muted { max-width: 100%; overflow-wrap: break-word; }
  .tile img { width: 64px; height: 64px; max-width: 100%; image-rendering: pixelated; object-fit: contain; }
  .xgrid {
    display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: 6px;
    padding: 3px; height: 100%;
  }
  .xtile { height: 144px; align-content: start; overflow: hidden; }
  .expandbar { display: flex; justify-content: center; padding: 6px 0 2px; }
  .table-card { padding: 6px 10px; margin-bottom: var(--gap); }
  table { width: 100%; border-collapse: collapse; }
  th { text-align: left; color: var(--muted); font-size: var(--small); padding: 4px 6px; }
  td { padding: 5px 6px; vertical-align: top; }
  .mcell { display: inline-flex; gap: 6px; align-items: flex-start; }
  .mcell img { width: 36px; height: 36px; image-rendering: pixelated; object-fit: contain; }
  /* Dropper monster cells are buttons (Item -> Monster
   * navigation): same negative-margin compensation as
   * .dropcell, so the row height is unchanged. */
  .moblink {
    display: inline-flex; gap: 6px; align-items: flex-start; text-align: left;
    background: none; border: 0; border-radius: 6px; cursor: pointer;
    padding: 2px 4px; margin: -2px -4px; color: inherit; font: inherit;
  }
  .moblink:hover { background: var(--field); }
  .moblink:hover .mname { color: var(--accent); }
  .moblink:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
  .mname { white-space: pre-line; }
  td.exp, .exp { color: var(--accent); }
  .access { display: block; color: var(--muted); font-size: var(--small); }
  /* Item dropper table: div rows share the Python table's
   * 3 / 1 / 6 column proportions, static or virtualized. */
  .itemtable { padding: 6px 10px; }
  .trow {
    display: grid; grid-template-columns: minmax(0, 3fr) minmax(0, 1fr) minmax(0, 6fr); gap: 8px;
    padding: 5px 6px; align-items: start;
  }
  .trow > * { min-width: 0; overflow-wrap: break-word; }
  .trow + .trow { border-top: 1px solid var(--edge); }
  .thead {
    color: var(--muted); font-size: var(--small); font-weight: 700;
    text-transform: uppercase; padding-top: 7px; padding-bottom: 4px;
  }
  .thead .exp-h { text-align: center; }
  .spotstoggle {
    display: block; background: none; border: 0; padding: 2px 0 0;
    color: var(--accent); font: inherit; font-size: var(--small); cursor: pointer;
  }
  .extraloc { display: block; margin-top: 3px; }
  .srccard { margin-bottom: 8px; min-height: 12px; }
  .statscard { margin-bottom: 8px; padding: 6px 10px; }
  /* The tooltip rows themselves (layout, order, hug-the-value
   * labels) live in ItemStatsCard.svelte since Jan 1, 2027 —
   * the one rendering the Finder detail card and the gear
   * hover popup share. */
  /* Atlas tile icon (v1.0.3): the same 64 px box the <img>
   * path uses; the sheet slice is positioned by the inline
   * style, so mounting the tile is paint-only. */
  .tileicon {
    width: 64px; height: 64px; max-width: 100%; display: block;
    background-repeat: no-repeat; image-rendering: pixelated;
  }
  .seghead { color: var(--accent); font-weight: 700; margin: 0 0 2px; }
  .srclabel { margin: 0 0 3px; }
  /* Shop route line: the .access treatment (muted, small)
   * the dropper table's route notes use. */
  .srcroute { color: var(--muted); font-size: var(--small); margin: -1px 0 4px; }
  .drops-head { color: var(--accent); font-size: calc(var(--body) + 1px); margin: 12px 0 6px; }
  .nodrops { margin: 6px 0; font-size: var(--small); }
  .dropcard { margin-bottom: 8px; padding: 0; overflow: hidden; }
  .drophead {
    width: 100%; display: flex; justify-content: space-between; align-items: center;
    background: none; border: 0; color: var(--accent); font: inherit; font-weight: 700;
    padding: 9px 10px; cursor: pointer;
  }
  .dropbody { padding: 0 10px 8px; animation: expand .18s ease-out; }
  @keyframes expand { from { opacity: 0; transform: translateY(-4px); } to { opacity: 1; transform: none; } }
  .subhead { color: var(--muted); font-weight: 700; font-size: var(--small); margin: 6px 0 3px; }
  .dropgrid {
    display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: 4px 8px; height: 100%;
  }
  /* Drop cells are buttons since v1.0.5 (click -> the item
   * in Item mode): the negative margin repays the padding so
   * the cell's layout size — and the 36 px flow-row height —
   * is unchanged from the span it replaces. */
  .dropcell {
    display: inline-flex; gap: 5px; align-items: center; font-size: var(--small);
    min-width: 0; justify-self: start; text-align: left;
    background: none; border: 0; border-radius: 6px; cursor: pointer;
    padding: 2px 4px; margin: -2px -4px; color: inherit; font: inherit;
  }
  .dropcell:hover { background: var(--field); }
  .dropcell:hover > span { color: var(--accent); }
  .dropcell:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
  .dropcell > span { min-width: 0; overflow-wrap: break-word; }
  .dropcell img { width: 28px; height: 28px; image-rendering: pixelated; object-fit: contain; flex: none; }
  p { margin: 0; }
</style>
