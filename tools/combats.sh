#!/bin/sh
# Asks Forge which attacks and blocks are allowed on small random boards, and compares that with the engine.
#
# Usage: [FORGE_CLASSES=DIR] tools/combats.sh FORGE_CHECKOUT FORGE_JAR [BOARDS] [SEED]
#
# The boards are full of cards that force, forbid, limit and tax attacks and blocks. No game is played, so this covers
# those rules far better than recorded games do: 5000 boards take about two minutes. On each of them at most 64 attacks
# and 64 groups of blocks are tried, and Forge's AI declares blocks once. FORGE_CLASSES is what tools/lockstep.sh
# compiles and has to be there already; see there for the rest.
set -eu
cd "$(dirname "$0")/.."
forge=$(cd "$1" && pwd) jar=$2 boards=${3:-5000} seed=${4:-1}
out=$PWD/target/combats
classes=${FORGE_CLASSES:-$PWD/target/lockstep/classes}
jdk=${JAVA_HOME:+$JAVA_HOME/bin/}
[ -e "$classes/compiled" ] || { echo "run tools/lockstep.sh first, it compiles Forge into $classes" >&2; exit 2; }
mkdir -p "$out/home" "$out/classes"
"${jdk}javac" -nowarn -proc:none -d "$out/classes" -cp "$classes:$jar" tools/lockstep/Combats.java
cargo build --release --quiet
target/release/forge --res "$forge/forge-gui/res" playable --names > "$out/names.txt"
rm -f "$out"/boards-*.txt
part=0
# Forge keeps what its AI played in memory, so each process gets only so many
while [ "$boards" -gt 0 ]; do
    n=$((boards < 3000 ? boards : 3000))
    (cd "$forge/forge-gui-desktop" &&
        "${jdk}java" -Xmx2g -Djava.awt.headless=true -Duser.home="$out/home" -cp "$out/classes:$classes:$jar" \
            Combats "$out/names.txt" "$n" "$((seed * 1000 + part))" "$out/boards-$part.txt") > "$out/java.log" 2>&1 ||
        { tail -n 20 "$out/java.log" >&2; exit 1; }
    boards=$((boards - n)) part=$((part + 1))
done
target/release/forge --res "$forge/forge-gui/res" combats "$out"/boards-*.txt
