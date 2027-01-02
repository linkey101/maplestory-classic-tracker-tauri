import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { atlasIconStyle, layoutAtlas } from '../frontend/src/iconAtlas.ts';
import { MAP_MAX_WIDTH, mapBoxHeight } from '../frontend/src/core.ts';
import {
  cappedQuestMapWidth, questMapBoxHeight, QUEST_MAP_MAX_WIDTH,
} from '../frontend/src/guide.ts';

// Release 1.0.3 proofs (Bruno's field notes on v1.0.2):
//  1. the tracker column and the guide scroll independently;
//  2. a map never hijacks the wheel — zoom is Ctrl+wheel;
//  3. expanded-grid item icons paint from ONE decoded sprite
//     sheet instead of decoding per tile on the scroll path;
//  5. weapons/gear show the stats they provide, from the
//     guide gear-slot records the Build tab renders;
//  6. Training rates are labelled EXP/hr and Mesos/hr, and
//     the Start/Setup row sits at the top of the tracker
//     column, directly above the Session chart (left-aligned
//     in 1.0.3; centred in 1.0.4 at Bruno's word, see the
//     controls test below);
//  7. the Setup and Settings panels fit their 340 px column:
//     rows wrap, groups shrink, long text wraps — no clipping;
//  8. maps keep a fixed maximum box size and centre, however
//     wide the window grows.
// Behavioural proofs for 5 live in finder.test.ts (data) and
// the stress harness (DOM); the atlas maths is proven here
// and driven end-to-end by bench/grid-fling.mjs.

const read = (rel: string) => readFileSync(new URL(rel, import.meta.url), 'utf8');

// ---- 1. Independent scrolling: a definite height chain and
// per-column scroll areas, so the window never scrolls as a
// page and a gesture over one column cannot move the other.

test('1.0.3 scroll: the shell has a definite height chain', () => {
  const css = read('../frontend/src/app.css');
  assert.ok(css.includes('html, body, #app { height: 100%; }'), 'height chain missing');
  assert.ok(css.includes('#app { display: flex; flex-direction: column;'),
    '#app is not the column shell');
  assert.ok(css.includes('overscroll-behavior: none;'), 'page overscroll not contained');
  const app = read('../frontend/src/App.svelte');
  assert.ok(app.includes('main { display: flex; flex: 1;'),
    'main does not take the remaining window height');
});

test('1.0.3 scroll: scroll areas contain their own overscroll', () => {
  const css = read('../frontend/src/app.css');
  const framed = css.slice(css.indexOf('.framed > .scroll'));
  assert.ok(framed.includes('overscroll-behavior: contain;'),
    'framed scroll viewports chain their overscroll');
  const vl = read('../frontend/src/VirtualList.svelte');
  assert.ok(vl.includes('overscroll-behavior: contain'), 'virtual list box chains overscroll');
  const app = read('../frontend/src/App.svelte');
  const panelCss = app.slice(app.indexOf('.panel-col {'), app.indexOf('}', app.indexOf('.panel-col {')));
  assert.ok(panelCss.includes('overscroll-behavior: contain;'),
    'panel column chains overscroll');
});

// ---- 2. Maps: plain wheel scrolls, Ctrl+wheel zooms.

test('1.0.3 maps: wheel zoom requires Ctrl in both map components', () => {
  for (const rel of ['../frontend/src/MapView.svelte', '../frontend/src/QuestMap.svelte']) {
    const src = read(rel);
    const wheel = src.slice(src.indexOf('function onWheel'), src.indexOf('function onPointerDown'));
    assert.ok(wheel.includes('if (!e.ctrlKey) return;'), `${rel}: plain wheel still zooms`);
    assert.ok(wheel.indexOf('if (!e.ctrlKey) return;') < wheel.indexOf('e.preventDefault()'),
      `${rel}: the gesture is claimed before the Ctrl check`);
    assert.ok(src.includes('Ctrl+wheel to zoom'), `${rel}: aria label not updated`);
    // Pan and reset survive untouched.
    assert.ok(src.includes('ondblclick={reset}'), `${rel}: double-click reset removed`);
    assert.ok(src.includes('onpointermove'), `${rel}: drag pan removed`);
  }
  const quest = read('../frontend/src/QuestMap.svelte');
  assert.ok(quest.includes('ctrl + scroll to zoom · drag to pan'),
    'quest map hint does not name the Ctrl+wheel zoom');
  assert.ok(!quest.includes('class="hint">scroll to zoom'),
    'quest map hint still promises plain-scroll zoom');
});

// ---- 3. Icon atlas: layout + style maths.

test('1.0.3 atlas: layout centres each icon in a uniform cell', () => {
  const layout = layoutAtlas([
    { url: 'a.png', w: 20, h: 10 },
    { url: 'b.png', w: 30, h: 30 },
  ]);
  assert.equal(layout.cell, 30);
  assert.equal(layout.cols, 2);
  assert.equal(layout.rows, 1);
  assert.equal(layout.width, 60);
  assert.equal(layout.height, 30);
  assert.deepEqual(layout.rects.get('a.png'), { x: 5, y: 10, w: 20, h: 10 });
  assert.deepEqual(layout.rects.get('b.png'), { x: 30, y: 0, w: 30, h: 30 });
  // Degenerate inputs never produce a broken sheet.
  assert.equal(layoutAtlas([]).rects.size, 0);
  assert.equal(layoutAtlas([{ url: 'x.png', w: 0, h: 0 }]).rects.size, 0);
});

test('1.0.3 atlas: tile style reproduces object-fit contain from the sheet', () => {
  const layout = layoutAtlas([
    { url: 'a.png', w: 20, h: 10 },
    { url: 'b.png', w: 30, h: 30 },
  ]);
  // a.png in a 60px box: contain scale = min(60/20, 60/10) = 3;
  // sheet drawn at 180x90; the icon centre (15, 15) must land
  // on the box centre (30, 30): position = 30 - 15*3 = -15.
  const style = atlasIconStyle(layout, 'blob:sheet', 'a.png', 60)!;
  assert.ok(style.includes('background-image:url("blob:sheet")'));
  assert.ok(style.includes('background-size:180px 90px'), style);
  assert.ok(style.includes('background-position:-15px -15px'), style);
  // A full-cell icon at 2x: no offset.
  const full = layoutAtlas([{ url: 'c.png', w: 32, h: 32 }]);
  const s2 = atlasIconStyle(full, 'blob:sheet', 'c.png', 64)!;
  assert.ok(s2.includes('background-size:64px 64px'), s2);
  assert.ok(s2.includes('background-position:0px 0px'), s2);
  // Missing icon -> null, so the tile keeps its <img>.
  assert.equal(atlasIconStyle(layout, 'blob:sheet', 'nope.png', 64), null);
});

test('1.0.3 atlas: the expanded item grid paints from the sheet when it exists', () => {
  const finder = read('../frontend/src/FinderTab.svelte');
  assert.ok(finder.includes("from './iconAtlas'"), 'Finder does not use the atlas');
  assert.ok(finder.includes('ensureIconAtlas'), 'Finder never builds the sheet');
  assert.ok(finder.includes('class="tileicon"'), 'expanded tiles have no sheet element');
  // The whole index warms up front, not just the visible filter.
  assert.ok(finder.includes('preloadIcons(all)') || finder.includes('itemIndex.map'),
    'item warm-up is not index-wide');
});

// ---- 5. Item stats in the Finder detail.

test('1.0.3 stats: the Finder detail renders a stats block from the slot records', () => {
  const finder = read('../frontend/src/FinderTab.svelte');
  assert.ok(finder.includes('buildSlotStats'), 'Finder ignores the selected build record');
  assert.ok(finder.includes('itemStatsLine'), 'Finder ignores the index record');
  // Amended in 1.0.5: the tooltip layout renders first when
  // the record parses into fields; the single-line block
  // remains as the else-branch, still gated on a record.
  assert.ok(finder.includes('{:else if itemStats}'), 'stats block is not gated on a record');
  assert.ok(finder.includes('>STATS<'), 'stats block heading missing');
  const guide = read('../frontend/src/Guide.svelte');
  assert.ok(guide.includes('<FinderTab {guide} {monsters} {build} />'),
    'Guide does not pass the selected build to the Finder');
});

// ---- 6. Training labels + controls at the top.

test('1.0.3 training: tile rates are labelled EXP/hr, yours and est. alike', () => {
  const src = read('../frontend/src/TrainingMode.svelte');
  const sub = src.slice(src.indexOf('function tileSubtitle'), src.indexOf('function estLine'));
  assert.ok(sub.includes('} EXP/hr`'), 'tile rate lost its EXP/hr label: ' + sub);
  assert.ok((sub.match(/EXP\/hr/g) ?? []).length >= 2,
    'only one of the yours/est. tile rates is labelled');
  assert.equal((sub.match(/\/hr/g) ?? []).length, (sub.match(/EXP\/hr/g) ?? []).length,
    'a bare /hr rate remains on the tiles');
  assert.ok(src.includes('} Mesos/hr ·'), 'Best spots mesos rate is not labelled Mesos/hr');
  assert.ok(!src.includes('mesos/hr'), 'lowercase mesos/hr remains in Training');
  // The removed "Sell to players" band stays removed.
  assert.ok(src.includes('visibleTrainingBands'), 'Training lost the band filter');
});

test('1.0.3 controls, as amended in 1.0.4: Start/Setup above the Session chart, one row, centred', () => {
  const col = read('../frontend/src/TrackerColumn.svelte');
  const controlsAt = col.indexOf('class="card controls"');
  const chartAt = col.indexOf('class="card chart-card"');
  assert.ok(controlsAt > 0 && chartAt > 0 && controlsAt < chartAt,
    'controls are not directly above the Session chart');
  const row = col.slice(controlsAt, chartAt);
  assert.ok(row.includes('toggleLive') && row.includes('runOneClickSetup'),
    'Start and Setup are not together in the top row');
  // Centred since v1.0.4 (Bruno: "please center the buttons
  // start and setup"), superseding the v1.0.3 left alignment:
  // the row carries the center modifier and the stylesheet
  // centres it.
  assert.ok(row.includes('class="row center"'), 'controls row lost its centering modifier');
  assert.ok(col.includes('.row.center'), 'a centering rule was left behind');
  assert.ok(col.includes('justify-content: center'), 'controls row is not centred');
});

// ---- 7. Panels fit their column. The panel column is
// 340 px wide with 14 px panel padding: 312 px of content.
// happy-dom (the stress harness) has no layout engine, so the
// geometric guarantee is pinned here at the CSS level and the
// DOM-level half (complete labels, all fields rendered) is
// asserted in the stress harness.

test('1.0.3 panels: Setup and Settings can never overflow the 312 px content box', () => {
  for (const rel of ['../frontend/src/SetupPanel.svelte', '../frontend/src/SettingsPanel.svelte']) {
    const src = read(rel);
    const style = src.slice(src.indexOf('<style>'));
    // Rows wrap: a nowrap button row wider than the column
    // was the clipping mechanism (Debug snapshot cut off).
    const row = style.slice(style.indexOf('.row {'), style.indexOf('}', style.indexOf('.row {')));
    assert.ok(row.includes('flex-wrap: wrap'), `${rel}: panel rows do not wrap`);
    assert.ok(row.includes('min-width: 0'), `${rel}: panel rows cannot shrink`);
    // Grid groups shrink to the panel instead of forcing it wide.
    assert.ok(/\.panel \{[^}]*min-width: 0/.test(style), `${rel}: .panel cannot shrink`);
    assert.ok(/\.group \{[^}]*min-width: 0/.test(style), `${rel}: .group cannot shrink`);
    // Long status/path text wraps inside the panel.
    assert.ok(style.includes('overflow-wrap: break-word'), `${rel}: long panel text cannot wrap`);
    // No fixed width anywhere near the content box width.
    for (const m of style.matchAll(/(?:^|[;{]\s*)(?:min-)?width:\s*(\d+)px/g)) {
      assert.ok(Number(m[1]) <= 312, `${rel}: fixed width ${m[1]}px exceeds the panel content box`);
    }
  }
  // The Setup panel's flexible pieces are actually flexible.
  const setup = read('../frontend/src/SetupPanel.svelte');
  assert.ok(setup.includes('.row .grow { flex: 1 1 128px; min-width: 0; }'),
    'Setup inputs do not flex from a small basis');
  assert.ok(setup.includes('.num { width: 52px; flex: 0 1 52px; min-width: 0; }'),
    'region number fields cannot shrink or wrap');
});

// ---- 8. Map box caps: identical size at any window width
// above the cap, centred in the extra space.

test('1.0.3 maps: world map box size is identical at two widths above the cap', () => {
  assert.equal(mapBoxHeight(900, 986, 726), mapBoxHeight(1600, 986, 726),
    'world map height still grows with the window');
  assert.equal(mapBoxHeight(1600, 986, 726), Math.round(MAP_MAX_WIDTH * 726 / 986));
  assert.equal(MAP_MAX_WIDTH, 720);
  // Below the cap nothing changes: the box follows the container.
  assert.equal(mapBoxHeight(500, 986, 726), Math.round(500 * 726 / 986));
  const mv = read('../frontend/src/MapView.svelte');
  assert.ok(mv.includes('max-width:{MAP_MAX_WIDTH}px'), 'MapView box is not capped');
  assert.ok(mv.includes('margin-inline: auto'), 'MapView box does not centre in extra width');
  for (const rel of ['../frontend/src/FinderTab.svelte', '../frontend/src/TrainingMode.svelte']) {
    assert.ok(read(rel).includes('mapBoxHeight(mapWrapW, 986, 726)'),
      `${rel}: map height is not derived from the capped width`);
  }
});

test('1.0.3 maps: quest map box size is identical at two widths above the cap', () => {
  assert.equal(cappedQuestMapWidth(900), cappedQuestMapWidth(1600));
  assert.equal(cappedQuestMapWidth(1600), QUEST_MAP_MAX_WIDTH);
  assert.equal(QUEST_MAP_MAX_WIDTH, 700);
  assert.equal(cappedQuestMapWidth(500), 500, 'below the cap the box must follow the container');
  // Height derives from the capped width through the
  // natural-aspect formula, so it is identical above the cap too.
  assert.equal(
    questMapBoxHeight(cappedQuestMapWidth(900), null),
    questMapBoxHeight(cappedQuestMapWidth(1600), null));
  const qm = read('../frontend/src/QuestMap.svelte');
  assert.ok(qm.includes('max-width: 700px; margin-inline: auto'),
    'quest map box is not capped and centred in CSS');
  assert.ok(qm.includes('cappedQuestMapWidth'), 'quest map maths do not clamp to the cap');
});
