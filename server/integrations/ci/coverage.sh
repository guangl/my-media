#!/usr/bin/env bash
set -euo pipefail
export PATH="$(dirname "$(rustup which --toolchain nightly-2026-12-20 rustc)"):$PATH"
output="$PWD/coverage"
(
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}/instrumented"
mkdir -p coverage
vars=$(cargo llvm-cov show-env --branch --sh)
eval "$vars"
cargo llvm-cov clean --workspace
cargo test --locked --no-run --message-format=json-render-diagnostics > coverage/targets.jsonl
harness=$(jq -ers '[.[] | select(.reason == "compiler-artifact" and .profile.test and .executable) | .executable] | unique | if length == 1 then .[0] else error("expected integration test executable") end' coverage/targets.jsonl)
"$harness" | tee coverage/tests.log
MYMEDIA_ADAPTER_HARNESS=1 MYMEDIA_ADAPTER_ONLY=1 MYMEDIA_TEST_INTEGRATIONS_BIN="$harness" \
    python3 ../../tests/service_egress.py | tee -a coverage/tests.log
cargo llvm-cov report --json --output-path coverage/results.json --ignore-filename-regex '/tests/|/build.rs$|/out/'
)

# The host-side adapter is a separate package in the main workspace.
(
cd ..
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}/peer-instrumented"
vars=$(cargo llvm-cov show-env --branch --sh)
eval "$vars"
cargo llvm-cov clean -p mymedia-peers
cargo test --locked -p mymedia-peers --lib
cargo llvm-cov report -p mymedia-peers --json --output-path "$output/peers.json" --ignore-filename-regex '/tests/|/build.rs$|/out/'
)

python3 - <<'PY'
import json
import re
from pathlib import Path

log = Path("coverage/tests.log").read_text()
passed = set(re.findall(r"^test ([\w:]+) \.\.\. ok$", log, re.MULTILINE))
passed.update(re.findall(r"^SCENARIO ([\w.]+)$", log, re.MULTILINE))
cases = json.loads(Path("ci/scenarios.json").read_text())
if not cases or len(set(cases)) != len(cases) or set(cases) - passed:
    raise SystemExit(f"Invalid scenario list or missing tests: {set(cases) - passed}")
print(f"scenarios: {len(cases)}/{len(cases)}")
for source, report in (("src", "results"), ("../crates/peers/src", "peers")):
    data = json.loads(Path(f"coverage/{report}.json").read_text())["data"][0]
    files = {Path(f["filename"]).resolve() for f in data["files"]}
    expected = {path.resolve() for path in Path(source).rglob("*.rs")}
    if not expected or files != expected:
        raise SystemExit(f"Coverage file mismatch: {files ^ expected}")
    for name in ("lines", "functions", "branches", "regions", "instantiations"):
        metric = data["totals"][name]
        print(f"{report} {name}: {metric['covered']}/{metric['count']}")
        if not metric["count"] or metric["covered"] != metric["count"]:
            raise SystemExit(f"Incomplete {name} coverage")
PY
