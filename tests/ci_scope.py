"""Select Linux image checks for local work and enforce fresh coverage for full runs."""

import json
import os
import re
import subprocess
import sys

from check_coverage import check

FULL_JOBS = {"web", "server-web", "image", "apple", "iphone", "rust", "acceptance"}


def scope(paths):
    # Include both sides of moves. New or unknown build inputs default to Linux.
    for path in paths:
        if path.startswith(("apple/", "web/", "docs/", "site/", "server/tests/")) or path.endswith(".md"):
            continue
        if path.startswith("tests/") and path not in (
            "tests/release.py", "tests/monitoring.py", "tests/fixtures/schema_v1.sql", "tests/ci_scope.py",
            "tests/whisper.cpp",
        ):
            continue
        if path.startswith("deploy/") and not path.startswith((
            "deploy/Dockerfile", "deploy/whisper-reuse.patch", "deploy/whisper/", "deploy/compose", "deploy/monitoring/",
        )):
            continue
        if path.startswith(".github/") and path != ".github/workflows/ci.yml":
            continue
        return "linux"
    return "local"


def plan(event, base, repository, head_repo):
    if event == "pull_request" and (not head_repo or head_repo != repository):
        return "full"
    if event not in ("push", "pull_request"):
        return "full"
    if not re.fullmatch(r"(?:[0-9a-f]{40}|[0-9a-f]{64})", base) or not base.strip("0"):
        return "linux"
    try:
        # A multi-commit push may start beyond the two-commit checkout.
        if subprocess.run(["git", "cat-file", "-e", base + "^{commit}"], stderr=subprocess.DEVNULL).returncode:
            subprocess.run(["git", "fetch", "--no-tags", "--depth=1", "origin", base], check=True)
        diff = subprocess.check_output(
            ["git", "diff", "--no-renames", "--name-only", "-z", base, "HEAD", "--"]
        )
    except (OSError, subprocess.CalledProcessError):
        print("Cannot read the commit range. Checking the Linux image.")
        return "linux"
    return scope(os.fsdecode(path) for path in diff.split(b"\0") if path)


def verify(jobs):
    selection = jobs["changes"]
    if selection["result"] != "success" or selection["outputs"]["scope"] != "full":
        raise SystemExit("Full verification required for coverage")
    for name in FULL_JOBS:
        if jobs[name]["result"] != "success":
            raise SystemExit(f"{name} must succeed, got {jobs[name]['result']}")
    integration = jobs["server-web"]["outputs"]
    check(
        server=integration.get("server"),
        web=integration.get("web"),
        apple=jobs["apple"]["outputs"].get("apple"),
    )


if __name__ == "__main__":
    env = os.environ
    if sys.argv[1:] == ["plan"]:
        selected = plan(env["GITHUB_EVENT_NAME"], env.get("BASE", ""), env["GITHUB_REPOSITORY"], env.get("HEAD_REPO"))
        with open(env["GITHUB_OUTPUT"], "a") as output:
            print(f"scope={selected}", file=output)
        with open(env["GITHUB_STEP_SUMMARY"], "a") as summary:
            print(f"Verify scope: **{selected}**", file=summary)
    elif sys.argv[1:] == ["verify"]:
        verify(json.loads(env["JOBS"]))
    else:
        raise SystemExit("Expected plan or verify")
