// Phase 2 stress entry: mounts the real App in a DOM shim and
// exercises the Phase 2 exit criteria — 20x guide tab switches and
// 20x class/build switches — asserting after every switch that the
// visible tab body holds exactly the expected content (no
// bleed-through, no stale content, no blank icons after switches).
// Built to an IIFE bundle by tests/stress.config.ts and driven by
// tests/stress.mjs. Not part of the app bundle.
import { mount } from 'svelte';
import App from '../frontend/src/App.svelte';
import { handleLiveSnapshot, handlePreviewSnapshot, ui } from '../frontend/src/state.svelte';

interface StressResult {
  ok: boolean;
  checks: number;
  failures: string[];
  tabsSeen: Record<string, number>;
  maxLatencyMs?: number;
}

const sleep = (ms: number) => new Promise(r => setTimeout(r, ms));

async function waitFor(fn: () => boolean, what: string, tries = 100): Promise<void> {
  for (let i = 0; i < tries; i++) {
    if (fn()) return;
    await sleep(25);
  }
  throw new Error('timeout waiting for ' + what);
}

export async function runStress(): Promise<StressResult> {
  const failures: string[] = [];
  let checks = 0;
  const tabsSeen: Record<string, number> = {};
  const check = (cond: boolean, msg: string) => {
    checks++;
    if (!cond) failures.push(msg);
  };

  // v1.0.5: any window error during the run fails the suite.
  // The expanded-grid selection loop surfaced ONLY as an
  // unhandled effect_update_depth_exceeded error while every
  // content check still passed — nothing asserted on errors.
  const domErrors: string[] = [];
  window.addEventListener('error', (ev) => {
    const e = ev as ErrorEvent;
    domErrors.push(String(e.error?.stack ?? e.message ?? ev).slice(0, 400));
  });

  mount(App, { target: document.getElementById('app')! });

  // Open the guide.
  await waitFor(() => [...document.querySelectorAll('button')].some(b => b.textContent?.includes('Guide')), 'guide button');
  [...document.querySelectorAll('button')].find(b => b.textContent?.includes('Guide'))!.click();
  await waitFor(() => document.querySelector('#guide') !== null || document.querySelector('.guide') !== null, 'guide open');

  const tabButtons = () => [...document.querySelectorAll<HTMLButtonElement>('.tabs button')];
  const tabBody = () => document.querySelector('.tab-body');
  const tabNames = ['Skills', 'Build', 'Quest Helper', 'Finder'];
  const markers: Record<string, string> = {
    Skills: '1st job', Build: 'Pros', 'Quest Helper': 'Quest Helper ·', Finder: 'Search monsters',
  };
  // Finder marker is an input placeholder, not text content.
  const hasMarker = (name: string): boolean => {
    const body = tabBody();
    if (!body) return false;
    if (name === 'Finder') return !!body.querySelector('input[placeholder="Search monsters"]');
    return (body.textContent ?? '').includes(markers[name]);
  };
  let maxLatencyMs = 0;

  await waitFor(() => tabButtons().length === 4, 'four tabs');
  check(tabButtons().map(b => b.textContent?.trim().replace(/\s+/g, ' ')).join(',') ===
    tabNames.join(','), 'tab labels/order: ' + tabButtons().map(b => b.textContent).join('|'));

  // 20x tab switches, round-robin, verifying content each time.
  // Poll briefly for the marker (DOM shims flush slower than a real
  // webview) and record the worst latency; a marker that never
  // arrives, or another tab's marker surviving, is a real failure.
  for (let i = 0; i < 20; i++) {
    const name = tabNames[i % 4];
    const t0 = Date.now();
    tabButtons()[i % 4].click();
    let arrived = false;
    for (let w = 0; w < 40; w++) {
      if (hasMarker(name)) { arrived = true; break; }
      await sleep(10);
    }
    maxLatencyMs = Math.max(maxLatencyMs, Date.now() - t0);
    const body = tabBody();
    check(!!body, `switch ${i} (${name}): tab body missing`);
    check(arrived, `switch ${i} (${name}): marker "${markers[name]}" never arrived`);
    const text = body?.textContent ?? '';
    for (const other of tabNames) {
      if (other !== name && other !== 'Finder') {
        check(!text.includes(markers[other]), `switch ${i}: stale ${other} content inside ${name}`);
      }
    }
    if (name !== 'Finder') {
      check(!body?.querySelector('input[placeholder="Search monsters"]'), `switch ${i}: stale Finder inside ${name}`);
    }
    tabsSeen[name] = (tabsSeen[name] ?? 0) + 1;
  }

  // Icons: every tab button carries an inline SVG (the vector set).
  for (const b of tabButtons()) {
    check(!!b.querySelector('svg'), 'tab button without svg icon: ' + b.textContent);
  }

  // ---- Phase 3 content checks ----
  const body = () => tabBody();
  const text = () => body()?.textContent ?? '';
  const clickTab = async (name: string) => {
    tabButtons()[tabNames.indexOf(name)].click();
    await waitFor(() => hasMarker(name), name + ' tab');
  };

  // Skills: points meters render, and the current level band is
  // coloured (Lv 17 sits in the 10-17 band of the default build).
  await clickTab('Skills');
  check(!!body()?.querySelector('.meter .fill'), 'skills: no points meter fill');
  check(!!body()?.querySelector('.bandtitle.here'), 'skills: current band not coloured');

  // Build: stat visual carries both final values, gear visual
  // shows the progression, slot grid is 3x3, slot detail works.
  await clickTab('Build');
  const svgText = [...body()?.querySelectorAll('.statvisual text') ?? []].map(t => t.textContent).join(' ');
  check(svgText.includes('INT 315'), 'build: stat bar missing INT 315, got: ' + svgText.slice(0, 120));
  check(svgText.includes('LUK 47'), 'build: stat bar missing LUK 47');
  check(svgText.includes('@ Lv 70'), 'build: stat visual missing final level');
  check(text().includes('Hardwood'), 'build: gear progression missing Hardwood');
  check(body()?.querySelectorAll('.slotgrid .slot').length === 9, 'build: slot grid is not 3x3');
  const weaponSlot = [...body()?.querySelectorAll<HTMLButtonElement>('.slotgrid .slot') ?? []]
    .find(b => b.textContent?.includes('WEAPON'));
  weaponSlot?.click();
  await sleep(30);
  check(text().includes('Where to get it'), 'build: slot detail missing sources');

  // Gear hover (Bruno, Jan 1, 2027): hovering a filled slot
  // shows the shared stats popup after the settle delay;
  // leaving the slot hides it. The popup lives at the app
  // root (.geartip), outside the tab body.
  const tipEl = () => document.querySelector('.geartip');
  check(!!weaponSlot?.querySelector('.itemname'), 'build hover: weapon slot carries no item');
  weaponSlot?.dispatchEvent(new Event('mouseenter'));
  await waitFor(() => !!tipEl(), 'build hover tip appears');
  check((tipEl()?.textContent ?? '').includes('Class'),
    'build hover: tip lacks the stats card, got: ' + (tipEl()?.textContent ?? '').slice(0, 120));
  weaponSlot?.dispatchEvent(new Event('mouseleave'));
  await waitFor(() => !tipEl(), 'build hover tip hides on leave');
  // A progression cell hovers too (its name is a shortened
  // notes name that must resolve to the full item).
  const progCell = [...body()?.querySelectorAll<HTMLElement>('.gearvisual .cell') ?? []]
    .find(c => c.textContent?.includes('Hardwood'));
  check(!!progCell, 'build hover: no Hardwood progression cell');
  progCell?.dispatchEvent(new Event('mouseenter'));
  await waitFor(() => !!tipEl(), 'build hover tip appears for progression cell');
  check((tipEl()?.textContent ?? '').includes('Hardwood Wand'),
    'build hover: progression tip did not resolve Hardwood Wand, got: '
    + (tipEl()?.textContent ?? '').slice(0, 120));
  progCell?.dispatchEvent(new Event('mouseleave'));
  await waitFor(() => !tipEl(), 'build hover progression tip hides on leave');

  // Quest Helper: sections, default map follows the first
  // recommended quest (Letter for Lucas, a Maple Island quest, so
  // the Victoria map), selecting Betty swaps to Ellinia with
  // the pin inside the image rect at the audited fraction.
  await clickTab('Quest Helper');
  check(text().includes('Recommended now'), 'quests: no Recommended section');
  check(text().includes('Victoria Island · Maria · Maple Island'),
    'quests: default map is not the first recommended quest (Letter for Lucas)');
  const bettyCard = [...body()?.querySelectorAll<HTMLElement>('.quest') ?? []]
    .find(c => c.textContent?.includes("Betty's Research") || c.textContent?.includes('Betty'));
  check(!!bettyCard, 'quests: Betty card not found');
  bettyCard?.click();
  await sleep(60);
  check(text().includes('Ellinia · Betty'), 'quests: map title did not swap to Ellinia/Betty');
  const qmap = body()?.querySelector<HTMLElement>('.questmap');
  check(!!qmap, 'quests: map element missing');
  // The map block sits directly above the selected quest's
  // card (Bruno, Jan 1, 2027), not in a fixed block at the top.
  check(bettyCard?.previousElementSibling?.classList.contains('mapblock') ?? false,
    'quests: map block is not directly above the selected card');
  // Shim width falls back to 580: the Ellinia box height is
  // the natural-aspect rule, round(580*318/171) = 1079.
  check(qmap?.style.height === '1079px', 'quests: map box height is ' + qmap?.style.height + ', expected 1079px (natural aspect)');
  const rect = (qmap?.dataset.rect ?? '').split(',').map(Number);
  const pin = body()?.querySelector<HTMLElement>('.npctip');
  check(rect.length === 4 && rect.every(n => Number.isFinite(n)), 'quests: no image rect recorded');
  if (pin && rect.length === 4) {
    const px = Number(pin.style.left.replace('px', ''));
    const py = Number(pin.style.top.replace('px', ''));
    const [rx, ry, rw, rh] = rect;
    check(px >= rx && px <= rx + rw && py >= ry && py <= ry + rh,
      `quests: pin (${px},${py}) outside image rect (${rect})`);
    check(Math.abs((px - rx) / rw - 0.23) < 0.02, 'quests: pin x fraction off: ' + ((px - rx) / rw));
    check(Math.abs((py - ry) / rh - 0.71) < 0.02, 'quests: pin y fraction off: ' + ((py - ry) / rh));
  } else {
    check(false, 'quests: NPC pin missing for Betty');
  }
  // Check-off: toggling a quest moves it to Done after the
  // completion animation window.
  const firstCheck = body()?.querySelector<HTMLButtonElement>('.quest .check');
  const doneBefore = text().includes('Done');
  firstCheck?.click();
  await sleep(650);
  check(text().includes('Done'), 'quests: Done section did not appear after check-off');
  check(doneBefore || true, 'quests: placeholder');

  // Quest Helper All view: the whole catalog is browsable one
  // page at a time, and the search box filters it.
  const allBtn = [...body()?.querySelectorAll<HTMLButtonElement>('.modes .chip') ?? []]
    .find(b => b.textContent === 'All');
  check(!!allBtn, 'quests: All view toggle missing');
  allBtn?.click();
  await sleep(60);
  check((body()?.querySelectorAll('.quest').length ?? 0) === 60,
    'quests: All view first page is not 60 cards, got ' + (body()?.querySelectorAll('.quest').length ?? 0));
  const qSearch = body()?.querySelector<HTMLInputElement>('input[placeholder="Search quests"]');
  check(!!qSearch, 'quests: search box missing');
  qSearch!.value = 'gladius';
  qSearch!.dispatchEvent(new Event('input', { bubbles: true }));
  await sleep(60);
  check(text().includes('Old Gladius'), 'quests: All search did not surface Old Gladius');
  qSearch!.value = '';
  qSearch!.dispatchEvent(new Event('input', { bubbles: true }));
  await sleep(30);

  // Quest Helper sort dropdown + category chips (Bruno,
  // Jan 1, 2027): the Sort dropdown (the Finder's control,
  // matched) offers Level/Name/Reward above the quest list,
  // changing it reorders the list, and the Daily category
  // chip leaves only Daily-tagged cards.
  const qSort = body()?.querySelector<HTMLSelectElement>('#questSortSelect');
  check(!!qSort, 'quests: sort dropdown missing');
  check([...qSort?.options ?? []].map(o => o.text).join() === 'Level,Name,Reward',
    'quests: sort dropdown options are not Level/Name/Reward');
  check(qSort?.value === 'Level', 'quests: sort dropdown does not default to Level');
  const firstQuestCard = body()?.querySelector('.quest');
  check(!!firstQuestCard
    && (qSort!.compareDocumentPosition(firstQuestCard) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0,
    'quests: sort dropdown is not above the quest list');
  const qTitles = () => [...body()?.querySelectorAll('.quest .qtitle') ?? []]
    .map(t => t.textContent ?? '');
  const levelOrder = qTitles();
  const setQSort = (v: string) => {
    qSort!.value = v;
    qSort!.dispatchEvent(new Event('change', { bubbles: true }));
  };
  setQSort('Name');
  await sleep(60);
  check(qTitles().length === levelOrder.length && qTitles().join() !== levelOrder.join(),
    'quests: Name sort did not reorder the quest list');
  setQSort('Level');
  await sleep(60);
  check(qTitles().join() === levelOrder.join(), 'quests: Level sort did not restore the quest order');
  const dailyChip = [...body()?.querySelectorAll<HTMLButtonElement>('.catchips .chip') ?? []]
    .find(b => b.textContent === 'Daily');
  check(!!dailyChip, 'quests: Daily category chip missing');
  dailyChip?.click();
  await sleep(60);
  const dailyCards = [...body()?.querySelectorAll('.quest .qtitle') ?? []];
  check(dailyCards.length > 0 && dailyCards.every(t => (t.textContent ?? '').includes('Daily')),
    'quests: Daily chip left a non-Daily card visible');
  [...body()?.querySelectorAll<HTMLButtonElement>('.catchips .chip') ?? []]
    .find(b => b.textContent === 'All')?.click();
  await sleep(30);

  // Finder (Monster): chips filter, search selects, drops
  // accordion opens ETC by default and toggles.
  await clickTab('Finder');
  const chipBtns = () => [...body()?.querySelectorAll<HTMLButtonElement>('.chips .chip') ?? []];
  check(chipBtns().length === 7, 'finder: expected 7 monster chips, got ' + chipBtns().length);
  chipBtns().find(b => b.textContent === 'Bosses')?.click();
  await sleep(30);
  check([...body()?.querySelectorAll('.grid .tile') ?? []].some(t => t.textContent?.includes('Mano')),
    'finder: Bosses chip did not surface Mano');
  chipBtns().find(b => b.textContent === 'All')?.click();
  await sleep(30);
  const search = body()?.querySelector<HTMLInputElement>('input[placeholder="Search monsters"]');
  search!.value = 'slime';
  search!.dispatchEvent(new Event('input', { bubbles: true }));
  await sleep(60);
  check(body()?.querySelector('.table-card .mcell strong')?.textContent === 'Slime',
    'finder: Slime detail missing');
  check(!body()?.querySelector('.detail-head'), 'finder: detail-head banner still rendered');
  check(text().includes('Drops · 19'), 'finder: Slime drops heading wrong');
  check(text().includes('ETC ·'), 'finder: drops accordion ETC section missing');
  check(text().includes('Squishy Liquid'), 'finder: ETC drops not open by default');
  const equipHead = [...body()?.querySelectorAll<HTMLButtonElement>('.drophead') ?? []]
    .find(b => b.textContent?.includes('EQUIP'));
  check(!!equipHead, 'finder: EQUIP accordion missing');
  equipHead?.click();
  await sleep(30);
  check(text().includes('Blue Training Shirt'), 'finder: EQUIP drops did not open on toggle');
  // Gear hover on a drop cell (Bruno, Jan 1, 2027): the same
  // shared popup as the Build tab, and the click underneath
  // (drop -> item) is unaffected — asserted by the Phase 4
  // navigation checks that follow this section.
  const dropCell = [...body()?.querySelectorAll<HTMLButtonElement>('.dropcell') ?? []]
    .find(b => b.textContent?.includes('Blue Training Shirt'));
  check(!!dropCell, 'finder hover: Blue Training Shirt drop cell missing');
  dropCell?.dispatchEvent(new Event('mouseenter'));
  await waitFor(() => !!document.querySelector('.geartip'), 'finder drop hover tip appears');
  check((document.querySelector('.geartip')?.textContent ?? '').includes('Blue Training Shirt'),
    'finder hover: drop tip does not name the item');
  dropCell?.dispatchEvent(new Event('mouseleave'));
  await waitFor(() => !document.querySelector('.geartip'), 'finder drop hover tip hides on leave');
  check((body()?.querySelectorAll('.mapwrap .pin').length ?? 0) > 0, 'finder: map has no pins');

  // ---- Phase 4: Item Finder ----
  const modeBtns = () => [...body()?.querySelectorAll<HTMLButtonElement>('.modes .chip') ?? []];
  check(modeBtns().length === 3, 'finder: expected 3 mode buttons, got ' + modeBtns().length);
  modeBtns().find(b => b.textContent?.includes('Item'))?.click();
  await sleep(60);
  check(!!body()?.querySelector('input[placeholder="Search items"]'), 'item: search placeholder did not switch');
  // The search box is shared across modes (Python behaviour):
  // clear the 'slime' query left over from the Monster section.
  const itemSearch = body()?.querySelector<HTMLInputElement>('input[placeholder="Search items"]');
  if (itemSearch && itemSearch.value) {
    itemSearch.value = '';
    itemSearch.dispatchEvent(new Event('input', { bubbles: true }));
    await sleep(60);
  }
  const itemChips = () => [...body()?.querySelectorAll<HTMLButtonElement>('.chips')[0]?.querySelectorAll('.chip') ?? []];
  check(itemChips().length === 7, 'item: expected 7 category chips, got ' + itemChips().length);
  // Default selection is Blue Potion: sources heading + dropper table.
  check(text().includes('Sources · 52 monsters'), 'item: Blue Potion sources heading missing, got: ' + text().slice(0, 200));
  check(text().includes('Shop: Mina (Lith Harbor)'), 'item: shop lines missing');
  check(text().includes('Green Mushroom'), 'item: dropper table first rows missing');
  const liveDropperRows = body()?.querySelectorAll('.itemtable .trow').length ?? 0;
  check(liveDropperRows > 1 && liveDropperRows < 52,
    `item: dropper table not virtualized (${liveDropperRows} live rows for 52 droppers)`);
  check(!text().includes('Blue Potion · Use'), 'item: selected-item title header should be gone (v0.9.28)');
  // Weapons chip surfaces the class sub-chips; Magician narrows to wands.
  itemChips().find(b => b.textContent === 'Weapons')?.click();
  await sleep(40);
  const classChips = () => [...body()?.querySelectorAll<HTMLButtonElement>('.classchips .chip') ?? []];
  check(classChips().length === 6, 'item: expected 6 class chips under Weapons, got ' + classChips().length);
  classChips().find(b => b.textContent === 'Magician')?.click();
  await sleep(40);
  const weaponTiles = [...body()?.querySelectorAll('.grid .tile') ?? []].map(t => t.textContent ?? '');
  check(weaponTiles.length > 0 && weaponTiles.length <= 8, 'item: collapsed tiles not bounded to 8');
  check(!weaponTiles.some(t => t.includes('Blue Potion')), 'item: stale potion tile under Weapons/Magician');
  check(weaponTiles.some(t => t.includes('Wand') || t.includes('Cromi')), 'item: no Magician weapon tile, got: ' + weaponTiles.join('|').slice(0, 160));
  // Gear hover on an item tile: a Magician weapon tile shows
  // the detailed stats card (its Class row proves the shared
  // card rendered, not the basic line).
  const itemTile = body()?.querySelector<HTMLElement>('.grid .tile');
  check(!!itemTile, 'item hover: no item tile to hover');
  itemTile?.dispatchEvent(new Event('mouseenter'));
  await waitFor(() => !!document.querySelector('.geartip'), 'item hover tip appears');
  check((document.querySelector('.geartip')?.textContent ?? '').includes('Class'),
    'item hover: tip lacks the stats card, got: '
    + (document.querySelector('.geartip')?.textContent ?? '').slice(0, 120));
  itemTile?.dispatchEvent(new Event('mouseleave'));
  await waitFor(() => !document.querySelector('.geartip'), 'item hover tip hides on leave');
  // Expand: full grid, virtualized, no stale tiles on chip switch.
  itemChips().find(b => b.textContent === 'All')?.click();
  await sleep(40);
  const expandBtn = () => [...body()?.querySelectorAll<HTMLButtonElement>('.expandbtn') ?? []][0];
  expandBtn()?.click();
  await sleep(80);
  const liveTiles = () => body()?.querySelectorAll('.xtile').length ?? 0;
  check(liveTiles() > 0 && liveTiles() <= 40, `item expand: ${liveTiles()} live tiles for 917 items (bound 40)`);
  check(text().includes('Collapse'), 'item expand: footer did not switch to Collapse');
  itemChips().find(b => b.textContent === 'Weapons')?.click();
  await sleep(60);
  const expandedTexts = [...body()?.querySelectorAll('.xtile') ?? []].map(t => t.textContent ?? '');
  check(expandedTexts.length > 0 && !expandedTexts.some(t => t.includes('Blue Potion')),
    'item expand: stale tiles after chip switch (v0.9.28)');
  expandBtn()?.click();
  await sleep(40);
  check((body()?.querySelectorAll('.xtile').length ?? 0) === 0, 'item expand: grid did not collapse');
  // Equip stats (v1.0.3): searching a weapon with a guide
  // record shows its stats block in the detail area, from the
  // same slot text the Build tab renders; a potion shows none.
  itemSearch!.value = 'razor';
  itemSearch!.dispatchEvent(new Event('input', { bubbles: true }));
  await sleep(60);
  check(text().includes('STATS'), 'item stats: no stats block for Razor');
  // Tooltip layout (v1.0.5; v1.0.6 order): the record renders
  // as game-style rows — Class, Req Lv, Type, one stat per
  // line — not the raw source string.
  const razorCard = body()?.querySelector('.statscard')?.textContent ?? '';
  check(razorCard.includes('Req Lv') && razorCard.includes('Weapon Atk') && razorCard.includes('+23'),
    'item stats: Razor tooltip rows missing, got: ' + razorCard.slice(0, 160));
  check(razorCard.includes('Attack Speed'), 'item stats: Razor attack speed line missing');
  check(razorCard.includes('All classes'), 'item stats: Razor class line missing (unrestricted in the data)');
  itemChips().find(b => b.textContent === 'All')?.click();
  await sleep(40);
  // Blue Plain Robe (Bruno's reference tooltip): the guide
  // record states only Lv 15 and INT +3, but the OSMS client
  // record (v1.0.6 enrichment) states the full stats — Req
  // INT 20, Weapon Def. +29, Magic Def. +38, 10 slots — and
  // the card must show exactly those, with Magician as the
  // ONLY class on the class line.
  itemSearch!.value = 'blue plain robe';
  itemSearch!.dispatchEvent(new Event('input', { bubbles: true }));
  await sleep(60);
  const robeCard = body()?.querySelector('.statscard')?.textContent ?? '';
  check(robeCard.includes('Req Lv') && robeCard.includes('15'),
    'tooltip: robe requirements block missing, got: ' + robeCard.slice(0, 160));
  check(robeCard.includes('Magician'), 'tooltip: robe class line missing');
  check(!robeCard.includes('Warrior') && !robeCard.includes('Bowman') && !robeCard.includes('Thief'),
    'tooltip: robe class line names classes the gear is not for');
  check(robeCard.includes('INT') && robeCard.includes('+3'), 'tooltip: robe INT line missing');
  check(robeCard.includes('Weapon Def.') && robeCard.includes('+29')
    && robeCard.includes('Magic Def.') && robeCard.includes('+38'),
    'tooltip: robe def lines from the client record missing, got: ' + robeCard.slice(0, 200));
  itemSearch!.value = 'blue potion';
  itemSearch!.dispatchEvent(new Event('input', { bubbles: true }));
  await sleep(60);
  check(text().includes('Sources · 52 monsters'), 'item stats: Blue Potion not re-selected');
  check(!text().includes('STATS'), 'item stats: Blue Potion gained a stats block');
  itemSearch!.value = '';
  itemSearch!.dispatchEvent(new Event('input', { bubbles: true }));
  await sleep(40);

  // ---- v1.0.5: the expanded Item grid under a search filter
  // — Bruno's exact v1.0.4 report (Gear chip + 'lo' search +
  // Expand): tiles showed names with no icons and clicks did
  // not select. Two real-app-only causes, both now covered
  // here: the atlas sheet was a blob: URL the app CSP blocks
  // (this harness only takes the atlas path at all because
  // tests/stress.mjs stubs Image/canvas), and the selection
  // effect compared the $state-proxied selection against raw
  // list entries by identity, looped, and ate the clicks.
  itemChips().find(b => b.textContent === 'Gear')?.click();
  await sleep(40);
  itemSearch!.value = 'lo';
  itemSearch!.dispatchEvent(new Event('input', { bubbles: true }));
  await sleep(60);
  expandBtn()?.click();
  const xTiles = () => [...body()?.querySelectorAll<HTMLElement>('.xtile') ?? []];
  const tileIconOk = (t: Element): boolean => {
    const span = t.querySelector<HTMLElement>('span.tileicon');
    if (span) return (span.getAttribute('style') ?? '').includes('url("data:image/');
    const img = t.querySelector<HTMLImageElement>('img');
    return !!img && !!img.getAttribute('src');
  };
  await waitFor(() => xTiles().length > 0 && xTiles().every(tileIconOk)
    && xTiles().some(t => !!t.querySelector('span.tileicon')),
    'expanded Gear/lo tiles painted from the atlas');
  check(xTiles().every(tileIconOk),
    'item expand (search): a live tile has no painted icon');
  const redTile = xTiles().find(t => (t.textContent ?? '').includes('Red Loosecap'));
  check(!!redTile, 'item expand (search): Red Loosecap tile missing under Gear/lo');
  redTile?.click();
  await waitFor(() => (body()?.querySelector('.itemtable')?.textContent ?? '').includes('Octopus'),
    'expanded click selects Red Loosecap (Octopus dropper)');
  check(redTile?.classList.contains('on') ?? false,
    'item expand (search): clicked tile did not gain the selected style');
  check(text().includes('Sources · 1 monster'),
    'item expand (search): detail did not follow the click');
  expandBtn()?.click();
  await sleep(40);
  check(xTiles().length === 0, 'item expand (search): grid did not collapse after the click checks');

  // ---- v1.0.5: Monster -> Item drop navigation. Clicking a
  // drop in Monster mode opens that item in Item mode,
  // expanded on the item, showing the item's own detail.
  modeBtns().find(b => b.textContent?.includes('Monster'))?.click();
  await sleep(60);
  const monsterSearch = body()?.querySelector<HTMLInputElement>('input[placeholder="Search monsters"]');
  check(!!monsterSearch, 'drop nav: monster search missing after mode switch');
  monsterSearch!.value = 'slime';
  monsterSearch!.dispatchEvent(new Event('input', { bubbles: true }));
  await sleep(60);
  check(body()?.querySelector('.table-card .mcell strong')?.textContent === 'Slime',
    'drop nav: Slime not selected');
  let shirtBtn = [...body()?.querySelectorAll<HTMLButtonElement>('.dropcell') ?? []]
    .find(b => (b.textContent ?? '').includes('Blue Training Shirt'));
  if (!shirtBtn) {
    [...body()?.querySelectorAll<HTMLButtonElement>('.drophead') ?? []]
      .find(b => b.textContent?.includes('EQUIP'))?.click();
    await sleep(60);
    shirtBtn = [...body()?.querySelectorAll<HTMLButtonElement>('.dropcell') ?? []]
      .find(b => (b.textContent ?? '').includes('Blue Training Shirt'));
  }
  check(!!shirtBtn, 'drop nav: Blue Training Shirt drop cell is not a clickable button');
  shirtBtn?.click();
  await waitFor(() => !!body()?.querySelector('input[placeholder="Search items"]'),
    'drop nav: click did not switch to Item mode');
  check(text().includes('Sources · 2 monsters'),
    'drop nav: detail is not Blue Training Shirt (Sources heading)');
  check((body()?.querySelector('.itemtable')?.textContent ?? '').includes('Slime'),
    'drop nav: dropper table does not list Slime');
  await waitFor(() => xTiles().some(t => (t.textContent ?? '').includes('Blue Training Shirt')
    && t.classList.contains('on')), 'drop nav: expanded grid landed on Blue Training Shirt');
  expandBtn()?.click();
  await sleep(40);

  // ---- Item -> Monster navigation + Item sort (Bruno,
  // Jan 1, 2027): the dropper table's monster cells are
  // buttons opening that monster in Monster mode (the
  // mirror of the drop navigation above), and the Sort
  // dropdown above the grid orders the item list.
  const navSearch = body()?.querySelector<HTMLInputElement>('input[placeholder="Search items"]');
  check(!!navSearch, 'item->monster: item search missing');
  navSearch!.value = 'blue training shirt';
  navSearch!.dispatchEvent(new Event('input', { bubbles: true }));
  await sleep(60);
  check(text().includes('Sources · 2 monsters'), 'item->monster: Blue Training Shirt not selected');
  const mobBtn = [...body()?.querySelectorAll<HTMLButtonElement>('.moblink') ?? []]
    .find(b => (b.textContent ?? '').includes('Slime'));
  check(!!mobBtn, 'item->monster: Slime dropper cell is not a clickable button');
  mobBtn?.click();
  await waitFor(() => !!body()?.querySelector('input[placeholder="Search monsters"]'),
    'item->monster: click did not switch to Monster mode');
  check(body()?.querySelector('.table-card .mcell strong')?.textContent === 'Slime',
    'item->monster: Slime detail not shown after navigation');
  await waitFor(() => xTiles().some(t => (t.textContent ?? '').includes('Slime')
    && t.classList.contains('on')), 'item->monster: expanded grid did not land on Slime');
  expandBtn()?.click();
  await sleep(40);
  modeBtns().find(b => b.textContent?.includes('Item'))?.click();
  await sleep(60);
  const sortSel = () => body()?.querySelector<HTMLSelectElement>('#itemSortSelect');
  check(!!sortSel(), 'item sort: sort dropdown missing');
  check([...sortSel()?.options ?? []].map(o => o.text).join() === 'Default,Name,Req Lv,Value',
    'item sort: dropdown options are not Default/Name/Req Lv/Value, got '
    + [...sortSel()?.options ?? []].map(o => o.text).join());
  check(sortSel()?.value === 'Default', 'item sort: dropdown does not default to Default');
  // Above the grid: the dropdown precedes the first tile in
  // the DOM (its row is right-aligned by the .sortrow rule,
  // source-pinned in the unit tests).
  const firstItemTile = body()?.querySelector('.grid .tile');
  check(!!firstItemTile
    && (sortSel()!.compareDocumentPosition(firstItemTile) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0,
    'item sort: dropdown is not above the item grid');
  const setSort = (v: string) => {
    const sel = sortSel()!;
    sel.value = v;
    sel.dispatchEvent(new Event('change', { bubbles: true }));
  };
  setSort('Value');
  await sleep(40);
  expandBtn()?.click();
  await sleep(80);
  check((body()?.querySelector('.xtile')?.textContent ?? '').includes('Rotten Mushmom Cap'),
    'item sort: Value did not put the top NPC-priced item first, got: '
    + (body()?.querySelector('.xtile')?.textContent ?? '').slice(0, 80));
  expandBtn()?.click();
  await sleep(40);
  setSort('Default');
  await sleep(40);

  // ---- Phase 4: Training mode ----
  modeBtns().find(b => b.textContent?.includes('Training'))?.click();
  await sleep(60);
  const bandTiles = () => [...body()?.querySelectorAll('.grid .tile') ?? []];
  // 5 visible bands: the 6th data entry is the "Sell to
  // players / Mesos" tile Bruno removed (change note 7).
  check(bandTiles().length === 5, 'training: expected 5 band tiles, got ' + bandTiles().length);
  check(!text().includes('Sell to players'), 'training: Sell to players tile still shown');
  check(bandTiles().some(t => t.className.includes('rim-green')), 'training: Lv 17 band has no green rim');
  check(text().includes('Est.'), 'training: labelled estimate missing');
  // Rate labels (v1.0.3): the band tiles say EXP/hr, not a
  // bare /hr, so a first-time reader knows what the rate is.
  check(bandTiles().some(t => (t.textContent ?? '').includes('EXP/hr')),
    'training: no band tile carries the EXP/hr label');
  check(!bandTiles().some(t => /(?<!EXP)\/hr/.test(t.textContent ?? '')),
    'training: a band tile still shows a bare /hr rate');
  check(text().includes('Green Mushroom'), 'training: table missing Green Mushroom');
  check((body()?.querySelectorAll('.mapwrap .pin').length ?? 0) > 0, 'training: map has no pins');
  check(!text().includes('Best spots'), 'training: Best spots should be empty without session rows');
  // Seed saved sessions (web-preview seam): rankings + "yours".
  localStorage.setItem('tracker-session-rows', JSON.stringify([
    { session_id: 's1', active_minutes: '45', exp_per_hour: '10000', mesos_per_hour: '6000', monster: 'Green Mushroom', map: 'Victoria Road : Tree Dungeon, Forest Up North IV' },
    { session_id: 's2', active_minutes: '20', exp_per_hour: '8000', mesos_per_hour: '4000', monster: 'Bubbling', map: 'Kerning City Subway : Line 1 <Area 1>' },
  ]));
  modeBtns().find(b => b.textContent?.includes('Monster'))?.click();
  await sleep(30);
  modeBtns().find(b => b.textContent?.includes('Training'))?.click();
  await sleep(60);
  check(text().includes('Best spots'), 'training: Best spots missing with seeded sessions');
  check(text().includes('Your sessions:'), 'training: "yours" estimate line missing with seeded sessions');
  check(text().includes('yours 9,385 EXP/hr'),
    'training: weighted yours rate not labelled EXP/hr, got: ' + text().slice(0, 300));
  check(text().includes('Mesos/hr'), 'training: Best spots mesos rate not labelled Mesos/hr');
  localStorage.removeItem('tracker-session-rows');

  // 20x class/build switches: cycle every class, then every build of
  // the default class, asserting the Skills tab re-renders and no
  // skill icon <img> is left with an empty src.
  const classSel = document.querySelector<HTMLSelectElement>('#classSelect')!;
  const buildSel = document.querySelector<HTMLSelectElement>('#buildSelect')!;
  const classes = [...classSel.options].map(o => o.text);
  check(classes.length === 5, 'five classes, got ' + classes.length);
  tabButtons()[0].click();
  await sleep(10);
  for (let i = 0; i < 20; i++) {
    if (i < classes.length) {
      classSel.value = classes[i];
      classSel.dispatchEvent(new Event('change', { bubbles: true }));
    } else {
      const opts = [...buildSel.options];
      buildSel.value = opts[i % opts.length].value;
      buildSel.dispatchEvent(new Event('change', { bubbles: true }));
    }
    await sleep(10);
    const body = tabBody();
    // Beginner builds use Python's Beginner/Past Lv 10 section
    // headers; every other family uses 1st job/2nd job.
    const skillsText = body?.textContent ?? '';
    check(!!body && (skillsText.includes('1st job') || skillsText.includes('Past Lv 10')),
      `class/build switch ${i}: skills tab stale`);
    const badImgs = [...document.querySelectorAll<HTMLImageElement>('.tab-body img')]
      .filter(img => !img.getAttribute('src'));
    check(badImgs.length === 0, `class/build switch ${i}: ${badImgs.length} imgs with empty src`);
  }

  // ---- Phase 7: the splash is a pure loading cover — by the
  // time the app is interactive it must be gone (no minimum
  // duration), and the update banner stays hidden until a real
  // check in the installed app finds something.
  check(document.querySelector('.splash') === null, 'phase7: splash cover still present after load');
  check(document.querySelector('.update-banner') === null, 'phase7: update banner visible without a check');

  // ---- 1.0.2 (change notes I + J): the main screen carries
  // exactly one Start/Pause and the one-click Setup button,
  // side by side in the tracker column; the Manual Feed is
  // gone; in the web preview (no Tauri) both buttons answer
  // with a visible message instead of failing silently.
  const allText = () => document.body.textContent ?? '';
  check(!allText().includes('Manual feed'), '1.0.2: Manual Feed still rendered');
  const startBtns = [...document.querySelectorAll<HTMLButtonElement>('button')]
    .filter(b => ['Start', 'Pause'].includes(b.textContent?.trim() ?? ''));
  check(startBtns.length === 1, '1.0.2: expected exactly one Start/Pause button, got ' + startBtns.length);
  const setupBtn = [...document.querySelectorAll<HTMLButtonElement>('button')]
    .find(b => b.textContent?.trim() === 'Setup');
  check(!!setupBtn, '1.0.2: Setup button missing from the main screen');
  check(!!startBtns[0] && !!setupBtn && startBtns[0].parentElement === setupBtn.parentElement,
    '1.0.2: Start and Setup are not side by side in one row');
  check(startBtns[0]?.textContent?.trim() === 'Start', '1.0.2: idle Start/Pause label is not Start');
  setupBtn?.click();
  await sleep(30);
  check(allText().includes('Setup needs the desktop app on Windows'),
    '1.0.2: Setup click gave no visible result in the preview');
  startBtns[0]?.click();
  await sleep(30);
  check(allText().includes('Live reading needs the desktop app on Windows'),
    '1.0.2: Start click gave no visible result in the preview');
  check(startBtns[0]?.textContent?.trim() === 'Start',
    '1.0.2: Start label flipped without a live session');

  // ---- Panels fit their column (v1.0.3): Bruno's Setup panel
  // clipped buttons mid-label and ran region rows off the
  // edge. happy-dom has no layout engine, so the geometric
  // guarantee is pinned at the CSS level in
  // tests/release-103.test.ts; here the panels are opened for
  // real (at the app's own 340 px column) and every control
  // must render with its COMPLETE label and every region
  // field present — the DOM-level half of "everything is
  // readable".
  const menuBtn = document.querySelector<HTMLButtonElement>('button[aria-label="Menu"]');
  const openPanelViaMenu = async (label: string) => {
    menuBtn?.click();
    await sleep(30);
    const item = [...document.querySelectorAll<HTMLButtonElement>('.menu button')]
      .find(b => (b.textContent ?? '').includes(label));
    item?.click();
    await sleep(40);
    return document.querySelector('.panel-col .panel');
  };
  const setupPanel = await openPanelViaMenu('Setup');
  check(!!setupPanel, 'panels: Setup panel did not open');
  const panelBtns = [...(setupPanel?.querySelectorAll<HTMLButtonElement>('button') ?? [])]
    .map(b => b.textContent?.trim() ?? '');
  check(panelBtns.includes('Debug snapshot'),
    'panels: Debug snapshot button label incomplete: ' + panelBtns.join(' | '));
  check(panelBtns.includes('Auto scan'), 'panels: Auto scan button missing');
  check(panelBtns.some(t => t === 'Start live' || t === 'Stop live'),
    'panels: live reader button missing');
  check((setupPanel?.querySelectorAll('input.num').length ?? 0) === 4,
    'panels: region row does not render all four numeric fields');
  check(panelBtns.includes('Set'), 'panels: region Set button missing');
  check((setupPanel?.querySelectorAll('input').length ?? 0) >= 6,
    'panels: character/region/path inputs missing');
  const settingsPanel = await openPanelViaMenu('Settings');
  check(!!settingsPanel, 'panels: Settings panel did not open');
  const settingsBtns = [...(settingsPanel?.querySelectorAll<HTMLButtonElement>('button') ?? [])]
    .map(b => b.textContent?.trim() ?? '');
  check(settingsBtns.includes('Check for updates'),
    'panels: Check for updates button label incomplete: ' + settingsBtns.join(' | '));
  // Five checkboxes since the Jan 1, 2027 removal took the
  // Auto-detect monster toggle out with the detector.
  check((settingsPanel?.querySelectorAll('input[type="checkbox"]').length ?? 0) >= 5,
    'panels: Settings checkboxes missing');

  // ---- v1.0.6 preview + Start path (Bruno: "once the setup
  // is complete, none of the data is updated on the tracker,
  // the current EXP doesnt show or the current mesos"): the
  // same snapshot handlers the Tauri listeners call are driven
  // with fixtures here, so the idle-after-Setup display and
  // the Start display are both asserted at the UI level — the
  // v1.0.1 failure mode (values never move) cannot pass.
  const cardByLabel = (label: string) =>
    [...document.querySelectorAll<HTMLElement>('.cards .card')]
      .find(c => c.querySelector('label')?.textContent?.trim() === label)?.textContent ?? '';
  // Idle, before any preview: the EXP card shows the dash.
  check(cardByLabel('Current EXP').includes('—'), 'preview: idle EXP card is not the dash before preview');
  handlePreviewSnapshot({
    running: true, level: 17, exp: 2513, percent: 59.83,
    inventory_mesos: 4802, error: null,
  });
  await sleep(40);
  check(cardByLabel('Current EXP').includes('2,513'),
    'preview: idle EXP card does not show the preview reading, got: ' + cardByLabel('Current EXP').slice(0, 120));
  // Jan 1, 2027 merge: the merged Current EXP card carries
  // the To level remainder beside the bar (Lv 17 needs
  // 11,040; 11,040 - 2,513 = 8,527), and the inventory
  // balance must NOT appear here — it lives only in the
  // Mesos picked up box (Bruno's word, same day).
  check(cardByLabel('Current EXP').includes('8,527 to level'),
    'preview: merged EXP card lacks the remaining EXP beside the bar, got: ' + cardByLabel('Current EXP').slice(0, 160));
  check(cardByLabel('To level') === '',
    'preview: a standalone To level card is back in the column');
  check(!cardByLabel('Current EXP').includes('Inventory'),
    'preview: idle EXP card still carries the inventory balance (Mesos picked up box only)');
  // Bruno, Jan 1, 2027: the inventory balance belongs WITH
  // the Mesos picked up box — as its own labelled line,
  // never as the pickup number (the big stays 0 here: this
  // preview has picked up nothing).
  const previewMesoCard = [...document.querySelectorAll<HTMLElement>('.cards .card')]
    .find(c => c.querySelector('label')?.textContent?.trim() === 'Mesos picked up');
  check((previewMesoCard?.querySelector('.big')?.textContent ?? '').trim() === '0'
    && (previewMesoCard?.textContent ?? '').includes('Inventory 4,802 mesos'),
    'preview: mesos card must carry the labelled inventory line without counting it as pickups, got: '
      + (previewMesoCard?.textContent ?? '').slice(0, 120));
  // A failing preview says so in the tracker column.
  handlePreviewSnapshot({
    running: true, level: null, exp: null, percent: null,
    inventory_mesos: null,
    error: 'game window not found (is MapleStory Classic running and visible?)',
  });
  await sleep(40);
  check(allText().includes('game window not found'),
    'preview: a failed preview read left no visible error');
  handlePreviewSnapshot({
    running: true, level: 17, exp: 2513, percent: 59.83,
    inventory_mesos: 4802, error: null,
  });
  await sleep(40);
  check(!allText().includes('game window not found'), 'preview: error did not clear after a good read');

  // ---- v1.0.8 preview counting (Bruno: "I'm farming and
  // it still doesnt show anything" — he farmed with Start
  // up and the cards sat at zero): a preview snapshot with
  // accumulated counters must move the idle EXP gained /
  // Mesos picked up cards, with the Session clock still at
  // 00:00:00 and the state named on the status line. Nothing
  // here is a session. (Jan 1, 2027: kills/drops left the
  // snapshot with the detector/drop removal — the column
  // must not grow a Kills or Drops card back.)
  handlePreviewSnapshot({
    running: true, level: 18, exp: 5527, percent: 40.30,
    inventory_mesos: 2940, error: null,
    gained_exp: 289, pickup_mesos: 300,
    inventory_mesos_gained: 914,
    exp_per_hour: 23120, meso_per_hour: 14880,
    rates5: { exp: 20000, meso: 12000 },
    rates15: { exp: 23120, meso: 14880 },
    recent_gains: [{ key: 'meso', text: '+300', at: Date.now() / 1000 }],
    level_up: false, map: null,
  });
  await sleep(40);
  check(cardByLabel('EXP gained').includes('289'),
    'preview counting: EXP gained card does not move in preview, got: ' + cardByLabel('EXP gained').slice(0, 120));
  // The pickup number is the ledger total (300); the
  // balance rides as its own labelled line (Bruno, Jan 1,
  // 2027: the balance belongs with the Mesos picked up box)
  // and is never the card's number.
  const countingMesoCard = [...document.querySelectorAll<HTMLElement>('.cards .card')]
    .find(c => c.querySelector('label')?.textContent?.trim() === 'Mesos picked up');
  check((countingMesoCard?.querySelector('.big')?.textContent ?? '').includes('300')
    && (countingMesoCard?.textContent ?? '').includes('Inventory 2,940 mesos'),
    'preview counting: mesos card must show pickups as the number and the balance as a labelled line, got: '
      + (countingMesoCard?.textContent ?? '').slice(0, 120));
  check(cardByLabel('Session').includes('00:00:00'),
    'preview counting: the session clock must stay at zero in preview, got: ' + cardByLabel('Session').slice(0, 120));
  // Rate cards (Bruno, Jan 1, 2027): EXP/hr and Mesos/hr
  // stand as their own cards — the session rate big, the
  // 5m/15m rates beneath — and the totals cards no longer
  // carry "/ hr" sub-lines or the banked figure.
  check(cardByLabel('EXP/hr').includes('23,120') && cardByLabel('EXP/hr').includes('5m 20,000')
    && cardByLabel('EXP/hr').includes('15m 23,120'),
    'rate cards: preview EXP/hr card does not carry the session + 5m/15m rates, got: ' + cardByLabel('EXP/hr').slice(0, 120));
  check(cardByLabel('Mesos/hr').includes('14,880') && cardByLabel('Mesos/hr').includes('5m 12,000'),
    'rate cards: preview Mesos/hr card does not carry the session + 5m rates, got: ' + cardByLabel('Mesos/hr').slice(0, 120));
  check(!cardByLabel('EXP gained').includes('/ hr'),
    'rate cards: EXP gained card still carries a "/ hr" sub-line, got: ' + cardByLabel('EXP gained').slice(0, 120));
  check(!cardByLabel('Mesos picked up').includes('banked'),
    'rate cards: Mesos picked up card still carries the banked figure');
  check(cardByLabel('Kills') === '' && cardByLabel('Drops') === '',
    'removal: the tracker column grew a Kills or Drops card back');
  check(allText().includes('preview · counting'),
    'preview counting: the status line does not name the preview state');

  // ---- v1.0.8 meso display latency: the engine credited
  // 300 mesos in Bruno's first minute while he watched the
  // card sit at zero. Two successive live snapshots — the
  // total must move on the NEXT snapshot, not at a save
  // boundary. This first snapshot also proves Start begins
  // the formal session from zero: the preview's 289/300 do
  // not bleed into the session cards.
  ui.liveOn = true;
  handleLiveSnapshot({
    running: true, promoted: true,
    promoter: { looks: 0, agreements: 0, disagreements: 0, agreement_rate: 0, promoted: false, disabled: false },
    level: 18, exp: 5527, percent: 40.30,
    gained_exp: 0, pickup_mesos: 0,
    inventory_mesos: 2940, inventory_mesos_gained: 0,
    exp_per_hour: 0, meso_per_hour: 0, active_seconds: 5,
    map: null, part_status: '', bad_exp_warning: false, level_up: false,
    last_exp_raw: '5,527 / 13,716 [40.30%]',
    rates5: { exp: 0, meso: 0 }, rates15: { exp: 0, meso: 0 },
    history_samples: [],
    recent_gains: [], session_id: 2,
  });
  await sleep(40);
  check(!cardByLabel('EXP gained').includes('289'),
    'start reset: preview EXP gains bled into the session, got: ' + cardByLabel('EXP gained').slice(0, 120));
  check(!cardByLabel('Mesos picked up').includes('300'),
    'start reset: preview mesos bled into the session, got: ' + cardByLabel('Mesos picked up').slice(0, 120));
  handleLiveSnapshot({
    running: true, promoted: true,
    promoter: { looks: 0, agreements: 0, disagreements: 0, agreement_rate: 0, promoted: false, disabled: false },
    level: 18, exp: 5767, percent: 42.05,
    gained_exp: 240, pickup_mesos: 300,
    inventory_mesos: 3240, inventory_mesos_gained: 300,
    exp_per_hour: 14400, meso_per_hour: 18000, active_seconds: 61,
    map: null, part_status: '', bad_exp_warning: false, level_up: false,
    last_exp_raw: '5,767 / 13,716 [42.05%]',
    rates5: { exp: 14400, meso: 18000 }, rates15: { exp: 14400, meso: 18000 },
    history_samples: [],
    recent_gains: [{ key: 'meso', text: '+300', at: Date.now() / 1000 }], session_id: 2,
  });
  await sleep(40);
  check(cardByLabel('Mesos picked up').includes('300'),
    'meso display: total did not move on the next snapshot, got: ' + cardByLabel('Mesos picked up').slice(0, 120));
  ui.liveOn = false;
  ui.liveSnapshot = null;

  // Start after Setup: a live snapshot drives the session
  // cards — current EXP, EXP gained, mesos picked up.
  ui.liveOn = true;
  handleLiveSnapshot({
    running: true, promoted: false,
    promoter: { looks: 0, agreements: 0, disagreements: 0, agreement_rate: 0, promoted: false, disabled: false },
    level: 17, exp: 2802, percent: 66.6,
    gained_exp: 289, pickup_mesos: 186,
    inventory_mesos: 4988, inventory_mesos_gained: 186,
    exp_per_hour: 23120, meso_per_hour: 14880, active_seconds: 45,
    map: null, part_status: '', bad_exp_warning: false, level_up: false,
    last_exp_raw: '2,802 / 4,207 [66.60%]',
    rates5: { exp: 0, meso: 0 }, rates15: { exp: 0, meso: 0 },
    history_samples: [],
    recent_gains: [], session_id: 1,
  });
  await sleep(40);
  check(cardByLabel('Current EXP').includes('2,802'),
    'start path: live EXP card does not show the session reading, got: ' + cardByLabel('Current EXP').slice(0, 120));
  check(cardByLabel('EXP gained').includes('289'),
    'start path: EXP gained card does not move, got: ' + cardByLabel('EXP gained').slice(0, 120));
  check(cardByLabel('Mesos picked up').includes('186'),
    'start path: mesos picked up card does not move, got: ' + cardByLabel('Mesos picked up').slice(0, 120));
  check(!cardByLabel('Current EXP').includes('Inventory'),
    'start path: live EXP card still carries the inventory balance (Mesos picked up box only)');
  check(cardByLabel('Current EXP').includes('8,238 to level'),
    'start path: merged EXP card lacks the remaining EXP beside the bar, got: ' + cardByLabel('Current EXP').slice(0, 160));
  check(cardByLabel('Mesos picked up').includes('Inventory 4,988 mesos'),
    'start path: live mesos card lacks the labelled inventory line');
  check(cardByLabel('EXP/hr').includes('23,120'),
    'rate cards: live EXP/hr card does not show the session rate, got: ' + cardByLabel('EXP/hr').slice(0, 120));
  check(cardByLabel('Mesos/hr').includes('14,880'),
    'rate cards: live Mesos/hr card does not show the session rate, got: ' + cardByLabel('Mesos/hr').slice(0, 120));
  check(!cardByLabel('EXP gained').includes('/ hr') && !cardByLabel('Mesos picked up').includes('banked'),
    'rate cards: live totals cards still carry rate sub-lines or the banked figure');
  ui.liveOn = false;
  ui.liveSnapshot = null;

  check(domErrors.length === 0,
    'window errors during run: ' + domErrors.slice(0, 3).join(' | '));

  return { ok: failures.length === 0, checks, failures: failures.slice(0, 12), tabsSeen, maxLatencyMs };
}
