"""Shared helpers for the Tauri source-push scripts
(plan-tauri-source-push.py for the initial tree,
push-tauri-followup.py for later commits): tree collection
with the standing exclusions, and remote-state reads through
the github-releases connector credential.
"""
import hashlib
import os
import sys

sys.path.insert(0, "/home/hatch/workspace/custom-connectors/custom.github-releases/bin")
from github_releases import call, fail, API  # noqa: E402

EXCLUDED_DIRS = {"keys", "node_modules", "target", "dist", ".git",
                 ".stress-dist", "__pycache__"}


def blob_sha(content: bytes) -> str:
    """The git blob id for raw bytes (what the API will report)."""
    return hashlib.sha1(b"blob %d\0" % len(content) + content).hexdigest()


def collect(source_dir):
    """Return [{repo_path, local_path, size, sha, content}] for
    every pushable file under source_dir, at repo-root paths."""
    items = []
    for root, dirs, files in os.walk(source_dir):
        dirs[:] = sorted(d for d in dirs if d not in EXCLUDED_DIRS)
        for name in sorted(files):
            if name.endswith(".key"):
                continue
            local = os.path.join(root, name)
            rel = os.path.relpath(local, source_dir).replace(os.sep, "/")
            with open(local, "rb") as fh:
                content = fh.read()
            items.append({
                "repo_path": rel,
                "local_path": local,
                "size": len(content),
                "sha": blob_sha(content),
                "content": content,
            })
    return sorted(items, key=lambda i: i["repo_path"])


def remote_state(repo, branch):
    """Return (head, tree_sha, {path: blob_sha}, status). When
    the repo or branch is not reachable (404: repo not created
    yet; 409: repo exists but is empty; 403: token not scoped to
    it), return (None, None, {}, status)."""
    status, _h, ref = call(f"{API}/repos/{repo}/git/ref/heads/{branch}")
    if status in (403, 404, 409):
        return None, None, {}, status
    if status != 200:
        fail(status, ref)
    head = ref["object"]["sha"]
    status, _h, commit = call(f"{API}/repos/{repo}/git/commits/{head}")
    if status != 200:
        fail(status, commit)
    status, _h, tree = call(f"{API}/repos/{repo}/git/trees/{commit['tree']['sha']}?recursive=1")
    if status != 200:
        fail(status, tree)
    if tree.get("truncated"):
        print("WARNING: remote tree listing truncated; conflict check incomplete")
    blobs = {
        e["path"]: e["sha"]
        for e in tree["tree"]
        if e["type"] == "blob"
    }
    return head, commit["tree"]["sha"], blobs, 200
