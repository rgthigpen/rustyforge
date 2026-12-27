#!/bin/sh
# Records games played by Forge and replays them here, comparing every state.
#
# With PUZZLES=1 nothing is played: Forge sets up each of its puzzles, and `rf puzzles` compares how it
# sets them up with that. GAMES, SEED and KNOWN do not count then.
#
# Usage: [DECIDES=ai|random|mixed] [OFFERS=true] [HAND=n] tools/lockstep.sh FORGE_CHECKOUT FORGE_JAR [GAMES] [SEED] [KNOWN]
#
# DECIDES says who decides: Forge's AI for every player unless told otherwise, players that do anything
# the rules allow (RandomPlayer.java), or the two in turns around the table.
#
# With COMMANDER=1 in the environment everybody has a commander, and PLAYERS=N makes it N players. With PLANECHASE=1,
# or a line `# planechase` in KNOWN (which `pc record` cannot pass on otherwise), everybody has a planar deck and it is a
# game of Planechase; the planes among the new cards are in them.
#
# With OFFERS=true the recordings also have what each player could have done whenever they had priority,
# which is compared with what is possible here. HAND says how many cards they start with and can keep.
#
# KNOWN is a list from an earlier `rf playable --names`; half of each deck is then cards that have
# become playable since. FORGE_JAR only supplies libraries; Forge itself is compiled from the checkout
# into target/, or into $FORGE_CLASSES, which several worktrees can share. Forge runs with a scratch
# home folder, so neither the checkout nor a real Forge profile is touched. Only one recording runs at
# a time on a machine; others wait for it.
set -eu
# not only for the recorder, which would be late to say so
case ${DECIDES:-ai} in ai | random | mixed) ;; *) echo "DECIDES is ai, random or mixed" >&2 && exit 2 ;; esac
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

if [ -n "${PUZZLES:-}" ]; then
    "${jdk}javac" -nowarn -proc:none -d "$out/recorder" -cp "$classes:$jar" tools/lockstep/Puzzles.java
    cargo build --release --quiet
    rm -rf "$out/puzzles"
    (
        cd "$forge/forge-gui-desktop"
        "${jdk}java" -Xmx4g -Djava.awt.headless=true -Duser.home="$out/home" -cp "$out/recorder:$classes:$jar" \
            Puzzles "$forge/forge-gui/res/puzzle" "$out/puzzles"
    ) > "$out/puzzles.log" 2>&1 || { tail -n 40 "$out/puzzles.log" >&2; exit 1; }
    grep -E '^[^ ]+: |could not be set up$' "$out/puzzles.log" || true
    target/release/rf --res "$forge/forge-gui/res" puzzles --java "$out/puzzles"
    exit
fi

cargo build --release --quiet
rm -rf "$out/decks" "$out/games"
target/release/rf --res "$forge/forge-gui/res" decks "$out/decks" "$games" "$seed" ${known:+"$known"} \
    --players "${PLAYERS:-2}" ${COMMANDER:+--commander} ${PLANECHASE:+--planechase}
parts=6
[ "$games" -lt 60 ] && parts=2
# Java does not let go of everything once a game is over, so each process only plays some 50 of them
rounds=$(((games + parts * 50 - 1) / (parts * 50)))
part=0
while [ "$part" -lt "$parts" ]; do
    mkdir -p "$out/home/$part"
    (
        cd "$forge/forge-gui-desktop"
        round=0
        while [ "$round" -lt "$rounds" ]; do
            # whatever goes wrong shows in the number of games
            "${jdk}java" -Xmx2g -Djava.awt.headless=true -Duser.home="$out/home/$part" -Ddecides="${DECIDES:-ai}" -Doffers="${OFFERS:-false}" ${HAND:+-Dhand="$HAND"} \
                -cp "$out/recorder:$classes:$jar" \
                Record "$out/decks" "$out/games" "$games" "$seed" "$((round * parts + part))" "$((rounds * parts))" "${PLAYERS:-2}" ${COMMANDER:+commander} || true
            round=$((round + 1))
        done
    ) > "$out/record-$part.log" 2>&1 &
    part=$((part + 1))
done
wait
if [ "$(ls "$out/games" | wc -l)" -ne "$games" ]; then
    tail -n 20 "$out"/record-*.log >&2
    exit 1
fi
target/release/rf --res "$forge/forge-gui/res" lockstep "$out/games" ${known:+"$known"}
