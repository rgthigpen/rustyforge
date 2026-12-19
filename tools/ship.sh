#!/usr/bin/env bash
# Packs Forge's cards and builds the installers for the computer this runs on.
#
#   tools/ship.sh pack                 only pack the cards, into ship/res (FORGE_RES names Forge's res folder, else
#                                      ../forge/forge-gui/res)
#   tools/ship.sh [--local-trial] [--no-pack] [ARGS...]
#                                      pack the cards (unless --no-pack: ship/res is there already), then build the
#                                      installers; they end up in target/ship/bundle. ARGS go to `cargo tauri build`.
#                                      The updater needs the key pair of docs/RELEASING.md (the public key in
#                                      crates/forge-app/tauri.ship.json, TAURI_SIGNING_PRIVATE_KEY in the
#                                      environment). --local-trial builds without the updater, for trying the installer.
#
# cargo-tauri: cargo install tauri-cli --locked --version "^2"
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
res="${FORGE_RES:-../forge/forge-gui/res}"

pack() {
  [ -d "$res/cardsfolder" ] || { echo "No Forge cards in $res: set FORGE_RES to Forge's forge-gui/res folder." >&2; exit 1; }
  rm -rf ship/res
  cargo build --release -p forge-cli
  target/release/forge --res "$res" pack ship/res
}

if [ "${1:-}" = pack ]; then
  pack
  exit 0
fi

trial=0
packing=1
args=()
for a in "$@"; do
  case "$a" in
    --local-trial) trial=1 ;;
    --no-pack) packing=0 ;;
    *) args+=("$a") ;;
  esac
done

config=crates/forge-app/tauri.ship.json
extra=()
if [ "$trial" = 1 ]; then
  # a merge patch: null takes the updater out
  extra=(--config '{"bundle":{"createUpdaterArtifacts":false},"plugins":{"updater":null}}')
elif grep -q 'REPLACE-WITH-PUBLIC-KEY' "$config"; then
  echo "$config still has the placeholder for the public key. Make the key pair first (docs/RELEASING.md)," >&2
  echo "or build with --local-trial to try the installer without the updater." >&2
  exit 1
elif [ -z "${TAURI_SIGNING_PRIVATE_KEY:-}" ]; then
  echo "TAURI_SIGNING_PRIVATE_KEY is not set: the updater files cannot be signed." >&2
  exit 1
fi

cargo tauri --version >/dev/null 2>&1 || { echo "cargo-tauri is missing: cargo install tauri-cli --locked --version \"^2\"" >&2; exit 1; }
if [ "$packing" = 1 ]; then pack; fi
[ -f ship/res/cardsfolder.pack ] || { echo "ship/res has no packed cards: run tools/ship.sh pack" >&2; exit 1; }

cd crates/forge-app
cargo tauri build --config tauri.ship.json ${extra[@]+"${extra[@]}"} ${args[@]+"${args[@]}"} -- --profile ship
