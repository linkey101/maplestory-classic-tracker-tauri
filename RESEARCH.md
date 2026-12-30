# Research — Tauri v2 best practices for this app, with decisions

Researched Dec 29, 2026. Each section ends in a concrete decision for
the MapleStory Classic Tracker. Sources are cited inline; the app
profile driving every decision is: one Windows user (plus friends he
shares the installer with), a 700 ms screen-reading loop that must
never jank the UI, ~1,100 image assets, lists up to 917 rows, maps
with pan/zoom and pins, and a Python theme (dark cards, orange
accent) Bruno already likes.

## 1. Frontend framework: vanilla vs Svelte vs React

Evidence:

- Svelte 5 compiles components to small vanilla JS with fine-grained
  reactivity and no virtual DOM; independent comparisons put its
  bundle at ~28 kB runtime vs ~142 kB for React+ReactDOM on a 10k
  component app, with ~42% faster first paint and ~37% lower memory
  at 10,000 DOM nodes
  (https://www.johal.in/performance-test-react-20-vs-svelte-desktop-app).
- Real Tauri projects standardise on "Svelte 5 (not SvelteKit) +
  TypeScript + Vite" for desktop SPAs: no SSR/routing layer is
  needed inside a webview, and the compiled output keeps the bundle
  in the 5–10 KB gzip range for the framework itself
  (https://git.jdneer.com/jd/meshberth/src/branch/main/doc/TECH-STACK.md).
- Vanilla JS is fastest in micro-benchmarks but "impossible to
  scale" in developer effort as UI complexity grows
  (https://www.reucodec.com/blog/data-driven-framework-selection-guide).
  The prototype's vanilla frontend is already showing this: 276
  lines of hand-rolled DOM for a fraction of the guide, with the
  tab structure already stale vs Python v0.9.23.

**Decision: Svelte 5 + TypeScript + Vite, plain SPA (no SvelteKit).**
The guide is component-shaped (cards, chips, tiles, accordions,
maps), state is reactive (session numbers tick every 700 ms), and
Svelte's compiled reactivity updates only the text nodes that
changed — exactly the per-tick cost profile this app needs. React's
ecosystem buys nothing here (no component library is used; all
visuals are custom). Migration cost is bounded: the prototype
frontend is small, and `frontend/core.js` logic ports to a TS
module unchanged in behaviour (tracker-core in Rust stays the
authority for maths).

## 2. Virtualized lists

Evidence:

- The standard model is viewport + full-height spacer + rendered
  slice positioned by transform; DOM cost becomes a function of the
  viewport, not the data. Rule of thumb: virtualize anything past a
  few hundred rows (https://completefrontend.com/system-design/learn/virtualization).
- Overscan of ~5 rows each side absorbs fast-scroll lag without
  meaningful extra DOM; libraries default lower (TanStack Virtual 1,
  react-window 3) but heavy rows want more buffer
  (https://completefrontend.com/system-design/learn/virtualization,
  https://rdinkarblog.vercel.app/blog/react-list-virtualization-from-scratch-windowing-tanstack-virtual-and-css-content-visibility).
- This mirrors what Python v0.9.29 already proved: ~24 live tiles
  for 917 items made the expanded grid scroll in 0.14–0.24 s.

**Decision: hand-roll one small `VirtualGrid`/`VirtualList` Svelte
component (fixed row height per list, spacer + translateY slice,
overscan 1 row of tiles / 5 rows of table), rather than adding a
virtual library.** The lists here have fixed tile/row heights by
design (Python fixed them deliberately in v0.9.28/v0.9.29), so the
hard part of general libraries (dynamic measurement) is unnecessary;
a ~100-line component with the same contract as the Python engine
(visible + buffer, recycled nodes, scroll-to-index) keeps the
dependency surface at zero. Apply it to: expanded Item/Monster
grids, dropper table, drops grids, quest cards, skills rows —
the same set Python virtualized.

## 3. Maps: pan/zoom + pins

Evidence:

- For hundreds (not thousands) of DOM nodes, DOM rendering holds
  60 fps if — and only if — gestures never trigger layout or
  framework re-render: keep the view transform in a ref, write
  `translate3d(...) scale(...)` directly to the container style in a
  requestAnimationFrame loop, and let the framework own only what
  exists, never where it is
  (https://www.arthis.land/guides/pan-zoom-600-dom-nodes).
- Canvas/WebGL wins at thousands of drawn objects but costs
  hit-testing, text crispness, and accessibility, all of which must
  be rebuilt by hand
  (https://www.hilla.ai/blog/building-the-spatial-canvas,
  https://upskill.trilochanprasad.com/fe-scale/06-canvas-2d-engineering/).
- Our maps are ONE raster image plus at most ~121 pins — far below
  the canvas threshold. The Python app's hard-won rule also applies
  verbatim: pin and image must derive from a single transform
  (v0.9.20 drift bug).

**Decision: keep DOM maps.** One transformed layer (the image)
with pins as absolutely positioned children at % coordinates —
the prototype's `MapView` already does this correctly. Pan/zoom
state lives outside Svelte reactivity (a plain object + rAF writer);
zoom is cursor-anchored, 0.5x–4x for quest maps, and settle
re-renders nothing but the transform. No canvas rewrite.

## 4. State management

Evidence/options: Svelte 5 runes ($state/$derived) cover component
and module state without a store library; Tauri adds two relevant
pieces: the official `@tauri-apps/plugin-store` for persisted
key-value state (a JSON file in the app data dir), and plain IPC
`invoke` + `listen` for backend state. The session engine already
lives in Rust behind IPC events (`shadow-reading` pattern).

**Decision:**

- **Session state lives in Rust** (tracker-core + worker thread),
  pushed to the frontend as throttled events (max 4/s UI snapshots,
  even though reading polls at 700 ms and can burst). The frontend
  never computes rates itself — one maths implementation, in Rust,
  mirroring how Python's single app owned it.
- **UI state** (tab, build selection, filters, expand state) lives
  in Svelte runes module stores — no extra library.
- **Persistent config** mirrors Python's config keys 1:1 in a JSON
  file written by Rust (same defaults/repair rules), NOT
  localStorage and NOT plugin-store: Python's config is a file
  Bruno can inspect beside the exe, migration is a file copy +
  key check, and quest check-offs move into the same file.
  (plugin-store would also work; a hand-owned file keeps the
  migration story identical to Python's `data/` folder.)

## 5. Updates: tauri-plugin-updater + GitHub Releases

Evidence:

- The official updater plugin verifies an Ed25519 (minisign)
  signature on every artifact; this is mandatory and cannot be
  disabled. The private key is generated once (`tauri signer
  generate`); losing it means installed apps can never update
  again. The public key goes in `tauri.conf.json`
  (https://skillmd.com/skills/stuffbucket/tauri-updater,
  https://github.com/s-stude/claude-code-tauri-v2-skills/blob/HEAD/skills/tauridoc-updater/SKILL.md).
- GitHub Releases is the conventional zero-infra endpoint:
  `https://github.com/<owner>/<repo>/releases/latest/download/latest.json`
  permanently redirects to the newest release's manifest; the
  manifest carries per-platform `url` + `signature` (the contents
  of the `.sig` file emitted when `bundle.createUpdaterArtifacts`
  is true). Version comparison is strict semver — the Tauri app
  must use clean semver (e.g. 1.0.0), not Python's 0.9.x scheme
  mixed into the same channel
  (https://raw.githubusercontent.com/stuffbucket/skills/7aaf34d91106361b95ed2a629114b1cf2d42252a/plugins/stuffbucket/skills/tauri-updater-github-releases/SKILL.md).
- On Windows the updater swaps the NSIS-installed app; Tauri's
  signature is separate from Authenticode, so SmartScreen still
  appears for unsigned builds — same situation as the Python exe
  today, no worse.
- Wiring has six required pieces (Rust dep, plugin registration,
  config, capability permission, frontend check, signed build);
  missing one fails silently
  (https://github.com/osamarehman/ai-sales-coach/blob/HEAD/.claude/skills/tauri-desktop-auto-update/SKILL.md).

**Decision: adopt tauri-plugin-updater on the SAME releases repo**
(`linkey101/maplestory-classic-tracker-releases`), separate asset
names and its own `latest.json`, starting at version **1.0.0** for
the Tauri line. Python's `update-manifest.json` channel keeps
working untouched until cutover; the two manifests coexist because
filenames differ. **[Superseded Dec 30, 2026: Bruno split the
repos — the Tauri line got its own source repo
(`linkey101/maplestory-classic-tracker-tauri`) and releases repo
(`linkey101/maplestory-classic-tracker-tauri-releases`) — and
then merged them back into the single public source repo, which
now also carries the releases; see RELEASES.md. Everything else
in this decision stands.]** Signing key: generated once on the build
machine, private key stored in Bruno's Secure Vault (never in the
repo, never in chat), public key in `tauri.conf.json`. Update UX
copies Python's: check on launch + every 6 h, banner/dot, nothing
downloads until clicked — implemented over the plugin's
`check()`/`downloadAndInstall()` with our own prompt timing (never
mid-session prompt; offer on Start screen / between sessions).

## 6. Bundling Tesseract and resources

Current state (already designed in RUNTIME-INSTALLER.md and
`tauri.conf.json`): NSIS currentUser install, WebView2
embedBootstrapper silent, Tesseract + eng.traineddata bundled as
resources beside the exe, `RUSTFLAGS=-C target-feature=+crt-static`
so no VC++ runtime, first-run `runtime_check` self-check.

**Decision: keep that design, with two changes.**

1. Guide assets (1,124 files) ship as resources too, but the data
   JSON (guide-data/monsters) should be fetched through Rust
   `load_data` (already the pattern) rather than webview-relative
   paths, so asset URLs never depend on the webview origin.
2. Resource size discipline: measure the NSIS payload in Phase 2;
   if assets push the installer past ~60 MB, pack guide assets
   into a single zip resource and extract on first run (Tauri
   resources support this pattern; decide on measured size, not
   speculation).

## 7. Performance: startup, memory, frame budget

Evidence:

- Tauri's shell cost is small because it uses the OS webview:
  typical Tauri apps idle at 30–50 MB and start in ~500 ms where
  Electron equivalents take 150–250 MB and 2–3 s
  (https://git.jdneer.com/jd/meshberth/src/branch/main/doc/TECH-STACK.md).
  Our real costs will be WebView2 (shared OS component), the
  700 ms capture+read loop in Rust, and image assets — all
  measurable on BrunoPC.
- The Python app's known pain (Tk canvas redraws, GIL stalls from
  OCR on the UI path) is structurally absent: capture/OCR runs on
  a Rust worker thread and the UI only receives snapshots.
- Budget enforcement practice worth copying: track a baseline file
  and fail the build on regression (FiberPath tracks bundle
  baseline with a +15% regression limit in CI
  (https://fiberpath.org/fiberpath/gui/guides/performance/)).

**Decision: budgets (measured on BrunoPC, recorded per phase in
PLAN.md): cold start to interactive ≤ 1.5 s (Python splash alone
is ~3 s), idle memory ≤ 150 MB with guide open, expanded-grid
scroll with no dropped-frame streaks (rAF frame time p95 ≤ 16.7 ms
during a scripted fling), reader loop CPU ≤ 5% of one core while
tracking.** A `bench/` harness (extending the existing one)
records these each phase; a phase does not pass on features alone.

## 8. UI quality: tokens, animation, text

**Decisions:**

- **Design tokens first.** Extract the Python theme into CSS
  custom properties before building components: background/card/
  edge colours, orange accent, green/red rim colours, radius,
  spacing scale, and the single body font size rule (v0.9.27:
  everything at the standard body size, scaled with window size
  via a root `font-size` driven by the same proportions Python
  used). One tokens file (`tokens.css`) is the single source;
  components never hard-code colours.
- **60 fps animation via compositor-only properties.** Guide
  slide, tab transitions, accordion expand, quest completion and
  toast dismissal animate `transform`/`opacity` only, driven by
  CSS transitions/rAF — the webview equivalent of Python's
  finalize-before-reveal rule (v0.9.22) is: lay out the incoming
  tab fully (it is already in the DOM), then transition; never
  animate while content is still mounting.
- **Icons:** port the Python vector icon set as inline SVGs (same
  glyphs: gear, wand, shield, scroll, target, search, hammer,
  chart, chevrons, play/pause, check) at one size — do not switch
  to an icon font or emoji.
- **Scrollbars:** thin styled webview scrollbars matching the
  Python pill look (`::-webkit-scrollbar` in WebView2), framed
  viewports with the same rounded border treatment (v0.9.28).
- **Reduced motion:** respect `prefers-reduced-motion` for the
  slide/splash animations (new capability the webview gives free;
  Python could not easily do this).

## Summary of decisions

| Topic | Decision |
|---|---|
| Framework | Svelte 5 + TypeScript + Vite, plain SPA |
| Virtualization | Hand-rolled fixed-height VirtualGrid/List, overscan ~1 tile row / 5 rows |
| Maps | DOM single-transform layer, pins as % children, rAF transform writer |
| State | Session in Rust over IPC snapshots; UI in Svelte runes; config as hand-owned JSON file |
| Updater | tauri-plugin-updater, same releases repo, own `latest.json`, Tauri line starts at 1.0.0, key in Secure Vault |
| Bundling | Keep NSIS/WebView2/Tesseract design; data via Rust IPC; measure before zip-packing assets |
| Performance | Written budgets per phase, bench harness gates phases |
| UI | tokens.css from the Python theme, transform/opacity-only animation, SVG port of the vector icons |
