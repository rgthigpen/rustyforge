#!/bin/sh
# Compares what the example `limited` of forge-app prints with what Forge's own classes print, for the same sets and seeds.
#
# Usage: tools/limited/compare.sh MODE SETS_FILE ARGS...    MODE is packs (ARGS: N SEED), draft or sealed (ARGS: SEED)
#
# SETS_FILE has one set code per line. Needs FORGE_RES (Forge's res folder), FORGE_CLASSES (Forge compiled from its
# checkout, as tools/lockstep.sh makes it) and FORGE_JAR (the libraries); Forge runs with a scratch home folder.
# Writes java.txt and rust.txt into $OUT (default target/limited) and says how many lines are the same.
set -eu
mode=$1 sets=$2
shift 2
cd "$(dirname "$0")/../.."
out=${OUT:-target/limited}
mkdir -p "$out/classes" "$out/home"
jdk=${JAVA_HOME:+$JAVA_HOME/bin/}
"${jdk}javac" -nowarn -proc:none -d "$out/classes" -cp "$FORGE_CLASSES:$FORGE_JAR" tools/limited/Limited.java
list=$(paste -sd, "$sets")
(cd "$(dirname "$FORGE_RES")/../forge-gui-desktop" 2> /dev/null || true
    "${jdk}java" -Xmx2g -Djava.awt.headless=true -Duser.home="$OLDPWD/$out/home" -cp "$OLDPWD/$out/classes:$FORGE_CLASSES:$FORGE_JAR" \
        Limited "$mode" "$list" "$@" 2> /dev/null | grep '^\[S\]' > "$OLDPWD/$out/java.txt")
cargo build --release --quiet -p forge-app --example limited
target/release/examples/limited "$mode" "$list" "$@" 2> /dev/null | grep '^\[S\]' > "$out/rust.txt" || true
echo "java: $(wc -l < "$out/java.txt") lines, rust: $(wc -l < "$out/rust.txt") lines, equal: $(comm -12 "$out/java.txt" "$out/rust.txt" | wc -l)"
