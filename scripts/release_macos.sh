#!/usr/bin/env bash
# Builds the Mac app on a NexaSecure Mac and adds it to the draft release.
# Run "Draft release" on GitHub first. This never publishes anything.
#   bash scripts/release_macos.sh              build, check and add to the draft
#   bash scripts/release_macos.sh --build-only build and check, upload nothing
set -euo pipefail
cd "$(dirname "$0")/.."

[[ "$(uname -s)" == Darwin ]] || { echo "Run this on a Mac."; exit 1; }
xcode-select -p >/dev/null 2>&1 || { echo "Xcode's command line tools are missing. Install them with: xcode-select --install"; exit 1; }
command -v rustup >/dev/null || { echo "Rust is missing. Install it from https://rustup.rs"; exit 1; }
command -v npx >/dev/null || { echo "Node.js is missing. Install it from https://nodejs.org"; exit 1; }
if [[ "${1:-}" != --build-only ]]; then
  command -v gh >/dev/null || { echo "GitHub's command line tool is missing. Install it from https://cli.github.com"; exit 1; }
  [[ -z "$(git status --porcelain)" ]] || { echo "There are changes that aren't committed."; exit 1; }
  git fetch -q origin main
  [[ "$(git rev-parse HEAD)" == "$(git rev-parse origin/main)" ]] || { echo "This isn't the newest main. Run: git switch main && git pull"; exit 1; }
fi

VERSION="$(node -p "require('./src-tauri/tauri.conf.json').version")"
TARGET=universal-apple-darwin
OUT="src-tauri/target/$TARGET/release/bundle"
rustup target add aarch64-apple-darwin x86_64-apple-darwin
cargo test --manifest-path src-tauri/Cargo.toml
rm -rf "$OUT"
npx --yes @tauri-apps/cli@2 build --target "$TARGET" --bundles app,dmg

APP="$OUT/macos/NexaShelf.app"
[[ "$(plutil -extract CFBundleShortVersionString raw "$APP/Contents/Info.plist")" == "$VERSION" ]] || { echo "The app has the wrong version."; exit 1; }
codesign --verify --deep --strict "$APP"
[[ "$("$APP/Contents/MacOS/nexashelf" --says-version)" == "$VERSION" ]] || { echo "The app doesn't say its version, which its own update needs."; exit 1; }
for ARCH in arm64 x86_64; do lipo "$APP/Contents/MacOS/nexashelf" -verify_arch "$ARCH"; done   # some versions of lipo take one at a time
FILE="$OUT/NexaShelf-$VERSION-macOS-universal.dmg"
mv "$OUT"/dmg/*.dmg "$FILE"
shasum -a 256 "$FILE"
[[ "${1:-}" != --build-only ]] || exit 0

[[ "$(gh release view "v$VERSION" --json isDraft -q .isDraft)" == true ]] || { echo "There's no draft for v$VERSION. Run Draft release on GitHub first."; exit 1; }
gh release upload "v$VERSION" "$FILE" --clobber
gh release edit "v$VERSION" --draft --target "$(git rev-parse HEAD)" >/dev/null   # publish from this code
echo "Added to the draft of v$VERSION. It isn't public until you publish the draft on GitHub."
