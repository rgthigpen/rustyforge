#!/bin/sh
# Everything that has to pass before a change is done. Set FORGE_RES if Forge is not at ../forge.
#
# Usage: tools/check.sh [RECORDINGS [full]]
#
# RECORDINGS is a folder of games from tools/lockstep.sh that matched before; they still have to. With
# "full" so do those that tools/pack.sh has put into RECORDINGS/packed. Nothing is pushed without that.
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
case ${2:-} in '' | full) ;; *) echo "the second argument can only be full" >&2 && exit 2 ;; esac
[ -z "${1:-}" ] || target/release/forge lockstep "$1"
if [ "${2:-}" = full ]; then
    bad=0 packs=0 games=
    trap '[ -z "$games" ] || rm -r "$games"' EXIT
    for pack in "$1"/packed/*.tar.zst; do
        [ -e "$pack" ] || { echo "there is nothing in $1/packed" >&2; exit 1; }
        games=$(mktemp -d "$PWD/target/unpacked.XXXXXX")
        zstd -dcq --long=27 "$pack" | tar xf - -C "$games"
        # a pack that was cut off has fewer games than its name says
        [ "$(ls "$games" | wc -l | tr -d ' ')" = "$(basename "$pack" .tar.zst | sed 's/.*-//')" ] ||
            { echo "$pack is not complete" >&2; exit 1; }
        echo "$(basename "$pack"):"
        target/release/forge lockstep "$games" || bad=$((bad + 1))
        rm -r "$games"
        games= packs=$((packs + 1))
    done
    echo "$packs packs, $bad with differences"
    [ "$bad" = 0 ]
fi
# the recorder is only compiled where Forge is, so that a change that breaks it is noticed there
classes=${FORGE_CLASSES:-target/lockstep/classes}
if [ -e "$classes/compiled" ] && [ -n "${FORGE_JAR:-}" ]; then
    mkdir -p target/recorder-check
    "${JAVA_HOME:+$JAVA_HOME/bin/}javac" -nowarn -proc:none -d target/recorder-check -cp "$classes:$FORGE_JAR" \
        tools/lockstep/*.java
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
