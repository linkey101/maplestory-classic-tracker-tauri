# Capture / reading architecture plan

## Transition programme (Dec 29, 2026)

Bruno approved starting the Tauri transition in phases. Phase 1
deliverables, which govern all later work:

- [PARITY.md](PARITY.md) — full Python v0.9.31 feature inventory
  (66 items: 11 done, 22 partial, 33 missing) with per-item status
  in this prototype.
- [RESEARCH.md](RESEARCH.md) — Tauri v2 best-practice research with
  the decisions taken (Svelte 5 + TS + Vite; hand-rolled
  virtualization; DOM maps; Rust-owned session state;
  tauri-plugin-updater on the existing releases repo).
- [PLAN.md](PLAN.md) — Phases 2–7 with exit criteria, performance
  budgets, the unchanged shadow promotion gate (≥98% over ≥200
  looks), cutover criteria, and the two-channel update migration.

The sections below remain the capture/reading architecture record
and the running parity notes through Python v0.9.31.

Rules carried over from the Python app, unchanged: screen-reading only,
no HP/MP scanning, no auto-pot, no game input, no process memory or
file reading, no network except the existing update check. Personal
use, not for sale; nothing publishes without Bruno's approval.

## Layers

1. **`crates/tracker-core`** (done): pure logic, no OS calls. EXP
   table, reading gate, pickup parser, session maths, and the
   `CaptureSource` trait. Unit-tested; mirrors `frontend/core.js` so
   the web preview behaves identically.
2. **Capture** (done Dec 29, 2026, `src-tauri/src/capture.rs`):
   strict-title game-window finding, PrintWindow
   (PW_RENDERFULLCONTENT, occlusion-proof, as v0.9.19 does) via raw
   user32/gdi32 FFI, validated BitBlt screen-grab fallback when the
   PrintWindow surface is black/blank. Regions predicted from the
   1024×768 design area scaled by window height. Never HP/MP
   regions. Manual calibration override still to come.
3. **Reading** (done, shadow): `tracker-core/src/reader.rs` ports
   `reader_v2.py` render-and-compare glyph reading (components,
   height-cluster line groups, score/lead/line/label thresholds,
   lost-leading-digit guard, over-requirement decimal-shift gate)
   plus predicted regions, frame hash/usability, and the shadow
   agreement scorer (promote at ≥98% over ≥200 looks). Pickup lines
   use colour-mask + external Tesseract subprocess (3 s bounded),
   same as Python, with render-and-compare (+NN) amounts as a
   cross-check. Digit-template auto-learn not ported yet.
4. **Worker** (done, shadow): a Rust thread polls capture+reading
   every 700 ms, frame-hash-skips unchanged pickup OCR, emits
   `shadow-reading` Tauri events, and stores the latest read for
   manual comparison IPC. It never mutates the session. The UI
   thread never blocks on OCR — the GIL starvation class of bug
   from Python v0.6.0 cannot recur.
5. **Frontend**: Svelte 5 + TypeScript + Vite SPA (Phase 2,
   Dec 29 2026; was vanilla JS). Components in `frontend/src/`,
   design tokens in `tokens.css` extracted from the Python theme,
   Python vector icons ported as inline SVG, config as a
   hand-owned JSON file via Rust `config_load`/`config_save`
   (Python keys/defaults/repair). Guide data and assets sync from
   the Python app until cutover; after parity the sync direction
   flips or the data moves here. Phase 2 record:
   `bench/phase2-2026-12-29.md`; DOM stress in `tests/stress.mjs`
   (`npm run stress`).

## Parity checklist before replacing Python

- [x] Capture + EXP/percent reading implemented, shadow mode,
      synthetic-frame tests + Windows type-check (Dec 29, 2026)
- [ ] Shadow agreement proven live on BrunoPC against Python
      (>= 98% over >= 200 looks) before promotion
- [ ] Pickup feed parsing with OCR-garble fuzzy matching
- [ ] Auto scan discovery (EXP/LV/identity/map/meso/party) with the
      v0.9.19 hardening: 3-capture consensus, status-strip rejection
- [ ] Item Finder, Stats, Settings/Setup, compact shapes, hotkeys
- [ ] Session CSV + config migration from the Python install
- [ ] Self-update or a deliberate decision to drop it
- [ ] Side-by-side session: same kills/EXP/mesos within tolerance,
      lower CPU than Python during play

## Known gaps in this first prototype

- Pickup parser covers headline shapes only; garble handling is a
  later port, tested against the Python live-log fixtures.
- Shadow reader is unverified live: PrintWindow, predicted regions
  and Tesseract pickup OCR have only synthetic-frame tests and a
  Windows type-check behind them. First BrunoPC run is the proof;
  the panel names the capture method and each read's gate verdict.
- Quest check-off persists in webview localStorage, not a data file.
- Training table shows spots but not per-monster EXP rows yet.
- No .exe yet: shell type-checks for Windows MSVC, linking happens
  on BrunoPC (or via cargo-xwin if Bruno prefers build-box builds).

## Quest map pins (v0.9.20 note, 2026-12-29)

The Python fix: pin tip and photo must derive from one image
rect; a stale cached photo size offset the photo from the pin
under zoom (Betty/Winston). The Tauri prototype already
follows the correct principle: pins are children of the
transformed `.mapinner` layer (`left/top` % of the image),
and `MapView.pin()` is test-covered, so pan/zoom cannot
drift them. When the quest town map is ported, keep pins
inside the transformed layer and reuse the audited
`QUEST_NPC_PINS` fractions and `QUEST_NPC_ROUTES` notes from
the Python app; never compute pin and image rect separately.

## Parity note (Python v0.9.21, Dec 29 2026)
- Quest cards: labelled two-column details (Quest giver | Location,
  Objective spanning, Reward | Needs/Next), grid fills the full card
  width; card height must re-track wrapped content after resize /
  font-scale changes or the last line clips. Apply the same layout
  when the Tauri Quests tab reaches parity.

## Parity note (Python v0.9.23, Dec 29 2026)
- Guide tabs are now Skills | Build | Quests | Finder. Gear is
  merged into Build (info boxes in a 2-column grid: Pros/Cons,
  then Stats/Gear/Training/Avoid; slot grid + sources below).
  Training is a third Finder mode (Monster | Item | Training
  toggle, icons on all three). Stats has no tab: the session
  chart sits at the top of the main tracker column (110px) and
  Best spots below Drops; the tracker column itself scrolls
  (same clamped scroll area, Start pinned outside it).
- Training EXP/hr: per band, Bruno's saved sessions win when
  they cover the band's monsters/maps (labelled "Your
  sessions"); otherwise a labelled estimate = real monster EXP
  x a stated kills/hr range by band level (TRAINING_KILLS_PER_HOUR
  in the Python app). Never present the estimate as sourced.
- Buttons auto-size to content: one req-size rule (font
  linespace + icon allowances + scaled pads) shared by creation
  and font rescale; the old rescale dropped the lead-icon
  allowance and clipped the Settings/Setup Back button.
- Still open from the earlier v0.9.23 quest task: quest giver
  location maps (QUEST_LOCATION_MAPS) were NOT in the tree for
  this build; that work remains separate.

## Parity note (Python v0.9.24)
- Quest giver location maps: givers not on a town map show their own
  map (MapleFM minimap render, same source as town maps) with the pin
  on it: Winston/East Rocky Mountain II (0.70, 0.69), Pia/Henesys Park
  (0.60, 0.67), Maya/Henesys Townstreet (0.39, 0.55), Luke/Henesys
  Dungeon Entrance (0.89, 0.65), Arthur/Henesys Town Hall (0.64, 0.78),
  Roxy/Kerning City Civic Center (0.90, 0.60) from maplesyrup minimap %;
  Grendel/Magic Library (0.50, 0.55) and Lyn/The Circulation Desk
  (0.50, 0.50) are sourced-centre approximations. Route text stays
  above location maps as directions. No-minimap locations (Bowman
  School, Thieves' Hideout, Warriors' Sanctuary, Niora Hospital,
  Sleepywood Hotel, VIP Sauna) keep town map + route; never fake a map.

## Parity note (Python v0.9.25)
- Build tab info grid is Pros/Cons + Stats/Gear only; Training and
  Avoid boxes are not rendered (training_notes/mistakes data stays).
- Build Stats visual: proportion bar of the final parsed milestone
  (main stat vs secondary) plus a milestone timeline (dots at parsed
  levels, stat values above, Lv below, alternating label rows, last
  label edge-anchored). Values come from parse_stat_plan over the
  build's own stat text; builds without @-milestones get no visual.
- Build Gear visual: icon row (4 per row, max 8) of the weapon
  progression parsed from gear text + structured gear_bands
  (this build's own band weapons first), name + required level
  under each icon.
- YOU ARE HERE tag removed everywhere: Skills band headers (current
  band shown by header colour only), Finder Training detail title
  (band name only, no sprite, no Lv range text), and the legacy
  text-tab highlight.
- Finder Training tiles: rim colour by viewer level vs band range
  (green in band, red above level, dim #454f5c below, none for the
  range-less Mesos band); selected tile keeps the accent fill plus
  an inner accent ring inside the rim. Re-evaluates on guide
  rebuild after level change.
- Item Finder chips: All | Weapons | Gear | Usables | Etc | Quest |
  Setup under the search box (Item mode only), single-select,
  combined with search text. Mapping over the item index category
  data: Weapons = equip with a Weapons subcategory (build gear-band
  weapons included), Gear = other equips, Usables = use, rest map
  to etc/quest/setup. Counts at v0.9.25: 146/474/172/87/33/5 of 917.

## Parity note (Python v0.9.26)
- Build Stats/Gear visuals are centered and full-width: the Stats
  canvas fills the card (fill="x", redrawn debounced on Configure),
  the proportion bar runs edge to edge, timeline dots are evenly
  spaced by milestone index across the full width (not by level
  value) with labels centered on dots, clamped inside, alternating
  rows. Gear icons use a dynamic column count (~78px per cell)
  over a doubled-column uniform grid so cells distribute across
  the full width and partial rows stay centered; name wraplength
  follows cell width. Relayout on resize.
- Item Finder Expand: Expand/Collapse button at the right of the
  chips row (Item mode) swaps the 8-tile results row for a full
  browsable grid of every item matching the active chip + search
  text, in its own scrollable area (own scrollbar, independent
  scroll). Tiles render in chunks of 48 from a reused pool.
  Clicking a tile selects it in place (detail + dropper table
  below, grid stays open, tile highlighted and scrolled into
  view); the selection survives filter/search changes while it
  still matches. Leaving Item mode collapses it.

## v0.9.27 parity (Python)
- Build Stats/Gear info boxes render no descriptive text line above their visuals; heading + visual only (visuals parse the same stat_plan / gear_notes data). Pros/Cons boxes keep their text lines.
- Info-box body text and all visualization labels (stat bar/timeline canvas text, gear icon name/level) use the standard body font size (design 10, window-scaled via the shared font helper) uniformly; stat visual layout metrics derive from that size so larger scales do not clip.

## Parity note v0.9.28 (Python, Dec 29 2026)
- Stats bar: secondary stat label always shown (inside segment if it fits at body size, else overflow row above bar in segment colour, centered/clamped; row height = linespace+12).
- Scroll viewports framed: guide tab viewports + tracker column get a rounded CARD_EDGE border via a border canvas that is the scroll canvas's PARENT (never place a scroll canvas relative to a non-master sibling: it stacks underneath and hides content). Scrollbar stays outside the frame.
- Selection grids: ONE fixed column count (4) everywhere (Finder results, expanded grids, Training tiles, drop tiles at 4 too); cells scale with width.
- Finder: Expand/Collapse footer bars under the results list for BOTH Item and Monster modes (chevron-down/up); shared expand host/pool/specs; expanded grid mirrors selection behaviour per mode. Item mode has NO selected-item title header row; Training has NO band title header.
- Item chips: pooled in-place reconfigure, first chunk (96) synchronous in the click, later chunks 128/16ms, per-chunk scroll refresh limited to the expand area only, rebuild resets expand scroll to top. Category mapping verified against the index (Weapons 146/Gear 474/Usables 172/Etc 87/Quest 33/Setup 5 = 917).
- Monster chips: All | Bosses | Lv 1-10 | 11-20 | 21-30 | 31-50 | 51+ over level/boss fields; All+no-query keeps legacy boss exclusion.
- Drops accordion: on animation completion, refresh all scroll areas + re-clamp so downward scroll into revealed items works immediately.
- Tab switches: settle passes at 60ms/300ms repaint dirty canvases, re-run guide resize callbacks, refresh scroll areas (kills bleed-through/overlap corruption).
- Gear icon cells sized at width//88 so names do not wrap mid-word.

## Parity note v0.9.29 (Python, Dec 29 2026)
- Virtualized scrolling app-wide: a generic recycled-window list (spacer carries full content height; only visible rows + 1-row buffer exist as widgets, re-bound on scroll via a 50ms ticker + settle refreshes). Applied to: Finder expanded Item grid (917 items, ~20-24 live tiles vs 917 before; full top-to-bottom scroll 0.14-0.24s in the Xvfb harness), expanded Monster grid, Finder dropper table (rows > 16: header card + virtual rows built by the same row builder; Show-more pagination gone, all rows addressable), Drops accordion subcategory grids. View offset is computed from the inner frame's real pixel position, not the yview fraction (X11 canvas windows saturate at 32,768px; the bound window must match displayed rows). Tile row pitch measures the live tile height.
- Mount-windowing for packed card lists (widgets persist, unmapped + same-height spacer when off-screen): Quests cards (48) and Skills rows. select_quest re-mounts its card before scrolling to it. Unit matching is by Tk pathname / container-level ancestor (pack_slaves returns fresh wrappers; _card returns an inner frame whose canvas is the slave).
- Item Finder class sub-filters: second chip row under Weapons/Gear only (All classes | Warrior | Magician | Bowman | Thief | Beginner/Common). Classification from Classic data fields only: explicit required class on a gear-band slot > weapon type (wand/staff Magician, bow/crossbow Bowman, claw/dagger Thief, sword/axe/mace/spear/polearm Warrior) > single job family whose build gear bands list the item (weapon-slot evidence for untyped weapons). No evidence or multi-family = Common; Common appears under Common + All classes only. Counts: Weapons W65/M15/B18/T28/Common20 = 146; Gear W45/M13/B37/T35/Common344 = 474.
- Finder expand grows the window: +45% height capped at the screen bottom (top-left fixed), grid viewport grows by the same delta; collapse (or mode switch) restores the exact saved geometry and the 336px viewport.
- Below a screenful, no change: collapsed Finder results (8 pooled tiles), Training tiles (6).

## Parity note v0.9.30 (Python, Dec 29 2026)
- Quests first-open layout: tabs prewarmed behind the splash are built at the closed-guide default width, so the Quests tab must re-fit once final geometry settles. A refresh_quest_layout pass (registered with the guide resize callbacks, run at build end +60/300/650ms and at guide-open finish via the settle mechanism) sets every card canvas, inner frame and canvas window item to the live width (frame allocation minus literal pack padding, not the scaled-reserve helper), recomputes wraplengths (title live-90, full columns live, half columns (live-90-18)//2), and re-fits the town map.
- Town map height is width-driven with NO height cap (was 340px): portrait town maps (Ellinia ~0.98 ratio) fill the box width at fit zoom instead of fitting by height with wide empty margins.
- Card heights derive from the box/check children (ordinary packed widgets), never from the canvas-embedded inner frame's reqheight, which Tk reports as the stale canvas item height (often 1) while a card is windower-unmapped; that had collapsed hidden cards to 9px.
- Card redraw skips unmapped (windower-swapped) cards entirely: their winfo sizes are stale last-mount values, and sizing the inner window from them on selection redraws shrank cards back to the prewarm width. Mapped redraw on Configure covers remount.

## Parity note v0.9.31 (Python, Dec 29 2026)
- Quest map viewport height is HALF the width-driven height (Bruno: the v0.9.30 uncapped width fill made portrait maps like Ellinia take ~half the screen). resize_quest_map computes full_height from the live width and the map aspect (Victoria fallback 726/986), then height = max(110, round(full_height * 0.5)). Applies generically to town and location maps (same canvas). The image aspect-fits inside the shorter box, centred, full width wherever the aspect allows; pan/zoom and the pin transform are unchanged because both derive from the canvas size and the single view rect.
