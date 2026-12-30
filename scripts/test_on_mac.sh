#!/usr/bin/env bash
# The tests that are safe on a Mac that people use. They work on copies in a
# temporary folder: nothing is installed, no real notes are opened, and no
# running app is closed.
#   bash scripts/test_on_mac.sh
set -euo pipefail
cd "$(dirname "$0")/.."

[[ "$(uname -s)" == Darwin ]] || { echo "Run this on a Mac."; exit 1; }
test_it() { cargo test --manifest-path src-tauri/Cargo.toml "$@"; }
T="$(mktemp -d /tmp/nexashelf-test.XXXXXX)"
test_it

# An app that asks about unsaved work stays open. Shows a small window for a moment.
mkdir -p "$T/Refuses.app/Contents/MacOS"
swiftc scripts/refuses/Refuses.swift -o "$T/Refuses.app/Contents/MacOS/Refuses"
REFUSES="$T/Refuses.app" test_it keeps_unsaved_work -- --ignored --nocapture

# A copy of NexaJot, run by a copy of Node.js that is named Claude.
ditto "/Applications/NexaJot by NexaSecureAI.app" "$T/NexaJot.app"
mkdir -p "$T/Claude.app/Contents/MacOS"
cp "$(node -p process.execPath)" "$T/Claude.app/Contents/MacOS/Claude"
"$T/Claude.app/Contents/MacOS/Claude" --version
COPY="$T/NexaJot.app" STAND_IN="$T/Claude.app/Contents/MacOS/Claude" test_it closes_a_copy -- --ignored --nocapture
echo "All tests passed. The copies are in $T."
