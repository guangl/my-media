#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
export MYMEDIA_TEST_METADATA_BIN="${MYMEDIA_TEST_METADATA_BIN:-$PWD/../metadata/target/debug/mymedia-metadata}"
if [[ ! -x "$MYMEDIA_TEST_METADATA_BIN" ]]; then
  echo "Set MYMEDIA_TEST_METADATA_BIN to the debug mymedia-metadata executable" >&2
  exit 1
fi
unset MYMEDIA_TEST_MEDIA MYMEDIA_TEST_RESULT MYMEDIA_TEST_GATEWAY MYMEDIA_TEST_RUNTIME MYMEDIA_TEST_INSTRUMENTED_BIN
mkdir -p coverage
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
(cd ../subscriptions && bash ci/coverage.sh)
cargo test --locked --lib --example cutover
for suite in compatibility metadata runtime; do
  cargo test --locked --test "$suite" -- --include-ignored | tee "coverage/$suite.log"
done
bash ci/measure.sh
cargo test --locked --test coverage -- --include-ignored --nocapture
