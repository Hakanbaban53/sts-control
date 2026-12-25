#!/usr/bin/env bash
# The app for macOS, unpacked in a tar.gz. `cargo sts package` runs it:  macos.sh <name> <version> <app> <sts>
set -euo pipefail
NAME="$1"; VERSION="$2"
OUT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/out"; DIR="$OUT/$NAME"
APP="$DIR/Steels Control.app/Contents"
rm -rf "$OUT/$NAME"; mkdir -p "$APP/MacOS"
cp "$3" "$APP/MacOS/sts-ui"; cp "$4" "$DIR/sts"
cat > "$APP/Info.plist" <<P
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Steels Control</string>
<key>CFBundleIdentifier</key><string>com.steelscontrol.sts.desktop</string>
<key>CFBundleExecutable</key><string>sts-ui</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$VERSION</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
P
codesign --force --deep --sign - "$DIR/Steels Control.app" # arm64 macOS never opens an unsigned file; this is a local signature
tar -C "$OUT" -czf "$OUT/$NAME.tar.gz" "$NAME"; rm -r "$DIR"
echo "Ready: $OUT/$NAME.tar.gz"
