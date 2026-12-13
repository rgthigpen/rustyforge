#!/bin/sh
# Everything that has to pass before a change is done. Set FORGE_RES if Forge is not at ../forge.
#
# Usage: tools/check.sh [RECORDINGS]
#
# RECORDINGS is a folder of games from tools/lockstep.sh that matched before; they still have to.
# With FORGE_JAR, and FORGE_CLASSES if tools/lockstep.sh was told where to put Forge's classes, this
# also compiles the recorder.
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
# the recorder is only compiled where Forge is, so that a change that breaks it is noticed there
classes=${FORGE_CLASSES:-target/lockstep/classes}
if [ -e "$classes/compiled" ] && [ -n "${FORGE_JAR:-}" ]; then
    mkdir -p target/recorder-check
    "${JAVA_HOME:+$JAVA_HOME/bin/}javac" -nowarn -proc:none -d target/recorder-check -cp "$classes:$FORGE_JAR" \
        tools/lockstep/Record.java tools/lockstep/RandomPlayer.java tools/lockstep/RecordTest.java
    echo "the recorder compiles"
    here=$PWD res=${FORGE_RES:-../forge/forge-gui/res}
    mkdir -p target/recorder-check/home
    (cd "$res/../../forge-gui-desktop" && "${JAVA_HOME:+$JAVA_HOME/bin/}java" -Xmx2g -Djava.awt.headless=true \
        -Duser.home="$here/target/recorder-check/home" -cp "$here/target/recorder-check:$(cd "$here" && cd "$classes" && pwd):$FORGE_JAR" \
        RecordTest) > target/recorder-check/test.txt 2>&1 || true
    tail -n 1 target/recorder-check/test.txt
    grep -q '^the recorder forgets what it takes back$' target/recorder-check/test.txt
else
    echo "the recorder was not compiled: set FORGE_CLASSES and FORGE_JAR as tools/lockstep.sh has them"
fi
target/release/forge playable | sed -n 1p
echo "all checks passed"
