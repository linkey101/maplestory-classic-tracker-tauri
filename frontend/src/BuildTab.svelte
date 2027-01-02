<script lang="ts">
  // Build tab (Python build_build_tab + _guide_gear_tab,
  // v0.9.23 merge, v0.9.25–v0.9.27 visuals): build name + suits
  // line, then a 2-column info grid — Pros/Cons row, Stats/Gear
  // row carrying ONLY the visuals (no text line above them) —
  // then the merged Gear section: "Equip" + equip-level
  // dropdown, band note, 3x3 slot grid, and the tap-a-slot
  // detail card with structured sources. Training and Avoid
  // boxes are NOT rendered (v0.9.25); no popularity/tagline
  // filler (v0.9.7 suits-only rule).
  //
  // Gear hover (Bruno, Jan 1, 2027): hovering a filled slot
  // (or a weapon progression cell in GearVisual) shows the
  // detailed stats card the Finder renders for the item —
  // the shared gearTip action publishing the shared model
  // (geartip.ts), resolved against the same item index the
  // Finder builds. The tap-to-select detail below is
  // unchanged.
  import { untrack } from 'svelte';
  import { assetUrl, type Build, type GearBand, type GearItem, type GuideData, type Monster } from './data';
  import {
    bottomCovered, gearBandForLevel, GEAR_SLOTS, gearSourceLines,
    gearSources, gearSourceTag,
  } from './guide';
  import { buildItemIndex } from './items';
  import { gearTipForGearItem } from './geartip';
  import { gearTip } from './geartip.svelte';
  import { cfg, equipStatsData, session } from './state.svelte';
  import StatVisual from './StatVisual.svelte';
  import GearVisual from './GearVisual.svelte';

  let { build, guide, monsters }: { build: Build; guide: GuideData; monsters: Monster[] } = $props();

  // The Finder's own index (same inputs, same builder), so a
  // gear name here resolves to the very entry the Finder
  // would select for it.
  const itemIndex = $derived(buildItemIndex(monsters, guide, equipStatsData.value));

  const level = $derived(session.level || cfg.value.settings.last_known_level || 17);
  const bands = $derived<GearBand[]>(build.gear_bands ?? []);

  let bandLevels = $state('');
  let selectedSlot = $state<string | null>(null);

  // Default band follows the character level (Python
  // gear_band_for_level at build); switching build resets it.
  // bands/level are read untracked so a level sync mid-session
  // does not yank the user's chosen band.
  $effect(() => {
    void build.id;
    const current = untrack(() => gearBandForLevel(bands, level));
    bandLevels = current ? current.levels : '';
    selectedSlot = null;
  });

  const band = $derived<GearBand | null>(
    bands.find(b => b.levels === bandLevels) ?? gearBandForLevel(bands, level));
  const item = $derived<GearItem | null>(
    selectedSlot && band ? (band.slots?.[selectedSlot] ?? null) : null);
  const sources = $derived(gearSources(item));
  const sourceLines = $derived(gearSourceLines(item));
  const slotLabel = $derived(
    GEAR_SLOTS.find(([k]) => k === selectedSlot)?.[1] ?? selectedSlot ?? '');

  function slotNote(key: string, it: GearItem | null): string {
    if (it?.empty_note) return it.empty_note;
    if (it) return '';
    if (key === 'bottom' && bottomCovered(band)) return 'Overall covers bottom';
    return 'Empty';
  }
</script>

<h3 class="buildname">{build.name}</h3>
{#if build.suits}<p class="muted suits">{build.suits}</p>{/if}

<div class="info-grid">
  <div class="card"><h4 class="green">Pros</h4><ul>{#each build.pros as p}<li>{p}</li>{/each}</ul></div>
  <div class="card"><h4 class="red">Cons</h4><ul>{#each build.cons as c}<li>{c}</li>{/each}</ul></div>
  <div class="card"><h4>Stats</h4><StatVisual {build} /></div>
  <div class="card"><h4>Gear</h4><GearVisual {build} {guide} {itemIndex} /></div>
</div>

{#if bands.length}
  <div class="equip-head">
    <h3>Equip</h3>
    <label for="equipLevel">Lv</label>
    <select id="equipLevel" bind:value={bandLevels}>
      {#each bands as b (b.levels)}<option value={b.levels}>Lv {b.levels}</option>{/each}
    </select>
    {#if band?.note}<span class="muted">{band.note}</span>{/if}
  </div>

  <div class="slotgrid">
    {#each GEAR_SLOTS as [key, label] (key)}
      {@const it = band?.slots?.[key] ?? null}
      {@const shown = it?.empty_note ? null : it}
      <button class="slot" class:sel={selectedSlot === key} onclick={() => (selectedSlot = key)}
        use:gearTip={() => (shown ? gearTipForGearItem(shown, itemIndex, build) : null)}>
        <span class="slotlabel">{label}</span>
        {#if shown}
          {#if shown.icon}<img src={assetUrl(shown.icon)} alt="" />{/if}
          <span class="itemname">{shown.name}</span>
          {#if gearSourceTag(shown)}<span class="srctag">{gearSourceTag(shown).toUpperCase()}</span>{/if}
        {:else}
          <span class="dash">—</span>
          <span class="muted slotnote">{slotNote(key, it)}</span>
        {/if}
      </button>
    {/each}
  </div>

  <div class="card detail">
    {#if !selectedSlot}
      <h4>Tap a slot</h4>
      <p class="muted">—</p>
    {:else if item?.empty_note}
      <h4>{slotLabel}</h4>
      <p class="muted">{item.empty_note}</p>
    {:else if item}
      <h4>{item.name}</h4>
      <p class="muted">{item.req ?? '—'} · {item.stats ?? '—'}{#if !sourceLines.length} · {item.where ?? '—'}{/if}</p>
      {#if sources.length}
        <h5>Where to get it</h5>
        {#each sources as s (s.label)}
          <div class="srcrow">
            {#if s.icon}<img src={assetUrl(s.icon)} alt="" />{/if}
            <span>{s.icon ? s.label : `· ${s.label}`}</span>
          </div>
        {/each}
      {/if}
    {:else}
      <h4>{slotLabel}</h4>
      <p class="muted">{selectedSlot === 'bottom' && bottomCovered(band) ? 'Overall covers bottom' : 'Empty'}</p>
    {/if}
  </div>
{:else if build.gear_notes}
  <p class="muted">{build.gear_notes}</p>
{/if}

<style>
  .buildname { color: var(--accent); font-size: calc(var(--body) + 4px); margin: 10px 0 2px; }
  .suits { margin: 0 0 8px; font-size: var(--small); }
  h4 { margin: 0 0 6px; font-size: var(--body); color: var(--accent); }
  h4.green { color: var(--green); }
  h4.red { color: var(--red); }
  h5 { margin: 8px 0 4px; font-size: var(--body); color: var(--muted); }
  ul { margin: 0; padding-left: 16px; }
  li { margin: 2px 0; }
  .info-grid { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); gap: var(--gap); }
  .equip-head {
    display: flex; align-items: center; gap: 10px; margin: 16px 0 6px; flex-wrap: wrap;
  }
  .equip-head h3 { color: var(--accent); margin: 0; font-size: calc(var(--body) + 2px); }
  .equip-head label { color: var(--muted); font-weight: 700; font-size: var(--small); }
  .slotgrid { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 8px; }
  .slot {
    position: relative; background: var(--card); border: 1px solid var(--edge);
    border-radius: 14px; min-height: 132px; padding: 10px 6px 8px; min-width: 0;
    display: grid; justify-items: center; align-content: start; gap: 3px;
    color: var(--text); cursor: pointer; font: inherit;
  }
  .slot.sel { border-color: var(--accent); border-width: 2px; }
  .slotlabel {
    position: absolute; left: 10px; top: 8px; color: var(--muted);
    font-size: var(--label); font-weight: 700;
  }
  .slot img { width: 64px; height: 64px; image-rendering: pixelated; margin-top: 14px; }
  .itemname { font-weight: 700; font-size: var(--small); text-align: center; max-width: 100%; overflow-wrap: break-word; }
  .srctag { color: var(--accent); font-size: var(--label); font-weight: 700; }
  .dash { font-size: calc(var(--big)); color: var(--muted); margin-top: 26px; }
  .slotnote { font-size: var(--small); text-align: center; }
  .detail { margin-top: var(--gap); }
  .detail p { margin: 0; }
  .srcrow { display: flex; gap: 8px; align-items: center; padding: 2px 0; }
  .srcrow img { width: 36px; height: 36px; image-rendering: pixelated; }
</style>
