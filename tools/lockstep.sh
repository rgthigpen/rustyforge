#!/bin/sh
# Records games played by Forge and replays them here, comparing every state.
#
# Usage: [PLAYERS=ai|random|mixed] tools/lockstep.sh FORGE_CHECKOUT FORGE_JAR [GAMES] [SEED] [KNOWN]
#
# PLAYERS says who plays: Forge's AI on both sides unless told otherwise, two players that do anything
# the rules allow (RandomPlayer.java), or one of each.
#
# KNOWN is a list from an earlier `forge playable --names`; half of each deck is then cards that have
# become playable since. FORGE_JAR only supplies libraries; Forge itself is compiled from the checkout
# into target/, or into $FORGE_CLASSES, which several worktrees can share. Forge runs with a scratch
# home folder, so neither the checkout nor a real Forge profile is touched. Only one recording runs at
# a time on a machine; others wait for it.
set -eu
[ -n "${5:-}" ] && known=$(cd "$(dirname "$5")" && pwd)/$(basename "$5") || known=
cd "$(dirname "$0")/.."
forge=$(cd "$1" && pwd) jar=$2 games=${3:-100} seed=${4:-1}
out=$PWD/target/lockstep
classes=${FORGE_CLASSES:-$out/classes}
jdk=${JAVA_HOME:+$JAVA_HOME/bin/}
mkdir -p "$out/home" "$out/recorder" "$classes"

if [ -z "${LOCKSTEP_LOCKED:-}" ] && command -v lockf > /dev/null; then
    cargo build --release --quiet
    LOCKSTEP_LOCKED=1 FORGE_CLASSES=$classes lockf -k "${TMPDIR:-/tmp}/rustyforge-lockstep.lock" \
        "$0" "$forge" "$jar" "$games" "$seed" "$known"
    exit
fi

if [ ! -e "$classes/compiled" ] || [ -n "$(find "$forge"/forge-*/src/main/java -name '*.java' -newer "$classes/compiled" | head -1)" ]; then
    rm -rf "$classes" && mkdir -p "$classes"
    for m in core game ai gui gui-desktop; do find "$forge/forge-$m/src/main/java" -name '*.java'; done > "$out/sources"
    "${jdk}javac" -nowarn -proc:none -encoding UTF-8 -d "$classes" -cp "$jar" @"$out/sources" 2> "$out/javac.log" ||
        { cat "$out/javac.log" >&2; exit 1; }
    touch "$classes/compiled"
fi
"${jdk}javac" -nowarn -proc:none -d "$out/recorder" -cp "$classes:$jar" tools/lockstep/Record.java tools/lockstep/RandomPlayer.java

cargo build --release --quiet
rm -rf "$out/decks" "$out/games"
target/release/forge --res "$forge/forge-gui/res" decks "$out/decks" "$games" "$seed" ${known:+"$known"}
parts=6
[ "$games" -lt 60 ] && parts=2
part=0
while [ "$part" -lt "$parts" ]; do
    mkdir -p "$out/home/$part"
    (cd "$forge/forge-gui-desktop" &&
        "${jdk}java" -Xmx2g -Djava.awt.headless=true -Duser.home="$out/home/$part" \
            -cp "$out/recorder:$classes:$jar" \
            Record "$out/decks" "$out/games" "$games" "$seed" "$part" "$parts" "${PLAYERS:-ai}") > "$out/record-$part.log" 2>&1 &
    part=$((part + 1))
done
wait
if [ "$(ls "$out/games" | wc -l)" -ne "$games" ]; then
    tail -n 20 "$out"/record-*.log >&2
    exit 1
fi
target/release/forge --res "$forge/forge-gui/res" lockstep "$out/games" ${known:+"$known"}
