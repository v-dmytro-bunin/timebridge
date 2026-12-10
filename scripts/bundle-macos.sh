#!/usr/bin/env bash
# Builds Timebridge.app (both binaries inside Contents/MacOS) into ./dist, ad-hoc signed.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
# The version shown in Finder: $VERSION (CI sets it from the tag), else Cargo.toml's.
VERSION="${VERSION:-$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)}"
cargo build --release
APP=dist/Timebridge.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp assets/Timebridge.icns "$APP/Contents/Resources/Timebridge.icns"
cp target/release/timebridge target/release/timebridge-login "$APP/Contents/MacOS/"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Timebridge</string>
  <key>CFBundleDisplayName</key><string>Timebridge</string>
  <key>CFBundleIdentifier</key><string>local.timebridge</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleExecutable</key><string>timebridge</string>
  <key>CFBundleIconFile</key><string>Timebridge</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSMinimumSystemVersion</key><string>12.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
# Sign the helper first, then the bundle, so the keychain recognises the app between launches.
codesign --force --sign - "$APP/Contents/MacOS/timebridge-login"
codesign --force --sign - "$APP"
echo "Built $APP"
