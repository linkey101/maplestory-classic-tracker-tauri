#!/usr/bin/env python3
"""Push a FOLLOW-UP commit to the Tauri repo
(linkey101/maplestory-classic-tracker-tauri) via the Git Data
API, using the same pattern as plan-tauri-source-push.py.

Difference from the plan script: the plan script lands the
initial tree and aborts on any conflict. A follow-up commit is
expected to MODIFY files that already exist remotely, so this
script uploads blobs only for files whose local sha differs
from the remote (plus new files), builds a tree on top of the
remote head tree, commits with the remote head as parent, and
moves the branch ref (never forced). Files deleted locally are
NOT deleted remotely (no deletion support: removals are rare
and should be a deliberate, separately reviewed step).

DEFAULT IS A DRY RUN: it lists the changed/new files and
changes nothing. `--execute` performs the push and verifies
every pushed path landed with the expected sha.

Exclusions match the plan script: keys/, any *.key,
node_modules/, any target/, dist/, tests/.stress-dist/, .git/.
"""
import argparse
import base64
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from plan_tauri_source_push_lib import collect, remote_state  # noqa: E402

sys.path.insert(0, "/home/hatch/workspace/custom-connectors/custom.github-releases/bin")
from github_releases import call, fail, API  # noqa: E402

DEFAULT_REPO = "linkey101/maplestory-classic-tracker-tauri"
DEFAULT_SOURCE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--source-dir", default=DEFAULT_SOURCE)
    ap.add_argument("--repo", default=DEFAULT_REPO)
    ap.add_argument("--branch", default="main")
    ap.add_argument("--message", required=True)
    ap.add_argument("--execute", action="store_true",
                    help="actually push (default is a dry-run plan)")
    args = ap.parse_args()

    items = collect(args.source_dir)
    head, base_tree, remote_blobs, remote_status = remote_state(args.repo,
                                                               args.branch)
    if head is None:
        print(f"ABORT: remote head unreachable (HTTP {remote_status}); "
              "follow-ups need an existing head commit.")
        sys.exit(1)

    changed = [i for i in items if remote_blobs.get(i["repo_path"]) != i["sha"]]
    total_bytes = sum(i["size"] for i in changed)
    print(f"repo:        {args.repo} (branch {args.branch})")
    print(f"remote head: {head}")
    print(f"changed:     {len(changed)} files ({total_bytes:,} bytes before base64)")
    for item in changed:
        kind = "new" if item["repo_path"] not in remote_blobs else "mod"
        print(f"  {kind} {item['repo_path']}  {item['size']:,} B  {item['sha'][:10]}")
    if not changed:
        print("\nNothing to push: the remote already matches.")
        return
    if not args.execute:
        print("\nDRY RUN: nothing was pushed. Re-run with --execute.")
        return

    entries = []
    for n, item in enumerate(changed, 1):
        status, _h, blob = call(
            f"{API}/repos/{args.repo}/git/blobs",
            method="POST",
            data=json.dumps({
                "content": base64.b64encode(item["content"]).decode(),
                "encoding": "base64",
            }).encode(),
            content_type="application/json",
        )
        if status not in (200, 201):
            fail(status, blob)
        if blob["sha"] != item["sha"]:
            print(f"BLOB SHA MISMATCH {item['repo_path']}")
            sys.exit(1)
        entries.append({"path": item["repo_path"], "mode": "100644",
                        "type": "blob", "sha": blob["sha"]})
        print(f"blob {n}/{len(changed)}: {item['repo_path']}")

    status, _h, tree = call(
        f"{API}/repos/{args.repo}/git/trees",
        method="POST",
        data=json.dumps({"tree": entries, "base_tree": base_tree}).encode(),
        content_type="application/json",
    )
    if status not in (200, 201):
        fail(status, tree)
    status, _h, commit = call(
        f"{API}/repos/{args.repo}/git/commits",
        method="POST",
        data=json.dumps({"message": args.message, "tree": tree["sha"],
                         "parents": [head]}).encode(),
        content_type="application/json",
    )
    if status not in (200, 201):
        fail(status, commit)
    status, _h, updated = call(
        f"{API}/repos/{args.repo}/git/refs/heads/{args.branch}",
        method="PATCH",
        data=json.dumps({"sha": commit["sha"], "force": False}).encode(),
        content_type="application/json",
    )
    if status not in (200, 201):
        fail(status, updated)
    print(f"ref updated: {updated['ref']} -> {updated['object']['sha']}")

    _h2, _t2, after, _s2 = remote_state(args.repo, args.branch)
    bad = [i["repo_path"] for i in changed if after.get(i["repo_path"]) != i["sha"]]
    print(json.dumps({"commit": commit["sha"], "pushed": len(changed),
                      "verified": not bad, "mismatched": bad}, indent=2))
    if bad:
        sys.exit(1)


if __name__ == "__main__":
    main()
