<script lang="ts">
  // The detailed item stats card body (v1.0.5 layout; v1.0.6
  // order and spacing): Class first (only the class the gear
  // belongs to), then Req Lv and the stat requirements, then
  // Type, then one stat per line, then Remaining
  // Enhancements, then notes. ONE rendering shared by the
  // Finder detail card and the gear hover popup (Bruno,
  // Jan 1, 2027), so the two surfaces can never drift apart.
  // Callers provide the chrome (the Finder's card wrapper,
  // the popup panel); this component renders only the rows.
  import type { ItemTooltip } from './items';

  let { tooltip }: { tooltip: ItemTooltip } = $props();
</script>

<p class="ttrow"><span class="ttlabel">Class</span><span class="ttclass">{tooltip.classLabel}</span></p>
{#if tooltip.reqLevel != null}
  <p class="ttrow"><span class="ttlabel">Req Lv</span><span>{tooltip.reqLevel}</span></p>
{/if}
{#each tooltip.reqStats as r (r.stat)}
  <p class="ttrow"><span class="ttlabel">Req {r.stat}</span><span>{r.value}</span></p>
{/each}
{#if tooltip.type}
  <p class="ttrow"><span class="ttlabel">Type:</span><span>{tooltip.type}</span></p>
{/if}
{#each tooltip.lines as l, i (i)}
  <p class="ttrow"><span class="ttlabel">{l.label}:</span><span>{l.value}</span></p>
{/each}
{#if tooltip.slots != null}
  <p class="ttrow"><span class="ttlabel">Remaining Enhancements:</span><span>{tooltip.slots}</span></p>
{/if}
{#each tooltip.notes as n, i (i)}
  <p class="ttnote">{n}</p>
{/each}

<style>
  /* Tooltip layout (v1.0.5; v1.0.6 spacing + order): labels
   * hug their values — the label is a flex: none item, never
   * a wide fixed column. */
  .ttrow { display: flex; gap: 6px; margin: 0 0 2px; align-items: baseline; }
  .ttlabel { color: var(--muted); flex: none; }
  .ttclass { color: var(--accent); font-weight: 700; }
  .ttnote { color: var(--muted); font-size: var(--small); margin: 2px 0 0; }
</style>
