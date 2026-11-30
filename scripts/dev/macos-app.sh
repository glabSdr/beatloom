#!/usr/bin/env bash
# Assemble an ad-hoc-signed universal Beatloom.app from an x86_64 and an arm64 Mach-O binary.
# Shared by build-local.sh (Linux cross path: llvm-lipo + ldid) and build-macos.sh (on a Mac:
# lipo + codesign).
#
#   scripts/dev/macos-app.sh <version tag> <x86_64 binary> <arm64 binary> <out dir>
#   → <out dir>/Beatloom.app
#
# Apple Silicon refuses to launch unsigned arm64 code, so the binary is always ad-hoc signed
# (free, no Apple account; not a Developer ID signature, so Gatekeeper still treats a
# quarantined download as unidentified — see README-TEST.txt).
set -euo pipefail
TAG="$1"; BIN_X86="$2"; BIN_ARM="$3"; OUT="$4"
APP="$OUT/Beatloom.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
BIN="$APP/Contents/MacOS/beatloom"

# ---- merge: lipo is a macOS tool; on Linux llvm-lipo does the same ----
LIPO="$(command -v lipo || command -v llvm-lipo || command -v llvm-lipo-20 || command -v llvm-lipo-19 || command -v llvm-lipo-18 || true)"
[ -n "$LIPO" ] || { echo "no lipo / llvm-lipo found" >&2; exit 1; }
"$LIPO" -create "$BIN_X86" "$BIN_ARM" -output "$BIN"
chmod 755 "$BIN"
ARCHS="$("$LIPO" -archs "$BIN" 2>/dev/null || "$LIPO" -info "$BIN")"
case "$ARCHS" in *x86_64*arm64*|*arm64*x86_64*) ;; *) echo "not universal: $ARCHS" >&2; exit 1 ;; esac

# ---- Info.plist (CFBundleVersion must be plain digits and dots) ----
SHORT="${TAG%%-*}"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Beatloom</string>
  <key>CFBundleDisplayName</key><string>Beatloom ($TAG)</string>
  <key>CFBundleIdentifier</key><string>io.github.glabsdr.beatloom</string>
  <key>CFBundleExecutable</key><string>beatloom</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$SHORT</string>
  <key>CFBundleVersion</key><string>$SHORT</string>
  <key>NSPrincipalClass</key><string>NSApplication</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSMicrophoneUsageDescription</key><string>Beatloom records audio from the input you choose.</string>
</dict>
</plist>
PLIST
printf 'APPL????' > "$APP/Contents/PkgInfo"
# Catch plist typos here rather than on the tester's Mac (the app would refuse to start).
if command -v plutil >/dev/null; then plutil -lint "$APP/Contents/Info.plist" >/dev/null
elif command -v xmllint >/dev/null; then xmllint --noout "$APP/Contents/Info.plist"
else python3 -I -c 'import plistlib,sys; plistlib.load(open(sys.argv[1],"rb"))' "$APP/Contents/Info.plist"; fi

# ---- ad-hoc signature ----
if [ "$(uname -s)" = Darwin ]; then
  codesign --force --deep --sign - "$APP"
  codesign --verify --deep --strict "$APP"
  echo "signed: codesign ad-hoc"
elif command -v ldid >/dev/null; then
  ldid -S "$BIN"
  echo "signed: ldid -S (host)"
else
  # ldid is not packaged in Debian/Ubuntu: build it once from pinned upstream source into a local
  # image (scripts/dev/ldid.Dockerfile) and run it there, so nothing is installed on the host.
  command -v docker >/dev/null || { echo "need ldid or docker to ad-hoc sign on Linux" >&2; exit 1; }
  IMG="beatloom-ldid:procursus8"
  docker image inspect "$IMG" >/dev/null 2>&1 || docker build -q --platform linux/amd64 -t "$IMG" -f "$(dirname "$0")/ldid.Dockerfile" "$(dirname "$0")" >/dev/null
  D="$(cd "$(dirname "$BIN")" && pwd)"
  docker run --rm --platform linux/amd64 --user "$(id -u):$(id -g)" -v "$D":/w "$IMG" -S /w/beatloom
  echo "signed: ldid -S ($IMG container)"
fi

# Every slice must carry a code signature (LC_CODE_SIGNATURE), or arm64 Macs kill it on launch.
OTOOL="$(command -v otool || command -v llvm-otool || command -v llvm-otool-20 || command -v llvm-otool-19 || command -v llvm-otool-18 || true)"
if [ -n "$OTOOL" ]; then
  for arch in x86_64 arm64; do
    "$OTOOL" -arch "$arch" -l "$BIN" | grep -q LC_CODE_SIGNATURE || { echo "no code signature on the $arch slice" >&2; exit 1; }
  done
  echo "code signature present on x86_64 and arm64"
fi
echo "$APP"
