#!/usr/bin/env bash
# Build Beatloom-<version>-universal.dmg: lipo the x86_64 and aarch64 binaries into one
# universal Beatloom.app, ad-hoc sign it (required for arm64 code; free, not a Developer ID
# signature), and wrap it in a compressed disk image with an /Applications link.
#   scripts/release/package-macos.sh <version> <x86_64 binary> <aarch64 binary> <outdir>
set -euo pipefail
umask 022
VERSION="$1"; BIN_X86="$2"; BIN_ARM="$3"; OUT="$4"
HERE="$(cd "$(dirname "$0")" && pwd)"
WORK="$(mktemp -d)"; trap 'rm -rf "$WORK"' EXIT
APP="$WORK/dmg/Beatloom.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
lipo -create "$BIN_X86" "$BIN_ARM" -output "$APP/Contents/MacOS/beatloom"
lipo -info "$APP/Contents/MacOS/beatloom" | grep -q "x86_64 arm64" || { lipo -info "$APP/Contents/MacOS/beatloom"; echo "error: not universal" >&2; exit 1; }
# Info.plist: a plain version for CFBundleVersion (no pre-release suffix allowed there).
SHORT="${VERSION%%-*}"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Beatloom</string>
  <key>CFBundleDisplayName</key><string>Beatloom</string>
  <key>CFBundleIdentifier</key><string>io.github.glabsdr.beatloom</string>
  <key>CFBundleExecutable</key><string>beatloom</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$SHORT</string>
  <key>CFBundleVersion</key><string>$SHORT</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.music</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSMicrophoneUsageDescription</key><string>Beatloom records audio from the input you choose.</string>
</dict></plist>
PLIST
codesign --force --deep --sign - "$APP"
codesign --verify --deep "$APP"
ln -s /Applications "$WORK/dmg/Applications"
mkdir -p "$OUT"
FILE="$OUT/$("${PY:-python3}" "$HERE/release_lib.py" filename macos-universal "$VERSION")"
hdiutil create -volname "Beatloom $VERSION" -srcfolder "$WORK/dmg" -fs HFS+ -format UDZO -ov "$FILE" >/dev/null
echo "$FILE"
