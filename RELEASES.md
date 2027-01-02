# Releasing the Tauri app — GitHub update system

Set up Dec 30, 2026 (Bruno: "please set up the git update system
just like the python app"). Repo layout history, all Dec 30,
2026: first a shared releases repo, then dedicated repos
(Bruno: "we should separate the repos so one is for the python
version and the other this one"), then merged back into ONE
public Tauri repo (Bruno: "Merge into one public Tauri repo"),
after being told the source, including the Phase 6 migration
fixture, would be public — he accepted that. The flow mirrors
the Python tracker's: releases live on a public repo, the app
checks on launch and on demand, offers the new version in-app,
and downloads, verifies, installs and restarts only on a click.
The difference is the mechanism underneath: where Python
verifies a SHA-256 from `update-manifest.json`, Tauri verifies
a minisign signature, which is why a signing key and a CI build
are involved.

## The merged repo (Dec 30, 2026)

The Tauri line has ONE public repo holding both the source and
the releases. The Python repos
(`linkey101/maplestory-classic-tracker` and
`linkey101/maplestory-classic-tracker-releases`) are
Python-only and this system never touches them.

| Piece | Where |
|---|---|
| Public repo (source + releases) | `linkey101/maplestory-classic-tracker-tauri` — the Tauri tree at the repo ROOT (no subfolder), releases on the same repo |
| Release workflow | `.github/workflows/tauri-release.yml` in that repo |
| App update endpoint | `https://github.com/linkey101/maplestory-classic-tracker-tauri/releases/latest/download/latest.json` (pinned in `src-tauri/tauri.conf.json`, verified by tests) |
| Signing pubkey | Embedded in `tauri.conf.json`; matches `keys/updater.key.pub` exactly (a test asserts this whenever the key file is present) |
| Signing private key | **Never in any repo, package, or chat.** Bruno holds it in secure storage; CI gets it as an Actions secret (below) |
| Publishing credential | None. The workflow publishes to its own repo with the built-in `GITHUB_TOKEN` (job `permissions: contents: write`) |
| latest.json generator | `scripts/generate-latest-json.mjs` (CLI) over `scripts/latest-json.mjs` (the same code the app-side tests exercise) |
| Manual fallback | `scripts/publish-tauri-release.mjs` — publishes a locally built, locally signed installer through the GitHub API helper, as before |

The short-lived separate releases repo
(`linkey101/maplestory-classic-tracker-tauri-releases`) is
retired: nothing points at it any more.

## How a release flows

1. Bruno (or Jarvis, on Bruno's go-ahead) bumps the version in
   all four places, together: `package.json`,
   `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml`,
   `frontend/src/version.ts`, and adds
   `release-notes/v<version>.json` with the person-facing
   notes (drafted at the bottom of this file). The Tauri line
   is strict semver from 1.0.0; the first Actions release is
   1.0.1 (1.0.0 was the BrunoPC local build, never published).
2. The version bump is pushed to the Tauri repo (Git Data API
   route, below), and a tag `tauri-v<version>` (e.g.
   `tauri-v1.0.1`) is created on that commit. Pushing the tag
   is the release trigger.
3. The workflow runs on `windows-latest` from the repo root:
   - verifies the tag version equals all four manifests (fails
     loudly on drift);
   - runs `npm test` and the tracker-core cargo tests;
   - builds with `cargo tauri build` with updater artifacts ON
     (the committed config; the `tauri.local-build.json`
     override that disables them is for local BrunoPC builds
     only and is never used here);
   - the build signs the updater artifact itself because
     `TAURI_SIGNING_PRIVATE_KEY` is in the environment,
     emitting `MapleStory Classic Tracker_<version>_x64-setup.exe`
     and its `.sig` in the NSIS bundle folder (the workflow
     fails if the `.sig` is missing);
   - generates `latest.json` from the `.sig`;
   - creates release `v<version>` on the SAME repo (built-in
     `GITHUB_TOKEN`, `contents: write`) and uploads exactly
     three assets: the installer, the `.sig`, and
     `latest.json`.
4. Installed apps pick it up: launch check (when Settings →
   Update notifications is on) or Settings / menu → Check for
   updates. The banner shows the version and release notes;
   "Download & install" downloads, the plugin verifies the
   signature against the embedded pubkey, installs passively,
   and offers "Restart now". The app's own manifest gate
   (`frontend/src/updateManifest.ts`) re-checks the plugin's
   answer against the same parse/compare logic the Python flow
   uses, and is fixture-tested against the workflow's output
   shape (`tests/fixtures/latest-actions.json`).

## Secrets (one time, on the Tauri repo)

On `linkey101/maplestory-classic-tracker-tauri`:
**Settings → Secrets and variables → Actions**, two entries —
both already set (Dec 30, 2026, via the API, the key read only
inside the setup script and sealed to GitHub, never printed):

1. `TAURI_SIGNING_PRIVATE_KEY` — the full contents of the
   updater private key file (currently
   `prototype/keys/updater.key` on the build box; it should
   live in Bruno's Secure Vault, and this secret is a copy of
   it, not a move). The key was generated with an **empty
   password**.
2. `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` — set (empty value).
   Only matters if the key is ever regenerated with a
   password.

No publishing secret exists: same-repo publishing runs on the
workflow's built-in `GITHUB_TOKEN`.

Losing the signing key (vault copy + this secret) means
installed Tauri apps can never verify an update again; a new
keypair would require a manual reinstall for every install.

## Source pushes

`scripts/plan-tauri-source-push.py` prepared the initial push
that landed this tree at the repo root (done Dec 30, 2026 —
see PLAN.md for the commit record):

- Default run is a **dry run**: it lists every repo path, size
  and blob sha that would be pushed, checks the remote tree
  for conflicts when the repo is reachable, and changes
  nothing.
- The tree lands at the repo **root**: this prototype folder's
  contents become the repo's contents, including
  `.github/workflows/tauri-release.yml`,
  `frontend/public/data` (the synced guide data the build
  bundles) and the Phase 6 migration fixture.
- Excluded, always: `keys/` and any `*.key`, `node_modules/`,
  `target/`, `dist/`, and the stress suite's generated
  `tests/.stress-dist/` output.
- `--execute` pushes new files as one squashed commit via the
  Git Data API (the connector credential cannot do an ordinary
  `git push`) and verifies every path landed with the expected
  sha. Follow-up commits (rework, version bumps) use the same
  Git Data API pattern via
  `scripts/push-tauri-followup.py`, which uploads only changed
  files on top of the remote head.

Tagging after a push: tags are created through the GitHub API
the same way (a `git/refs` create for
`refs/tags/tauri-v<version>` pointing at the version-bump
commit), or by Bruno from any git client with repo access.
The workflow also accepts a manual `workflow_dispatch` run
naming an existing tag, for re-runs after a secret fix.

## What is verified, and what is not

Verified on the build box (Dec 30, 2026): endpoint URL and
pubkey match the generated keypair and point at the merged
Tauri repo; the app-side manifest gate accepts the exact
`latest.json` shape the workflow generates (fixture test,
including the post-rename asset name
`MapleStory Classic Tracker_<version>_x64-setup.exe`);
workflow YAML reviewed against the repo-root, same-repo
layout; the push plan script collects the tree at root paths
with the exclusions intact; the source push itself landed and
verified blob-for-blob (PLAN.md has the record).

Proven by the first release run (see PLAN.md's update-system
section for the run URL and outcome): the workflow building
and signing on GitHub, the release landing on the merged repo,
and the manifest the app polls. The last Phase 7 exit
criterion — an installed app completing the round trip
(check → download → signature verify → install → restart)
against that signed release — is proven on BrunoPC.

## Release notes — v1.0.2 (drafted Dec 30, 2026)

As of v1.0.2 the pipeline reads its notes from a file: the
workflow loads `release-notes/v<version>.json` from the
tagged tree (failing loudly if it is missing or its version
drifts), uses its `short` field as the `latest.json` notes,
its `body` field as the GitHub release body, and titles the
release plainly `MapleStory Classic Tracker v<version>` —
the "(Tauri)" suffix is gone, since the release page is what
friends see. The notes below are the drafting home; the JSON
file mirrors them and a test pins the two together by
version. For future releases: draft here, then add the new
`release-notes/v<version>.json` before tagging.

### Short notes (for latest.json — shown in the app's update banner)

MapleStory Classic Tracker 1.0.2: the live tracker now updates
on screen as you play, your Python tracker data imports on
first run, and a one-click Setup button handles calibration.

### Full notes (for the GitHub release body)

**MapleStory Classic Tracker 1.0.2**

A companion overlay for MapleStory Classic. It watches your
game screen and keeps a live tally of your session — current
EXP and percent, EXP/kills/mesos per hour, drops with NPC
values, and a to-level ETA — alongside a full Classic guide
(builds and skills for all 25 paths, 48 quests with maps, and a
monster/item/training finder). It only ever *reads* the
screen: no game input, no automation, no HP/MP scanning, no
reading of the game's memory or files, and no network traffic
except checking for its own updates.

**What is fixed in 1.0.2** (over the 1.0.1 first release):

- The live display now updates as you play. In 1.0.1 the
  reader could watch and log a session without ever driving
  the numbers on screen; the reader now drives the display
  from the first good read, like the Python tracker does.
- Your existing data comes with you. On first run the app now
  finds the Python tracker's data folder (Projects, then
  Downloads) and imports your character, quest check-offs,
  learned digit templates and session history. Fresh installs
  with no old data simply start clean.
- One-click Setup. The old Manual Feed is gone; a Setup
  button beside Start/Pause runs the full Auto scan and data
  recognition in one press and tells you plainly what it
  found or what went wrong. Buttons throughout Setup and
  Settings now report their results instead of failing
  silently.
- Start/Pause sits on the main screen and reads Pause while
  a session is running, so the state is always visible.

**Installing:** download the `.exe` below and run it — it
installs per-user with no administrator prompt, brings its
own WebView2 and Tesseract, and needs no other downloads.
Already on 1.0.1? The app will offer this update itself
(check on launch, or Settings → Check for updates), verify
its signature, and restart into it.

Free for personal use and sharing with friends. Not for sale.

## Release notes — v1.0.3 (Dec 31, 2026)

Published via tag tauri-v1.0.3 (Actions run 53014164561,
all steps green). The workflow read these notes from
`release-notes/v1.0.3.json`; they are mirrored here as the
drafting record.

### Short notes (for latest.json — shown in the app's update banner)

MapleStory Classic Tracker 1.0.3: the tracker panel stays
put while you browse the guide, map zoom no longer hijacks
scrolling, item icons load instantly, every build shows its
Stats, and weapons and gear now list their stats in the
Item Finder.

### Full notes (for the GitHub release body)

**MapleStory Classic Tracker 1.0.3**

A companion overlay for MapleStory Classic. It watches your
game screen and keeps a live tally of your session — current
EXP and percent, EXP/kills/mesos per hour, drops with NPC
values, and a to-level ETA — alongside a full Classic guide
(builds and skills for all 25 paths, 48 quests with maps, and a
monster/item/training finder). It only ever *reads* the
screen: no game input, no automation, no HP/MP scanning, no
reading of the game's memory or files, and no network traffic
except checking for its own updates.

**What is new in 1.0.3:**

- The tracker panel on the left now stays in place while
  you scroll the guide. Scrolling the guide only scrolls
  the guide, and the tracker column keeps its own place.
- Maps behave while you scroll. Moving the mouse wheel over
  a map scrolls the page again; hold Ctrl and scroll when
  you want to zoom. Maps also keep their size when the
  window grows instead of swelling to fill a bigger screen.
- Item Finder icons are instant. Item pictures now come
  from a single bundled atlas, so scrolling fast through
  the full item list no longer waits on images loading one
  by one.
- Every build shows its Stats. Warrior builds (and a few
  others) could open to an empty Stats box; that is fixed,
  and every one of the 25 builds now shows its stat plan,
  skills, and gear. Assassin gear rows that came up short
  are fixed too.
- Weapons and gear show what they give. In the Item
  Finder, weapons and armour now list their stats (attack,
  defence, stat bonuses, and the rest) so you can judge a
  drop without leaving the app.
- Training rates are labelled. Training spots now say
  EXP/hr and Mesos/hr right on the numbers, so it is clear
  at a glance which rate is which.
- Start and Setup sit at the top. The Start and Setup
  buttons now live at the top of the tracker panel, just
  above the session graph, always in reach.
- The Setup panel fits. Everything in Setup is now
  readable on screen with nothing clipped off the edge.

**Installing:** download the `.exe` below and run it — it
installs per-user with no administrator prompt, brings its
own WebView2 and Tesseract, and needs no other downloads.
Already running the tracker? The app will offer this update
itself (check on launch, or Settings → Check for updates),
verify its signature, and restart into it.

Free for personal use and sharing with friends. Not for sale.

## Release notes — v1.0.4 (Dec 31, 2026)

Published via tag tauri-v1.0.4 (Actions run 53019334187,
all steps green). The workflow read these notes from
`release-notes/v1.0.4.json`; they are mirrored here as the
drafting record.

### Short notes (for latest.json — shown in the app's update banner)

MapleStory Classic Tracker 1.0.4: Warrior builds now show
their full stat plan with the Lv 30 and Lv 50 DEX
milestones, Assassin Low-DEX and STR-less Crossbowman get
the stat chart too, and the Start and Setup buttons are
centred.

### Full notes (for the GitHub release body)

**MapleStory Classic Tracker 1.0.4**

A companion overlay for MapleStory Classic. It watches your
game screen and keeps a live tally of your session — current
EXP and percent, EXP/kills/mesos per hour, drops with NPC
values, and a to-level ETA — alongside a full Classic guide
(builds and skills for all 25 paths, 48 quests with maps, and a
monster/item/training finder). It only ever *reads* the
screen: no game input, no automation, no HP/MP scanning, no
reading of the game's memory or files, and no network traffic
except checking for its own updates.

**What is new in 1.0.4:**

- Warrior builds show their full stat plan. The Stats box
  for Warrior builds used to show only a single DEX note;
  it now lays out the whole plan, including the DEX
  milestones at Lv 30 and Lv 50, in the same chart every
  other build gets.
- More builds get the stat chart. Assassin Low-DEX and
  STR-less Crossbowman showed their stat plan as plain
  text; they now get the proper visualization, built from
  the numbers in their own plans.
- Start and Setup are centred. The Start and Setup buttons
  at the top of the tracker panel now sit centred, lined
  up neatly above the session graph.

**Installing:** download the `.exe` below and run it — it
installs per-user with no administrator prompt, brings its
own WebView2 and Tesseract, and needs no other downloads.
Already running the tracker? The app will offer this update
itself (check on launch, or Settings → Check for updates),
verify its signature, and restart into it.

Free for personal use and sharing with friends. Not for sale.

## Release notes — v1.0.5 (Dec 31, 2026)

Published via tag tauri-v1.0.5 (Actions run 53025940818,
all steps green). The workflow read these notes from
`release-notes/v1.0.5.json`; they are mirrored here as the
drafting record.

### Short notes (for latest.json — shown in the app's update banner)

MapleStory Classic Tracker 1.0.5: the expanded Item Finder
shows item icons again and clicking a tile selects it,
clicking a drop in the Monster tab opens that item in the
Item tab, and item stats now follow the in-game tooltip
layout.

### Full notes (for the GitHub release body)

**MapleStory Classic Tracker 1.0.5**

A companion overlay for MapleStory Classic. It watches your
game screen and keeps a live tally of your session — current
EXP and percent, EXP/kills/mesos per hour, drops with NPC
values, and a to-level ETA — alongside a full Classic guide
(builds and skills for all 25 paths, 48 quests with maps, and a
monster/item/training finder). It only ever *reads* the
screen: no game input, no automation, no HP/MP scanning, no
reading of the game's memory or files, and no network traffic
except checking for its own updates.

**What is new in 1.0.5:**

- Item Finder icons are back in the expanded view. Opening
  the Item Finder to see more items at once could leave the
  larger tiles blank, with no picture and no way to click
  them; every tile now shows its icon and selects normally.
- Monster drops jump straight to the item. Clicking an item
  in a monster's drop list in the Monster tab now takes you
  to that same item in the Item tab, so you can see
  everywhere else it comes from.
- Item stats read like the game. Weapon and gear stats in
  the Item Finder are laid out the way the in-game tooltip
  shows them: the requirements first, then which classes
  can use the item, then one stat per line.

**Installing:** download the `.exe` below and run it — it
installs per-user with no administrator prompt, brings its
own WebView2 and Tesseract, and needs no other downloads.
Already running the tracker? The app will offer this update
itself (check on launch, or Settings → Check for updates),
verify its signature, and restart into it.

Free for personal use and sharing with friends. Not for sale.

## Release notes — v1.0.6 (Dec 31, 2026)

Published via tag tauri-v1.0.6 (first run 53029826941 failed
at the latest.json step because the short text below
originally contained an apostrophe, which broke the
workflow's single-quoted PowerShell interpolation; the short
was reworded, the tag moved, and run 53030570619 succeeded,
all steps green). The workflow read these notes from
`release-notes/v1.0.6.json`; they are mirrored here as the
drafting record.

### Short notes (for latest.json — shown in the app's update banner)

MapleStory Classic Tracker 1.0.6: item stats cards show only
the class the gear belongs to, in Class / Req Lv / Type /
Stats order with the full game stats including defences, all
buttons and filters share one text size, and the tracker
shows your current EXP and inventory mesos as soon as Setup
completes.

### Full notes (for the GitHub release body)

**MapleStory Classic Tracker 1.0.6**

A companion overlay for MapleStory Classic. It watches your
game screen and keeps a live tally of your session — current
EXP and percent, EXP/kills/mesos per hour, drops with NPC
values, and a to-level ETA — alongside a full Classic guide
(builds and skills for all 25 paths, 48 quests with maps, and a
monster/item/training finder). It only ever *reads* the
screen: no game input, no automation, no HP/MP scanning, no
reading of the game's memory or files, and no network traffic
except checking for its own updates.

**What is new in 1.0.6:**

- Item stats cards are cleaner and complete. Each weapon or
  gear card now shows only the class that gear belongs to,
  laid out in the game's order: class, required level, type,
  then the stats, with tighter spacing. The stats themselves
  now come from the full game data, so defences and
  everything else the item gives are listed, not just the
  headline number.
- Every button reads the same. Tabs, toggles, and filters
  across the app now all use the same text size, so nothing
  looks shrunken next to the rest.
- Your numbers appear as soon as Setup finishes. The tracker
  now shows your current EXP and the mesos in your inventory
  straight away, without waiting for you to press Start.

**Installing:** download the `.exe` below and run it — it
installs per-user with no administrator prompt, brings its
own WebView2 and Tesseract, and needs no other downloads.
Already running the tracker? The app will offer this update
itself (check on launch, or Settings → Check for updates),
verify its signature, and restart into it.

Free for personal use and sharing with friends. Not for sale.

## Release notes — v1.0.7 (Dec 31, 2026)

Published via tag tauri-v1.0.7; Actions run 53038714924
succeeded end to end, all steps green, including the Build
and sign step for the shell changes that only compile on
Windows CI. The workflow read these notes from
`release-notes/v1.0.7.json`; they are mirrored here as the
drafting record.

### Short notes (for latest.json — shown in the app's update banner)

MapleStory Classic Tracker 1.0.7: the screen reading was
rebuilt around the fixed parts of the game screen so regions
stay in the right place, Setup now proves each reading by
reading it back and reports plainly what was verified, EXP
is cross-checked against its percent so a misread digit gets
corrected, phantom meso pickups are fixed, and the tracker
now says on screen when EXP stops reading and keeps a
diagnostics log.

### Full notes (for the GitHub release body)

**MapleStory Classic Tracker 1.0.7**

A companion overlay for MapleStory Classic. It watches your
game screen and keeps a live tally of your session — current
EXP and percent, EXP/kills/mesos per hour, drops with NPC
values, and a to-level ETA — alongside a full Classic guide
(builds and skills for all 25 paths, 48 quests with maps, and
a monster/item/training finder). It only ever *reads* the
screen: no game input, no automation, no HP/MP scanning, no
reading of the game's memory or files, and no network traffic
except checking for its own updates.

**What is new in 1.0.7:**

- The screen reading was rebuilt around the fixed parts of
  the game screen. Every reading strip is now located from
  the status bar and the message window, which never move,
  so a region can no longer end up sitting over the game
  world or somewhere else it does not belong.
- Setup now proves each reading before it calls itself
  done. It reads every value back from your screen and tells
  you plainly what was verified and what was not, instead of
  reporting success on faith.
- EXP readings are cross-checked against the percent. If one
  digit is misread, the percent exposes it and the value gets
  corrected instead of dropped, so your current EXP keeps
  updating.
- Phantom meso pickups are fixed. A meso pickup now only
  counts when a full pickup line appears in the message
  feed, never from a stray fragment of scenery or numbers
  elsewhere on screen.
- The tracker speaks up when something is wrong. If EXP
  stops reading, the tracker says so on screen instead of
  sitting on a dash, and it keeps a diagnostics log on your
  PC so a fault can be pinned down from files.

**Installing:** download the `.exe` below and run it — it
installs per-user with no administrator prompt, brings its
own WebView2 and Tesseract, and needs no other downloads.
Already running the tracker? The app will offer this update
itself (check on launch, or Settings → Check for updates),
verify its signature, and restart into it.

Free for personal use and sharing with friends. Not for sale.

## Release notes — v1.0.8 (Dec 31, 2026)

Published via tag tauri-v1.0.8; Actions run 53069701121
succeeded end to end, all steps green, including the Build
and sign step for the shell changes that only compile on
Windows CI. The workflow read these notes from
`release-notes/v1.0.8.json`; they are mirrored here as the
drafting record.

### Short notes (for latest.json — shown in the app's update banner)

MapleStory Classic Tracker 1.0.8: the tracker now counts
your EXP and pickups right after Setup, before you press
Start, the pickup feed is read from its fixed spot at the
bottom right of the game screen and is no longer scanned
for, mesos are counted from your inventory balance and
cross-checked against the pickup feed so the number stays
accurate and spending never counts against you, gains show
on screen as they happen, and Setup now verifies your level
properly.

### Full notes (for the GitHub release body)

**MapleStory Classic Tracker 1.0.8**

A companion overlay for MapleStory Classic. It watches your
game screen and keeps a live tally of your session — current
EXP and percent, EXP/kills/mesos per hour, drops with NPC
values, and a to-level ETA — alongside a full Classic guide
(builds and skills for all 25 paths, 48 quests with maps, and
a monster/item/training finder). It only ever *reads* the
screen: no game input, no automation, no HP/MP scanning, no
reading of the game's memory or files, and no network traffic
except checking for its own updates.

**What is new in 1.0.8:**

- Counting starts right after Setup. EXP gained, mesos and
  drops now tally up as soon as Setup finishes and you are in
  game, before you press Start. Pressing Start still begins
  a formal timed session, exactly as before.
- The pickup feed is read from its fixed home. Pickup
  messages always appear in the same spot at the bottom right
  of the game screen, so the tracker now reads that fixed
  spot. The feed is no longer scanned for, and no scan can
  move it onto the wrong part of the screen again.
- Mesos are counted from your inventory balance. Each time
  the amount in your inventory rises, the increase counts as
  picked up, and the pickup feed cross-checks the running
  total so the number stays accurate. Spending, fees and
  trading lower your balance without ever counting against
  the mesos you picked up.
- Gains show on screen as they happen. A display delay that
  could leave the mesos card sitting at zero while the
  tracker was already counting behind the scenes is fixed.
- Setup verifies your level properly. The level check in
  Setup now reads your level badge the same way the live
  tracker does, so it no longer reports your level as
  unreadable when the live reading is fine.

**Installing:** download the `.exe` below and run it — it
installs per-user with no administrator prompt, brings its
own WebView2 and Tesseract, and needs no other downloads.
Already running the tracker? The app will offer this update
itself (check on launch, or Settings → Check for updates),
verify its signature, and restart into it.

Free for personal use and sharing with friends. Not for sale.

## Release notes — v1.0.9 (Jan 1, 2027)

Published via tag tauri-v1.0.9; Actions run 53180867080
succeeded end to end, all steps green, including Build
and sign. The workflow read these notes from
`release-notes/v1.0.9.json`; they are mirrored here as the
drafting record.

### Short notes (for latest.json — shown in the app's update banner)

MapleStory Classic Tracker 1.0.9: the screen reader was
rebuilt to read the whole status bar at once and match
the numbers against the game text itself, so digits can
no longer be clipped or misread the way they were, the
EXP bar fill is measured as a second check on the
percent, Setup is now a simple read-back of what the
tracker sees, your level can only come from your EXP and
never from a badge guess, and the reader was tested
against real captures from your screen and read every
value exactly.

### Full notes (release body)

**MapleStory Classic Tracker 1.0.9**

A companion overlay for MapleStory Classic. It watches your game screen and keeps a live tally of your session — current EXP and percent, EXP/kills/mesos per hour, drops with NPC values, and a to-level ETA — alongside a full Classic guide (builds and skills for all 25 paths, 48 quests with maps, and a monster/item/training finder). It only ever *reads* the screen: no game input, no automation, no HP/MP scanning, no reading of the game's memory or files, and no network traffic except checking for its own updates.

**What is new in 1.0.9:**

- The screen reader was rebuilt around the whole status bar. Instead of hunting for small cropped strips, the tracker now reads the entire status bar in one picture and finds each value inside it, so a digit at the edge of a crop can no longer be cut off.
- Numbers are matched against the game text itself. Each digit is compared with the way the game actually draws it, at the size the game draws it, so look-alike digits are no longer confused and a misread digit gets corrected by the percent rather than slipping through.
- The EXP bar fill is a second check. The tracker measures how full the EXP bar is and compares it with the percent it read; the two have to agree before a reading counts.
- Setup is now a simple read-back. It shows what the tracker currently sees for each value, in plain language, instead of running a pass-or-fail scan.
- Your level only ever comes from your EXP. A badge reading on its own can no longer set or override your level.
- Proven against real captures before release. The rebuilt reader was tested against labelled captures taken from an actual game screen and read every value exactly, 9 out of 9 cases.

**Installing:** download the `.exe` below and run it — it installs per-user with no administrator prompt, brings its own WebView2 and Tesseract, and needs no other downloads. Already running the tracker? The app will offer this update itself (check on launch, or Settings → Check for updates), verify its signature, and restart into it.

Free for personal use and sharing with friends. Not for sale.

## Release notes — v1.0.10 (Jan 1, 2027) — TEST BUILD

Published via tag tauri-v1.0.10; Actions run 53197528695
succeeded end to end, all steps green, including Build
and sign. TEST BUILD for the WGC capture programme:
the default capture backend remains Legacy and WGC is
unproven until Bruno runs it on BrunoPC. The workflow
read these notes from `release-notes/v1.0.10.json`;
they are mirrored here as the drafting record.

### Short notes (for latest.json — shown in the app's update banner)

MapleStory Classic Tracker 1.0.10 is a test build for a new screen capture method: Settings now has a Capture section where you can switch to the new capture and record frames while you play, the app still starts on the current capture method, and the guide and finder are unchanged. Please try the new capture, record a few minutes of play with your inventory open part of the time, and report back how it went.

### Full notes (release body)

**MapleStory Classic Tracker 1.0.10 (test build)**

A companion overlay for MapleStory Classic. It watches your game screen and keeps a live tally of your session — current EXP and percent, EXP/kills/mesos per hour, drops with NPC values, and a to-level ETA — alongside a full Classic guide (builds and skills for all 25 paths, 48 quests with maps, and a monster/item/training finder). It only ever *reads* the screen: no game input, no automation, no HP/MP scanning, no reading of the game's memory or files, and no network traffic except checking for its own updates.

**What this test build is for:**

This build exists to try a new way of capturing the game screen. The current capture method is the prime suspect behind the readings that worked on saved pictures but failed live, so a new capture method has been built and needs a real game session to prove itself. Nothing else about the tracker changes in this build: the guide and the finder are exactly as they were.

**What is new in 1.0.10:**

- Settings has a new Capture section. It holds a switch between the current capture method and the new one, and a Record frames option.
- The app still starts on the current capture method. The new method only runs when you switch to it in Settings.
- Record frames saves pictures of the game window while you play, on this PC only. Those recordings are what the new reader will be measured against, frame by frame, before it is trusted.

**Please try this:**

1. Open Settings, find the Capture section, and switch to the new capture method.
2. Turn on Record frames, then play for a few minutes as you normally would.
3. Keep your inventory open for part of the recording, so the mesos panel is on screen.
4. Stop the recording, switch back if you like, and report back: did the new capture keep up with the game, did anything look wrong, and did the tracker readings behave?

**Installing:** download the `.exe` below and run it — it installs per-user with no administrator prompt, brings its own WebView2 and Tesseract, and needs no other downloads. Already running the tracker? The app will offer this update itself (check on launch, or Settings → Check for updates), verify its signature, and restart into it.

Free for personal use and sharing with friends. Not for sale.

## Release notes — v1.0.11 (Jan 1, 2027)

Published via tag tauri-v1.0.11; the first Actions run
(53204187457) failed at Build and sign on two wrong png
0.17 API names in the recorder, fixed and retagged, and
the second run (53204834249) succeeded end to end, all
steps green, including Build and sign. This release
carries the capture-switch fix (the 1.0.10 switch
silently never applied), the recorder behaviour fixes,
and the poison guard against bad readings. The workflow
read these notes from `release-notes/v1.0.11.json`;
they are mirrored here as the drafting record.

### Short notes (for latest.json — shown in the app's update banner)

MapleStory Classic Tracker 1.0.11 fixes three things: the Settings capture switch now really applies, so the new capture method can finally be tried for real; the frame recorder now always explains why it stopped, guards your disk space, and saves smaller frames; and a guard against bad readings stops one wrong percent from inflating your EXP or walking your level up on its own.

### Full notes (release body)

**MapleStory Classic Tracker 1.0.11**

A companion overlay for MapleStory Classic. It watches your game screen and keeps a live tally of your session — current EXP and percent, EXP/kills/mesos per hour, drops with NPC values, and a to-level ETA — alongside a full Classic guide (builds and skills for all 25 paths, 48 quests with maps, and a monster/item/training finder). It only ever *reads* the screen: no game input, no automation, no HP/MP scanning, no reading of the memory or files of the game, and no network traffic except checking for its own updates.

**What is fixed in 1.0.11:**

- **The capture switch in Settings now really applies.** In 1.0.10, choosing Windows Graphics Capture looked accepted but silently did nothing, so the app kept using the old capture method. That is fixed: the new capture method can now actually be tried, which is what the 1.0.10 test build was for.
- **The frame recorder is better behaved.** When a recording stops it now says why, both in Settings and in the diagnostics log. It watches your free disk space and stops before filling the drive, the saved frame count matches the files on disk, frames take about 12 percent less space, and the limit is a stated 18,000 frames.
- **Bad readings can no longer poison your numbers.** One wrong percent read could latch in, push the true readings away, and slowly walk the level up (all the way to a nonsense Lv 80) while inflating EXP gained. The tracker now only moves the level one step at a time on a true level crossing, ignores text that does not match the real EXP format, re-syncs itself to consistent readings, and repairs a wrong stored level by itself.

**Installing:** download the `.exe` below and run it — it installs per-user with no administrator prompt, brings its own WebView2 and Tesseract, and needs no other downloads. Already running the tracker? The app will offer this update itself (check on launch, or Settings → Check for updates), verify its signature, and restart into it.

Free for personal use and sharing with friends. Not for sale.

## Release notes — v1.0.12 (Jan 1, 2027)

Published via tag tauri-v1.0.12; the Actions run
(53213940089) succeeded end to end on the first attempt,
all steps green, including Build and sign. This release
wires the researched reading pipeline in as the live
reader, renames the quest tab to Quest Helper with the
full 459-quest catalogue, adds item sorting and
item-to-monster navigation, fixes monster detection and
kill counting, shows the inventory mesos balance in the
Mesos Picked Up card, and fixes the inventory panel
reader. The PP-OCR feed reader stays out (feature off,
model not bundled) on Bruno's decision. The workflow
read these notes from `release-notes/v1.0.12.json`;
they are mirrored here as the drafting record.

### Short notes (for latest.json — shown in the app's update banner)

MapleStory Classic Tracker 1.0.12 brings the new screen reader to the live tracker: it anchors on the game buttons, so no setup regions are needed. The quest tab is now Quest Helper with every quest listed, items can be sorted and clicked through to the monsters that drop them, monster detection and kill counting are fixed, your mesos balance now shows inside the mesos card, and the inventory mesos reader is fixed.

### Full notes (release body)

**MapleStory Classic Tracker 1.0.12**

A companion overlay for MapleStory Classic. It watches your game screen and keeps a live tally of your session — current EXP and percent, EXP/kills/mesos per hour, drops with NPC values, and a to-level ETA — alongside a full Classic guide (builds and skills for all 25 paths, every quest with maps, and a monster/item/training finder). It only ever *reads* the screen: no game input, no automation, no HP/MP scanning, no reading of the memory or files of the game, and no network traffic except checking for its own updates.

**What is new in 1.0.12:**

- **The new screen reader is live.** The tracker now finds the game by its on-screen buttons and anchors everything to them, so there are no setup regions to hunt for. Setup is now just a quick anchor check that reads your EXP, level, and mesos back to you. The old reader stays on as a per-frame backup and the app logs which reader produced each reading.
- **Quest Helper.** The quest tab now lists every quest in the game (459, up from the old curated 48), with an All view and search on top of the usual Recommended / Upcoming / Missed / Done groups. Your existing check-offs are untouched.
- **Item sorting and click-through.** The Item tab can now be sorted by name, required level, or NPC value, and clicking a monster that drops an item takes you straight to that monster in the Monster tab.
- **Monster detection fixed.** Your saved monster no longer blocks auto-detect: it is only a starting guess, and detection takes over as soon as it confirms what you are killing.
- **Kill counting fixed.** Kills are now counted as they happen, at the rate of the monster in front of you, instead of being recalculated from your whole session. No more inflated totals when the detected monster changes.
- **Your mesos balance is on the tracker.** The Mesos Picked Up card now shows your current inventory mesos as its own line, and the inventory reader itself is fixed: it reads the real panel reliably instead of refusing it.

**Installing:** download the `.exe` below and run it — it installs per-user with no administrator prompt, brings its own WebView2 and Tesseract, and needs no other downloads. Already running the tracker? The app will offer this update itself (check on launch, or Settings → Check for updates), verify its signature, and restart into it.

Just play as normal and report what the numbers do — the diagnostics log records which reader saw what, so anything odd can be traced.

Free for personal use and sharing with friends. Not for sale.

## Release notes — v1.0.13 (Jan 1, 2027)

Published via tag tauri-v1.0.13; the Actions run
(53218818334) succeeded end to end on the first attempt,
all steps green, including Build and sign. This release
removes session drops, monster detection, and the kills
card (Finder drop tables unchanged), rebuilds the session
graph, stops the stray badge warning from latching into
the status line, and renames the Quest Helper view toggle
to Recommended and All. The workflow read these notes
from `release-notes/v1.0.13.json`; they are mirrored here
as the drafting record.

### Short notes (for latest.json — shown in the app's update banner)

MapleStory Classic Tracker 1.0.13 makes the tracker simpler and smoother: session drops, monster detection, and the kills card are removed (the Finder is unchanged), the session graph now updates every few seconds with smooth motion, the status line no longer shows the stray level badge warning, and the Quest Helper view toggle is renamed to Recommended and All.

### Full notes (release body)

**MapleStory Classic Tracker 1.0.13**

A companion overlay for MapleStory Classic. It watches your game screen and keeps a live tally of your session — current EXP and percent, EXP and mesos per hour, and a to-level ETA — alongside a full Classic guide (builds and skills for all 25 paths, every quest with maps, and a monster/item/training finder). It only ever *reads* the screen: no game input, no automation, no HP/MP scanning, no reading of the memory or files of the game, and no network traffic except checking for its own updates.

**What is new in 1.0.13:**

- **A simpler tracker.** Session drops, automatic monster detection, and the kills card are removed. Those numbers depended on reading item names and monster changes off the screen, and they were the least reliable part of the tracker, so they are gone. The session view is now just the solid core: current EXP, EXP gained, mesos picked up with your inventory balance, to level, and session time. The Finder keeps its full drop tables, unchanged.
- **A smoother session graph.** The chart is rebuilt: it samples every few seconds even in quiet stretches, glides new points in instead of jumping, and draws smooth curves with a clean fill over a rolling 15-minute window.
- **A quieter status line.** The status no longer shows the stray level badge warning while your EXP is reading fine. The badge check still runs and is still recorded in the diagnostics log; it just stays out of your way.
- **Quest Helper toggle renamed.** The view toggle in Quest Helper is now labelled Recommended and All.

**Installing:** download the `.exe` below and run it — it installs per-user with no administrator prompt, brings its own WebView2 and Tesseract, and needs no other downloads. Already running the tracker? The app will offer this update itself (check on launch, or Settings → Check for updates), verify its signature, and restart into it.

Free for personal use and sharing with friends. Not for sale.

## Release notes — v1.0.14 (Jan 1, 2027)

Published via tag tauri-v1.0.14; the Actions run
(53223970250) succeeded end to end on the first attempt,
all steps green, including Build and sign. This release
makes the values update at the full set rate (the poll
loop is deadline-based, the anchor is verified locally,
the meso panel read is change-gated, and the 1.5 s
preview floor is gone), removes the legacy PrintWindow
capture so Windows Graphics Capture is the only method,
merges current EXP and to level into one card with the
inventory balance shown only in the Mesos picked up
card, and adds map routes to shop sources in the Item
Finder. The workflow read these notes from
`release-notes/v1.0.14.json`; they are mirrored here as
the drafting record.

### Short notes (for latest.json — shown in the app's update banner)

MapleStory Classic Tracker 1.0.14 makes the numbers keep up: values now update at the full rate you set instead of falling behind, the old screen capture method is removed so only the new one remains, current EXP and to level are combined into one card, your inventory mesos show only in the Mesos picked up card, and shop sources in the Item Finder now show the route of maps to reach the shop.

### Full notes (release body)

**MapleStory Classic Tracker 1.0.14**

A companion overlay for MapleStory Classic. It watches your game screen and keeps a live tally of your session — current EXP and percent, EXP and mesos per hour, and a to-level ETA — alongside a full Classic guide (builds and skills for all 25 paths, every quest with maps, and a monster/item/training finder). It only ever *reads* the screen: no game input, no automation, no HP/MP scanning, no reading of the memory or files of the game, and no network traffic except checking for its own updates.

**What is new in 1.0.14:**

- **Values update at the rate you set.** The tracker was quietly falling behind: each reading round took its time and then waited the full interval on top, so the numbers lagged behind the game. The reading loop now runs on a proper schedule, checks the parts of the screen that matter instead of redoing the whole search every round, and the preview before you press Start updates at the same rate as a live session. In practice the display now keeps up with play.
- **One capture method.** The old legacy screen capture is removed entirely. The newer Windows Graphics Capture is now the only method, and the capture setting in Settings is gone with it. If an old settings file still mentions the legacy method, it is simply ignored.
- **EXP and to level in one card.** Current EXP and to level are combined into a single wide card: your EXP with its gain tick, the progress bar with the remaining EXP beside it, and the percent line underneath.
- **Inventory mesos in one place.** Your inventory balance now appears only in the Mesos picked up card, and no longer also in the EXP card.
- **Shop routes in the Item Finder.** When an item source is a shop, the Item Finder now shows the sequence of maps to take to reach that shop, in the same route style as the Finder locations.

**Installing:** download the `.exe` below and run it — it installs per-user with no administrator prompt, brings its own WebView2 and Tesseract, and needs no other downloads. Already running the tracker? The app will offer this update itself (check on launch, or Settings → Check for updates), verify its signature, and restart into it.

Free for personal use and sharing with friends. Not for sale.

## Release notes — v1.0.15 (Jan 1, 2027)

Published via tag tauri-v1.0.15; the Actions run
(53245440024) succeeded end to end on the first attempt,
all steps green, including Build and sign. This release
makes mesos keep pace with EXP (exact-grade inventory
readings confirm on a single sighting instead of waiting
for repeat sightings, and the panel is checked every
poll), makes spending move the inventory baseline
without dragging the picked up counter backwards or
sending the gains figure negative, and adds the Ant
Tunnel Park route for the 24 Hr Mobile Store that
missed 1.0.14. The workflow read these notes from
`release-notes/v1.0.15.json`; they are mirrored here as
the drafting record.

### Short notes (for latest.json — shown in the app's update banner)

MapleStory Classic Tracker 1.0.15 makes mesos keep pace with EXP: inventory readings now confirm on the first clean look instead of waiting for repeat sightings, spending mesos no longer knocks the picked up counter backwards, and the Item Finder now shows the route to the 24 Hr Mobile Store in Ant Tunnel Park.

### Full notes (release body)

**MapleStory Classic Tracker 1.0.15**

A companion overlay for MapleStory Classic. It watches your game screen and keeps a live tally of your session — current EXP and percent, EXP and mesos per hour, and a to-level ETA — alongside a full Classic guide (builds and skills for all 25 paths, every quest with maps, and a monster/item/training finder). It only ever *reads* the screen: no game input, no automation, no HP/MP scanning, no reading of the memory or files of the game, and no network traffic except checking for its own updates.

**What is new in 1.0.15:**

- **Mesos keep pace with EXP.** The meso counter used to lag minutes behind: an inventory reading had to be seen more than once, and confirmed by two different readers, before the tracker trusted it, so a balance that kept changing rarely got confirmed at all. A clean, exact reading is now trusted on the first look, and the inventory is checked every reading round, so the picked up counter moves almost as soon as the mesos land.
- **Spending no longer knocks the counter backwards.** Buying something used to drag the picked up total down, because the spend looked like negative earnings. A spend now simply moves the starting point for the next reading, your picked up total never steps backwards because of a purchase, and the session gains figure can no longer go negative from spending.
- **Ant Tunnel shop route.** The Item Finder now shows the route to the 24 Hr Mobile Store in Ant Tunnel Park: the full chain of maps from Sleepywood through the Ant Tunnels.

**Installing:** download the `.exe` below and run it — it installs per-user with no administrator prompt, brings its own WebView2 and Tesseract, and needs no other downloads. Already running the tracker? The app will offer this update itself (check on launch, or Settings → Check for updates), verify its signature, and restart into it.

Free for personal use and sharing with friends. Not for sale.

## Release notes — v1.0.16 (Jan 1, 2027)

Published via tag tauri-v1.0.16; the Actions run
(53254498813) succeeded end to end on the first attempt,
all steps green, including Build and sign. This release
fixes a phantom meso pickup: a reading that missed the
first digit of the balance (47,335 for 447,335) could be
accepted, and when the true balance returned, the
restored amount was credited as earnings — one live
session gained a phantom 400,000 mesos that way. The
tracker now recognises that pattern and refuses it as a
misread, a drop restored within a minute re-baselines
instead of crediting, and large jumps credit only up to
what the pickup feed could plausibly have delivered
until the higher balance sustains. The workflow read
these notes from `release-notes/v1.0.16.json`; they are
mirrored here as the drafting record.

### Short notes (for latest.json — shown in the app's update banner)

MapleStory Classic Tracker 1.0.16 fixes a meso misread: if the reader missed the first digit of your balance, the tracker could treat the dip and the return as a huge pickup. It now spots that pattern and refuses it, and a balance that dips and comes back no longer counts as earnings.

### Full notes (release body)

**MapleStory Classic Tracker 1.0.16**

A companion overlay for MapleStory Classic. It watches your game screen and keeps a live tally of your session — current EXP and percent, EXP and mesos per hour, and a to-level ETA — alongside a full Classic guide (builds and skills for all 25 paths, every quest with maps, and a monster/item/training finder). It only ever *reads* the screen: no game input, no automation, no HP/MP scanning, no reading of the memory or files of the game, and no network traffic except checking for its own updates.

**What is new in 1.0.16:**

- **A balance misread can no longer fake a huge pickup.** If the reader missed the first digit of your meso balance, the balance seemed to plunge and then return, and the return was counted as earnings — one live session gained a phantom 400,000 mesos that way. The tracker now recognises that pattern, a reading equal to your balance with its leading digits stripped, and refuses it as a misread.
- **Dips that come back are no longer earnings.** A balance drop that is restored within a minute now simply resets the starting point, and a large jump only counts once the higher balance has held for a few seconds and fits what the pickup feed could plausibly have delivered.

**Installing:** download the `.exe` below and run it — it installs per-user with no administrator prompt, brings its own WebView2 and Tesseract, and needs no other downloads. Already running the tracker? The app will offer this update itself (check on launch, or Settings → Check for updates), verify its signature, and restart into it.

Free for personal use and sharing with friends. Not for sale.

## Release notes — v1.0.17 (Jan 1, 2027)

Published via tag tauri-v1.0.17; the Actions run
(53259288075) succeeded end to end on the first attempt,
all steps green, including Build and sign. This release
replaces the meso picked-up accounting with endpoint
accounting: the total is derived from the session start
balance, the latest confirmed balance, and confirmed
spends, so it can never claim more than the inventory
supports (Bruno's incident sequence, which the old
accumulation turned into 905,229, now derives 1,506).
It also gives EXP/hr and Mesos/hr their own cards,
scales each session-chart line independently so neither
goes flat at large divergence, and removes the duplicate
monster banner from the Finder detail view. The workflow
read these notes from `release-notes/v1.0.17.json`; they
are mirrored here as the drafting record.

### Short notes (for latest.json — shown in the app's update banner)

MapleStory Classic Tracker 1.0.17 reworks the meso total: picked up mesos are now worked out from your starting balance, your current balance, and what you spent, so the total can never claim more than your inventory supports. EXP per hour and Mesos per hour now have their own cards, the session chart scales each line on its own so neither line goes flat, and the duplicate monster banner in the Finder is gone.

### Full notes (release body)

**MapleStory Classic Tracker 1.0.17**

A companion overlay for MapleStory Classic. It watches your game screen and keeps a live tally of your session — current EXP and percent, EXP and mesos per hour, and a to-level ETA — alongside a full Classic guide (builds and skills for all 25 paths, every quest with maps, and a monster/item/training finder). It only ever *reads* the screen: no game input, no automation, no HP/MP scanning, no reading of the memory or files of the game, and no network traffic except checking for its own updates.

**What is new in 1.0.17:**

- **The meso total can no longer outrun your inventory.** Picked up mesos used to be built up jump by jump, and one bad balance reading could snowball into a wildly wrong total — one session claimed over 900,000 mesos picked up against a balance of about 452,000. The total is now worked out directly from your starting balance, your current balance, and what you verifiably spent along the way, so it can never claim more than your inventory supports.
- **EXP per hour and Mesos per hour have their own cards.** Each rate now sits in its own card beside its total, with the session rate large and the 5 minute and 15 minute rates beneath it.
- **The session chart scales each line separately.** When one rate dwarfs the other, the smaller line no longer presses flat along the bottom; each line uses its own scale and the legend shows its current rate in its own colour.
- **The duplicate monster banner in the Finder is removed.** The detail view no longer repeats the monster name, level, EXP, and HP in a banner above the table; the table, map, and drops are unchanged.

**Installing:** download the `.exe` below and run it — it installs per-user with no administrator prompt, brings its own WebView2 and Tesseract, and needs no other downloads. Already running the tracker? The app will offer this update itself (check on launch, or Settings → Check for updates), verify its signature, and restart into it.

Free for personal use and sharing with friends. Not for sale.

## Release notes — v1.0.18 (Jan 1, 2027)

Published via tag tauri-v1.0.18; the Actions run
(53262878175) succeeded end to end on the first attempt,
all steps green, including Build and sign. This release
improves the Quest Helper (the selected quest map now
sits directly above its card and travels with the
selection, every quest map renders at its true
proportions, and quests gain sorting plus category
filters: Job, Event, Community Board, Daily, Weekly,
Normal), turns the Item Finder and Quest Helper sort
controls into dropdown selectors, adds the shared
detailed stats card on gear hover in the Build and
Finder tabs, and re-derives every class filter from
the same OSMS item record as the stats card (348 of
615 covered equips reclassified). The workflow read
these notes from `release-notes/v1.0.18.json`; they
are mirrored here as the drafting record.

### Short notes (for latest.json — shown in the app's update banner)

MapleStory Classic Tracker 1.0.18 improves the Quest Helper: the map for your selected quest now sits right above its card and every quest map renders at its true proportions. Quests gain sorting and category filters including Event, Community Board, Daily and Weekly. Sort controls are dropdowns now, hovering gear in the Build and Finder tabs shows its full stats, and the class filters were audited against the real item data so hundreds of pieces sit under their correct class.

### Full notes (release body)

**MapleStory Classic Tracker 1.0.18**

A companion overlay for MapleStory Classic. It watches your game screen and keeps a live tally of your session — current EXP and percent, EXP and mesos per hour, and a to-level ETA — alongside a full Classic guide (builds and skills for all 25 paths, every quest with maps, and a monster/item/training finder). It only ever *reads* the screen: no game input, no automation, no HP/MP scanning, no reading of the memory or files of the game, and no network traffic except checking for its own updates.

**What is new in 1.0.18:**

- **The Quest Helper map follows your selected quest.** The map for the quest you pick now sits directly above its card and moves with your selection, and every quest map renders at its true proportions — the Victoria Island map was being squashed to half its height by an old sizing rule, and that is fixed.
- **Quest sorting and category filters.** Quests can now be sorted by level, name, or reward, and filtered by category: Job, Event, Community Board, Daily, Weekly, and Normal.
- **Sort controls are dropdowns now.** The Item Finder and Quest Helper sorts are dropdown selectors in the same style as the Class and Build selectors, sitting at the right above the list.
- **Hovering gear shows its full stats.** In the Build tab and the Finder alike, hovering any piece of gear brings up its detailed stats card — requirements, class, and every stat line — the same card everywhere.
- **The class filters were audited against the real item data.** Hundreds of pieces of gear were sitting under the wrong class (most of them lumped into Beginner/Common); each one now derives its class from the same item record as its stats card, so the filters and the stats can never disagree.

**Installing:** download the `.exe` below and run it — it installs per-user with no administrator prompt, brings its own WebView2 and Tesseract, and needs no other downloads. Already running the tracker? The app will offer this update itself (check on launch, or Settings → Check for updates), verify its signature, and restart into it.

Free for personal use and sharing with friends. Not for sale.
