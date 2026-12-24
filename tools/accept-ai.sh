#!/bin/sh
# Accepts the current AI: copies crates/rf-ai over crates/rf-ai-base, the frozen copy that `rf bench` plays
# the candidate against. Run it in the commit that accepts a change, after the benchmark said KEPT.
# The tests are not copied; the base is only played against.
set -eu
cd "$(dirname "$0")/.."
rm -rf crates/rf-ai-base/src
cp -R crates/rf-ai/src crates/rf-ai-base/src
sed -e 's/^name = "rf-ai"/name = "rf-ai-base"/' \
    -e 's/^description = .*/description = "The last accepted computer player: the frozen copy that rf bench plays the candidate against"/' \
    crates/rf-ai/Cargo.toml | awk '/^\[dev-dependencies\]/ { skip = 1; next } /^\[/ { skip = 0 } !skip' > crates/rf-ai-base/Cargo.toml
# a crate cannot name itself in its docs and paths by the old name
if grep -rn "rf_ai::" crates/rf-ai-base/src; then
    grep -rl "rf_ai::" crates/rf-ai-base/src | xargs sed -i.bak 's/rf_ai::/rf_ai_base::/g'
    find crates/rf-ai-base/src -name '*.bak' -delete
fi
printf '%s\n' '# rf-ai-base' '' 'The last accepted AI; re-copied from rf-ai when a change is accepted (`tools/accept-ai.sh`). Do not edit by hand.' \
    > crates/rf-ai-base/README.md
echo "rf-ai-base is now a copy of rf-ai"
