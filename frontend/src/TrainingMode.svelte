<script lang="ts">
  // Finder — Training mode (Python _guide_training_tab as
  // hosted by the Finder since v0.9.23): band tiles in the
  // fixed 4-column selection grid with level rims (v0.9.25:
  // green in-band, red above, dim below), the selected band's
  // detail card with the EXP/hr line — Bruno's own sessions
  // labelled as his, else a labelled est. range with the
  // kills/hr assumption stated (v0.9.23) — the Monster | EXP |
  // Location table, and the Victoria map with the band's spots
  // pulsing and other bands' spots dimmed and clickable.
  // The Best spots ranking (ex tracker-column card, trimmed
  // Dec 29, 2026) lives at the bottom here, fed by the same
  // saved-session rankings as the "yours" figures.
  import { assetUrl, iconFile, type GuideData, type Monster, type MapPin } from './data';
  import { levelRange, pinLabelSuffix } from './guide';
  import { mapBoxHeight } from './core';
  import {
    bandIndexForLevel, formatNumber, spotRankings, trainingBandRim,
    trainingEstimate, trainingTableRows, visibleTrainingBands, type RankedSpot,
  } from './items';
  import { cfg, session, sessionRows } from './state.svelte';
  import MapView from './MapView.svelte';

  let { guide, monsters }: { guide: GuideData; monsters: Monster[] } = $props();

  const level = $derived(session.level || cfg.value.settings.last_known_level || 17);
  // "Sell to players / Mesos" tile removed (Bruno, Dec 30, 2026).
  const entries = $derived(visibleTrainingBands(guide.training));
  const ranked = $derived(spotRankings(sessionRows(), 50));
  const bestSpots = $derived(spotRankings(sessionRows(), 6));
  const estimates = $derived(entries.map(e => trainingEstimate(e, monsters, ranked)));
  const hereIndex = $derived(bandIndexForLevel(entries, level));

  let selectedIndex = $state<number | null>(null);
  const index = $derived(
    selectedIndex !== null && selectedIndex < entries.length
      ? selectedIndex
      : (hereIndex ?? 0));
  const entry = $derived(entries[index]);
  const estimate = $derived(estimates[index]);
  const rows = $derived(entry ? trainingTableRows(entry, monsters) : []);

  function tileSubtitle(i: number): string {
    const e = entries[i];
    let sub = e.levels === 'Mesos' ? 'Mesos' : `Lv ${e.levels ?? ''}`;
    if (i === hereIndex) sub += ' · here';
    const est = estimates[i];
    // Rates are labelled EXP/hr (v1.0.3): an unlabelled
    // per-hour figure on the tile did not say what it counts.
    if (est?.basis === 'sessions') sub += ` · yours ${formatNumber(est.exp_per_hour ?? 0)} EXP/hr`;
    else if (est) sub += ` · est. ${formatNumber(est.low ?? 0)}-${formatNumber(est.high ?? 0)} EXP/hr`;
    return sub;
  }

  function estLine(): string {
    const est = estimate;
    if (!est) return '';
    if (est.basis === 'sessions') {
      const names = [...new Set((est.spots ?? []).map(
        (s: RankedSpot) => s.monster + (s.map ? ` · ${s.map}` : '')))].sort();
      return `Your sessions: ${formatNumber(est.exp_per_hour ?? 0)} EXP/hr · `
        + `${est.sessions} session${est.sessions !== 1 ? 's' : ''}, `
        + `${(est.minutes ?? 0).toFixed(0)}m · ${names.join(', ')}`;
    }
    return `Est. ${formatNumber(est.low ?? 0)}-${formatNumber(est.high ?? 0)} EXP/hr · avg `
      + `${(est.avg_exp ?? 0).toLocaleString('en-US', { maximumFractionDigits: 0 })} EXP/kill × `
      + `${est.kills?.[0]}-${est.kills?.[1]} kills/hr assumed for this band`;
  }

  const mapPins = $derived.by<MapPin[]>(() => {
    const pins: MapPin[] = [];
    entries.forEach((e, i) => {
      for (const spot of e.spots ?? []) {
        pins.push({
          x: spot.x, y: spot.y,
          name: spot.name + (i === index ? pinLabelSuffix(spot.name, spot.accuracy ?? 'spot') : ''),
          dim: i !== index,
        });
      }
    });
    return pins;
  });

  function onPinPick(pin: MapPin) {
    const base = pin.name.replace(/ \((hidden portal|entrance)\)$/, '');
    const i = entries.findIndex(e => (e.spots ?? []).some(s => s.name === base));
    if (i >= 0) selectedIndex = i;
  }

  let mapWrapW = $state(580);
</script>

<div class="grid">
  {#each entries as e, i (e.title + e.levels)}
    {@const rim = trainingBandRim(level, levelRange(e))}
    <button class="tile" class:on={i === index} class:rim-green={rim === 'green'}
      class:rim-red={rim === 'red'} class:rim-dim={rim === 'dim'}
      onclick={() => (selectedIndex = i)}>
      <img src={assetUrl(iconFile('monster', e.sprite || e.monsters?.[0]?.name || ''))} alt=""
        onerror={(ev) => (ev.currentTarget as HTMLImageElement).remove()} />
      <strong>{e.title}</strong>
      <span class="muted">{tileSubtitle(i)}</span>
    </button>
  {/each}
</div>

{#if entry}
  <div class="card detail">
    <p>{entry.body}</p>
    {#if estLine()}<p class="est">{estLine()}</p>{/if}
  </div>

  <div class="card table-card">
    <table>
      <thead><tr><th>Monster</th><th>EXP</th><th>Location</th></tr></thead>
      <tbody>
        {#each rows as r (r.location)}
          <tr>
            <td><strong>{r.monster}</strong></td>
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
    <MapView image={guide.map.image} height={mapBoxHeight(mapWrapW, 986, 726)}
      pins={mapPins} onpinpick={onPinPick} />
  </div>
{/if}

{#if bestSpots.length}
  <h3 class="best-head">Best spots</h3>
  <div class="card best">
    {#each bestSpots as s (s.monster + '|' + s.map)}
      <div class="best-row">
        <span class="best-name">{s.monster}{#if s.map} · {s.map}{/if}</span>
        <span class="muted">{formatNumber(s.exp_per_hour)} EXP/hr · {formatNumber(s.mesos_per_hour)} Mesos/hr · {s.sessions} session{s.sessions !== 1 ? 's' : ''} · {s.minutes.toFixed(0)}m</span>
      </div>
    {/each}
  </div>
{/if}

<style>
  .grid { display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: 8px; }
  .tile {
    display: grid; justify-items: center; gap: 2px; text-align: center;
    padding: 10px 6px; white-space: pre-line; min-width: 0;
  }
  .tile strong, .tile .muted { max-width: 100%; overflow-wrap: break-word; }
  .tile img { width: 64px; height: 64px; image-rendering: pixelated; object-fit: contain; }
  /* Level rims (v0.9.25 colours, from the Python theme). */
  .tile.rim-green { border-color: var(--green); box-shadow: inset 0 0 0 1px var(--green); }
  .tile.rim-red { border-color: var(--red); box-shadow: inset 0 0 0 1px var(--red); }
  .tile.rim-dim { border-color: #454f5c; box-shadow: inset 0 0 0 1px #454f5c; }
  .detail { margin: var(--gap) 0; }
  .detail p { margin: 0; }
  .detail .est { color: var(--accent); font-weight: 700; margin-top: 4px; }
  .table-card { padding: 6px 10px; margin-bottom: var(--gap); }
  table { width: 100%; border-collapse: collapse; }
  th { text-align: left; color: var(--muted); font-size: var(--small); padding: 4px 6px; }
  td { padding: 5px 6px; vertical-align: top; }
  td.exp { color: var(--accent); }
  .access { display: block; color: var(--muted); font-size: var(--small); }
  .best-head { color: var(--accent); font-size: calc(var(--body) + 1px); margin: 12px 0 6px; }
  .best { display: grid; gap: 6px; }
  .best-row { display: grid; gap: 1px; }
  .best-name { font-weight: 700; }
  p { margin: 0; }
</style>
