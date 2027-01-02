# Staged build plan — Tauri transition

## Bruno's change notes (Dec 30, 2026, from first live run of the Tauri build)

Recorded from Bruno's screenshots and message; to be implemented as
a batch, not yet started:

**Implemented Dec 30, 2026** (all 8 notes, one batch): layout
overflow audit + fixes incl. the Manual Feed row (note 1, with a
standing audit test in tests/change-notes.test.ts), Stats labels
all above the bar in colour (2), quest pin label bottom-anchored
clear of the pin (3), Expand window growth removed entirely —
windowExpand.ts deleted, expanded grids fixed in-window (4),
virtual-list buffer raised to a full viewport + rAF-coalesced
scroll commits + background icon decode preload; fling bench
6/352 blank frames → 0 (5, bench/grid-fling.mjs), Python-parity
update surface completed — launch/menu/Settings checks, banner
with release notes, fixture-tested manifest logic in
updateManifest.ts; end-to-end apply still needs a signed release
from the publish pipeline (6), "Sell to players / Mesos" band
filtered out of Training (7), and guide open/close window sizing
via guideWindow.ts — delta model, manual resizes preserved (8).
Tests: npm 85/85, stress 203 checks, tracker-core 69/69.
Bench record: bench/change-notes-2026-12-30.md. BrunoPC visual
proof of the batch is his next run, as with every phase.

**Follow-up Dec 30, 2026** (from Bruno's screenshots of the
rebuilt app, three fixes): (a) the Settings/Setup panel column
moved from the left edge of the window to the RIGHT edge, after
the tracker and guide in the row, under the header buttons that
open it — same 340px width, slide-in and behaviour, divider now
on its left side (both panels share the one `.panel-col`
section in App.svelte, so they moved together). (b) "Update
check failed: undefined" fixed at the root: tauri-plugin-updater
serializes its Rust errors as plain strings, so the JS rejection
is a string and reading `.message` off it gave undefined.
updater.ts now routes rejections through formatUpdateError /
classifyUpdateCheckError (updateLogic.ts): strings, Errors and
message-less objects all format to real text, and the expected
not-yet-published case (endpoint 404 → the plugin's
ReleaseNotFound, "Could not fetch a valid release JSON from the
remote") surfaces as a calm "No updates available yet." instead
of a failure; a manifest missing this platform stays a real
error. (c) Stats bar labels: every segment label is now centred
over its own segment on one shared baseline row (pure rule in
statVisual.ts, numerically tested) — the old alternating rows
plus edge clamping made INT 315 read as centred while LUK 47
sat flush at the right edge. Tests: npm 98/98, stress 203
checks, tracker-core 69/69. BrunoPC visual proof still owed.

**Follow-up 2 Dec 30, 2026** (Bruno's screenshot of the
expanded Item grid on the real app: tiles with names but NO
icons, icons catching up slowly while scrolling — in the build
that already had the note-5 fling fix). Investigation of the
real icon path: icons are bundled web assets
(data/guide-assets/<file>; 952 item icons, ~3.8 MB, ~705 B
average in the item set) resolved as plain relative URLs, and
the note-5 preload had two gaps. (1) No retention: the
preloader's Image was dropped once decode() resolved, so a
remounting tile's icon survival was up to the engine's cache
eviction and could be fetched/decoded again. (2) Linear order:
the queue walked the result set from index 0, so a jump or
fling deep into the grid outran it and nothing re-prioritized
around the scroll position. Fixes: iconCache now RETAINS each
decoded image in a session-long Map keyed by URL (the held
Image keeps its bitmap in the engine's image cache), and
VirtualList reports its rendered item range (new onrange
callback) so FinderTab's warmAround pulls that range plus a
window of lookahead on both sides to the FRONT of the decode
queue via prioritizeIcons — decoding follows the scroll, off
the scroll path. A cache-generation guard keeps the test-only
reset honest against in-flight drains. Bench
(bench/grid-fling.mjs, extended): with a stated modelling
assumption (single decode lane, 6 ms/icon — anchored to
Bruno's observed multi-second catch-up; the harness has no
image pipeline, so this is what it can and cannot prove),
post-fling settle fell 2,847 ms → 208 ms and a jump+slow-
scroll ends with 0 cold tiles (was 16, still fully cold);
during a max-speed fling itself the lane is saturated in both
models and no ordering can paint icons mid-flight. Tests:
npm 102/102, stress 203 checks, tracker-core 69/69. Package
rebuild for this follow-up round is pending Bruno's explicit
go-ahead (see the round's report).

1. **UI clipped on the right side.** Parts of the tracker UI
   disappear off the right edge (Class/Build labels and dropdowns,
   Finder panel). Likely a width/overflow issue in the shell layout
   at Bruno's window size; audit fixed widths and horizontal overflow
   in the tracker column and guide.
2. **Stats bar: INT numbers should match LUK's treatment.** In the
   Build Stats visual, LUK shows its number above the bar, coloured;
   INT's number sits inside the bar in dark text. Make INT match:
   number above the bar, in the stat colour.
3. **Quest map: pin covers the giver's name label.** The location
   pin overlaps the quest giver's name tag on the map (Arthur in the
   screenshot). Offset the name label or the pin so both stay
   readable.
4. **Expand must not resize the app window.** Expanding the Item
   Finder currently grows the whole app window. Bruno: "please
   ensure the screen always stays the same size unless the user
   adjusts themselves." This reverses the Python v0.9.29 expand
   window-growth behaviour for the Tauri app: window geometry is
   user-controlled only; expanded grids scroll inside the existing
   window.
5. **Expanded Item grid loads very slowly and blanks while
   scrolling.** The expanded all-items view populates slowly and
   shows blank space during scroll. The virtual list needs to keep
   up: check row rendering cost (icon loading/decoding for 917
   items), overscan/buffer sizing, and tile reuse so flinging never
   shows blank rows.
6. **Implement the update system like the Python version.** Bring
   the Python tracker's in-app update experience to Tauri: check
   for updates, notify in-app, download and apply with the same
   flow Bruno knows from the Python app (the current Tauri updater
   wiring is launch/manual check plus a passive banner only).
7. **Remove "sell to players for mesos".** Bruno's screenshot
   shows it is the "Sell to players / Mesos" tile in the Finder
   Training view (the meso-farming option tile with the hooded
   sprite). Remove that tile/option from Training.
9. **Text must not scale with window size.** Added Dec 30, 2026:
   Bruno reports the app's text scales when he resizes the window.
   He wants one fixed text size at every window size ("I want the
   text to remain the same size throughout no matter the size of
   the app"). Remove the window-size-driven font scaling in the
   Tauri shell; layout may reflow, typography stays constant.
   **Implemented Dec 30, 2026:** the mechanism was App.svelte's
   applyFontScale() (scale = clamp(window.innerWidth / 1180,
   0.75–1.4) written to a --font-scale custom property on every
   resize, with --body/--small/--label/--big in tokens.css all
   calc()s of it). Removed end to end: the function, its resize
   listener and its onMount call are gone; the tokens are fixed
   pixel sizes (--body 14px, --small 12px, --label 11px,
   --big 24px — the old scale-1.0 values, so the default look is
   unchanged); App.svelte's one direct calc(16px * var(--font-scale))
   is a plain 16px. No vw/clamp font sizing existed anywhere.
   Proof: three new tests in tests/change-notes.test.ts (note 9)
   plus the Phase 7 font-token test rewritten from "derives from
   --font-scale" to "fixed px values"; PARITY 3.6 marked
   superseded-for-Tauri. Suites: npm 105/105, stress 203 checks,
   tracker-core cargo 69/69. BrunoPC visual proof is his next
   run, as with every batch.

8. **Closing the guide must shrink the window back.** Added Dec 30,
   2026 from Bruno's full-window screenshot: with the guide closed,
   the window stays wide with a large empty area on the right
   instead of contracting to the tracker column, the way the Python
   app resizes. Window width follows guide open/closed state (user
   resizing still respected; this is separate from note 4, which is
   about Expand not resizing the window). The same screenshot also
   confirms note 1 inside the tracker column itself: the Manual
   Feed inputs are clipped on the right with a horizontal scrollbar
   at the bottom of the column.

## GitHub update system setup (Dec 30, 2026, Bruno authorized)

Bruno: "please set up the git update system just like the python
app." Done on the code/docs side; full detail in RELEASES.md.
Later the same day Bruno decided to separate the repos
("we should separate the repos so one is for the python
version and the other this one"), so the layout below is the
dedicated-repo one; the earlier shared-releases-repo draft
(including its shared "latest" pointer conflict) is retired.

- **Dedicated repos**: source (private)
  `linkey101/maplestory-classic-tracker-tauri` with the Tauri
  tree at the repo ROOT, and releases (public)
  `linkey101/maplestory-classic-tracker-tauri-releases`. The
  Python repos are Python-only and untouched by this system.
- **Workflow**: `.github/workflows/tauri-release.yml` (in this
  tree, destined for the Tauri source repo root). Trigger: tag
  `tauri-v*` (plus workflow_dispatch re-runs). Runs on
  windows-latest from the repo root: version-drift check across
  all four manifests, npm + tracker-core tests, `cargo tauri
  build` with updater artifacts ON (never the local-build
  override), signing via the `TAURI_SIGNING_PRIVATE_KEY`
  secret, latest.json generated by
  `scripts/generate-latest-json.mjs`, and a release
  `v<version>` on the Tauri releases repo carrying exactly the
  installer, its `.sig`, and `latest.json` (uploaded with
  `RELEASES_TOKEN`).
- **App side verified**: updater endpoint in tauri.conf.json is
  the Tauri releases repo's
  `releases/latest/download/latest.json`; the embedded pubkey
  matches `keys/updater.key.pub` exactly (standing phase7
  test). Fixture `tests/fixtures/latest-actions.json` pins the
  exact shape the workflow generates, and the generator was
  smoke-tested against it (keys/version/URL identical).
- **Bug fixed en route**: `scripts/latest-json.mjs`
  `nsisAssetName` still carried the pre-rename "(Tauri
  prototype)" suffix; the real bundler name (BrunoPC-proven) is
  `MapleStory Classic Tracker_<version>_x64-setup.exe`.
- **Remaining Bruno steps** (nothing pushed or published yet):
  1. Create the two new repos on GitHub, both empty:
     `maplestory-classic-tracker-tauri` (private) and
     `maplestory-classic-tracker-tauri-releases` (public).
  2. Widen his fine-grained token: add both new repos to its
     scope, plus Actions and Secrets read/write (Contents
     read/write already there). With Secrets write, Jarvis can
     set the three Actions secrets on the new source repo
     through the API (key read by script and encrypted to
     GitHub, never printed): `TAURI_SIGNING_PRIVATE_KEY`,
     `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` (optional; empty
     password), `RELEASES_TOKEN` (fine-grained PAT, Contents
     read/write on the Tauri releases repo only).
  3. Approve the source push to the new repo —
     `scripts/plan-tauri-source-push.py` (dry run by default;
     tree at root now, exclusions unchanged). `--execute` runs
     only on his word.
  4. Approve cutting the first tag, `tauri-v1.0.1` (version
     bump in all four manifests first). That run is also the
     Phase 7 end-to-end updater proof, still open below.

- **Chain run Dec 30, 2026** (Bruno: "do it" — note 9 plus this
  chain, as far as access allows):
  - Access re-probed: both new repos reachable (HTTP 200,
    empty, admin/push), Actions secrets public-key GET on the
    source repo HTTP 200, workflows endpoint HTTP 200. Secrets
    access confirmed granted.
  - **Source pushed**: the Git Data API cannot create blobs in
    a zero-commit repo (HTTP 409 "Git Repository is empty"), so
    the repo was seeded with one Contents-API commit
    (`18ef8ee2`, README.md only, exact local bytes), then the
    full tree landed as commit
    `6447cdb5822f5bd6e506944db07c922d3400299d` — 1,272 files,
    verified blob-for-blob against the local tree (which
    includes the dedicated-repo rework and change note 9).
    One casualty: an early tree attempt died at blob 630/1,272
    when the service restarted; the re-run completed all blobs.
  - **Workflow file NOT yet pushed — blocker**: tree creation
    containing `.github/workflows/tauri-release.yml` returns
    HTTP 403 "Resource not accessible by personal access
    token"; the identical tree without that path returns 201
    (proven by direct probe). GitHub requires the fine-grained
    token to hold **Workflows: Read and write** before any tree
    may touch `.github/workflows/*`. Bruno adds it in the
    token's settings; the workflow file then lands as a small
    follow-up commit (its blob is already uploaded).
  - **Signing secrets set** on the source repo via the Actions
    secrets API (key read only inside the script, sealed with
    the repo public key via libsodium, never printed):
    `TAURI_SIGNING_PRIVATE_KEY` PUT → HTTP 201;
    `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` also set (empty value
    accepted). Secrets list now shows exactly those two.
  - **RELEASES_TOKEN missing — blocker**: the source repo's
    secrets list has no `RELEASES_TOKEN`, and only Bruno can
    create that token. The chain therefore stopped before the
    version bump and the `tauri-v1.0.1` tag. Bruno's steps:
    create a fine-grained PAT with Contents Read and write on
    `maplestory-classic-tracker-tauri-releases` ONLY, then add
    it as the `RELEASES_TOKEN` secret on
    `maplestory-classic-tracker-tauri` (Settings → Secrets and
    variables → Actions → New repository secret). In the same
    token-settings visit, add **Workflows: Read and write** to
    the existing connector token (see the workflow blocker
    above). Once both are done, the remaining chain is: push
    the workflow file, bump all four manifests to 1.0.1, push,
    tag `tauri-v1.0.1`, watch the Actions run, verify the
    release (installer + .sig + latest.json) on the releases
    repo.

- **Merged into ONE public Tauri repo (Dec 30, 2026, Bruno's
  decision)**: after the split above, Bruno asked what the
  cross-repo token was for, was told the split is what forces
  it, and chose "Merge into one public Tauri repo" — accepting
  that the source, including the Phase 6 migration fixture,
  becomes public. Local rework is DONE and verified (npm
  105/105, stress 203 ok, tracker-core cargo 69/69):
  - Updater endpoint in tauri.conf.json now points at the
    source repo itself:
    `linkey101/maplestory-classic-tracker-tauri/releases/latest/download/latest.json`
    (pubkey unchanged).
  - The workflow publishes to the SAME repo with the built-in
    `GITHUB_TOKEN` (job `permissions: contents: write`); all
    cross-repo publishing and the extra releases token are
    gone (tests assert no live file references it).
  - `scripts/latest-json.mjs` `RELEASES_REPO` is now the merged
    repo; fixtures, updater tests, RELEASES.md and README.md
    updated to match. Follow-up commits use the new
    `scripts/push-tauri-followup.py` (Git Data API, changed
    files only, on top of the remote head).
  - **BLOCKED on Bruno (GitHub API refusals)**: making the
    repo public via the API returned **HTTP 403** (fine-grained
    tokens cannot change repo visibility), and deleting the
    now-unused empty `maplestory-classic-tracker-tauri-releases`
    repo also returned **HTTP 403** ("Resource not accessible
    by personal access token"). Per the stop condition, the
    chain halted BEFORE the rework push, the 1.0.1 bump/tag,
    and the package rebuild. Bruno's two clicks:
    1. `maplestory-classic-tracker-tauri` → Settings → Danger
       Zone → Change repository visibility → Public.
    2. Optionally delete `maplestory-classic-tracker-tauri-releases`
       (empty, retired; harmless if left).
    Once the repo is public, the remaining chain runs as
    planned: push the rework commit (workflow file included —
    the token now has Workflows write), bump all four
    manifests to 1.0.1, push, tag `tauri-v1.0.1`, watch the
    Actions run, verify the release (installer + .sig +
    latest.json), then rebuild the local build package with
    the new endpoint and note 9.

- **Chain resumed and run (Dec 30, 2026, after Bruno made the
  repo public)**:
  - Repo verified public via the API (`private: false`).
  - **Rework pushed**: follow-up commit
    `804b702289306114319c816087a3c02b62ff9ecf` — 16 files
    (3 new including `.github/workflows/tauri-release.yml`,
    13 modified), all sha-verified. The workflow file is on
    the remote and registered with Actions (1 workflow).
  - **Version bump pushed**: all four manifests to 1.0.1
    (package.json, tauri.conf.json, Cargo.toml,
    frontend/src/version.ts), npm tests 105/105, commit
    `7ff795bcec109fe70a180a010d0d6f761b3c7d33`.
  - **Tag created**: `refs/tags/tauri-v1.0.1` → the bump
    commit (HTTP 201).
  - **BLOCKED on GitHub's side — no runner is ever
    assigned.** Run 52828704721 (tag push, created 19:58
    UTC) sat `queued` with runner null and 0 steps for over
    an hour. It was cancelled and re-triggered via the
    workflow's own workflow_dispatch: run 52839609458
    (created 21:04 UTC) shows the identical state, still
    `queued` at last check. The workflow file and the
    `windows-latest` label are correct (run and job are
    created properly), and GitHub's status page reports
    Actions operational (the Dec 30 runner-group incident
    resolved 16:21 UTC), so the hold is at account/runner
    allocation level, not in our code or config. Only Bruno
    can see the likely causes: his account's Actions billing
    / spending state (github.com/settings/billing) or an
    account-level Actions restriction. The API token cannot
    read those (actions/permissions returns 403).
  - **Release verification therefore still pending**: no
    release exists yet (releases list empty;
    `releases/latest/download/latest.json` returns 404,
    which the app correctly reports as "No updates available
    yet"). The moment a run completes, the remaining checks
    are: release v1.0.1 carries the NSIS installer, its
    `.sig`, and latest.json; latest.json parses with version
    1.0.1, the windows-x86_64 URL pointing at this repo's
    installer asset, and a non-empty signature.
  - **Local build package rebuilt (v7)**:
    `TauriTracker-Build-Package.zip` — 2,657,375 bytes,
    SHA-256
    `2bf2d4c0efae5eebfe94193c26a2993088e5dd95fd096c3e0821c4f3f802bfbd`.
    Fresh script in package-fresh-v7/ (no earlier script
    read), all v5/v6 properties kept (clean top level with
    source/, cmd /c isolation, full logging, no elevation
    when tools are present, rc.exe discovery + RC env,
    local-build override, CRLF, single closing pause), and
    the source inside carries 1.0.1 with the new update
    address and the fixed text size. Verified: clean
    listing, no keys/node_modules/target/dist/.stress-dist,
    override JSON correct, main.rs subsystem attribute
    present, committed tauri.conf.json still has
    createUpdaterArtifacts: true.

## Future note (Dec 30, 2026, Bruno): simplify install and setup

Bruno, after the first BrunoPC build-package runs: "The install and
setup need to be simplified for sure, not yet but we should add it
our notes." Direction when picked up: the multi-step local build
package (extract, run .cmd, winget tool installs, compile) should
collapse toward a single downloadable installer built centrally
(e.g. a GitHub Actions Windows build publishing the signed NSIS
installer to the releases repo), so installing is download, run,
done. Not scheduled; recorded here so it is not lost.

Written Dec 29, 2026, after PARITY.md and RESEARCH.md. Updated
Dec 29, 2026: Bruno approved all 10 trims in TRIM-REVIEW.md plus
its supporting small trims; phase scopes and exit criteria below
reflect the trimmed scope (PARITY.md items marked Trimmed are out
of scope; Python is untouched). Rule for
every phase: **the Python app stays the shipped tracker until the
cutover criteria at the end are all met.** Each phase ends with its
exit criteria checked on BrunoPC (not just the build box), a bench
record appended to `bench/`, and Bruno's go-ahead before the next
phase starts. No phase publishes or shares anything.

Performance budgets (BrunoPC, from RESEARCH.md §7), measured from
Phase 2 onward and treated as exit criteria, not aspirations:

- Cold start to interactive ≤ 1.5 s
- Idle memory ≤ 150 MB with the guide open
- Scripted expanded-grid fling: rAF frame time p95 ≤ 16.7 ms
- Reader loop CPU ≤ 5% of one core while tracking

## Phase 2 — Shell, tokens, guide structure at current parity target

Build: Svelte 5 + TS + Vite scaffold replacing the vanilla
frontend; `tokens.css` extracted from the Python theme; window,
guide slide, and tab shell; splash as a pure loading cover with
no minimum duration (trimmed, PARITY 3.8); Class/Build dropdowns; tabs brought to
the CURRENT Python structure (Skills / Build / Quests / Finder —
the prototype's six-tab layout is retired); data sync re-run and
asset manifest verified at 1,124 files.

Exit criteria:

- [x] All four tabs render from synced data; switching tabs 20×
      shows no bleed-through, overlap, or stale content (the
      v0.9.28 corruption class, re-proven in the webview model)
      — proven in a happy-dom shim (`npm run stress`, 146 checks);
      BrunoPC/WebView2 re-proof still owed
- [x] Class/Build switching updates Skills/Build/Quests/Finder
      with no blank icons after 20 switches (the v0.8.4 class)
      — same stress run (zero empty-src imgs; one real bug found
      and fixed: null gear slots crashed the Build tab)
- [ ] Startup and memory budgets measured and recorded (first
      bench record) — bench record written
      (`bench/phase2-2026-12-29.md`) with build-box proxies;
      the BrunoPC cold-start and idle-memory numbers themselves
      are still pending a Windows run
- [x] Web preview still runs (`npm run dev`) for Bruno to look at
      — now the Vite dev server on port 1420; `npm run preview`
      serves the production build the same way

Phase 2 build notes (Dec 29, 2026): Svelte 5 + TS + Vite shell in
`frontend/src/` (App, TrackerColumn, Guide, four tab components,
MapView, Icon + icons.ts, tokens.css, core.ts, config.ts,
state.svelte.ts). Config is a hand-owned JSON file via Rust
`config_load`/`config_save` (Python keys/defaults/repair ported,
unit-tested in Rust standalone and in TS). Trimmed scope held:
no potion/goal/hotkey/compact/learn-digits/level-up-card UI, no
party detection, no background update checks, no splash minimum.
Bruno's go-ahead still required before Phase 3, and the two
BrunoPC-pending criteria above close only after a Windows run.

## Phase 3 — Guide content parity

Build: Skills rows with pips/meter and band colouring; Build tab
merged exactly as Python v0.9.23–v0.9.27 (Pros/Cons + Stats/Gear
grid, stat bar + timeline, gear icon progression, slot grid with
structured sources); Quests (sections, two-column cards, check-off
persisted to the config file, completion animation, town +
location maps with single-transform pins, 0.5x–4x pan/zoom,
half-height viewport, routes for the 16 off-map givers, no fake
maps for the 6 interiors); Finder Monster mode (fuzzy search,
filter chips, map above drops, drops accordion).

Exit criteria:

- [x] PARITY.md Sections 3–6 and 7.2/7.3/7.4/7.13 all Done
      (Phase 3, Dec 29, 2026; Sections 3 items 3.4–3.7 remain
      Partial as cross-cutting shell items, per PARITY.md)
- [x] Quest pin test: Betty and Luke pins land inside their image
      rects at fit, 2x zoom, and after pan (numeric assert, the
      v0.9.20/v0.9.24 tests ported) — ported to
      tests/guide.test.ts (fraction invariance <1e-9 over 60
      combinations) plus a DOM-level pin-inside-rect assert in
      the stress run
- [ ] Side-by-side screenshots vs Python for Skills/Build/Quests/
      Finder at Bruno's window size; Bruno judges them equivalent
      or better — still owed: needs a real webview on BrunoPC;
      the happy-dom shim has no layout engine

Phase 3 build notes (Dec 29, 2026): all Phase 3 content landed —
Skills (pips/meter, band colouring), Build (stat bar + timeline
and gear progression visuals, equip dropdown + 3×3 slot grid +
structured sources), Quests (sections, two-column cards,
check-off animation, town + location maps with the single-
transform pin, routes, half-height viewport), Finder Monster
mode (fuzzy search, chips, table, map above drops, drops
accordion). Python logic lives in `frontend/src/guide.ts` with
the Python test asserts ported to `tests/guide.test.ts` and
cross-checked against Python's own functions on the synced
data. Bench record: `bench/phase3-2026-12-29.md`. Bruno's
go-ahead still required before Phase 4.

## Phase 4 — Finder completion: Items, Training, virtualization

Build: Item Finder (917-item index derivation ported, category +
class chips with the v0.9.25/v0.9.29 counts, dropper table with
+N spots), Training mode inside Finder (band tiles with level
rims, monster table, Victoria map, hidden-spot routes, EXP/hr
"yours" vs labelled est., Best spots ranking merged in here,
ex-2.6), Expand for Items and Monsters (footer
button, fixed 4 columns, window grows +45% and restores),
VirtualGrid/VirtualList everywhere Python virtualized.

Exit criteria:

- [x] PARITY.md Section 7 all Done; chip counts match Python
      exactly (917 total; Weapons 146 / Gear 474 / Usables 172 /
      Etc 87 / Quest 33 / Setup 5; class sub-counts equal) —
      asserted in tests/finder.test.ts against values produced
      by Python's own functions (Phase 4, Dec 29, 2026)
- [x] Expanded Item grid: ≤ ~40 live tile nodes for 917 items
      (16 live @336 px, 24 grown; bound 24/32 by the window
      formula) — the fling budget itself (p95 frame ≤ 16.7 ms)
      is a BrunoPC/WebView2 number and stays pending there,
      as in Phases 2–3
- [x] Filter switching shows correct first paint synchronously,
      no blank flash, no stale tiles (the v0.9.28 test, ported)
      — stress asserts no stale tiles after a chip switch in
      both the collapsed and expanded grids
- [x] Expand/collapse restores window geometry exactly —
      the save/restore state machine is unit-tested for an
      exact round-trip; the live Tauri window application is
      proven on the first BrunoPC run (shell crate does not
      compile on the Linux build box)

Phase 4 build notes (Dec 29, 2026): Item Finder landed whole —
items.ts ports build_item_index / item_class_for /
item_filter_match / search_items (aliases incl. hp/mp pot,
difflib quick-ratio fuzzy) / item_monster_rows /
item_source_segments; FinderTab hosts all three modes with
the shared Expand footer; TrainingMode.svelte carries the
bands, rims, yours-vs-est. maths and the merged Best spots
ranking; VirtualList.svelte is the hand-rolled fixed-height
engine (box + flow modes) over the pure windowing maths in
virt.ts; windowExpand.ts ports the v0.9.29 grow/restore
geometry with a Tauri window adapter (capability
core:window:allow-set-size added). Bench record:
`bench/phase4-2026-12-29.md`. Bruno's go-ahead still required
before Phase 5.

## Phase 5 — Live reader: promotion, Auto scan, session wiring

Build: live shadow runs on BrunoPC; reader promoted to drive the
session (Start/Pause) once the gate passes; Auto scan discovery
with the v0.9.19 hardening (anchor search, 3-capture consensus,
status-strip rejection, checklist UI, no party step, trimmed);
manual calibration +
repair-on-load; inventory meso reading + reconciliation; pickup
fuzzy garble matching + dedupe/outlier rules; digit template
auto-learn (engine only; no Learn digits UI, trimmed); per-map
sessions; idle pause; debug snapshot button in Setup (no View
capture panel, trimmed).

**Status Dec 29, 2026: code complete.** tracker-core gained
levelmath/gate/exp_tracker/templates/ocr_parse/pickup/autoscan/
live modules (full Python ports); fixture parity against the
Python implementation itself is exact (see
bench/phase5-2026-12-29.md — including the Dec 26 live-log
replay, event for event, and the real-font EXP crop that
exposed and fixed the PIL resize and drawn-% ports). Shell
wiring: live worker + live_start/live_stop/live_status/
auto_scan/live_debug_snapshot commands, learned-template
persistence, config repair-on-load; live card in the tracker
column. Shell modules compile- and test-verified in a stub
harness (the shell crate itself needs Windows system
libraries). The four exit criteria below are all BrunoPC-live
gates and remain open.

Exit criteria:

- [ ] **Shadow promotion gate: ≥98% agreement over ≥200 looks
      against the Python tracker, live on BrunoPC** (unchanged
      rule; no promotion on synthetic frames)
- [ ] Side-by-side grind (≥20 min, same character/map): kills,
      EXP gained, mesos within ±2% of Python, no Bad EXP events
- [ ] Auto scan on Bruno's real layout finds EXP/LV/identity/map/
      pickup/mesos and passes the same acceptance reads Python
      v0.9.19 required (3 agreeing captures)
- [ ] Reader CPU budget passes while tracking (Linux build-box
      numbers: 0.06–0.09% of one core per poll vs the ≤5%
      budget — BrunoPC confirmation still required)

## Phase 6 — Session completeness, Settings/Setup, migration

Build: rolling 5/15 min rates, session chart, level-up
banner/sound (no summary card, trimmed), recent-gain ticks, drops
NPC values, always-on-top. (Goal tracker, potion estimate/net/hr,
compact mode, and hotkeys are trimmed and NOT built.) Settings
(Tracking + App groups, Advanced = idle pause + poll only) and
Setup panels (no Learn digits UI, no View capture panel; debug
snapshot button instead); hamburger menu (Settings, Setup, Reset
session, Check for updates); **migration**: first run detects the Python
install at `C:\Projects\MapleStory Classic Tracker\`, imports
config (all keys), `sessions-auto.csv`, learned digit templates,
and quest check-offs, with a report of what was imported; the
Python files are never modified.

Exit criteria:

- [x] PARITY.md Sections 2 and 8 all Done for non-trimmed items
      (2.6 session chart included; Best spots verified merged
      into Finder Training in Phase 4) — Dec 29, 2026, plus the
      Phase 5 carry-over 1.16 (MonsterDetector) ported with
      fixture parity
- [x] Migration test on a copy of Bruno's real data: config
      values, session history (Best spots identical), quest
      check-offs all survive; Python install untouched
      (bench/phase6-2026-12-29.md)
- [x] Sessions written by Tauri are readable CSV in the same
      schema (rollback path: Python can still read them —
      verified with Python's csv module + spot_rankings)

Phase 6 code-complete Dec 29, 2026. Still open, all
BrunoPC-live: the shell built and run end-to-end on Windows,
live autosave/banner/beep in a real session, and the migration
run against the real Python folder from the app (the fixture
run used a read-only copy of the same files). Phase 7 does not
start until Bruno's go-ahead after this report.

## Phase 7 — Updates and installer hardening

Build: tauri-plugin-updater wired per RESEARCH.md §5 (keypair
generated once, private key to Secure Vault, pubkey in config,
`createUpdaterArtifacts`, own `latest.json` on the Tauri line's
dedicated releases repo — repos split Dec 30, 2026, see the
update-system section above — Tauri line versioned from 1.0.0);
update UX
(launch + manual checks only, in-app banner, click-to-download
only, never mid-session; no 6-hourly background check, dot, or
balloon, trimmed); NSIS installer end-to-end test on a
clean profile (WebView2 bootstrapper, bundled Tesseract,
self-check); publish pipeline script extends the existing GitHub
API helper to upload the Tauri assets + `latest.json` to the
Tauri releases repo.

**Status Dec 29, 2026: code complete.** The updater is wired
(Rust plugins + capabilities + config endpoint/pubkey, frontend
`updater.ts` with launch/manual checks and the passive banner),
the signing keypair exists (generated once with the minisign
crate v0.10.0 — the exact library/version tauri-cli 2.13.1's
signer is built on — because the full CLI is a heavy build for
this box; keys in `prototype/keys/`, gitignored, private key at
mode 0600), installer hardening is pinned in config
(+crt-static in `src-tauri/.cargo/config.toml`), and the
publish pipeline is written (`scripts/publish-tauri-release.mjs`
+ `scripts/latest-json.mjs`, never run). The tampered-artifact
negative test PASSES locally against the plugin's own verify
path (bench/phase7-2026-12-29.md). A draft 1.0.0 asset set sits
in `../release-draft-1.0.0/` for review; nothing is published.

**Signing key — action for Bruno:** the private key currently
lives only at `prototype/keys/updater.key` (gitignored, never
committed, never printed). **It must be moved into the Secure
Vault before the first signed release**; losing it means
installed Tauri apps can never update again. It was generated
with an empty password (the CLI's --ci behaviour), so the file
itself is the whole secret.

Exit criteria:

- [ ] A test release (v1.0.0-rc on a draft/private basis, or a
      local latest.json endpoint) updates an installed 0.9.x
      Tauri build end-to-end: check → prompt → download → verify
      → swap → relaunch, with a tampered-artifact negative test
      failing signature verification — the negative test half is
      PROVEN locally (genuine artifact verifies; one flipped
      byte and a wrong key both fail, through minisign-verify
      0.3 exactly as the plugin runs it); the installed-build
      round trip itself is BrunoPC-only and still open
- [ ] Fresh-install test: installer on a profile without
      Tesseract/WebView2 interaction from Bruno completes and the
      self-check reports all-green — BrunoPC-only, still open
- [ ] Bruno approves the exact update UX copy and timing — the
      copy is now concrete for his review: banner "Version
      {v} available" with [Download & install] [Later];
      "Downloading update… {n}%"; "Update installed" with
      [Restart now] [Later]; menu check with no update answers
      "You are up to date." Launch check runs once at startup,
      only when Settings → Update notifications is on; the menu
      check always runs; nothing downloads or restarts without
      a click

## Cutover — when Tauri replaces Python as the shipped app

All of the following, no exceptions:

1. PARITY.md shows **zero Missing and zero Partial among
   non-trimmed items** (trimmed items are out of scope per the
   Dec 29, 2026 decision; or a Partial that Bruno has explicitly
   accepted in writing in this file's margin).
2. Phase 5's live gates passed: shadow ≥98%/200, side-by-side
   grind within ±2%, Auto scan accepted live.
3. All four performance budgets met on BrunoPC in the final
   bench record.
4. Migration from Bruno's real Python data verified (Phase 6).
5. Updater proven end-to-end (Phase 7), including the negative
   signature test.
6. Bruno uses the Tauri build as his only tracker for at least
   three real sessions and says so; the Python `.update` in
   `C:\Projects\MapleStory Classic Tracker\` is removed only on
   his word.
7. Friends' sharing switches to the Tauri installer only after
   cutover; the Python share zip stays available on the releases
   page until then.

After cutover: the Python repo is archived (not deleted), the
data sync direction flips (Tauri becomes the source of truth for
guide data), and Python parity notes stop being written.

## Update migration story (summary)

- Separate repos per line (Bruno, Dec 30, 2026): Python keeps
  `linkey101/maplestory-classic-tracker` +
  `linkey101/maplestory-classic-tracker-releases`; Tauri gets
  `linkey101/maplestory-classic-tracker-tauri` +
  `linkey101/maplestory-classic-tracker-tauri-releases`.
- Python channel: `update-manifest.json` + `.update` assets on
  its own releases repo — untouched until cutover, so existing
  Python installs (including friends') keep updating normally.
- Tauri channel: `latest.json` + NSIS updater artifacts on its
  own releases repo, versioned 1.0.0+ (strict semver, required
  by the plugin). Neither client reads the other's repo, so
  there is no shared "latest" pointer.
- There is no in-place Python→Tauri auto-update (different update
  mechanisms and signature schemes); the switch is one manual
  install, with data migration (Phase 6) making it lossless.

## Rename (Dec 30, 2026, Bruno approved)
The app is now plain **MapleStory Classic Tracker**: productName "MapleStory Classic Tracker", identifier `ca.clowdiacreates.maplestory-tracker` (the `.tauri-prototype` suffix dropped before any signed release, so the app data dir is final), window title and page title cleaned. Version stays 1.0.0; updater public key unchanged. Bruno also approved building the BrunoPC build package the same day.

## Completeness audit for 1.0.2 (Dec 30, 2026)

Bruno's ask, alongside the 1.0.2 fixes: the rest of the app
completed in every aspect and ready to share. A dedicated audit
re-checked all 77 in-scope PARITY items against the code and
ran the suites fresh (npm 121/121, stress 211 checks,
tracker-core 72/72 — full record appended to PARITY.md).
Findings: no missing or stubbed in-scope feature; version
manifests consistent at 1.0.1 pre-bump; installer config and
data counts verified; prototype wording confined to docs and
cleaned (README rewritten to the current app, RUNTIME-INSTALLER
build-path section corrected). Person-facing 1.0.2 release
notes are drafted in RELEASES.md — the workflow still
hardcodes generic notes and a "(Tauri)" release title, so the
release step should paste the drafted notes in (or wire the
workflow to them) when v1.0.2 is published. Remaining risks are
unchanged and live-only: BrunoPC proof of the 1.0.2 reader and
migration behaviour, the end-to-end signed updater apply, and
a clean-machine first install. Verdict recorded in PARITY.md:
ready to share with friends once 1.0.2 proves live on BrunoPC.

## Release v1.0.2 (Dec 30, 2026)

Release step executed after the three focused 1.0.2 workstreams
(engine, interface, audit) completed and verified:

- Version bumped 1.0.1 → 1.0.2 in all four manifests
  (package.json, src-tauri/tauri.conf.json, src-tauri/Cargo.toml,
  frontend/src/version.ts); suites re-run green before pushing
  (recorded in the release report).
- Audit item G1 closed: the release workflow no longer hardcodes
  generic notes or the "(Tauri)" title. It loads
  release-notes/v<version>.json from the tagged tree (failing
  loudly if missing or version-drifted), uses its `short` field
  as the latest.json notes and its `body` as the release body,
  and titles the release plainly "MapleStory Classic Tracker
  v<version>". The manual fallback publisher
  (scripts/publish-tauri-release.mjs) got the same title fix.
  tests/release-102.test.ts pins the wiring (G1 tests).
- Pushed via scripts/push-tauri-followup.py and tagged
  tauri-v1.0.2; the Actions run record follows below.
- Push record: bump + workstreams landed as commit
  26e5a19b1dd08b28dca94b31939e07c8684b8d15 (30 files, verified);
  tag tauri-v1.0.2 created on it. First Actions run
  (52918139514) failed at "Build and sign": rustc E0599 in
  src-tauri/src/lib.rs — the migration wiring used
  app.state::<AppState>() in the setup closure while
  `use tauri::Manager;` sat inside the nested #[cfg(desktop)]
  block, out of scope there (the local suites never compile
  the shell crate on Linux, so only CI could catch it). Fix
  (import hoisted to the closure top) pushed as
  43df79ccea43d6847658d55a0a7486786cc7af1b; the unpublished
  tag was moved to it and the re-triggered run 52918786487
  succeeded end to end:
  https://github.com/linkey101/maplestory-classic-tracker-tauri/actions/runs/52918786487
- Release verified: v1.0.2, title "MapleStory Classic Tracker
  v1.0.2" (no "(Tauri)"), body = the full person-facing notes,
  assets latest.json + MapleStory.Classic.Tracker_1.0.2_x64-setup.exe
  (7,548,745 B) + its .sig (460 B).
- Verification then caught a real updater defect, present in
  v1.0.1 too: GitHub stores uploaded assets with spaces in the
  file name replaced by dots, but latest.json pointed at the
  spaced name, which 404s — an installed app could never have
  downloaded an update. scripts/latest-json.mjs now builds
  download URLs from the GitHub-stored name (githubAssetName;
  tests + the Actions fixture updated to match), and the
  published v1.0.2 latest.json asset was regenerated with the
  fixed generator and swapped in place (same signature). The
  unauthenticated releases/latest/download/latest.json now
  serves the 1.0.2 manifest whose installer URL returns 200.
  The workflow at the v1.0.2 tag still contains the old
  generator; the fix is on main and rides the next tag.

## Release v1.0.3 (Dec 31, 2026)

Release step executed after the two focused 1.0.3 workstreams
(Task A: scroll/icons/layout; Task B: class/build data
consistency) completed and verified:

- Version bumped 1.0.2 → 1.0.3 in all four manifests
  (package.json, src-tauri/tauri.conf.json, src-tauri/Cargo.toml,
  frontend/src/version.ts). Suites re-run green on the bumped
  tree before pushing: npm test 143/143, tsc clean, stress
  228 checks / 0 failures, tracker-core cargo 72/72.
- Release notes written to release-notes/v1.0.3.json (short +
  person-facing body covering all eight 1.0.3 changes).
- Pushed via scripts/push-tauri-followup.py (dry run first):
  29 files landed as commit
  18641824f3e2039017ec2c58a111b2524f7c5ef0, every pushed path
  sha-verified against the local tree. The pushed tree carries
  the latest.json generator fix (githubAssetName in
  scripts/latest-json.mjs), so the manifest is generated
  correctly in the pipeline this time — no in-place swap
  needed, unlike v1.0.2.
- Tag tauri-v1.0.3 created on that commit. Actions run
  53014164561 succeeded end to end, every step green
  (version discipline, tests before build, build and sign,
  latest.json generation, publish, asset upload):
  https://github.com/linkey101/maplestory-classic-tracker-tauri/actions/runs/53014164561
- Release verified: v1.0.3, title "MapleStory Classic Tracker
  v1.0.3" (no "(Tauri)"), body = the full person-facing notes,
  assets latest.json (1,011 B) +
  MapleStory.Classic.Tracker_1.0.3_x64-setup.exe (7,546,275 B)
  + its .sig (460 B). The unauthenticated
  releases/latest/download/latest.json serves the 1.0.3
  manifest with a non-empty signature, and its installer URL
  (dotted GitHub-stored name) returns HTTP 200.

## Release v1.0.4 (Dec 31, 2026)

Release step executed after the v1.0.4 workstream (Stats
visualization completeness + centred Start/Setup) completed
and verified:

- Version bumped 1.0.3 → 1.0.4 in all four manifests
  (package.json, src-tauri/tauri.conf.json, src-tauri/Cargo.toml,
  frontend/src/version.ts). Suites re-run green on the bumped
  tree before pushing: npm test 146/146, tsc clean, stress
  228 checks / 0 failures, tracker-core cargo 72/72.
- Release notes written to release-notes/v1.0.4.json (short +
  person-facing body covering the Warrior full stat plan, the
  Assassin Low-DEX and STR-less Crossbowman stat charts, and
  the centred Start/Setup buttons).
- Pushed via scripts/push-tauri-followup.py (dry run first):
  11 files landed as commit
  1426f109e505de9290a27b2aeabf08a7d873c442, every pushed path
  sha-verified against the local tree.
- Tag tauri-v1.0.4 created on that commit. Actions run
  53019334187 succeeded end to end, every step green
  (version discipline, tests before build, build and sign,
  latest.json generation, publish, asset upload):
  https://github.com/linkey101/maplestory-classic-tracker-tauri/actions/runs/53019334187
- Release verified: v1.0.4, title "MapleStory Classic Tracker
  v1.0.4" (no "(Tauri)"), body = the full person-facing notes,
  assets latest.json (996 B) +
  MapleStory.Classic.Tracker_1.0.4_x64-setup.exe (7,552,297 B)
  + its .sig (460 B). The unauthenticated
  releases/latest/download/latest.json serves the 1.0.4
  manifest with a non-empty signature, and its installer URL
  (dotted GitHub-stored name) returns HTTP 200.

## Release v1.0.5 (Dec 31, 2026)

Release step executed after the v1.0.5 workstream (Item
Finder expanded-grid fix, Monster-to-Item navigation, and
the in-game tooltip stats layout) completed and verified:

- Version bumped 1.0.4 → 1.0.5 in all four manifests
  (package.json, src-tauri/tauri.conf.json, src-tauri/Cargo.toml,
  frontend/src/version.ts). Suites re-run green on the bumped
  tree before pushing: npm test 163/163, tsc clean, stress
  244 checks / 0 failures, tracker-core cargo 72/72.
- Release notes written to release-notes/v1.0.5.json (short +
  person-facing body covering the expanded Item Finder icon
  and selection fix, Monster-tab drop clicks opening the item
  in the Item tab, and item stats in the in-game tooltip
  layout).
- Pushed via scripts/push-tauri-followup.py (dry run first):
  12 files landed as commit
  28bba13cb1c86a97e7d2bed71042e35cac32c373, every pushed path
  sha-verified against the local tree. (Scratch repro files
  left by the workstream — tests/.repro-entry.ts,
  tests/.repro.config.ts, tests/.repro-dist/ — were moved out
  of the tree before pushing and were NOT pushed.)
- Tag tauri-v1.0.5 created on that commit. Actions run
  53025940818 succeeded end to end, every step green:
  https://github.com/linkey101/maplestory-classic-tracker-tauri/actions/runs/53025940818
- Release verified: v1.0.5, title "MapleStory Classic Tracker
  v1.0.5" (no "(Tauri)"), body = the full person-facing notes,
  assets latest.json (1,001 B) +
  MapleStory.Classic.Tracker_1.0.5_x64-setup.exe (7,556,592 B)
  + its .sig (460 B). The unauthenticated
  releases/latest/download/latest.json serves the 1.0.5
  manifest with a non-empty signature, and its installer URL
  (dotted GitHub-stored name) returns HTTP 200.

## Release v1.0.6 (Dec 31, 2026)

Release step executed after the v1.0.6 workstream (item
stats card corrections with full equip stats, unified button
text size, and the post-Setup preview poller in the shell)
completed and verified:

- Version bumped 1.0.5 → 1.0.6 in all four manifests
  (package.json, src-tauri/tauri.conf.json, src-tauri/Cargo.toml,
  frontend/src/version.ts). Suites re-run green on the bumped
  tree before pushing: npm test 174/174, tsc clean, stress
  256 checks / 0 failures, tracker-core cargo 72/72.
- Release notes written to release-notes/v1.0.6.json (short +
  person-facing body covering the stats card showing only the
  gear's own class in Class / Req Lv / Type / Stats order with
  the full game stats including defences, the unified button
  and filter text size, and current EXP / inventory mesos
  showing as soon as Setup completes).
- Pushed via scripts/push-tauri-followup.py (dry run first):
  23 files (including the new
  frontend/public/data/equip-stats.json and the shell changes
  in src-tauri/src/live.rs and lib.rs) landed as commit
  6f74739aa680b4d6fe7e4ee872e1ab90f2951666, every pushed path
  sha-verified against the local tree.
- Tag tauri-v1.0.6 created on that commit. Actions run
  53029826941: the Build and sign step SUCCEEDED (the shell
  Rust changes compile cleanly on Windows CI), but the
  "Generate latest.json from the .sig" step failed with a
  PowerShell ParserError: the release notes `short` text
  contained an apostrophe ("gear's"), which terminated the
  single-quoted pwsh string the workflow interpolates it
  into. Fix: the short text was reworded without an
  apostrophe (follow-up commit
  9200a6cc932e50a2c004f70ba5dbcec70a4a154e), the tag was
  deleted and recreated on that commit, and Actions run
  53030570619 succeeded end to end, every step green:
  https://github.com/linkey101/maplestory-classic-tracker-tauri/actions/runs/53030570619
  LESSON for future release notes: the `short` text must
  never contain an apostrophe (or other single-quote) — the
  workflow embeds it in a single-quoted PowerShell string.
  The body is safe: it travels via release-body.md.
- Release verified: v1.0.6, title "MapleStory Classic Tracker
  v1.0.6" (no "(Tauri)"), body = the full person-facing notes,
  assets latest.json (1,073 B) +
  MapleStory.Classic.Tracker_1.0.6_x64-setup.exe (7,582,639 B)
  + its .sig (460 B). The unauthenticated
  releases/latest/download/latest.json serves the 1.0.6
  manifest with a non-empty signature (460 chars), and its
  installer URL (dotted GitHub-stored name) returns HTTP 200.

## Release v1.0.7 (Dec 31, 2026)

Release step executed after the discovery-rework workstream
(anchor-based region discovery off the status bar and message
window, the Setup verification gate, percent-authoritative
EXP rescue, pickup parser hardening, the honest live status
line, persisted reader diagnostics, and the shell's
multi-variant OCR / diagnostics log / debug capture refactor)
completed and verified:

- Version bumped 1.0.6 → 1.0.7 in all four manifests
  (package.json, src-tauri/tauri.conf.json, src-tauri/Cargo.toml,
  frontend/src/version.ts). Suites re-run green on the bumped
  tree before pushing: npm test 184/184, tsc clean, stress
  256 checks / 0 failures, tracker-core cargo 79/79
  (67 + 6 + 6).
- Release notes written to release-notes/v1.0.7.json (short +
  person-facing body covering the anchor-based reading
  rebuild, Setup proving each reading by reading it back,
  the percent cross-check that corrects a misread EXP digit,
  the phantom meso pickup fix, and the on-screen EXP failure
  notice plus diagnostics log). The `short` text contains no
  apostrophe, per the v1.0.6 lesson.
- Pushed via scripts/push-tauri-followup.py (dry run first):
  22 files (the tracker-core rework in autoscan.rs,
  levelmath.rs, live.rs, pickup.rs, reader.rs; Bruno's real
  debug crops as new test fixtures; the frontend Setup
  summary and tracker column changes; the shell changes in
  src-tauri/src/live.rs) landed as commit
  0171762cdc26759960c1e39c5647728c4b513b94, every pushed path
  sha-verified against the local tree.
- Tag tauri-v1.0.7 created on that commit. Actions run
  53038714924 succeeded end to end, every step green,
  including Build and sign — so the shell Rust changes
  (multi-variant OCR, diagnostics log, debug capture
  refactor), which cannot compile on the Linux VM, compiled
  cleanly on Windows CI on the first attempt; no fix or
  retag was needed:
  https://github.com/linkey101/maplestory-classic-tracker-tauri/actions/runs/53038714924
- Release verified: v1.0.7, title "MapleStory Classic Tracker
  v1.0.7" (no "(Tauri)"), body = the full person-facing notes,
  assets latest.json (1,191 B) +
  MapleStory.Classic.Tracker_1.0.7_x64-setup.exe (7,601,481 B)
  + its .sig (460 B). The unauthenticated
  releases/latest/download/latest.json serves the 1.0.7
  manifest with a non-empty signature (460 chars), and its
  installer URL (dotted GitHub-stored name) returns HTTP 200.
- Trade-off recorded with this release: the pickup hardening
  means three credits in the sparse Dec 26 Python replay log
  now need a repeat sighting before they count. Live polling
  runs every 300 ms, so a real pickup line is seen many times
  and this is unaffected in practice; the stricter rule is
  what keeps scenery fragments from ever crediting a meso.

## Release v1.0.8 (Dec 31, 2026)

Release step executed after the v1.0.8 workstream (preview
counting so the cards tally before Start is pressed, the
fixed bottom-right pickup region, inventory-delta meso
accounting with feed cross-check, the meso display latency
fix, scan level parity, and one plain vocabulary for meso
scan notes) completed and verified:

- Pre-release cleanup: the SetupPanel manual region dropdown
  no longer offers 'pickup'. The pickup region is fixed now,
  so a manual Set for it silently never applied. Pinned by a
  new test in tests/release-108.test.ts; suites re-run green
  after the cleanup.
- Version bumped 1.0.7 → 1.0.8 in all four manifests
  (package.json, src-tauri/tauri.conf.json, src-tauri/Cargo.toml,
  frontend/src/version.ts). Suites re-run green on the bumped
  tree before pushing: npm test 193/193, tsc clean, stress
  265 checks / 0 failures, tracker-core cargo 91/91
  (79 + 6 + 6).
- Release notes written to release-notes/v1.0.8.json (short +
  person-facing body covering counting that starts right
  after Setup, the pickup feed read from its fixed bottom-
  right spot and no longer scanned for, mesos counted from
  inventory balance changes cross-checked against the feed,
  the pickup display delay fix, and Setup verifying the
  level properly). The `short` text contains no apostrophe,
  per the v1.0.6 lesson.
- Pushed via scripts/push-tauri-followup.py (dry run first):
  16 files (the tracker-core changes in autoscan.rs, live.rs,
  pickup.rs, reader.rs; the frontend changes in
  SetupPanel.svelte, TrackerColumn.svelte, state.svelte.ts,
  version.ts; the shell changes in src-tauri/src/live.rs; the
  four-manifest bump; release-notes/v1.0.8.json; the release
  test updates) landed as commit
  bfbfc8b7c3b533cc90339c55c7c683b3af556526, every pushed path
  sha-verified against the local tree.
- Tag tauri-v1.0.8 created on that commit. Actions run
  53069701121 succeeded end to end, every step green,
  including Build and sign — so the shell Rust changes
  (preview counting, MesoLedger totals in the snapshot and
  the saved CSV, discrepancy logging), which cannot compile
  on the Linux VM, compiled cleanly on Windows CI on the
  first attempt; no fix or retag was needed:
  https://github.com/linkey101/maplestory-classic-tracker-tauri/actions/runs/53069701121
- Release verified: v1.0.8, title "MapleStory Classic Tracker
  v1.0.8" (no "(Tauri)"), body = the full person-facing notes,
  assets latest.json (1,236 B) +
  MapleStory.Classic.Tracker_1.0.8_x64-setup.exe (7,607,416 B)
  + its .sig (460 B). The unauthenticated
  releases/latest/download/latest.json serves the 1.0.8
  manifest with a non-empty signature (460 chars), and its
  installer URL (dotted GitHub-stored name) returns HTTP 200.
- MesoLedger reconciliation rules (Bruno's design, shipped in
  this release; implemented in crates/tracker-core/src/
  pickup.rs): both sources run continuously. The red-box
  feed's full meso lines credit provisionally the moment they
  are confirmed. Every accepted inventory reading anchors a
  window: the inventory delta across the window is compared
  with the feed sum across the same window, and the committed
  total advances by the delta when it is non-negative (the
  delta is the authority: it catches lines the feed missed
  and refutes lines the feed garbled). When the delta is
  negative, spending contaminates it, so the committed total
  advances by the feed sum instead and the spend itself is
  never counted. Either way the window's provisional feed sum
  is superseded, so no gain is ever counted twice, and any
  disagreement is written to the diagnostics log as a
  meso_discrepancy entry so accuracy is auditable. The first
  accepted reading is a baseline and credits nothing itself;
  feed credits made before it stand. An excluded (shop or
  trade window) reading moves the anchor without crediting
  anything, and that window's provisional feed sum is
  discarded. Gap rule: there is no baseline reset when the
  inventory becomes readable again after an unreadable gap;
  the same reconciliation covers the gap window, the delta
  across the gap is authoritative, the feed sum is the
  cross-check, and each gain is credited exactly once.

## Release v1.0.9 (Jan 1, 2027)

Release step executed after the font-matched reader
workstream (whole-status-bar reading with font-matched
glyph templates extracted from Bruno's real captures, the
EXP bar fill measured as a second check on the percent,
Setup reduced to a plain read-back of what the tracker
sees, the level derivable only from EXP and never from a
badge read alone, and a labelled proof set) completed and
verified:

- Version bumped 1.0.8 → 1.0.9 in all four manifests
  (repo-root package.json, src-tauri/tauri.conf.json,
  src-tauri/Cargo.toml, frontend/src/version.ts).
- Release notes written to release-notes/v1.0.9.json
  (short + body; the short text was asserted free of
  apostrophes, per the v1.0.6 lesson).
- Suites on the bumped tree, all green: npm test 193/193,
  tsc clean, stress 265 checks / 0 failures, tracker-core
  cargo 102/102 (81 lib + 6 phase5 + 6 phase6 + the 9
  proof-set tests).
- Push: scripts/push-tauri-followup.py, dry run first,
  then executed. 17 files (the tracker-core font-matched
  reader in fontglyphs.rs, reader.rs, live.rs,
  autoscan.rs, lib.rs; the proof-set test and its two new
  fixtures; setupSummary.ts; scripts/extract-font-glyphs.py;
  bench/proof-set-2027-01-01.md; the four-manifest bump;
  release-notes/v1.0.9.json) landed as commit
  8d0985360873e62800de40b85f8c23c4788f76ec, every pushed
  path sha-verified against the local tree.
- Tag tauri-v1.0.9 created on that commit. Actions run
  53180867080 succeeded end to end, every step green,
  including Build and sign; no fix or retag was needed.
  This round changed tracker-core only (plus manifests,
  notes, and setupSummary.ts); the shell crate source was
  untouched:
  https://github.com/linkey101/maplestory-classic-tracker-tauri/actions/runs/53180867080
- Release verified: v1.0.9, title "MapleStory Classic
  Tracker v1.0.9" (no "(Tauri)"), body = the full
  person-facing notes, assets latest.json (1,268 B) +
  MapleStory.Classic.Tracker_1.0.9_x64-setup.exe
  (7,622,481 B) + its .sig (460 B). The unauthenticated
  releases/latest/download/latest.json serves the 1.0.9
  manifest with a non-empty signature (460 chars), and
  its installer URL (dotted GitHub-stored name) returns
  HTTP 200 with the matching content length.
- Proof set (bench/proof-set-2027-01-01.md, run by
  crates/tracker-core/tests/proof_set.rs): 9/9 labelled
  cases from Bruno's real captures read exactly. The
  Dec 31 debug crops read EXP 5,138 @ 37.46% (including
  the frame whose raw OCR had read 5,133); the Jan 1
  full-screenshot strip reads EXP 6,173 @ 45.01%, Lv 18
  with the badge agreeing at 18; the same screenshot's
  inventory reads 2,940 MESOS and the Dec 31 inventory
  search reads 2,026; the Dec 26 fixture reads EXP
  2,513 @ 59.83%, Lv 13; a deliberately clipped frame
  (leading digit cut off) is never accepted; the Jan 1
  unit case pins EXP 6,204 @ 45.23% at Lv 18 while a
  clipped 204 can never stand as itself; and a meso-only
  image fed as a status strip returns no reading, so no
  level is ever fabricated from a badge alone. Bar-fill
  cross-check errors measured in Rust: max 0.24
  percentage points against a ±2.5 point tolerance.

## 2027-01-01 (later) — the reader line scrapped; the researched pipeline programme

Bruno's decision (Jan 1, 2027, after v1.0.9 still failed live
on mesos): **the entire v1.0.2–v1.0.9 reader line is retired**
— live region discovery, the Setup flow, saved regions, and
the font-matched/template reader as the primary recogniser.
v1.0.9 stays the last shipped release (its guide/finder UI is
unaffected). The Setup panel in the v1.0.9 UI is deprecated
and slated for removal when the new pipeline ships.

The replacement is the pipeline from the commissioned
research (~/workspace/research_notes/
maplestory-screen-reading-methods-20270101-1847/report.md),
implemented as a staged, gated programme (no release, no
version bump):

- Stage 1 (shell): Windows Graphics Capture behind a
  `capture_backend` setting (legacy PrintWindow kept for A/B),
  via src-tauri/src/wgc.rs; a frame recorder
  (src-tauri/src/recorder.rs, commands recorder_start/stop/
  status) that saves full frames + timestamps under app data
  `recordings/` so a real corpus can be collected on BrunoPC.
  Windows-target compile verified via a standalone probe
  crate (the src-tauri crate itself cannot fully compile on
  this Linux VM — pre-existing ring/MSVC limitation). UNPROVEN
  until Bruno runs it: WGC against the elevated game, WGC
  yellow-border behaviour, occlusion behaviour.
- Stage 2 (corpus): corpus/v1 — 14 labelled frames (EXP,
  percent, level, mesos, feed lines) assembled from every
  usable capture on disk, with sources and truth provenance.
  Honest count 14 of the 500+ target; the recorder is how the
  rest is collected. labels.jsonl carries an anchor_present
  flag per frame.
- Stage 3 (anchor): crates/tracker-core/src/anchor.rs —
  CASH SHOP / MENU / SHORT CUT button-cluster template,
  coarse-to-fine NCC over 5 scales, all ROIs derived (EXP
  line, LV badge, bar strip, fixed feed box). Corpus: found
  2/2 where present, 0 false positives on 12 absent frames.
  The >=99% gate is NOT certifiable on 14 frames.
- Stage 4 (digits): crates/tracker-core/src/cnn.rs (pure-Rust
  MSCN1 inference for the tiny CNN; format and cell rule in
  scripts/cnn/README.md) + digits.rs (segmentation, CNN
  primary, max-over-shift NCC fallback on the extracted
  sprites, '?' poisoning so gates reject). Training runs
  offline on synthetic composites (scripts/cnn/). Corpus
  head-to-head via examples/corpus_eval.rs: retired reader
  EXP 5 exact / 2 rejected / 0 accepted-wrong on 7 labelled
  frames; the new reader's numbers depend on the trained
  weights and are reported in bench/ with the weights used.
- Stage 5 (feed): feedocr.rs — ItemNameRecognizer trait (the
  PP-OCRv5 recogniser-only seam, behind the future `ppocr`
  feature) + DictionaryResolver (exact, game-truncation
  prefix, and KnownItems::canonical at >=0.85; unresolved
  names are dropped, never guessed). Deterministic meso/EXP
  feed parsing unchanged. Corpus: 2/2 labelled lines
  parsed/resolved, 0 wrong-accepted.
- Stage 6 (mesos): mesopanel.rs — per-open panel anchoring
  via find_meso_box, shop-window exclusion, bright-panel and
  occlusion (oversized merged component) rejection, and a
  two-recogniser agreement gate (new digit pipeline vs the
  legacy scan's value; disagreement rejects). Corpus: 3
  exact / 2 rejected / 0 accepted-wrong on 5 labelled frames
  (placeholder-CNN run; see bench/).

Gate discipline: accepted-wrong stays 0 everywhere it was
measured; where the corpus is too small to certify a
threshold, this plan says so instead of claiming it. No
release is cut from this programme until the BrunoPC stages
(WGC proof + a recorded 500+ frame corpus) exist.

## Release v1.0.10 (Jan 1, 2027) — TEST BUILD for the WGC capture programme

Published at Bruno's approval so he can run the WGC truth
test and record corpus frames on BrunoPC. This is a TEST
BUILD of the programme tree (bench/programme-2027-01-01.md),
not a reader release: the default capture backend remains
Legacy, the new Windows Graphics Capture backend runs only
when switched on in the new Settings Capture group, and WGC
is UNPROVEN against the elevated game window until Bruno
runs it. The PP-OCR model is NOT bundled: the tracker-core
`ppocr` feature stays off in the release build (ort not
compiled), the bundle resources are unchanged, and models/
plus the generated CNN datasets were held out of the source
push (packaging the model remains Bruno's call). The
installer size confirms it: 7,699,705 B vs 1.0.9's
7,622,481 B (+77 KB of new capture/recorder code, not the
~42 MB the model and runtime would add).

- Version bumped 1.0.9 → 1.0.10 in all four manifests
  (repo-root package.json, src-tauri/tauri.conf.json,
  src-tauri/Cargo.toml, frontend/src/version.ts).
- Release notes written to release-notes/v1.0.10.json
  (short + body; the short text was asserted free of
  apostrophes, per the v1.0.6 lesson). The notes frame the
  build plainly as a capture test build and ask Bruno to
  switch to the new capture, record a few minutes of play
  with the inventory open part of the time, and report back.
- Suites on the bumped tree, all green: npm test 193/193,
  tsc clean, stress 265 checks / 0 failures, tracker-core
  cargo 112 passing (91 lib + 6 phase5 + 6 phase6 + 9
  proof-set; the ppocr test compiles to 0 without its
  feature).
- Push: scripts/push-tauri-followup.py, dry run first
  (107 files, ~4.06 MB, no models/, no keys), then executed.
  107 files (the whole programme: wgc.rs, capture.rs
  backend dispatch, recorder.rs, Settings Capture group,
  anchor/cnn/digits/feedocr/mesopanel in tracker-core,
  corpus/v1, scripts/cnn tooling and sprites,
  bench/programme-2027-01-01.md, the four-manifest bump,
  release-notes/v1.0.10.json) landed as commit
  268c4ea8988620a6c27d4869d82377e47e80eb20, every pushed
  path sha-verified against the local tree.
- Tag tauri-v1.0.10 created on that commit. Actions run
  53197528695 succeeded end to end, every step green,
  including Build and sign, on the FIRST attempt — the full
  src-tauri crate's first real compile of the new shell
  code (wgc.rs, capture.rs, recorder.rs), which had only
  passed a standalone probe check on this VM:
  https://github.com/linkey101/maplestory-classic-tracker-tauri/actions/runs/53197528695
- Release verified: v1.0.10, title "MapleStory Classic
  Tracker v1.0.10" (no "(Tauri)"), body = the full
  person-facing notes, assets latest.json (1,185 B) +
  MapleStory.Classic.Tracker_1.0.10_x64-setup.exe
  (7,699,705 B) + its .sig (464 B). The unauthenticated
  releases/latest/download/latest.json serves the 1.0.10
  manifest with a non-empty signature (464 chars), and
  its installer URL (dotted GitHub-stored name) returns
  HTTP 200 with the matching content length (7,699,705).
- Still unproven (the point of this test build): WGC vs
  the elevated game, WGC border/occlusion behaviour, the
  WGC-vs-legacy A/B on identical mesos scenes, and every
  percentage gate, which needs the 500+ frame corpus the
  recorder now collects on BrunoPC.

## Release v1.0.11 (Jan 1, 2027) — capture switch, recorder, and poison-guard fixes

The three fixes Bruno's live 1.0.10 session exposed:

- (a) The Settings capture switch silently failed in
  1.0.10 (the command parameter name mismatch meant the
  selection never reached the shell), so the app stayed on
  the old capture even with Windows Graphics Capture
  selected. The switch now applies, so the new capture can
  really be tried.
- (b) The frame recorder: every stop now gives a reason in
  Settings and in reader-diagnostics.jsonl (recorder start
  and stop are both logged, with the backend actually in
  use; the folder suffix reflects the backend pinned at
  record start), a free-disk-space guard stops a recording
  before it can fill the drive, the reported frame count
  matches the files on disk, frames are written at the
  strongest lossless settings with the opaque-alpha drop
  (about 12% smaller on Bruno's real corpus frame), and
  the frame limit is a stated 18,000.
- (c) The numbers poisoning: a single bad percent read
  could latch, reject the true readings, accept garbled
  text, and walk the level up to Lv 80 while inflating EXP
  gained (Bruno's screenshot: Lv 80, CURRENT EXP 3,147 at
  0.09% of 3,517,093, EXP gained 34,865). The guards now:
  level moves only one step on a true crossing, garbled
  text without the proper EXP format never counts, the
  tracker re-syncs to consistent readings, and a wrong
  stored level is repaired by the app itself
  (persist_corrected_level in the shell live loop).

- Version bumped 1.0.10 → 1.0.11 in all four manifests.
- Release notes written to release-notes/v1.0.11.json
  (short + body; the short text was asserted free of
  apostrophes, per the v1.0.6 lesson).
- Suites on the bumped tree, all green: npm test 203/203,
  tsc clean, stress 265 checks / 0 failures, tracker-core
  cargo 119 passing.
- Push: scripts/push-tauri-followup.py, dry run first,
  then executed. 23 files (the two fix batches, the
  four-manifest bump, release-notes/v1.0.11.json) landed
  as commit e56ea77cdb3e6e7e89cc7edf557c671c01979692,
  every pushed path sha-verified. models/ and the
  generated CNN datasets were held out of the push and
  restored afterwards, as in the 1.0.10 cycle.
- FIRST Actions run 53204187457 FAILED at Build and sign:
  rustc E0433/E0599 in src-tauri/src/recorder.rs — the
  new write_png used png 0.18-style names
  (png::Compression::High, png::Filter::Adaptive) that do
  not exist in the locked png 0.17.16. Corrected to
  png::Compression::Best and
  set_adaptive_filter(png::AdaptiveFilterType::Adaptive),
  verified against the vendored 0.17.16 source and with a
  standalone probe crate exercising the exact calls. The
  recorder source test had pinned the wrong names and was
  corrected to pin the real API. Fix landed as commit
  042ec468f41108543f32ea2274f0e780e9889dd3 (2 files,
  sha-verified); suites re-run green (npm 203/203, stress
  265/0). Tag tauri-v1.0.11 was deleted and recreated on
  the fix commit.
- Second Actions run 53204834249 succeeded end to end,
  every step green, including Build and sign, Generate
  latest.json, Publish, and Upload assets:
  https://github.com/linkey101/maplestory-classic-tracker-tauri/actions/runs/53204834249
- Release verified: v1.0.11, title "MapleStory Classic
  Tracker v1.0.11" (no "(Tauri)"), assets latest.json
  (1,154 B) + MapleStory.Classic.Tracker_1.0.11_x64-setup.exe
  (7,720,877 B) + its .sig (464 B). The unauthenticated
  releases/latest/download/latest.json serves the 1.0.11
  manifest with a non-empty signature (464 chars), and
  its installer URL (dotted GitHub-stored name) returns
  HTTP 200 with the matching content length (7,720,877).
- Next proof is Bruno's, unchanged from the 1.0.10 entry:
  with the switch fixed, WGC can now actually run against
  the elevated game; the corpus gates still wait on
  recorded frames.

## Release v1.0.12 (Jan 1, 2027) — the new reader goes live, Quest Helper, Finder and engine fixes

Five verified workstreams since v1.0.11, shipped together
on Bruno's go ("Ship 1.0.12 now, decide the feed reader
later" — the PP-OCR feed reader stays feature-off and its
model unbundled; that decision is revisited separately):

- (a) The researched pipeline is now the live reader:
  capture → button-cluster anchor localisation (position
  and scale, no stored regions) → CNN digit reader for
  the EXP line with the NCC fallback → anchored meso
  panel reader → fixed-box feed reader → the existing
  LiveEngine with its poison guards, self-heal, and
  MesoLedger. The retired strip reader remains as a
  per-poll fallback when the anchor is missed; every
  diagnostics heartbeat records read_path and
  anchor_score. Setup is now an anchor check with
  read-backs (level verified only from EXP, never from
  the badge alone). Wiring record:
  bench/pipeline-wiring-2027-01-01.md; the anchor
  template is the CASH SHOP + MENU pair after per-button
  measurement (SHORT CUT anti-aliases differently per
  capture source).
- (b) Quest Helper: the tab is renamed, gains an All
  view and search over the whole catalogue, and the
  dataset grew 48 → 459 quests (ms-classic.com quest
  database, cross-checked against MeowDB and
  mapleclassic.wiki; the original 48 entries are
  content-identical, so Bruno's quest_done check-offs
  are untouched). Caveat recorded with the data: a
  future sync-data run from the Python app would
  overwrite the expansion, which lives in the Tauri
  copy only.
- (c) Item tab: sort control (Default / Name / Req Lv /
  NPC Value, unpriced items last) across collapsed,
  expanded, filtered, and searched views; clicking a
  monster in an item's dropper list navigates to that
  monster in the Monster tab (filter widened so the
  target is actually shown), mirroring the v1.0.5
  Monster → Item direction.
- (d) Engine: the saved config monster no longer
  latches the detector when auto-detect is on (it is a
  seed divisor only; detection replaces it on
  confirmation — the "Ribbon Pig · manual" stall), and
  kills are an incremental ledger (each accepted gain
  divided by the divisor in force at that moment, zero
  without a confirmed monster, plausibility ceiling),
  so totals never rescale retroactively. The Mesos
  Picked Up card now shows the current inventory mesos
  as a labelled line when a reading exists.
- (e) Meso panel finder: row-aware line grouping (the
  shared grouping shattered the amount into fragments),
  the '8' lead floor lowered for the filled path, a
  full-height '1' misread as a separator is
  re-classified against digits, and the panel check is
  now a white-box check (quest parchment proposed a
  false 30,300 candidate and is excluded by it).
  Corpus mesos 5/5 exact, accepted-wrong 0. Record:
  bench/mesopanel-finder-fix-2027-01-01.md. Known
  remainder: the CNN second recogniser still vetoes
  some panel frames (it misreads this panel font), a
  digit-training follow-up, not a blocker.

- Version bumped 1.0.11 → 1.0.12 in all four manifests.
- Release notes written to release-notes/v1.0.12.json
  (short + body; the short text was asserted free of
  apostrophes, per the v1.0.6 lesson).
- Suites on the bumped tree, all green: npm test
  226/226, tsc clean, stress 276 checks / 0 failures,
  tracker-core cargo 133 passing.
- Push: scripts/push-tauri-followup.py, dry run first,
  then executed. 57 files (the five workstreams, the
  four-manifest bump, release-notes/v1.0.12.json, and
  the corpus v2-wgc frames + labels and legacy-sample
  frames the wiring round ingested; the corpus is
  versioned with the tree, as with v1) landed as commit
  ca1773f9d32de326da8609edef694f002c044b0e, every pushed
  path sha-verified. models/ and the generated CNN
  datasets were held out of the push and restored
  afterwards, as in the 1.0.10 and 1.0.11 cycles.
- Actions run 53213940089 succeeded end to end on the
  first attempt, every step green, including Build and
  sign (the new shell wiring compiled clean in CI, as
  with prior rounds the shell crate's first full
  compile):
  https://github.com/linkey101/maplestory-classic-tracker-tauri/actions/runs/53213940089
- Release verified: v1.0.12, title "MapleStory Classic
  Tracker v1.0.12" (no "(Tauri)"), assets latest.json
  (1,191 B) + MapleStory.Classic.Tracker_1.0.12_x64-setup.exe
  (7,871,581 B) + its .sig (464 B). The unauthenticated
  releases/latest/download/latest.json serves the 1.0.12
  manifest with a non-empty signature (464 chars), and
  its installer URL (dotted GitHub-stored name) returns
  HTTP 200 with the matching content length (7,871,581).
- Next proof is Bruno's: play on the new reader and
  report what the numbers do; the diagnostics log now
  shows which reader produced each reading. Open items
  carried forward: PP-OCR feed-reader bundling decision,
  CNN panel-font training, corpus growth toward the
  500+ frame certification target.

## Release v1.0.13 (Jan 1, 2027) — removals, new session graph, badge status fix, Quest Helper toggle rename

Four verified batches since v1.0.12, shipped together:

- (a) Removals (Bruno's decision): the session Drops
  card and item crediting are gone (the pickup feed is
  parsed for meso lines only), the auto monster
  detector is deleted entirely, the monster selector
  and the saved-monster seed/latch machinery are gone,
  and the Kills card is removed with them (no honest
  EXP divisor remains). Finder drop tables are
  untouched. The session column is now: controls,
  chart, Current EXP | EXP gained / Mesos picked up
  (with the Inventory line) | To level | Session time.
  The session CSV keeps its 24-field layout with the
  removed fields written empty.
- (b) Session graph rebuilt as a canvas chart: samples
  every 3 s even in quiet stretches, 450 ms glide-in on
  new points, smooth splines with area fill,
  DPR-crisp rendering, 15-minute rolling window.
- (c) Badge status fix: a badge misread no longer
  latches into the user-facing status text while EXP
  is healthy; the diagnostics log still records it.
- (d) Quest Helper: the view toggle is renamed to
  "Recommended | All" (was "Status | All").

- Version bumped 1.0.12 → 1.0.13 in all four manifests.
- Release notes written to release-notes/v1.0.13.json
  (short + body; the short text was asserted free of
  apostrophes, per the v1.0.6 lesson).
- Suites on the bumped tree, all green: npm test
  239/239, tsc clean, stress 275 checks / 0 failures,
  tracker-core cargo 124 passing.
- Push: scripts/push-tauri-followup.py, dry run first,
  then executed. 31 files landed as commit
  a2d2f9778668a04dd3b3b87a9853a39303a5d559, every
  pushed path sha-verified. models/ and the generated
  CNN datasets (scripts/cnn/data, scripts/cnn/sprites)
  were held out of the push and restored afterwards,
  as in prior cycles.
- Actions run 53218818334 succeeded end to end on the
  first attempt, every step green, including Build and
  sign (the shell live.rs changes compiled clean in
  CI):
  https://github.com/linkey101/maplestory-classic-tracker-tauri/actions/runs/53218818334
- Release verified: v1.0.13, title "MapleStory Classic
  Tracker v1.0.13" (no "(Tauri)"), assets latest.json
  (1,137 B) + MapleStory.Classic.Tracker_1.0.13_x64-setup.exe
  (7,841,323 B) + its .sig (464 B). The unauthenticated
  releases/latest/download/latest.json serves the
  1.0.13 manifest with a non-empty signature (464
  chars), and its installer URL (dotted GitHub-stored
  name) returns HTTP 200 with the matching content
  length (7,841,323).
- Open items carried forward, unchanged: PP-OCR
  feed-reader bundling decision, CNN panel-font
  training, corpus growth toward the 500+ frame
  certification target.

## Release v1.0.14 (Jan 1, 2027) — performance pass, legacy capture removal, EXP card merge, shop routes

Three verified batches since v1.0.13, shipped together:

- (a) Performance + legacy capture removal: the poll
  loop is deadline-based, so the configured rate is
  now the real rate in the session and preview alike
  (the 1.5 s preview floor is gone); the buttons
  anchor is verified locally per poll (151 ms -> ~6 ms)
  with a full search only on a miss; the meso panel
  read is change-gated (561 ms -> ~5 ms typical);
  steady poll 327 ms -> 12 ms, ~4% of one core at
  poll_ms 300. PrintWindow legacy capture is DELETED:
  Windows Graphics Capture is the only capture method,
  the Settings backend dropdown is gone, and a saved
  capture_backend key is dropped on load. Per-stage
  timings now land in reader-diagnostics.jsonl.
  Record: bench/performance-2027-01-01.md.
- (b) EXP card merge: Current EXP and To level are
  one wide card (big EXP value with gain tick,
  progress bar with the remaining EXP beside it,
  percent line underneath) in both branches; the
  inventory balance display was removed from the EXP
  card sub-line, so it appears ONLY in the Mesos
  picked up card.
- (c) Shop routes: Item Finder shop sources show the
  map sequence to reach the shop (87 of 91 labels;
  4 honestly routeless).

- Version bumped 1.0.13 → 1.0.14 in all four manifests.
- Release notes written to release-notes/v1.0.14.json
  (short + body; the short text was asserted free of
  apostrophes, per the v1.0.6 lesson).
- Suites on the bumped tree, all green: npm test
  255/255, tsc clean, stress ok (0 failures),
  tracker-core cargo 125 passing.
- Push: scripts/push-tauri-followup.py, dry run first,
  then executed. 26 files landed as commit
  a655ce7acabd2e5b672aa248c9851192a6a8801c, every
  pushed path sha-verified. models/ and the generated
  CNN datasets (scripts/cnn/data) were held out of the
  push and restored afterwards, as in prior cycles.
- Actions run 53223970250 succeeded end to end on the
  first attempt, every step green, including Build and
  sign (the shell live.rs/capture.rs/config.rs changes
  and the new config.rs unit test compiled and passed
  in CI):
  https://github.com/linkey101/maplestory-classic-tracker-tauri/actions/runs/53223970250
- Release verified: v1.0.14, title "MapleStory Classic
  Tracker v1.0.14" (no "(Tauri)"), assets latest.json
  (1,168 B) + MapleStory.Classic.Tracker_1.0.14_x64-setup.exe
  (7,832,754 B) + its .sig (464 B). The unauthenticated
  releases/latest/download/latest.json serves the
  1.0.14 manifest with a non-empty signature (464
  chars), and its installer URL (dotted GitHub-stored
  name) returns HTTP 200 with the matching content
  length (7,832,754).
- Open items carried forward, unchanged: PP-OCR
  feed-reader bundling decision, CNN panel-font
  training, corpus growth toward the 500+ frame
  certification target.
- Post-tag note: minutes after the release push, the
  shop-routes workstream landed Bruno's supplied
  Ant Tunnel route for the 24 Hr Mobile Store
  (Sleepywood -> Ant Tunnel Park, source henesys.gg)
  in items.ts + tests/shop-routes.test.ts. It is on
  main (records follow-up commit) but NOT in the
  tagged 1.0.14 build, which ships with that shop
  honestly routeless; the route rides the next
  release. Suites with it: npm 256/256, stress ok.

## Release v1.0.15 (Jan 1, 2027) — meso latency fix, Ant Tunnel shop route

Two verified batches since v1.0.14, shipped together:

- (a) Meso latency fix: exact-grade panel reads now
  confirm on a SINGLE sighting (the CNN agreement leg
  no longer vetoes exact reads; weaker reads keep the
  old two-recogniser path); the panel stage runs every
  poll with pixel change gating; spends move the
  inventory baseline without poisoning gained (gained
  floors at 0, feed credits stand through a
  re-baseline), so meso_picked_up is monotonic apart
  from genuine over-credit correction; poll
  diagnostics gain a meso_note field. Replay proof:
  WGC balances confirmed 0/10 -> 10/10, accepted-wrong
  0 everywhere; Bruno's live scenario (455,999 ->
  spend 15,093 -> 440,906 -> 442,003) replays with
  picked_up 0 -> 1,036 -> 1,559 -> 1,559 -> 2,656,
  never stepping down. Record:
  bench/meso-latency-2027-01-01.md.
- (b) The Ant Tunnel Park route for the 24 Hr Mobile
  Store (Bruno-supplied, source henesys.gg) that
  missed the v1.0.14 tag; it landed on main with the
  v1.0.14 records follow-up and ships in this build.

- Version bumped 1.0.14 → 1.0.15 in all four manifests.
- Release notes written to release-notes/v1.0.15.json
  (short + body; the short text was asserted free of
  apostrophes, per the v1.0.6 lesson).
- Suites on the bumped tree, all green: npm test
  256/256, tsc clean, stress ok (278 checks / 0
  failures), tracker-core cargo 130 passing
  (110 lib + 6 + 5 + 9).
- Push: scripts/push-tauri-followup.py, dry run first,
  then executed. 19 files landed as commit
  5422bd5917ff4ad8b9fa62b6bbdfe2c5b43f7bc6, every
  pushed path sha-verified. models/ and the generated
  CNN datasets (scripts/cnn/data, scripts/cnn/sprites)
  were held out of the push and restored afterwards,
  as in prior cycles.
- Actions run 53245440024 succeeded end to end on the
  first attempt, every step green, including the
  in-CI test suites and Build and sign (the shell
  live.rs meso_note change compiled clean in CI):
  https://github.com/linkey101/maplestory-classic-tracker-tauri/actions/runs/53245440024
- Release verified: v1.0.15, title "MapleStory Classic
  Tracker v1.0.15" (no "(Tauri)"), assets latest.json
  (1,085 B) + MapleStory.Classic.Tracker_1.0.15_x64-setup.exe
  (7,832,500 B) + its .sig (464 B). The unauthenticated
  releases/latest/download/latest.json serves the
  1.0.15 manifest with a non-empty signature (464
  chars), and its installer URL (dotted GitHub-stored
  name) returns HTTP 200 with the matching content
  length (7,832,500, confirmed via Content-Range).
- Open items carried forward, unchanged: PP-OCR
  feed-reader bundling decision, CNN panel-font
  training, corpus growth toward the 500+ frame
  certification target.

## Release v1.0.16 (Jan 1, 2027) — phantom meso fix

One verified batch since v1.0.15:

- Phantom meso fix: a leading-digit-miss read (a
  candidate equal to the confirmed balance with its
  leading digits stripped, e.g. 47,335 for 447,335)
  is now refused outright as a misread on every path
  (sole exception: a pending shop/trade re-baseline
  with a sustained sighting span); reversal pairs (a
  feed-implausible drop restored within 60 s)
  re-baseline instead of crediting; positive
  inventory jumps credit immediately only up to
  feed-window + 2,500, with the excess held until
  the higher balance sustains ~5 s; meso_note now
  truthfully reports how a read resolved, including
  "rejected: looks like a missed leading digit of
  N". The live Bruno sequence replays with
  picked_up pinned at its honest figure and no
  phantom credit; the v1.0.15 spend fixtures stay
  green. Record: bench/phantom-meso-2027-01-01.md.

- Version bumped 1.0.15 → 1.0.16 in all four manifests.
- Release notes written to release-notes/v1.0.16.json
  (short + body; the short text was asserted free of
  apostrophes, per the v1.0.6 lesson).
- Suites on the bumped tree, all green: npm test
  256/256, tsc clean, stress ok (0 failures),
  tracker-core cargo 141 passing
  (121 lib + 6 + 5 + 9).
- Push: scripts/push-tauri-followup.py, dry run first,
  then executed. 10 files landed as commit
  7986bc64fd1c49d78581eca4ceef4dec8000ab61, every
  pushed path sha-verified. models/ and the generated
  CNN datasets (scripts/cnn/data, scripts/cnn/sprites)
  were held out of the push and restored afterwards,
  as in prior cycles.
- Tag: annotated tag tauri-v1.0.16 (tag object
  3e1bcc9ad43bf3f8fdcd1ffe4909c28b5fae561f) on the
  release commit, created via the Git Data API.
- Actions run 53254498813 succeeded end to end on the
  first attempt, every step green, including Build
  and sign:
  https://github.com/linkey101/maplestory-classic-tracker-tauri/actions/runs/53254498813
- Release verified: v1.0.16, title "MapleStory Classic
  Tracker v1.0.16" (no "(Tauri)"), assets latest.json
  (1,058 B) + MapleStory.Classic.Tracker_1.0.16_x64-setup.exe
  (7,834,288 B) + its .sig (464 B). The unauthenticated
  releases/latest/download/latest.json serves the
  1.0.16 manifest with a non-empty signature (464
  chars), and its installer URL (dotted GitHub-stored
  name) returns HTTP 200 with the matching content
  length (7,834,288; Range requests return 206).
- Open items carried forward, unchanged: PP-OCR
  feed-reader bundling decision, CNN panel-font
  training, corpus growth toward the 500+ frame
  certification target.

## Release v1.0.17 (Jan 1, 2027) — meso endpoint accounting, rate cards, dual-scale chart

Three verified batches since v1.0.16:

- Meso endpoint accounting: picked_up is now DERIVED,
  never accumulated: max(0, latest confirmed balance -
  session start balance + confirmed spends). Delta
  crediting and the sustain-release are abolished;
  spends confirm as pending episodes on sustain (or
  shop context); wild-swing candidates (beyond half
  the confirmed balance) are refused on every path
  and flip-flopping values mark the panel unreadable
  until a consistent read returns. Bruno's incident
  sequence replays to 1,506 (452,292 - 450,786,
  spends 0) where the old code produced 905,229.
  Record: bench/meso-endpoint-accounting-2027-01-01.md.
- Rate cards + dual-scale chart: EXP/hr and Mesos/hr
  are their own cards beside their totals (session
  rate big, 5m/15m beneath) in both branches; the
  "banked" figure is gone; the session chart scales
  each series independently with each legend entry
  showing its current rate in its colour; a pin
  proves both lines fill the chart at 100x
  divergence.
- Monster banner removed: the detail-head banner
  (sprite + "Name · Lv · EXP · HP") is removed from
  the Monster Finder detail for all monsters; table,
  map, drops, and grid untouched.

- Version bumped 1.0.16 → 1.0.17 in all four manifests.
- Release notes written to release-notes/v1.0.17.json
  (short + body; the short text was asserted free of
  apostrophes, per the v1.0.6 lesson).
- Suites on the bumped tree, all green: npm test
  262/262, tsc clean, stress ok (286 checks,
  0 failures), tracker-core cargo 146 passing
  (126 lib + 6 + 5 + 9).
- Push: scripts/push-tauri-followup.py, dry run first,
  then executed. 15 files landed as commit
  aba458dc826f3765e39efcbc7ce3e01962e1cf91, every
  pushed path sha-verified. models/ and the generated
  CNN datasets (scripts/cnn/data, scripts/cnn/sprites)
  were held out of the push and restored afterwards,
  as in prior cycles.
- Tag: annotated tag tauri-v1.0.17 (tag object
  632ce877a9365313e5084919afdfd1f83741897d) on the
  release commit, created via the Git Data API.
- Actions run 53259288075 succeeded end to end on the
  first attempt, every step green, including Build
  and sign:
  https://github.com/linkey101/maplestory-classic-tracker-tauri/actions/runs/53259288075
- Release verified: v1.0.17, title "MapleStory Classic
  Tracker v1.0.17" (no "(Tauri)"), assets latest.json
  (1,186 B) + MapleStory.Classic.Tracker_1.0.17_x64-setup.exe
  (7,840,545 B) + its .sig (464 B). The unauthenticated
  releases/latest/download/latest.json serves the
  1.0.17 manifest with a non-empty signature (464
  chars), and its installer URL (dotted GitHub-stored
  name) returns HTTP 200 with the matching content
  length (7,840,545).
- Open items carried forward, unchanged: PP-OCR
  feed-reader bundling decision, CNN panel-font
  training, corpus growth toward the 500+ frame
  certification target.

## Release v1.0.18 (Jan 1, 2027) — Quest Helper maps, sorting, categories, gear hover, class audit

Four verified batches since v1.0.17:

- Quest Helper: the selected quest's map now renders
  directly above the selected quest card and travels
  with the selection in both views; all quest maps
  render at natural aspect (the Victoria map was
  being squashed to half height by an old rule;
  object-fit contain + aspect-correct boxes, swept
  over all 19 assets); quest sorting (Level / Name /
  Reward); category chips from real dataset evidence
  (All 459, Job 24, Event 35, Community Board 72 -
  genuinely the giver name, Daily 26, Weekly 43,
  Normal 321); the "the the" note typo fixed.
- Sort dropdowns: Item Finder and Quest Helper sorts
  are now dropdown selectors in the Class/Build
  style, right-aligned above the grid/list,
  replacing the chips rows.
- Gear hover tooltips: one shared stats card
  (ItemStatsCard) now appears on hover (300 ms
  settle, edge-flipping, clicks untouched) over gear
  in the Build tab (slots + weapon progression,
  shortened names resolved) and the Finder (tiles in
  both grids + drop cells); the five OSMS-unmatched
  equips stay prose-only.
- Class filter audit: filter classes now derive from
  the same OSMS record class list as the stats card;
  348 of 615 covered equips were reclassified (Gear
  Beginner/Common 344 -> 69; Lemona Common ->
  Magician); the 5 record-less equips keep
  guide-based classes, documented. Record:
  bench/class-filter-audit-2027-01-01.md.

- Version bumped 1.0.17 → 1.0.18 in all four manifests.
- Release notes written to release-notes/v1.0.18.json
  (short + body; the short text was asserted free of
  apostrophes, per the v1.0.6 lesson).
- Suites on the bumped tree, all green: npm test
  286/286, tsc clean, stress ok (306 checks,
  0 failures), tracker-core cargo 146 passing
  (126 lib + 6 + 5 + 9).
- Push: scripts/push-tauri-followup.py, dry run first,
  then executed. 28 files landed as commit
  3f377f452e04f1309d98964972fb0d0565dbfb97, every
  pushed path sha-verified. models/ and the generated
  CNN datasets (scripts/cnn/data) were held out of
  the push and restored afterwards, as in prior
  cycles.
- Tag: annotated tag tauri-v1.0.18 (tag object
  789e0750a612a3651fc85b01347245f8c0245d79) on the
  release commit, created via the Git Data API.
- Actions run 53262878175 succeeded end to end on the
  first attempt, every step green, including Build
  and sign:
  https://github.com/linkey101/maplestory-classic-tracker-tauri/actions/runs/53262878175
- Release verified: v1.0.18, title "MapleStory Classic
  Tracker v1.0.18" (no "(Tauri)"), assets latest.json
  (1,254 B) + MapleStory.Classic.Tracker_1.0.18_x64-setup.exe
  (7,843,400 B) + its .sig (464 B). The unauthenticated
  releases/latest/download/latest.json serves the
  1.0.18 manifest with a non-empty signature (464
  chars), and its installer URL (dotted GitHub-stored
  name) returns HTTP 200 with the matching content
  length (7,843,400).
- Open items carried forward, unchanged: PP-OCR
  feed-reader bundling decision, CNN panel-font
  training, corpus growth toward the 500+ frame
  certification target.