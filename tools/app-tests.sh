#!/usr/bin/env bash
# The tests of the app and of online play, in parts that run side by side (release.yml).
#
#   tools/app-tests.sh PART [ARGS...]    run one part; ARGS go to the tests (`--list` only names them)
#   tools/app-tests.sh parts             the parts, as a JSON list
#
# Only the long files are named here. `rest` is whatever no other part names, so a new file is never left out.
set -euo pipefail
cd "$(dirname "$0")/.."

parts="hidden watched events saved online rooms rest"

# the files of a part
files() {
  case "$1" in
    hidden | watched) echo leaks ;;
    events) echo event_online commander_draft ;;
    saved) echo saved tour ;;
    online) echo online server_restart ;;
    rooms) echo room_matches fair server ;;
  esac
}

app() { cargo test -p rf-app --no-default-features --no-fail-fast "$@"; }

part="${1:-}"
shift || true
case "$part" in
  parts)
    printf '["%s"]\n' "${parts// /\",\"}"
    ;;
  # leaks.rs is the longest: those who watch in one part, everything else of it in the other
  hidden) app --test leaks -- --skip to_a_watcher "$@" ;;
  watched) app --test leaks -- to_a_watcher "$@" ;;
  events | saved | online | rooms)
    tests=()
    for name in $(files "$part"); do tests+=(--test "$name"); done
    app "${tests[@]}" -- "$@"
    ;;
  rest)
    long=" "
    for p in $parts; do long+="$(files "$p") "; done
    tests=()
    for file in crates/rf-app/tests/*.rs; do
      name="$(basename "$file" .rs)"
      [[ "$long" == *" $name "* ]] || tests+=(--test "$name")
    done
    failed=0
    app --lib --bins --examples "${tests[@]}" -- "$@" || failed=1
    app --doc -- "$@" || failed=1
    cargo test -p rf-net --no-default-features --no-fail-fast -- "$@" || failed=1
    exit "$failed"
    ;;
  *)
    echo "No such part: '$part'. The parts: $parts" >&2
    exit 2
    ;;
esac
