"""Select Verify jobs and check both fresh and unchanged platform results."""

import json
import os
import re
import subprocess
import sys
from pathlib import Path

from check_coverage import check

PLATFORMS = ("server", "web", "apple")
WEB_JOBS = {"web", "server-web", "image"}
APPLE_JOBS = {"apple", "iphone"}
ALL_JOBS = WEB_JOBS | APPLE_JOBS | {"rust"}


def scope(paths):
    # --no-renames reports both sides of a move. Unknown and shared inputs run everything.
    if not paths or {"web/package.json", "apple/Phone/App.xcconfig"}.intersection(paths):
        return "full"
    for side in ("web", "apple"):
        if all(path.startswith(side + "/") for path in paths):
            return side
    return "full"


def plan(event, base, hit, record):
    if event not in ("push", "pull_request") or not hit:
        return "full", {}
    if len(base) not in (40, 64) or not re.fullmatch(r"[0-9a-f]+", base):
        return "full", {}
    try:
        saved = json.loads(record.read_text())
        if saved["sha"] != base:
            return "full", {}
        counts = {name: saved[name] for name in PLATFORMS}
        if not all(re.fullmatch(r"[0-9]+/[0-9]+", value) for value in counts.values()):
            return "full", {}
        check(**counts)
        # A two-commit checkout covers normal pushes and the PR merge's first parent.
        # Multi-commit pushes only need one additional tree, not the entire history.
        if subprocess.run(["git", "cat-file", "-e", base + "^{commit}"], stderr=subprocess.DEVNULL).returncode:
            subprocess.run(["git", "fetch", "--no-tags", "--depth=1", "origin", base], check=True)
        diff = subprocess.check_output(
            ["git", "diff", "--no-renames", "--name-only", "-z", base, "HEAD", "--"]
        )
    except (OSError, KeyError, TypeError, ValueError, SystemExit, subprocess.CalledProcessError):
        print("No valid baseline or commit range. Running all checks.")
        return "full", {}
    selected = scope([os.fsdecode(path) for path in diff.split(b"\0") if path])
    return selected, counts if selected != "full" else {}


def verify(jobs, event):
    selection = jobs["changes"]
    selected = selection["outputs"]["scope"]
    if selection["result"] != "success" or (event == "workflow_dispatch" and selected != "full"):
        raise SystemExit("Invalid Verify selection")
    required = {"full": ALL_JOBS, "web": WEB_JOBS, "apple": APPLE_JOBS}[selected]
    if event == "workflow_dispatch":
        required = required | {"acceptance"}
    for name in ALL_JOBS | {"acceptance"}:
        expected = "success" if name in required else "skipped"
        if jobs[name]["result"] != expected:
            raise SystemExit(f"{name} must be {expected}, got {jobs[name]['result']}")
    counts = {}
    for name in PLATFORMS:
        owner = "apple" if name == "apple" else "server-web"
        source = owner if owner in required else "changes"
        counts[name] = jobs[source]["outputs"].get(name)
        print(f"{name} from {source}: {counts[name]}")
    check(**counts)
    return counts


if __name__ == "__main__":
    env = os.environ
    record = Path(env["RUNNER_TEMP"]) / "verify-counts.json"
    if sys.argv[1:] == ["plan"]:
        selected, counts = plan(env["GITHUB_EVENT_NAME"], env.get("BASE", ""), env.get("HIT") == "true", record)
        with open(env["GITHUB_OUTPUT"], "a") as output:
            print(f"scope={selected}", file=output)
            for name, value in counts.items():
                print(f"{name}={value}", file=output)
        with open(env["GITHUB_STEP_SUMMARY"], "a") as summary:
            print(f"Verify scope: **{selected}**", file=summary)
            if counts:
                print(f"Unchanged coverage from `{env['BASE']}`.", file=summary)
    elif sys.argv[1:] == ["verify"]:
        counts = verify(json.loads(env["JOBS"]), env["GITHUB_EVENT_NAME"])
        record.write_text(json.dumps(dict(sha=env["GITHUB_SHA"], **counts)))
    else:
        raise SystemExit("Expected plan or verify")
