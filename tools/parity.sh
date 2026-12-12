#!/bin/sh
# Compares this parser with Forge's own on every card script. Prints nothing but a count if they agree.
#
# Usage: tools/parity.sh FORGE_CHECKOUT FORGE_JAR
#
# FORGE_JAR is any forge-gui-desktop-*-jar-with-dependencies.jar; only its libraries are used.
# Forge's classes are compiled from the checkout into target/, so the checkout stays untouched.
set -eu
cd "$(dirname "$0")/.."
forge=$1 jar=$2 out=target/parity
jdk=${JAVA_HOME:+$JAVA_HOME/bin/}

rm -rf "$out" && mkdir -p "$out/classes"
find "$forge/forge-core/src/main/java" "$forge/forge-game/src/main/java" -name '*.java' > "$out/sources"
"${jdk}javac" -nowarn -proc:none -encoding UTF-8 -d "$out/classes" -cp "$jar" @"$out/sources" 2> "$out/javac.log" ||
    { cat "$out/javac.log" >&2; exit 1; }
"${jdk}javac" -nowarn -proc:none -d "$out/classes" -cp "$out/classes:$jar" tools/parity/Dump.java

"${jdk}java" -cp "$out/classes:$jar" Dump "$forge/forge-gui/res" | LC_ALL=C sort > "$out/java.tsv"
cargo build --release --quiet
target/release/forge --res "$forge/forge-gui/res" dump | LC_ALL=C sort > "$out/rust.tsv"

echo "$(wc -l < "$out/java.tsv") values from Java, $(wc -l < "$out/rust.tsv") from Rust"
if diff "$out/java.tsv" "$out/rust.tsv" > "$out/diff"; then
    echo "identical"
else
    echo "$(grep -c '^[<>]' "$out/diff") differing lines, in $out/diff (< Java, > Rust)"
    exit 1
fi
