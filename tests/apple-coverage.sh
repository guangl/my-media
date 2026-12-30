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
export MYMEDIA_SWIFT_PROFILE="$dir/default.profdata"
profiles=(coverage/live.profdata coverage/offline.profdata)
pids=()
# Without prebuilt products, m3 builds the test bundle before other suites use it.
if [[ "${MYMEDIA_SWIFT_BUILT:-}" == 1 ]]; then
  python3 tests/m3.py &
  pids+=("$!")
else
  python3 tests/m3.py
fi
if [[ -n "${MYMEDIA_PEOPLE_TEST_DATABASE_URL:-}" ]]; then
  cargo build --locked --manifest-path server/metadata/Cargo.toml
  profiles+=(coverage/people.profdata)
  MYMEDIA_TEST_DATABASE_URL="$MYMEDIA_PEOPLE_TEST_DATABASE_URL" \
    MYMEDIA_TEST_APPLE_PEOPLE=1 python3 tests/movie_sets.py &
  pids+=("$!")
fi
if [[ -n "${MYMEDIA_ORDER_TEST_DATABASE_URL:-}" ]]; then
  profiles+=(coverage/order.profdata)
  MYMEDIA_TEST_DATABASE_URL="$MYMEDIA_ORDER_TEST_DATABASE_URL" \
    MYMEDIA_TEST_APPLE_ORDER=1 python3 tests/versions.py &
  pids+=("$!")
fi
failed=0
for pid in "${pids[@]:-}"; do
  [[ -n "$pid" ]] || continue
  wait "$pid" || failed=1
done
if (( failed )); then exit 1; fi
bin=$(dirname "$dir")
# SwiftPM may emit separate test products or a single package test bundle.
objects=()
for bundle in "$bin"/*.xctest; do
  binary="$bundle/Contents/MacOS/$(basename "$bundle" .xctest)"
  if [[ -x "$binary" ]]; then objects+=(-object "$binary"); fi
done
(( ${#objects[@]} > 0 ))
xcrun llvm-profdata merge "${profiles[@]}" -o coverage/apple.profdata
xcrun llvm-cov export -format=lcov -instr-profile=coverage/apple.profdata \
  "$bin/MyMedia" "${objects[@]}" "$PWD/apple/Sources" > coverage/apple.info
python3 tests/check_coverage.py apple
