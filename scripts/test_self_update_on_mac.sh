#!/usr/bin/env bash
# NexaShelf updating itself on a Mac that people use. Two test builds with their own
# identifier and settings work in a temporary folder. The NexaShelf in Applications isn't
# touched. A test window opens and closes a few times.
#   bash scripts/test_self_update_on_mac.sh
set -euo pipefail
cd "$(dirname "$0")/.."

[[ "$(uname -s)" == Darwin ]] || { echo "Run this on a Mac."; exit 1; }
export LAUNCHER_BUNDLE=com.nexasecure.launcher.test
export FROM="$(node -p "require('./src-tauri/tauri.conf.json').version")"
export TO="$(node -p "process.env.FROM.replace(/\d+\$/, (n) => +n + 1)")"
export CARGO_TARGET_DIR="$PWD/src-tauri/target/self-update"
T="$(mktemp -d /tmp/nexashelf-update.XXXXXX)"
mkdir "$T/Apps" "$T/new"
for V in "$FROM" "$TO"; do
  npx --yes @tauri-apps/cli@2 build --debug --bundles app --config "{\"version\":\"$V\",\"identifier\":\"$LAUNCHER_BUNDLE\"}"
  [[ "$V" == "$FROM" ]] && TO_FOLDER="$T/Apps" || TO_FOLDER="$T/new"
  ditto "$CARGO_TARGET_DIR/debug/bundle/macos/NexaShelf.app" "$TO_FOLDER/NexaShelf.app"
done
hdiutil create -quiet -srcfolder "$T/new" -volname NexaShelf "$T/new.dmg"
node scripts/try_self_update.mjs "$T/Apps/NexaShelf.app" "$T/new.dmg"
rm -rf "$T"
