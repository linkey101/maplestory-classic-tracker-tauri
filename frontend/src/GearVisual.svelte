<script lang="ts">
  // Gear box visual (Python _gear_visual, v0.9.25–v0.9.27):
  // weapon progression icon row parsed from gear_notes, real
  // icons from the structured gear data, name + required level
  // under each. Cells distribute across the full box width;
  // partial rows are centered. Entries with no known icon are
  // skipped, exactly like Python.
  import { assetUrl, type Build, type GuideData } from './data';
  import { parseGearProgression } from './guide';

  let { build, guide }: { build: Build; guide: GuideData } = $props();

  const entries = $derived(
    parseGearProgression(build, guide).filter(e => e.icon).slice(0, 8));
</script>

{#if entries.length}
  <div class="gearvisual">
    {#each entries as e (e.name)}
      <div class="cell">
        <img src={assetUrl(e.icon)} alt="" />
        <span class="name">{e.name}</span>
        <span class="lv">Lv {e.level}</span>
      </div>
    {/each}
  </div>
{/if}

<style>
  .gearvisual {
    display: flex; flex-wrap: wrap; justify-content: center;
    gap: 4px 2px; width: 100%;
  }
  .cell {
    flex: 1 1 78px; max-width: 130px; display: grid; justify-items: center;
    gap: 1px; padding: 2px; text-align: center;
  }
  .cell img { width: 36px; height: 36px; image-rendering: pixelated; }
  .name { font-size: var(--body); overflow-wrap: anywhere; }
  .lv { color: var(--muted); font-size: var(--body); }
</style>
