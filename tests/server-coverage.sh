#!/usr/bin/env bash
# Run from a clean checkout with the test virtualenv active.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p coverage
export MYMEDIA_WEB_COVERAGE="$PWD/coverage"
export MYMEDIA_WEB_DIR="$PWD/coverage/web"
# Browser fixtures only consume the instrumented UI, so prepare them while
# Cargo builds. Join before any integration suite opens a page.
(
  cd web
  bun run build:coverage
  : > ../coverage/units.jsonl
  bun run vitest run --config vitest.coverage.mjs
  cd ..
  python3 tests/web_scenarios.py
) &
web_pid=$!
cd server
# Build the real debug services outside the MyMedia coverage environment.
if [[ -z "${MYMEDIA_TEST_TRANSLATION_BIN:-}" ]]; then
  if [[ ! -f translation/Cargo.toml ]]; then
    echo 'Missing translation service. Run git submodule update --init -- server/translation from the repository root or set MYMEDIA_TEST_TRANSLATION_BIN.' >&2
    exit 1
  fi
  cargo build --locked --manifest-path translation/Cargo.toml --target-dir translation/target
fi
if [[ -z "${MYMEDIA_TEST_SUBTITLES_BIN:-}" ]]; then
  cargo build --locked --manifest-path subtitles/Cargo.toml --target-dir subtitles/target
  export MYMEDIA_TEST_SUBTITLES_BIN="$PWD/subtitles/target/debug/mymedia-subtitles"
fi
if [[ -z "${MYMEDIA_TEST_METADATA_BIN:-}" ]]; then
  cargo build --locked --manifest-path metadata/Cargo.toml --target-dir metadata/target
  export MYMEDIA_TEST_METADATA_BIN="$PWD/metadata/target/debug/mymedia-metadata"
fi
cargo build --locked --manifest-path integrations/Cargo.toml --target-dir integrations/target
cargo build --locked --manifest-path subscriptions/Cargo.toml --target-dir subscriptions/target
(cd integrations && cargo llvm-cov --locked --lcov --output-path ../../coverage/integrations.info)
# The embedded libraries have independent test workspaces.
for app in metadata subtitles organizer inspector subscriptions translation; do
  (cd "$app/core" && cargo llvm-cov --locked --all-features --lib --lcov --output-path "../../../coverage/$app-core.info")
done
cargo llvm-cov show-env --sh > ../coverage/cargo-env.sh
source ../coverage/cargo-env.sh
# Cargo may reuse a binary built before the coverage wrapper was enabled.
cargo clean --profile dev -p mymedia -p mymedia-core \
  -p media-format-core -p media-probe-core -p media-organizer-core \
  -p media-fingerprint-core -p mymedia-peers -p subtitle-core -p metadata-core -p subscription-core -p translation-core
cargo llvm-cov clean --profraw-only
cargo test --locked --workspace
# Keep the cached binary outside target until the clean and unit tests finish.
if [[ -n "${MYMEDIA_SERVER_CACHE:-}" && -x "$MYMEDIA_SERVER_CACHE" ]]; then
  cp "$MYMEDIA_SERVER_CACHE" target/debug/mymedia
else
  cargo build --locked -p mymedia
  if [[ -n "${MYMEDIA_SERVER_CACHE:-}" ]]; then
    cp target/debug/mymedia "$MYMEDIA_SERVER_CACHE"
  fi
fi
cd ..
wait "$web_pid"
server/target/debug/mymedia --check-images
python3 tests/startup.py
if [[ "${MYMEDIA_COVERAGE_WORKERS:-1}" == 1 ]]; then
  python3 tests/outbox.py
  python3 tests/m1.py
fi
optical=$(mktemp -d "$PWD/coverage/optical-XXXXXXXX")
trap 'rm -r "$optical"' EXIT
export MYMEDIA_DISC_HELPER="$optical/mymedia-disc"
CC=clang CFLAGS="$(pkg-config --cflags dvdnav dvdread libbluray libpng) -fprofile-instr-generate=$optical/disc-%p.profraw -fcoverage-mapping" \
  sh server/disc/build.sh "$MYMEDIA_DISC_HELPER"
clang -std=gnu11 -Wall -Wextra -Werror -O2 -fprofile-instr-generate="$optical/overlay-%p.profraw" \
  -fcoverage-mapping tests/optical/overlay.c $(pkg-config --cflags --libs dvdnav dvdread libbluray libpng) \
  -lpthread -o "$optical/overlay"
# cargo-llvm-cov exports LLVM_PROFILE_FILE, which overrides Clang's output path.
# Keep the raw formats separate and merge only their exported LCOV records.
env -u LLVM_PROFILE_FILE "$optical/overlay"
test -s "$(find "$optical" -name 'overlay-*.profraw' -print -quit)"
python3 - "$optical" <<'PY'
import json
import sys
from pathlib import Path

disc = Path("server/disc").resolve()
commands = json.loads((disc / "compile_commands.json").read_text())
assert sorted(entry["file"] for entry in commands) == ["menu.c", "read.c"]
for entry in commands:
    args = entry["arguments"]
    assert Path(entry["directory"]) == disc
    assert args[0] == "clang" and args[-2:] == ["-c", entry["file"]]
    assert f"-fprofile-instr-generate={sys.argv[1]}/disc-%p.profraw" in args
PY
if [[ "${MYMEDIA_COVERAGE_WORKERS:-1}" == 1 ]]; then
  python3 tests/containers.py --browser
else
  python3 tests/coverage_suites.py --with-migrations --workers "$MYMEDIA_COVERAGE_WORKERS"
fi
(cd server && cargo llvm-cov report --lcov --output-path ../coverage/server.info)
printf '\n' >> coverage/server.info
cat coverage/integrations.info >> coverage/server.info
llvm-profdata merge -sparse "$optical"/*.profraw -o "$optical/disc.profdata"
for app in metadata subtitles organizer inspector subscriptions translation; do
  printf '\n' >> coverage/server.info
  cat "coverage/$app-core.info" >> coverage/server.info
done
# LCOV records must stay separated even if cargo-llvm-cov omitted the last newline.
printf '\n' >> coverage/server.info
llvm-cov export -format=lcov -instr-profile="$optical/disc.profdata" "$MYMEDIA_DISC_HELPER" -object "$optical/overlay" >> coverage/server.info
python3 tests/check_coverage.py server-web
