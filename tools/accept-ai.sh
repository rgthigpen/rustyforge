#!/bin/sh
# Accepts the current AI: copies crates/forge-ai over crates/forge-ai-base, the frozen copy that `forge bench` plays
# the candidate against. Run it in the commit that accepts a change, after the benchmark said KEPT.
# The tests are not copied; the base is only played against.
set -eu
cd "$(dirname "$0")/.."
rm -rf crates/forge-ai-base/src
cp -R crates/forge-ai/src crates/forge-ai-base/src
sed -e 's/^name = "forge-ai"/name = "forge-ai-base"/' \
    -e 's/^description = .*/description = "The last accepted computer player: the frozen copy that forge bench plays the candidate against"/' \
    crates/forge-ai/Cargo.toml | awk '/^\[dev-dependencies\]/ { skip = 1; next } /^\[/ { skip = 0 } !skip' > crates/forge-ai-base/Cargo.toml
# a crate cannot name itself in its docs and paths by the old name
if grep -rn "forge_ai::" crates/forge-ai-base/src; then
    grep -rl "forge_ai::" crates/forge-ai-base/src | xargs sed -i.bak 's/forge_ai::/forge_ai_base::/g'
    find crates/forge-ai-base/src -name '*.bak' -delete
fi
printf '%s\n' '# forge-ai-base' '' 'The last accepted AI; re-copied from forge-ai when a change is accepted (`tools/accept-ai.sh`). Do not edit by hand.' \
    > crates/forge-ai-base/README.md
echo "forge-ai-base is now a copy of forge-ai"
