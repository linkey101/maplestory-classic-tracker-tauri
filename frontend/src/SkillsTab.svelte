<script lang="ts">
  // Skills tab (Python build_skills): section headers, band
  // headers coloured for the character's current band (no
  // YOU ARE HERE tag, v0.9.25), and one card row per skill:
  // icon left (initials tile when no icon), name + note, and on
  // the right "Lv {points}" with the points meter under it
  // (Python parse_skill_points bar, 72x6).
  import { assetUrl, iconFile, type Build } from './data';
  import { levelRange, parseSkillPoints } from './guide';
  import { cfg, session } from './state.svelte';

  let { build }: { build: Build } = $props();

  const level = $derived(session.level || cfg.value.settings.last_known_level || 17);
  const headers = $derived<[string, string]>(
    build.family === 'Beginner' ? ['Beginner', 'Past Lv 10'] : ['1st job', '2nd job']);
  const sections = $derived([
    { label: headers[0], bands: build.first_job ?? [] },
    { label: headers[1], bands: build.second_job ?? [] },
  ]);

  const initials = (name: string) =>
    name.split(/\s+/).slice(0, 2).map(w => w[0] ?? '').join('').toUpperCase() || '?';
</script>

{#each sections as section (section.label)}
  {#if section.bands.length}
    <h3 class="section">{section.label}</h3>
    {#each section.bands as band (band.levels + band.title)}
      {@const span = levelRange(band)}
      {@const here = Boolean(level && span && span[0] <= level && level <= span[1])}
      <div class="bandhead">
        <span class="bandtitle" class:here>Lv {band.levels} · {band.title}</span>
        {#if band.body}<span class="bandbody">{band.body}</span>{/if}
      </div>
      {#each band.skills ?? [] as s (s.name)}
        {@const pts = parseSkillPoints(s.points)}
        <div class="card skill">
          <img class="icon" src={assetUrl(iconFile('skill', s.name))} alt=""
            onerror={(e) => {
              const img = e.currentTarget as HTMLImageElement;
              img.style.display = 'none';
              img.nextElementSibling?.removeAttribute('hidden');
            }} />
          <span class="initials" hidden>{initials(s.name)}</span>
          <span class="txt">
            <strong>{s.name}</strong>
            {#if s.note}<span class="muted note">{s.note}</span>{/if}
          </span>
          <span class="right">
            <span class="lv">Lv {s.points}</span>
            {#if pts}
              {@const frac = Math.max(0, Math.min(1, pts[0] / pts[1]))}
              <span class="meter">{#if frac}<span class="fill" style="width:{Math.max(6, 72 * frac) / 72 * 100}%"></span>{/if}</span>
            {/if}
          </span>
        </div>
      {/each}
    {/each}
  {/if}
{/each}

<style>
  .section { color: var(--accent); font-size: calc(var(--body) + 2px); margin: 12px 0 2px; }
  .bandhead {
    display: flex; justify-content: space-between; align-items: baseline;
    gap: 12px; margin: 12px 0 4px;
  }
  .bandtitle { font-weight: 700; font-size: calc(var(--body) + 1px); }
  .bandtitle.here { color: var(--accent); }
  .bandbody { color: var(--muted); font-size: var(--small); text-align: right; max-width: 320px; }
  .skill { display: flex; gap: 10px; align-items: center; padding: 6px 10px; margin-top: 6px; }
  .skill .icon { width: 36px; height: 36px; image-rendering: pixelated; }
  .initials {
    width: 36px; height: 36px; flex: none; display: grid; place-items: center;
    background: #2c343f; color: var(--accent); font-weight: 700; border-radius: 6px;
  }
  .initials[hidden] { display: none; }
  .txt { flex: 1; display: grid; }
  .txt .note { font-size: var(--small); }
  .right { display: grid; justify-items: end; gap: 3px; }
  .right .lv { color: var(--accent); font-weight: 700; }
  .meter {
    width: 72px; height: 6px; border-radius: 3px; background: var(--field);
    overflow: hidden; display: block;
  }
  .meter .fill { display: block; height: 100%; background: var(--accent); border-radius: 3px; }
</style>
