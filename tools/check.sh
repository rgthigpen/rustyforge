#!/bin/sh
# Everything that has to pass before a change is done. Set FORGE_RES if Forge is not at ../forge.
#
# Usage: tools/check.sh [RECORDINGS]
#
# RECORDINGS is a folder of games from tools/lockstep.sh that matched before; they still have to.
set -eu
cd "$(dirname "$0")/.."
cargo fmt --check
cargo clippy --all-targets --quiet -- -D warnings
cargo test --quiet 2>&1 | grep -E '^test result: FAILED|panicked|^failures' && exit 1
cargo build --release --quiet
cargo build --profile checked --quiet
target/checked/forge stress 20000 "$(date +%s)" > target/stress.txt || { tail -n 20 target/stress.txt; exit 1; }
tail -n 1 target/stress.txt
grep -q ' 0 broke' target/stress.txt
[ -z "${1:-}" ] || target/release/forge lockstep "$1"
target/release/forge playable | sed -n 1p
echo "all checks passed"
