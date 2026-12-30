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
   `frontend/src/version.ts`. The Tauri line is strict semver
   from 1.0.0; the first Actions release is 1.0.1 (1.0.0 was
   the BrunoPC local build, never published).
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
