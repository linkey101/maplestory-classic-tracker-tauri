# Releasing the Tauri app — GitHub update system

Set up Dec 30, 2026 (Bruno: "please set up the git update system
just like the python app"), then reworked the same day to
dedicated repos (Bruno: "we should separate the repos so one
is for the python version and the other this one"). The flow
mirrors the Python tracker's: releases live on a public
releases repo, the app checks on launch and on demand, offers
the new version in-app, and downloads, verifies, installs and
restarts only on a click. The difference is the mechanism
underneath: where Python verifies a SHA-256 from
`update-manifest.json`, Tauri verifies a minisign signature,
which is why a signing key and a CI build are involved.

## Dedicated repos (Dec 30, 2026)

The Tauri line has its own pair of repos. The Python repos
(`linkey101/maplestory-classic-tracker` and
`linkey101/maplestory-classic-tracker-releases`) are
Python-only and this system never touches them — in
particular there is no shared "latest" pointer to fight over:
the Tauri app reads only its own releases repo, the Python
app reads only its own.

| Piece | Where |
|---|---|
| Private source repo | `linkey101/maplestory-classic-tracker-tauri` — the Tauri tree at the repo ROOT (no subfolder) |
| Release workflow | `.github/workflows/tauri-release.yml` in the Tauri source repo |
| Public releases repo | `linkey101/maplestory-classic-tracker-tauri-releases` — Tauri releases only |
| App update endpoint | `https://github.com/linkey101/maplestory-classic-tracker-tauri-releases/releases/latest/download/latest.json` (pinned in `src-tauri/tauri.conf.json`, verified by tests) |
| Signing pubkey | Embedded in `tauri.conf.json`; matches `keys/updater.key.pub` exactly (a test asserts this whenever the key file is present) |
| Signing private key | **Never in any repo, package, or chat.** Bruno holds it in secure storage; CI gets it as an Actions secret (below) |
| latest.json generator | `scripts/generate-latest-json.mjs` (CLI) over `scripts/latest-json.mjs` (the same code the app-side tests exercise) |
| Manual fallback | `scripts/publish-tauri-release.mjs` — publishes a locally built, locally signed installer through the GitHub API helper, as before |

## How a release flows

1. Bruno (or Jarvis, on Bruno's go-ahead) bumps the version in
   all four places, together: `package.json`,
   `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml`,
   `frontend/src/version.ts`. The Tauri line is strict semver
   from 1.0.0; the first Actions release will be 1.0.1 (1.0.0
   was the BrunoPC local build, never published).
2. The version bump is pushed to the Tauri source repo (Git
   Data API route, below), and a tag `tauri-v<version>` (e.g.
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
   - creates release `v<version>` on the Tauri releases repo
     and uploads exactly three assets: the installer, the
     `.sig`, and `latest.json`.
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

## What Bruno still needs to do (one time)

1. **Create the two new repos on GitHub**, both empty (no
   README, no .gitignore — the push brings everything):
   - `linkey101/maplestory-classic-tracker-tauri` — **private**
     (the source repo).
   - `linkey101/maplestory-classic-tracker-tauri-releases` —
     **public** (installed apps download from it without
     signing in, same as the Python releases repo).
2. **Widen the fine-grained token** he already uses for the
   github-releases connector (GitHub → Settings → Developer
   settings → Personal access tokens → Fine-grained tokens):
   - add BOTH new repos to its repository access (the two
     Python repos stay as they are);
   - add **Actions: Read and write** and **Secrets: Read and
     write** (Contents: Read and write is already there).
   With Secrets write on the token, the Actions secrets below
   can be set through the API by a script that reads the key
   file and encrypts it to GitHub without the key ever being
   printed or entering chat — Bruno does not have to paste the
   key into GitHub's UI himself unless he prefers to.

## Secrets (one time, on the Tauri source repo)

On `linkey101/maplestory-classic-tracker-tauri`:
**Settings → Secrets and variables → Actions**, three entries:

1. `TAURI_SIGNING_PRIVATE_KEY` — the full contents of the
   updater private key file (currently
   `prototype/keys/updater.key` on the build box; it should
   live in Bruno's Secure Vault, and this secret is a copy of
   it, not a move). The key was generated with an **empty
   password**.
2. `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` — optional today
   (empty password). Only needed if the key is ever
   regenerated with a password.
3. `RELEASES_TOKEN` — a fine-grained personal access token
   with **resource owner linkey101**, **repository access
   limited to `maplestory-classic-tracker-tauri-releases`**,
   and **Contents: Read and write**. The workflow's own
   `GITHUB_TOKEN` cannot write to a different repo, which is
   why this exists.

Losing the signing key (vault copy + this secret) means
installed Tauri apps can never verify an update again; a new
keypair would require a manual reinstall for every install.

## First-time setup: the source push (needs Bruno's OK)

`scripts/plan-tauri-source-push.py` prepares the push that
lands this tree at the root of the new source repo:

- Default run is a **dry run**: it lists every repo path, size
  and blob sha that would be pushed, checks the remote tree
  for conflicts when the repo is reachable, and changes
  nothing. If the repo does not exist yet (or the token is not
  scoped to it), the dry run still prints the full local plan
  and notes that the conflict check was skipped.
- The tree lands at the repo **root**: this prototype folder's
  contents become the repo's contents, including
  `.github/workflows/tauri-release.yml`,
  `frontend/public/data` (the synced guide data the build
  bundles) and the Phase 6 migration fixture.
- Excluded, always: `keys/` and any `*.key`, `node_modules/`,
  `target/`, `dist/`, and the stress suite's generated
  `tests/.stress-dist/` output.
- `--execute` pushes it as one squashed commit via the Git
  Data API (the connector credential cannot do an ordinary
  `git push`) — parented on the remote head, or as the root
  commit of the empty repo — then verifies every path landed
  with the expected sha. It aborts rather than overwrite any
  existing remote file.
- **Nothing has been pushed yet.** This step runs only on
  Bruno's explicit go-ahead, and later source backups follow
  the same rule (ordinary version bumps ride along with a
  release, each approved the same way).

Tagging after the push: tags are created through the GitHub
API the same way (a `git/refs/tags/tauri-v<version>` ref
pointing at the version-bump commit), or by Bruno from any
git client with repo access. The workflow also accepts a
manual `workflow_dispatch` run naming an existing tag, for
re-runs after a secret fix.

## What is verified, and what is not

Verified on the build box (Dec 30, 2026): endpoint URL and
pubkey match the generated keypair and point at the dedicated
Tauri releases repo; the app-side manifest gate accepts the
exact `latest.json` shape the workflow generates (fixture
test, including the post-rename asset name
`MapleStory Classic Tracker_<version>_x64-setup.exe`);
workflow YAML reviewed against the repo-root layout; the
push plan script collects the tree at root paths with the
exclusions intact.

Not yet proven (all need the Bruno steps above): the source
push against the new repo (the repo does not exist yet, so
the remote conflict check has nothing to check against), the
workflow itself running on GitHub (needs the push, the
secrets, and a tag), and the end-to-end round trip —
installed app → check → download → signature verify →
install → restart — against a real signed release (Phase 7
exit criterion, still open in PLAN.md).
