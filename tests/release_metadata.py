"""Exercise the tag gate without creating a tag or contacting a registry."""

import json
import subprocess
import sys
from pathlib import Path

root = Path(__file__).resolve().parents[1]
tag = "v" + json.loads((root / "web/package.json").read_text())["version"]
sha = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=root, text=True).strip()


def run(name, revision):
    return subprocess.run([sys.executable, root / "deploy/release-metadata.py", name, revision],
                          text=True, capture_output=True)


result = run(tag, sha)
assert result.returncode == 0 and sha in result.stdout and tag in result.stdout, result.stderr
for invalid in ["v00.1.0", tag + "-rc", tag + ".1", "v99999.0.0", tag[1:]]:
    assert run(invalid, sha).returncode != 0
assert run(tag, "0" * 40).returncode != 0
print("Release metadata OK")
