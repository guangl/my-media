#!/usr/bin/env bash
# Use the same FFmpeg and PostgreSQL fixtures as the server playback suite.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p coverage
if [[ "${MYMEDIA_SERVER_BUILT:-}" != 1 || ! -x server/target/debug/mymedia ]]; then
  cargo build --locked --manifest-path server/Cargo.toml -p mymedia
fi
export MYMEDIA_SWIFT_PROBE=1 MYMEDIA_APPLE_COVERAGE=1
python3 tests/m3.py
report=$(cd apple && swift test --show-codecov-path --disable-automatic-resolution)
dir=$(dirname "$report")
bin=$(dirname "$dir")
bundle=$(find "$bin" -maxdepth 1 -name '*.xctest' -print -quit)
test_binary="$bundle/Contents/MacOS/$(basename "$bundle" .xctest)"
profile="$dir/default.profdata"
# SwiftPM replaces its last profile. Preserve each run and merge data from
# the same test binary after the optional database-backed suites finish.
profiles=()
if [[ -n "${MYMEDIA_PEOPLE_TEST_DATABASE_URL:-}" ]]; then
  cp "$profile" coverage/playback.profdata
  profiles+=(coverage/playback.profdata)
  MYMEDIA_TEST_DATABASE_URL="$MYMEDIA_PEOPLE_TEST_DATABASE_URL" \
    MYMEDIA_TEST_APPLE_PEOPLE=1 python3 tests/movie_sets.py
fi
if [[ -n "${MYMEDIA_ORDER_TEST_DATABASE_URL:-}" ]]; then
  cp "$profile" coverage/pre-order.profdata
  profiles+=(coverage/pre-order.profdata)
  MYMEDIA_TEST_DATABASE_URL="$MYMEDIA_ORDER_TEST_DATABASE_URL" \
    MYMEDIA_TEST_APPLE_ORDER=1 python3 tests/versions.py
fi
if (( ${#profiles[@]} )); then
  xcrun llvm-profdata merge "${profiles[@]}" "$profile" -o coverage/apple.profdata
  profile=coverage/apple.profdata
fi
xcrun llvm-cov export -format=lcov -instr-profile="$profile" \
  "$test_binary" -object "$bin/MyMedia" "$PWD/apple/Sources" > coverage/apple.info
python3 tests/check_coverage.py apple
