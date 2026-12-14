#!/usr/bin/env bash
# Run from a clean checkout with the test virtualenv active.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p coverage
export MYMEDIA_WEB_COVERAGE="$PWD/coverage"
export MYMEDIA_WEB_DIR="$PWD/coverage/web"
(cd web && bun run build:coverage)
cd server
cargo llvm-cov show-env --sh > ../coverage/cargo-env.sh
source ../coverage/cargo-env.sh
# Cargo may reuse a binary built before the coverage wrapper was enabled.
cargo clean --profile dev -p mymedia -p mymedia-core
cargo llvm-cov clean --profraw-only
cargo test --locked --workspace
cargo build --locked -p mymedia
cd ..
server/target/debug/mymedia --check-images
python3 tests/startup.py
python3 tests/outbox.py
python3 tests/m1.py
python3 tests/containers.py --browser
(cd server && cargo llvm-cov report --lcov --output-path ../coverage/server.info)
python3 tests/check_coverage.py server-web
