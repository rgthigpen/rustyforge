#!/bin/sh
# Packs recorded games that are only replayed before a push. They take about a hundredth of the space.
#
# Usage: tools/pack.sh RECORDINGS KEEP
#
# KEEP is a list of games that stay as they are, as from `forge fewest`. All others are put into
# RECORDINGS/packed, 1000 in each file, whose name ends in how many it has. tools/check.sh RECORDINGS
# full unpacks them. A game is only taken out of RECORDINGS once it was read back from its pack and is
# still the same.
set -eu
[ $# = 2 ] && [ -d "$1" ] && [ -s "$2" ] || { sed -n 2,11p "$0" >&2; exit 2; }
keep=$(cd "$(dirname "$2")" && pwd)/$(basename "$2")
cd "$1"
mkdir -p packed
work=$(mktemp -d packed/work.XXXXXX)
trap 'rm -r "$work"' EXIT
cut -d ' ' -f 1 "$keep" | sed 's/$/.txt/' | sort > "$work/keep"
find . -maxdepth 1 -name '*.txt' | sed 's|^\./||' | sort | comm -23 - "$work/keep" | sort -n > "$work/rest"
split -l 1000 "$work/rest" "$work/part."
for part in "$work"/part.*; do
    [ -e "$part" ] || { echo "nothing to pack"; exit 0; }
    n=$(wc -l < "$part" | tr -d ' ')
    out=packed/$(head -1 "$part" | sed 's/\.txt$//')-$n.tar.zst
    [ ! -e "$out" ] || { echo "$out is there already" >&2; exit 1; }
    COPYFILE_DISABLE=1 tar cf - -T "$part" | zstd -q -10 --long=27 -T0 > "$work/out"
    mkdir "$work/back"
    zstd -dcq --long=27 "$work/out" | tar xf - -C "$work/back"
    while read -r game; do cmp "$game" "$work/back/$game"; done < "$part"
    rm -r "$work/back"
    mv "$work/out" "$out"
    while read -r game; do rm "$game"; done < "$part"
    echo "$out"
done
