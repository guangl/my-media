"""Check stable and RC tags against all three products and write local release notes."""

import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT, text=True).strip()


def validate(tag, revision):
    version = json.loads((ROOT / "web/package.json").read_text())["version"]
    if not re.fullmatch(r"v(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}(?:-rc\.[1-9][0-9]*)?", tag) or tag != "v" + version:
        raise ValueError("Expected release tag v" + version)
    if f'version = "{version}"' not in (ROOT / "server/Cargo.toml").read_text().splitlines():
        raise ValueError("Server version mismatch")
    if f"MARKETING_VERSION = {version.split('-')[0]}" not in (ROOT / "apple/Phone/App.xcconfig").read_text().splitlines():
        raise ValueError("Apple version mismatch")
    if git("rev-parse", "HEAD") != revision:
        raise ValueError("Commit mismatch")


def notes(tag, revision):
    validate(tag, revision)
    tags = git("tag", "--merged", "HEAD", "--sort=-version:refname").splitlines()
    previous = next((t for t in tags if t != tag and re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", t)
                     and git("rev-list", "-1", t) != revision), None)
    changes = git("log", "--no-merges", "--format=- %s (%h)", previous + "..HEAD" if previous else "HEAD")
    return f"MyMedia {tag}\n\nCommit `{revision}`\n\n{changes}"


if __name__ == "__main__":
    print(notes(*sys.argv[1:]))
