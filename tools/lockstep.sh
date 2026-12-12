#!/bin/sh
# Records games played by Forge's own AI and replays them here, comparing every state.
#
# Usage: tools/lockstep.sh FORGE_CHECKOUT FORGE_JAR [GAMES] [SEED]
#
# FORGE_JAR only supplies libraries; Forge itself is compiled from the checkout into target/. Forge
# runs with a scratch home folder, so neither the checkout nor a real Forge profile is touched.
set -eu
cd "$(dirname "$0")/.."
forge=$(cd "$1" && pwd) jar=$2 games=${3:-100} seed=${4:-1}
out=$PWD/target/lockstep
jdk=${JAVA_HOME:+$JAVA_HOME/bin/}
mkdir -p "$out/home"

if [ ! -e "$out/compiled" ] || [ -n "$(find "$forge"/forge-*/src/main/java -name '*.java' -newer "$out/compiled" | head -1)" ]; then
    rm -rf "$out/classes" && mkdir -p "$out/classes"
    for m in core game ai gui gui-desktop; do find "$forge/forge-$m/src/main/java" -name '*.java'; done > "$out/sources"
    "${jdk}javac" -nowarn -proc:none -encoding UTF-8 -d "$out/classes" -cp "$jar" @"$out/sources" 2> "$out/javac.log" ||
        { cat "$out/javac.log" >&2; exit 1; }
    touch "$out/compiled"
fi
"${jdk}javac" -nowarn -proc:none -d "$out/classes" -cp "$out/classes:$jar" tools/lockstep/Record.java

cargo build --release --quiet
rm -rf "$out/decks" "$out/games"
target/release/forge --res "$forge/forge-gui/res" decks "$out/decks" "$games" "$seed"
parts=6
[ "$games" -lt 60 ] && parts=1
part=0
while [ "$part" -lt "$parts" ]; do
    mkdir -p "$out/home/$part"
    (cd "$forge/forge-gui-desktop" &&
        "${jdk}java" -Xmx3g -Djava.awt.headless=true -Duser.home="$out/home/$part" -cp "$out/classes:$jar" \
            Record "$out/decks" "$out/games" "$games" "$seed" "$part" "$parts") > "$out/record-$part.log" 2>&1 &
    part=$((part + 1))
done
wait
if [ "$(ls "$out/games" | wc -l)" -ne "$games" ]; then
    tail -n 20 "$out"/record-*.log >&2
    exit 1
fi
target/release/forge --res "$forge/forge-gui/res" lockstep "$out/games"
