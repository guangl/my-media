#!/usr/bin/env bash
# Use the same FFmpeg and PostgreSQL fixtures as the server playback suite.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p coverage
if [[ "${MYMEDIA_SERVER_BUILT:-}" != 1 || ! -x server/target/debug/mymedia ]]; then
  cargo build --locked --manifest-path server/Cargo.toml -p mymedia
fi
export MYMEDIA_SWIFT_PROBE=1 MYMEDIA_APPLE_COVERAGE=1
report=$(cd apple && swift test --show-codecov-path --disable-automatic-resolution)
dir=$(dirname "$report")
profile="$dir/default.profdata"
MYMEDIA_SWIFT_PROFILE="$profile" python3 tests/m3.py
bin=$(dirname "$dir")
bundle=$(find "$bin" -maxdepth 1 -name '*.xctest' -print -quit)
test_binary="$bundle/Contents/MacOS/$(basename "$bundle" .xctest)"
# SwiftPM replaces its last profile. Preserve each run and merge data from
# the same test binary after the optional database-backed suites finish.
profiles=(coverage/live.profdata)
if [[ -n "${MYMEDIA_PEOPLE_TEST_DATABASE_URL:-}" ]]; then
  cp "$profile" coverage/offline.profdata
  profiles+=(coverage/offline.profdata)
  MYMEDIA_TEST_DATABASE_URL="$MYMEDIA_PEOPLE_TEST_DATABASE_URL" \
    MYMEDIA_TEST_APPLE_PEOPLE=1 python3 tests/movie_sets.py
fi
if [[ -n "${MYMEDIA_ORDER_TEST_DATABASE_URL:-}" ]]; then
  cp "$profile" coverage/pre-order.profdata
  profiles+=(coverage/pre-order.profdata)
  MYMEDIA_TEST_DATABASE_URL="$MYMEDIA_ORDER_TEST_DATABASE_URL" \
    MYMEDIA_TEST_APPLE_ORDER=1 python3 tests/versions.py
fi
xcrun llvm-profdata merge "${profiles[@]}" "$profile" -o coverage/apple.profdata
xcrun llvm-cov export -format=lcov -instr-profile=coverage/apple.profdata \
  "$test_binary" -object "$bin/MyMedia" "$PWD/apple/Sources" > coverage/apple.info
python3 tests/check_coverage.py apple
