#!/bin/bash
# Builds her for macOS and wraps the binary in Wakuwaku.app, so macOS gives
# her a stable identity (notifications, permissions, login item, Keychain).
#
#   scripts/build-mac.sh [debug|release] [--without-mail]
#
# The app lands in src-tauri/target/<profile>/bundle/macos/Wakuwaku.app,
# or under bundle/macos-no-mail for her optional build.
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT="$PWD"
PROFILE=debug
case "${1:-}" in
  debug|release) PROFILE=$1; shift ;;
esac
BUILD=(--locked -p wakuwaku)
BUNDLE=macos
if [ "${1:-}" = "--without-mail" ]; then
  BUILD+=(--no-default-features --features custom-protocol)
  BUNDLE=macos-no-mail
  shift
fi
if [ "$#" -ne 0 ]; then
  echo "usage: $0 [debug|release] [--without-mail]" >&2
  exit 2
fi

export PATH="$HOME/.cargo/bin:$PATH"

cd "$ROOT/src-tauri"
if [ "$PROFILE" = "release" ]; then
  # WAKUWAKU_ASSET=1: build.rs leaves the source tree out (data.rs), so a
  # release build run from here is not tied to this checkout.
  WAKUWAKU_ASSET=1 cargo build "${BUILD[@]}" --release
  TARGET="target/release"
else
  cargo build "${BUILD[@]}"
  TARGET="target/debug"
fi
cd "$ROOT"

APP="$ROOT/src-tauri/$TARGET/bundle/$BUNDLE/Wakuwaku.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$ROOT/src-tauri/$TARGET/wakuwaku" "$APP/Contents/MacOS/wakuwaku"
cp "$ROOT/src-tauri/icons/icon.icns" "$APP/Contents/Resources/icon.icns"

VERSION="$(grep -m1 '^version' "$ROOT/src-tauri/Cargo.toml" | sed 's/.*"\(.*\)"/\1/')"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>zh_CN</string>
  <key>CFBundleDisplayName</key>
  <string>Wakuwaku</string>
  <key>CFBundleExecutable</key>
  <string>wakuwaku</string>
  <key>CFBundleIconFile</key>
  <string>icon.icns</string>
  <key>CFBundleIdentifier</key>
  <string>com.zhoupengjie.wakuwaku</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>Wakuwaku</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>$VERSION</string>
  <key>CFBundleVersion</key>
  <string>$VERSION</string>
  <key>LSMinimumSystemVersion</key>
  <string>12.0</string>
  <key>LSUIElement</key>
  <true/>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSAppleEventsUsageDescription</key>
  <string>Wakuwaku 需要控制其他应用，用来跳转到会话所在的窗口。</string>
</dict>
</plist>
PLIST

# An ad-hoc signature: enough for a stable identity on this machine. Its
# errors are kept: a failed signature stops the script (set -e).
codesign --force --deep --sign - "$APP"
echo "$APP"
