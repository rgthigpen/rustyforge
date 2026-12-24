#!/usr/bin/env bash
# What the Release workflow does with the installers that `cargo tauri build` made (see docs/RELEASING.md).
#
#   tools/release.sh collect BUNDLE_DIR OUT VERSION ARCH
#       copy the installers and the updater files from a bundle folder (target/.../ship/bundle) to OUT, the macOS
#       updater archive named by VERSION and ARCH (aarch64 or x64) because both have the same name
#   tools/release.sh latest DIR TAG [BASE_URL]
#       write DIR/latest.json for the updater from the signed files in DIR; the files are expected at
#       BASE_URL/TAG/ (default: the releases of rustyforge on GitHub)
#   tools/release.sh notes OUT
#       write OUT, the release's description: what changed since the last release, one line a commit
set -euo pipefail

case "${1:-}" in
  collect)
    bundle="$2" out="$3" version="$4" arch="$5"
    mkdir -p "$out"
    shopt -s nullglob
    # only a Mac build with the updater makes these
    for f in "$bundle"/macos/RustyForge.app.tar.gz "$bundle"/macos/RustyForge.app.tar.gz.sig; do
      [ -e "$f" ] || continue
      cp "$f" "$out/RustyForge_${version}_${arch}.app.tar.gz${f##*.tar.gz}"
    done
    for f in "$bundle"/dmg/*.dmg "$bundle"/nsis/*-setup.exe* "$bundle"/appimage/*.AppImage*; do
      cp "$f" "$out/"
    done
    ls -l "$out"
    ;;
  latest)
    dir="$2" tag="$3" base="${4:-https://github.com/rgthigpen/rustyforge/releases/download}"
    platforms='{}'
    for sig in "$dir"/*.sig; do
      file="$(basename "${sig%.sig}")"
      case "$file" in
        *_aarch64.app.tar.gz) key=darwin-aarch64 ;;
        *_x64.app.tar.gz) key=darwin-x86_64 ;;
        *-setup.exe) key=windows-x86_64 ;;
        *.AppImage) key=linux-x86_64 ;;
        *) echo "no platform for $file" >&2; exit 1 ;;
      esac
      platforms="$(jq --arg key "$key" --arg url "$base/$tag/$file" --rawfile sig "$sig" \
        '. + {($key): {signature: ($sig | rtrimstr("\n")), url: $url}}' <<<"$platforms")"
    done
    jq -n --arg version "${tag#v}" --arg date "$(date -u +%Y-%m-%dT%H:%M:%SZ)" --argjson platforms "$platforms" \
      '{version: $version, pub_date: $date, platforms: $platforms}' >"$dir/latest.json"
    cat "$dir/latest.json"
    ;;
  notes)
    out="$2"
    since="$(git describe --tags --abbrev=0 HEAD 2>/dev/null || true)"
    range="${since:+$since..}HEAD"
    {
      echo "${since:+What changed since $since:}"
      echo
      # the version commits, the README and the release machinery say nothing new about the game
      git log --no-merges --format='- %s' "$range" | grep -vE '^- (Version [0-9]|README|Release:|Releases?:|wip|throwaway)' || true
    } >"$out"
    cat "$out"
    ;;
  *)
    sed -n '2,/^set /p' "$0" | sed '$d' >&2
    exit 2
    ;;
esac
