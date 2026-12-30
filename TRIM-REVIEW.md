# Trim review — Python v0.9.31 features, for the Tauri transition

Compiled Dec 29, 2026 from `PARITY.md` (66 line items) and the Python
app source (`app/MapleStoryClassicAutoTracker.py`, VERSION 0.9.31).
Purpose: decide what the Tauri build should carry, lean, or leave
behind, so Phase 2–7 scope is the concept Bruno actually uses, not a
line-by-line clone. **No code was changed for this review.**

**Decision (Dec 29, 2026): Bruno approved ALL 10 trims on the
shortlist below, plus the supporting small trims (manual Save
session, Tesseract path field, game UI size mode, shadow-test
toggle, Capture mesos as a menu item, View capture as a standing
panel).** The trims are applied in PARITY.md (items marked
TRIMMED, out of Tauri scope) and PLAN.md (phase scopes and exit
criteria updated). All trims are Tauri-only; Python v0.9.31 is
untouched.

Classification key:

- **KEEP** — core to the concept (screen-reading tracker + Classic
  guide), recently requested by Bruno, or load-bearing for accuracy.
- **TRIM CANDIDATE** — rarely useful, redundant, duplicated elsewhere,
  or superseded. Reason and evidence given per item.
- **MERGE/SIMPLIFY** — the function is worth keeping, the current form
  is heavier than it needs to be, especially in a webview where the
  Tk-era workarounds that created the weight no longer apply.

Standing evidence used throughout:

- Bruno has already trimmed this app four times when shown the
  weight: Guide Sources UI removed (v0.9.6), Settings cut down to
  Tracking/Goal/Potions/App with the rest demoted to a collapsed
  Advanced block (v0.9.22), Training and Avoid boxes removed from
  Build (v0.9.25), YOU ARE HERE labels removed (v0.9.25). The pattern
  is consistent: if a feature lives in Advanced or needs a paragraph
  to justify, it is already on probation.
- Bruno's stated UI rule (Dec 28–29): simple, straightforward,
  minimal text unless required, uniform sizing.
- Several features below ship **defaulted off or empty** in the
  current config code, which is the app's own admission that they are
  not part of the everyday loop: goal tracker defaults to Off,
  potion-in-net defaults to False with potion price defaulting to 0,
  hotkeys / compact shape / shadow-test reader / Tesseract path all
  sit in the collapsed Advanced block.
- Bruno's actual loop, from the build history: Start, watch
  EXP/mesos/kills rates and drops, check the guide (Skills/Build/
  Quests/Finder), expand a Finder grid, done. Everything that does
  not feed that loop has to argue for its seat.

Scope note: every TRIM recommendation below is **Tauri-only** unless
stated. Python v0.9.31 stays exactly as it is; it is the fallback
until cutover, and spending Python work removing features from an app
that will be frozen at cutover buys nothing. After cutover the
question is moot.

---

## 1. Screen reading (core engine)

| # | Item | Call | Notes |
|---|---|---|---|
| 1.1 | PrintWindow capture + BitBlt fallback | KEEP | The engine. v0.9.19 fix ended the occlusion failures. |
| 1.2 | Render-and-compare glyph reader | KEEP | Core accuracy; the whole reason the tracker is trustworthy. |
| 1.3 | Reading gate (percent/level agreement, vetoes, gain caps) | KEEP | Prevents the Dec 27 false-level incidents (224k EXP / Lv88). Non-negotiable. |
| 1.4 | Digit template auto-learn (engine) | KEEP | Silent accuracy: seed digits 1,2,3,5,8,9, the rest learned from validated reads. No UI cost. |
| 1.4b | Setup "Learn digits" manual teaching UI | **TRIM CANDIDATE** | See detailed entry below. |
| 1.5 | OCR fallback (Tesseract) for EXP/level strip | KEEP | Fallback path when glyph reading has no template yet; cheap in Rust via bundled Tesseract. |
| 1.6 | Pickup feed reading (fuzzy match, dedupe, outlier confirmation) | KEEP | Dedupe/outlier logic is what fixed the Dec 26 meso overcount (replay hand-count 195, exact). |
| 1.7 | Inventory meso reading + reconciliation | KEEP | See detailed entry below. This one earns its seat. |
| 1.8 | Auto scan discovery + checklist UI | KEEP | Bruno's onboarding path since v0.9.16; the alternative is hand-drawing four regions. Checklist is one screen, shown once per setup. |
| 1.9 | Manual calibration regions | MERGE/SIMPLIFY | Keep as an Advanced fallback inside Setup only. Auto scan is the primary path; manual region drawing should not be a peer feature, just the escape hatch when discovery fails. Repair-on-load logic carries over silently. |
| 1.10 | Party size detection | **TRIM CANDIDATE** | See detailed entry below. |
| 1.11 | Poll loop, idle pause, frame-hash skip | KEEP | Performance core; idle pause and hash skip are why the reader can run beside the game at ≤5% of one core. |
| 1.12 | Shadow agreement scoring + promotion gate | KEEP | The cutover safety mechanism (≥98% over ≥200 looks). Retire it only after cutover, not before. |
| 1.13 | Live promotion (Start/Pause drives session) | KEEP | The point of the app. |
| 1.14 | Level-up detection, poison guard, death/resync handling | KEEP | Accuracy. The guard exists because of real poisoned reads in Dec 27 testing. |
| 1.15 | View capture / debug crops | MERGE/SIMPLIFY | Keep the capability, lose the panel. Every reader diagnosis so far (EXP clipping, status-strip meso) was solved from saved crops, so the function is proven; in Tauri it becomes one "Save debug snapshot" button in Setup that writes crops + last readings to `logs/`, not a standing screen. |

## 2. Session and tracker column

| # | Item | Call | Notes |
|---|---|---|---|
| 2.1 | Start/Pause, Reset session | KEEP | Bruno asked for Start/Pause-only wording (v0.9.5). |
| 2.2 | Current EXP card + current mesos | KEEP | The two numbers the tracker exists to show (v0.9.14). |
| 2.3 | Rates: kills/EXP/mesos per hr, rolling 5/15 min | KEEP | Core. The net/hr-after-potions variant is separable — see 2.9. |
| 2.4a | TO LEVEL ETA | KEEP | One number, derived from the rolling rate, no input needed. |
| 2.4b | Goal tracker (type + target + goal bar) | **TRIM CANDIDATE** | See detailed entry below. |
| 2.5 | Drops card (counts, NPC value, green recent-gain ticks) | KEEP | Bruno watches drops live; the dimming +value ticks were his v0.4.9-era request and are the at-a-glance feed. |
| 2.6a | Session chart (top of tracker column) | MERGE/SIMPLIFY | See detailed entry below. |
| 2.6b | Best spots card (bottom of tracker column) | **MERGE/SIMPLIFY (fold into Finder Training)** | See detailed entry below. |
| 2.7a | Sessions auto-save (5 min + on close) to CSV | KEEP | Silent, and it is the data source for Training "yours" figures and any spot ranking. |
| 2.7b | Manual "Save session" (menu item) | **TRIM CANDIDATE** | Redundant with 2.7a: autosave already writes every 5 minutes and on close. A manual save button made sense before autosave existed; now it saves the same file the app just saved. Losing it costs nothing measurable. |
| 2.8a | Level pill syncing everywhere instantly | KEEP | v0.9.18 fix; a stale level anywhere was a real bug Bruno reported. |
| 2.8b | Level-up banner + optional beep | KEEP | Small, joyful, and the beep is the one sound Bruno has explicitly kept (optional, off-switchable). |
| 2.8c | Level-up summary card (modal, "Nice" button) | **TRIM CANDIDATE** | See detailed entry below. |
| 2.9 | Potion burn estimate + potion cost tracking | **TRIM CANDIDATE** | See detailed entry below. Strongest candidate in this review. |
| 2.10a | Always-on-top toggle (off by default) | KEEP | One toggle, real overlay use beside the game on the 49-inch ultrawide. |
| 2.10b | Compact mode + compact shapes (Square and slimmer variants) | **TRIM CANDIDATE** | See detailed entry below. |
| 2.11 | Hotkeys Ctrl+Shift+1..4 | **TRIM CANDIDATE** | See detailed entry below. |
| 2.12 | Header: name, class, current map, LV pill | KEEP | Identity + context in one row; the exact `<Region> : <Map>` name was Bruno's own formatting rule. |

## 3. Guide — shared shell

| # | Item | Call | Notes |
|---|---|---|---|
| 3.1 | Guide slide-in, geometry anchoring, prewarm, settle passes | MERGE/SIMPLIFY | The behaviour (guide opens instantly, no drift, no repaint tearing) is KEEP; the machinery is Tk-specific. A webview does not need prewarm-behind-splash or the v0.9.28 settle passes. Build the slide with a CSS transform, prove no tearing in the Phase 2 bench, and delete the whole category of workaround. |
| 3.2 | Tabs exactly Skills / Build / Quests / Finder | KEEP | Bruno's v0.9.23 structure. The prototype's stale six tabs are a parity bug, not a trim question. |
| 3.3 | Class + Build dropdowns, 25 builds, persists | KEEP | Core guide navigation. |
| 3.4 | Vector icon set on all buttons/tabs | KEEP | Bruno asked for logical icons app-wide in v0.9.22 (gear for Settings etc.). In Tauri they are inline SVG, cheaper than the Tk canvas renderer. |
| 3.5 | Pill scrollbars, framed viewports, scroll-anywhere, clamp | KEEP | Bruno's repeated, specific asks (v0.9.22, v0.9.28, v0.9.29). CSS does this natively; keep the look, drop the Tk effort. |
| 3.6 | Font scaling with window size | MERGE/SIMPLIFY | Keep responsive sizing, drop the Python implementation's complexity: the single `_button_req_size` rule and per-scale redraw bookkeeping exist because Tk clips text. CSS with a small set of size steps (or one fluid root size) gives the same result; do not port the per-widget sizing machinery. |
| 3.7 | Minimal text rule, no Guide Sources UI | KEEP | Already trimmed once (v0.9.6); the rule itself is the trim. |
| 3.8 | Splash screen (~3 s, full-window, click to skip) | MERGE/SIMPLIFY | See detailed entry below. |

## 4. Guide — Skills tab

| # | Item | Call | Notes |
|---|---|---|---|
| 4.1 | Skill order rows, icons, pips/points meter, current-band colouring | KEEP | The tab's whole content; Bruno follows build order while levelling. |
| 4.2 | SP totals validation (data) | KEEP | Data correctness, invisible when right. |

## 5. Guide — Build tab

| # | Item | Call | Notes |
|---|---|---|---|
| 5.1 | Info grid: Pros/Cons, Stats, Gear (Training/Avoid already not rendered) | KEEP | Current form is itself the result of Bruno's v0.9.25 trim. Do not re-litigate; port as-is. |
| 5.2 | Stats visual (proportion bar, both values labelled, milestone timeline) | KEEP | Bruno iterated on this three times in one evening (v0.9.25–v0.9.28: centre it, fill the width, label the secondary stat). Recently and specifically requested. |
| 5.3 | Gear visual (weapon progression icon row) | KEEP | Same evening, same reasoning as 5.2. |
| 5.4 | Gear section: equip-level dropdown, 3×3 slot grid, tap-a-slot detail with sources | KEEP | Core build planning; source tags (SHOP/DROP/QUEST/CRAFT, disputed labelled) are the data-quality rule Bruno set. |
| 5.5 | Earrings and capes per class/build | KEEP | Data completeness Bruno asked for in v0.8.0. |

## 6. Guide — Quests tab

| # | Item | Call | Notes |
|---|---|---|---|
| 6.1 | 48 quests, Recommended/Upcoming/Missed/Done sections | KEEP | The tab's structure; Bruno uses Recommended now as his to-do list. |
| 6.2 | Labelled two-column cards, uniform full width | KEEP | Bruno's v0.9.21 ask, fixed again v0.9.30. |
| 6.3a | Quest check-off + Done persistence | KEEP | See detailed entry below. This is state Bruno would lose work over. |
| 6.3b | Completion animation into Done | MERGE/SIMPLIFY | Keep a short CSS fade/collapse (the v0.8.6 animation exists so text never vanishes mid-complete, a real bug once). Do not port the Tk frame-by-frame machinery; a 200 ms CSS transition is the whole feature in a webview. |
| 6.4 | Town map with NPC pin from one transform | KEEP | v0.9.20 pin-drift fix; the one-transform rule is the lesson, DOM pins-in-layer already satisfy it. |
| 6.5 | Map pan/zoom 0.5x–4x, cursor-anchored, Reset | KEEP | Bruno's v0.9.19 ask. |
| 6.6 | Map viewport height = half width-driven height | KEEP | Bruno's v0.9.31 ask, one line of layout. |
| 6.7 | Location maps for 8 off-town givers with pins | KEEP | Bruno's v0.9.24 ask, screenshot-driven. |
| 6.8 | No-minimap interiors: town map + route text, never fake | KEEP | Data-honesty rule, costs nothing. |
| 6.9 | Route labels for 16 off-map givers | KEEP | The text Bruno actually follows to reach Winston and friends. |

## 7. Guide — Finder tab

| # | Item | Call | Notes |
|---|---|---|---|
| 7.1 | Mode toggle Monster \| Item \| Training | KEEP | Bruno's v0.9.23 merge. |
| 7.2 | Monster Finder (fuzzy search, map above drops, entrance pins) | KEEP | Core lookup. |
| 7.3 | Monster filter chips (All/Bosses/Lv bands) | KEEP | Bruno's v0.9.28 ask, days old. |
| 7.4 | Drops accordion by category, name+photo only | KEEP | Bruno's v0.9.15/v0.9.28 form; the accordion is what makes 1,402 drops browsable. |
| 7.5 | Item Finder (917 items, pot aliases, dropper table, +N spots) | KEEP | Core lookup, Bruno's v0.8.7 ask. |
| 7.6 | Item category chips + class sub-chips | KEEP | See detailed entry below. Both layers were Bruno's explicit asks on Dec 29 (v0.9.25, v0.9.29). |
| 7.7 | Expand grids for Items and Monsters (4 columns, own scroll) | KEEP | Bruno's v0.9.26/v0.9.28 asks. |
| 7.8 | Virtualized scrolling | KEEP | The v0.9.29 lag fix; in Tauri it is also the performance headline. |
| 7.9 | Expand grows window +45%, collapse restores geometry | KEEP | Bruno's v0.9.29 ask, same day as the lag complaint it accompanies. |
| 7.10 | No selected-item / band title headers | KEEP | Absence is the feature (Bruno, v0.9.28). Costs nothing to keep absent. |
| 7.11 | Training mode (level rims, monster table, map + pulse, hidden-spot routes) | KEEP | Where Bruno picks where to grind; rims and routes were his asks. |
| 7.12 | Training EXP/hr: "yours" from sessions, else labelled est. | KEEP | The honest-labelling rule in action; also the natural new home for Best spots data (see 2.6b). |
| 7.13 | Hidden-spot explanations, entrance pins, exact map names | KEEP | Bruno's Dec 27 rule; without the explanation the spot is unfindable. |

## 8. Settings / Setup / menus

| # | Item | Call | Notes |
|---|---|---|---|
| 8.1a | Settings: Tracking toggles, Goal group, Potions group, App group | MERGE/SIMPLIFY | Follows from 2.4b and 2.9: if goal and potions are trimmed, Settings loses two of its four groups and becomes one short screen (Tracking + App). That is the v0.9.22 trim taken to its conclusion. |
| 8.1b | Settings Advanced: idle pause, poll interval | KEEP (in Advanced) | Rarely touched, genuinely useful when the game or PC changes; two fields is cheap. |
| 8.1c | Settings Advanced: Tesseract path | **TRIM CANDIDATE** | Tauri bundles Tesseract beside the exe (RUNTIME-INSTALLER design); a path override for a bundled binary is a Python-era survival feature. The runtime self-check (8.5) reporting "Tesseract missing" in plain language covers the failure case better than a path field nobody should edit. |
| 8.1d | Settings Advanced: game UI size mode (`ui_size_mode`) | **TRIM CANDIDATE** | Legacy of pre-Auto-scan calibration eras. Anchor search (v0.9.19) finds regions at any UI size; no recent build has touched this setting. If a size problem ever appears, Auto scan re-run is the fix Bruno already knows. |
| 8.1e | Settings Advanced: shadow-test reader toggle | **TRIM CANDIDATE** | A development instrument, not a user feature. Shadow mode is the prototype's Phase 5 gate; once promoted, the toggle's only audience is Jarvis debugging. Keep an internal config flag if needed, remove the checkbox. |
| 8.1f | Settings Advanced: compact shape, hotkeys toggles | **TRIM CANDIDATE** | Settings surface for 2.10b and 2.11; they go with their features. |
| 8.2a | Setup: Auto scan + checklist | KEEP | See 1.8. |
| 8.2b | Setup: Test OCR | MERGE/SIMPLIFY | Fold into the debug snapshot (1.15): one button that captures, reads, and shows the result inline in Setup. Same diagnostic value, one less standing tool. |
| 8.3 | Hamburger menu (Settings, Setup, Save session, Capture mesos, Reset, Check for updates) | MERGE/SIMPLIFY | Keep the menu, shorten it: Save session goes with 2.7b; "Capture mesos" (a manual one-shot inventory read) folds into Setup next to Test OCR as a diagnostic, since automatic meso reading made it a debugging tool, not a tracking action. Result: Settings, Setup, Reset session, Check for updates. |
| 8.4 | Config persistence in `data/` beside the exe, with defaults + repair | KEEP | The migration story depends on it (Python keys mirrored). Repair-on-load has silently saved Bruno's config at least once (v0.9.19 bad regions). |
| 8.5 | First-run runtime self-check | KEEP | Plain-language failure beats a silent dead app, especially for friends installing it. |

## 9. Updates and distribution

| # | Item | Call | Notes |
|---|---|---|---|
| 9.1 | Updater (tauri-plugin-updater, signed, same releases repo) | KEEP | Decided in RESEARCH.md; the Python .update dance is the clunk Bruno asked to escape. |
| 9.2a | Update check on launch + manual Check for updates | KEEP | The two moments Bruno actually acts on. |
| 9.2b | 6-hourly background check, gear dot, Windows balloon | **TRIM CANDIDATE** | See detailed entry below. |
| 9.3 | Shareable NSIS installer for friends | KEEP | Bruno's Dec 28 ask; friends are a real audience, which is also why trims below are judged for them too. |
| 9.4 | Single-file exe | KEEP (as decided: NSIS instead) | Already a settled simplification in PLAN.md; not re-opened here. |

## 10. Data

| # | Item | Call | Notes |
|---|---|---|---|
| 10.1 | monsters.json (72 monsters, 1,402 drops) | KEEP | Source of truth, Classic databases only. |
| 10.2 | guide-data.json (25 builds, 48 quests) | KEEP | Same. |
| 10.3 | Guide assets (1,124 files) | KEEP | Every icon real, no placeholders: Bruno's rule since Pure Water (v0.9.20). |
| 10.4 | Item index (917 items, derived) | KEEP | Derivation ports once; the index itself is Item Finder's backbone. |
| 10.5 | EXP table + digit seed templates | KEEP | Engine data. |
| 10.6 | User data migration (config, sessions CSV, templates, quest checks) | KEEP | Cutover requirement in PLAN.md; losing Bruno's quest check-offs or learned templates on migration would be a real, felt loss. |

---

## Detailed entries for the named candidates

### Potion cost tracking (2.9) — TRIM, highest confidence

What it is: an estimate stack. The user types MP per cast,
casts per kill, potion MP and potion price; the app multiplies
estimates together to produce potions/hr and a cost/hr, and can
subtract it from mesos/hr to give net/hr.

Why it is a candidate: it is the only tracker feature that needs
four hand-typed numbers before it says anything, and what it says
is an estimate of an estimate (casts/kill is itself guessed from
kills, which are derived from EXP). It ships off: `potion_in_net`
defaults to False and potion price defaults to 0, so the headline
net/hr Bruno sees today already excludes it. No build in the
v0.9.x line touched it at Bruno's request; it is a v0.5.0 survivor.

What is lost: a theoretical "true profit per hour" figure. Bruno's
real cost signal, his meso total going up or down, is already on
screen and needs no inputs.

Who misses it: nobody identified. Bruno has never asked for a
potion figure in the recorded history; a friend receiving the
installer would face four unexplained fields in Settings.

Scope: Tauri-only. Also delete the Potions group from Tauri
Settings (8.1a). Python keeps it, untouched, until cutover.

### Goal tracker (2.4b) — TRIM, high confidence

What it is: pick a goal type (Level / Mesos gained / Mesos total),
type a target, get a progress bar in the tracker column.

Why it is a candidate: it defaults to Off, it duplicates TO LEVEL
ETA (2.4a) for the only goal Bruno has ever visibly had, which is
the next level, and a typed mesos target is a number he would set
once and never revisit. It also carries a Settings group (Goal) all
to itself. Two features answering "how long until X" is one too
many when one of them needs zero input.

What is lost: a progress bar toward an arbitrary typed target.

Who misses it: a hypothetical friend who likes savings-goal bars.
Bruno's levelling goal is fully covered by TO LEVEL.

Scope: Tauri-only, including its Settings group.

### Hotkeys Ctrl+Shift+1..4 (2.11) — TRIM, high confidence

What it is: a global Windows keyboard hook (via `v2_logic.
GlobalHotkeys`) for toggle tracking / compact / guide / reset,
with a Settings toggle, defaulted on.

Why it is a candidate: it is the only feature that reaches outside
the app's window, it exists to serve compact mode (itself a
candidate, 2.10b) and guide toggling, and Start/Pause is one click
on a button Bruno keeps on screen anyway. Global hooks are also
the feature most likely to collide with the game or Discord on a
friend's PC, and the hardest to explain in a failure report. It
sits in Advanced, defaulted on but, on the recorded evidence,
never mentioned by Bruno once.

What is lost: keyboard control of the tracker while the game has
focus. The app window is beside the game on an ultrawide; the
mouse trip is short.

Who misses it: power users in the abstract. Not Bruno, on any
evidence available.

Scope: Tauri-only. Removing it also removes a whole Rust-side
global-hook dependency and its permission surface.

### Compact mode + shapes (2.10b) — TRIM, high confidence

What it is: a second, miniature layout of the tracker (320×440
design space, its own start button, drops one-liner, expand
button) plus a shape picker (Square and slimmer variants) in
Advanced, with its own font-scaling branch.

Why it is a candidate: it is a second UI to design, build, and
regression-test for every tracker-column change, forever, in both
apps' histories it has repeatedly complicated layout work (it has
its own branches in `panel_widths`, `font_scale_for`, and the
compact round-trip test). Bruno plays on a 49-inch ultrawide with
the full tracker beside the game; the space pressure compact mode
answers does not exist on his desk. No message in the recorded
history shows Bruno using or asking about compact mode.

What is lost: a mini overlay form for small screens.

Who misses it: potentially a friend on a single small monitor.
That is a real but speculative audience, and the honest answer is
that a simple always-on-top full window serves them almost as
well. If a friend actually asks, a Tauri mini-mode is a small,
clean addition later; building it speculatively now costs every
Phase 6 layout decision.

Scope: Tauri-only, including the shape picker and its hotkey.

### Level-up summary card (2.8c) — TRIM, medium-high confidence

What it is: on level-up, a modal card over the tracker column
(Lv, time, kills, EXP, mesos picked, drops, NPC value) with a
"Nice" button Bruno must click to dismiss, on top of the green
LEVEL UP banner and optional beep (2.8b, KEEP).

Why it is a candidate: two celebrations for one event is one too
many, and the modal is the only tracker element that demands a
click mid-grind. Everything on the card is a session total that
is already on screen or in the saved CSV. The banner says the
thing Bruno cares about (you levelled) in the form he kept asking
to simplify everything else into.

What is lost: a tidy at-level-up snapshot. If missed, the same
lines can appear as a non-modal line in the session area or in the
level-up entry of the CSV, at a fraction of the build cost.

Who misses it: Bruno, mildly, if he enjoys the card; this is the
one candidate where the honest answer is "ask him", which is why
it sits below the top three despite the duplication argument.

Scope: Tauri-only. Banner + beep carry over unchanged.

### Learn digits UI (1.4b) — TRIM the UI, KEEP the engine, medium-high confidence

What it is: a Setup screen where the user shows the app a frame
with known EXP text to teach it digit glyphs by hand.

Why it is a candidate: it was built for the era before Auto scan
and auto-learn matured. Today digits 0, 4, 6, 7 are learned
automatically from validated reads (1.4), Auto scan seeds the
regions, and the OCR fallback (1.5) covers the gap before templates
exist. The manual teacher is the third line of defence for a
problem the first two now solve, and it is the most technical
screen in the app: a friend hitting it has already had a bad day.

What is lost: a manual recovery path if auto-learn and OCR both
fail on an unusual game font or resolution. Mitigation: the debug
snapshot (1.15) gives Jarvis the crops to diagnose with, which is
how the real failures were actually solved.

Who misses it: Jarvis, during debugging, slightly. Not Bruno.

Scope: Tauri-only UI trim. Auto-learn engine is KEEP (1.4).

### Party size detection (1.10) — TRIM, medium confidence

What it is: Auto scan looks for party bars (shape only) and the
header shows "Party N". Nothing else consumes it: EXP splitting
is handled by the reading gate refusing to force matches, and no
rate is adjusted by party size anywhere in the app.

Why it is a candidate: it is detection work, an Auto scan
checklist line, and a header element, all in service of a label.
It answers a question Bruno has never needed the app to answer,
since he knows whether he is in a party.

What is lost: the "Party N" header text and one checklist tick.

Who misses it: nobody identified. If party EXP attribution ever
becomes a real feature request, detection comes back with a
purpose attached.

Scope: Tauri-only, including its Auto scan step (which also makes
Auto scan's checklist one line shorter).

### Best spots card (2.6b) — MERGE into Finder Training, medium-high confidence

What it is: a card at the bottom of the tracker column ranking
Bruno's saved sessions by EXP/hr per monster+map, fed by
`sessions-auto.csv`.

Why merge rather than keep or cut: the data is genuinely useful,
but it is duplicated. Training mode (7.12) already reads the same
sessions to label EXP/hr "yours", and Training is where Bruno is
when he is deciding where to grind, which is the only moment a
spot ranking matters. In the tracker column the card mostly
displays "No saved sessions" until history accumulates, and it
competes for the column Bruno keeps asking to keep simple. Bruno
asked for it in v0.9.23 as part of moving Stats to the main
screen, which is why this is a merge and not a cut: the ranking
survives, in the place it is used.

What is lost: at-a-glance rankings while tracking. Nothing else;
the CSV and the ranking function carry over.

Who misses it: Bruno, if he glances at it mid-session more than
the history shows. Moving it is reversible in a later phase if
he asks.

Scope: Tauri-only. Session chart stays in the column (2.6a).

### Session chart (2.6a) — MERGE/SIMPLIFY, keep in place

What it is: a two-series line chart (EXP/hr, mesos/hr over the
session) at the top of the tracker column, Bruno's v0.9.23 ask
when Stats moved to the main screen.

Why not trim: he asked for it three days ago, by name, as part of
a layout he then iterated on. Why simplify: in Tk it is hand-drawn
canvas work with signature-check redraw logic; in a webview it is
one small canvas or SVG sparkline component fed by the history
samples Rust already keeps. Keep both series, keep it at the top
of the column, spend an hour instead of a day.

What is lost in the simplification: nothing visible.

Scope: Tauri-only implementation simplification.

### Splash screen (3.8) — MERGE/SIMPLIFY, medium confidence

What it is: a full-window animated splash, minimum ~3 s, maximum
5 s, click to skip, whose real job in Python is hiding the heavy
first layout (finalize-before-reveal, v0.9.22/v0.9.30 fixes exist
because of what happens without it).

Why simplify: the minimum duration is a Python-era tax. Tauri's
own budget in PLAN.md is cold start ≤1.5 s; holding a splash for
3 s to look smooth would make the faster app feel slower than the
slow one. Keep a splash only as a loading cover: show the app the
moment the UI is ready, no minimum time, keep click-to-skip and
the "Updated to vX ✓" line after an update, which is the one
splash detail Bruno has actually seen value from.

What is lost: the deliberate 3-second brand moment. Bruno asked
for longer and smoother in v0.9.2, in an app that needed the
cover; the request was about not seeing a half-built UI, and the
simplified version honours exactly that.

Scope: Tauri-only. Python keeps its splash.

### Update notifications (9.2b) — TRIM the background machinery, medium confidence

What it is: checks on launch and every 6 hours, an in-app banner,
a gear-menu dot, and a Windows tray balloon via a ctypes
Shell_NotifyIcon implementation, with Later/Dismiss snooze state.

Why it is a candidate: Bruno updates when he relaunches and is
told, or from Check for updates in the menu; both are KEEP
(9.2a). The 6-hourly poll exists for sessions that run for days,
which a beside-the-game tracker does not, and the balloon is a
hand-rolled ctypes notification stack (with its own hide/cleanup
path) duplicating the banner that already appears in-app. For
friends, tauri-plugin-updater's own check-on-launch covers the
realistic case.

What is lost: a mid-session nudge if a release ships while the
app is open for 6+ hours, and an out-of-app balloon.

Who misses it: nobody on the recorded pattern of use. Bruno's
update loop is relaunch-driven.

Scope: Tauri-only. Keep launch check + manual check + banner;
drop the timer, the dot, and the balloon.

### Quest check-off / Done (6.3a) — KEEP, explicitly not a candidate

Considered because check-off systems often go unused. Not here:
Recommended now functions as Bruno's quest to-do list, check-offs
persist across every build since v0.8.0, and the migration plan
(10.6) already treats his check-off state as data he must not
lose. The animation around it simplifies (6.3b); the feature is
core.

### Class sub-chips in Item Finder (7.6) — KEEP, explicitly not a candidate

Considered because two filter layers can be one too many. Not
here: the class layer was Bruno's own follow-up ask on Dec 29,
hours after the category chips shipped, with a specific complaint
behind it (finding gear for a class). Both layers are days old
and in active use. Revisit only if a later version's usage says
otherwise.

### Meso reconciliation (1.7) — KEEP, explicitly not a candidate

Considered because it is invisible when it works. That is the
point: it is the guard that ended the Dec 26 overcounting, where
picked-up totals could outrun the inventory figure. It costs no
UI, no input, and no screen space. Trimming invisible accuracy
work to save build effort is how the tracker becomes a number
Bruno stops trusting. The same argument covers the reading gate
(1.3) and digit auto-learn (1.4).

### Expand modes (7.7, 7.9) — KEEP, explicitly not a candidate

Considered because Expand duplicates the collapsed lists. The
history says otherwise: Bruno asked for Expand, then asked for
it on Monsters too, then asked for the window to grow with it,
then reported the lag that produced virtualization. This is one
of the most actively used Finder behaviours in the record.

---

## Shortlist for Bruno's decision (strongest first)

1. **Potion cost tracking (2.9)** — estimate stacked on estimates,
   four typed inputs, ships off with price 0, never requested.
   Trimming also removes the Potions group from Settings.
   *Confidence: highest.*
2. **Goal tracker (2.4b)** — defaults Off, duplicates TO LEVEL
   ETA, carries its own Settings group. *Confidence: high.*
3. **Hotkeys Ctrl+Shift+1..4 (2.11)** — global hook, serves
   compact/guide toggles, never mentioned by Bruno, riskiest
   feature on a friend's PC. *Confidence: high.*
4. **Compact mode + shapes (2.10b)** — a second UI to maintain
   forever, answering space pressure Bruno's ultrawide does not
   have. *Confidence: high.*
5. **Learn digits UI (1.4b)** — manual teacher superseded by
   auto-learn + Auto scan + OCR fallback; engine stays.
   *Confidence: medium-high.*
6. **Level-up summary card (2.8c)** — modal duplicate of the
   banner + beep; the one candidate Bruno may personally enjoy,
   so his call. *Confidence: medium-high.*
7. **Best spots card (2.6b) → merge into Finder Training** —
   data survives where it is used; tracker column gets simpler.
   *Confidence: medium-high.*
8. **Party size detection (1.10)** — a label with no consumer.
   *Confidence: medium.*
9. **Update background machinery (9.2b)** — drop the 6-hourly
   check, gear dot, and Windows balloon; launch + manual check
   and the banner stay. *Confidence: medium.*
10. **Splash minimum duration (3.8)** — splash becomes a pure
    loading cover with no 3 s floor, matching Tauri's speed
    budget. *Confidence: medium.*

Supporting small trims (no decision needed unless Bruno objects):
manual Save session (2.7b), Tesseract path field (8.1c), game UI
size mode (8.1d), shadow-test toggle (8.1e), Capture mesos as a
menu item (8.3, folds into Setup diagnostics), View capture as a
standing panel (1.15, becomes a debug snapshot button).

Explicitly kept after honest consideration: meso reconciliation
(1.7), quest check-off/Done (6.3a), class sub-chips (7.6), Expand
modes (7.7/7.9), session chart (2.6a, simplified), Auto scan
(1.8), digit auto-learn engine (1.4).

All trims are Tauri-only. Python v0.9.31 is unchanged either way,
and any trim Bruno rejects simply returns to the parity list for
its phase in PLAN.md.
