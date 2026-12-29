#!/usr/bin/env bash
# Exercise the instrumented service through the same Rust client as the real executable.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p coverage
if ! mkdir coverage/measure.lock.d; then
  echo "Another LLVM measurement is using coverage/measure.lock.d" >&2
  exit 1
fi
trap 'rmdir coverage/measure.lock.d' EXIT
unset MYMEDIA_TEST_MEDIA MYMEDIA_TEST_RESULT MYMEDIA_TEST_GATEWAY MYMEDIA_TEST_RUNTIME MYMEDIA_TEST_INSTRUMENTED_BIN

executable() {
  jq -ers --arg name "$1" '
    [.[] | select(.reason == "compiler-artifact" and .profile.test and .target.name == $name and .executable) | .executable]
    | unique | if length == 1 then .[0] else error("expected one test executable for " + $name) end
  ' "$2"
}

cargo test --locked --test runtime --no-run --message-format=json-render-diagnostics >coverage/client.targets
client=$(executable runtime coverage/client.targets)
toolchain=nightly-2026-12-20
export RUSTC="$(rustup which --toolchain "$toolchain" rustc)"
export RUSTDOC="$(rustup which --toolchain "$toolchain" rustdoc)"
export PATH="$(dirname "$RUSTC"):$PATH"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}/instrumented"
variables=$(cargo llvm-cov show-env --branch --sh)
eval "$variables"
cargo llvm-cov clean --workspace
# The linked provider is a separate workspace. Instrument it too, and
# compile the controller only once with coverage (the lib test harness).
cargo clean -p mymedia-subscriptions
export __CARGO_LLVM_COV_RUSTC_WRAPPER_CRATE_NAMES=mymedia_subscriptions,cutover,providers
cargo test --locked --example cutover --test providers --no-run \
  --message-format=json-render-diagnostics >coverage/providers.targets
export __CARGO_LLVM_COV_RUSTC_WRAPPER_CRATE_NAMES=mymedia_subscriptions,mymedia_acquisition
cargo test --locked --lib --no-run \
  --message-format=json-render-diagnostics >coverage/service.targets
service=$(executable mymedia_acquisition coverage/service.targets)
cutover=$(executable cutover coverage/providers.targets)
providers=$(executable providers coverage/providers.targets)
"$providers" | tee coverage/providers.log
"$service" | tee coverage/service.log
"$cutover" | tee coverage/cutover.log
MYMEDIA_TEST_INSTRUMENTED_BIN="$service" "$client" | tee coverage/instrumented.log

cargo rustc --locked --manifest-path ../subscriptions/Cargo.toml --bin mymedia-discovery --features fixtures -- -Cinstrument-coverage -Zcoverage-options=branch -Ccodegen-units=1 --emit=obj="$PWD/coverage/discovery.o"
python3 ../subscriptions/tests/discovery.py "$CARGO_TARGET_DIR/debug/mymedia-discovery"
llvm="$("$RUSTC" --print sysroot)/lib/rustlib/$("$RUSTC" -vV | awk '/^host:/ {print $2}')/bin"
"$llvm/llvm-profdata" merge -sparse "$CARGO_TARGET_DIR"/*.profraw -o coverage/subscriptions.profdata
for format in text lcov; do
  extension=json
  if [[ "$format" == lcov ]]; then extension=lcov; fi
  "$llvm/llvm-cov" export -format="$format" -instr-profile=coverage/subscriptions.profdata \
    -ignore-filename-regex='/tests/' "$service" -object "$cutover" -object "$providers" -object "$PWD/coverage/discovery.o" "$PWD/src" "$PWD/examples" "$(cd ../subscriptions && pwd)/src" > "coverage/subscriptions.$extension"
done
