#!/usr/bin/env bash
# Build beatloom_<version>_<arch>.deb from a release binary.
#   scripts/release/package-deb.sh <version> <amd64|arm64> <path/to/beatloom> <outdir>
# Depends is computed from the binary's real shared libraries (dpkg-shlibdeps) and must
# include WebKitGTK 4.1 (libwebkit2gtk-4.1-0); built on Ubuntu 24.04, so the 64-bit-time_t
# package names (libasound2t64, …) target Ubuntu 24.04+ / Debian 13+.
set -euo pipefail
umask 022
VERSION="$1"; ARCH="$2"; BIN="$3"; OUT="$4"
case "$ARCH" in amd64|arm64) ;; *) echo "deb arch must be amd64 or arm64" >&2; exit 2;; esac
HERE="$(cd "$(dirname "$0")" && pwd)"
WORK="$(mktemp -d)"; trap 'rm -rf "$WORK"' EXIT
PKG="$WORK/pkg"
install -Dm755 "$BIN" "$PKG/usr/bin/beatloom"
install -Dm644 "$HERE/beatloom.desktop" "$PKG/usr/share/applications/beatloom.desktop"
mkdir -p "$PKG/usr/share/icons/hicolor/scalable/apps"
"${PY:-python3}" "$HERE/release_lib.py" logo > "$PKG/usr/share/icons/hicolor/scalable/apps/beatloom.svg"
install -Dm644 "$HERE/../../LICENSE" "$PKG/usr/share/doc/beatloom/copyright"

# Shared-library dependencies of the actual binary.
mkdir -p "$WORK/src/debian"
printf 'Source: beatloom\n\nPackage: beatloom\nArchitecture: %s\n' "$ARCH" > "$WORK/src/debian/control"
DEPS="$(cd "$WORK/src" && dpkg-shlibdeps -O -e"$PKG/usr/bin/beatloom" 2>/dev/null | sed -n 's/^shlibs:Depends=//p')"
case "$DEPS" in
  *libwebkit2gtk-4.1-0*) ;;
  *) echo "error: computed Depends lacks libwebkit2gtk-4.1-0: $DEPS" >&2; exit 1;;
esac

SIZE_KB="$(du -sk "$PKG/usr" | cut -f1)"
mkdir -p "$PKG/DEBIAN"
cat > "$PKG/DEBIAN/control" <<CTRL
Package: beatloom
Version: $VERSION
Architecture: $ARCH
Maintainer: Beatloom contributors <https://github.com/glabSdr/beatloom>
Installed-Size: $SIZE_KB
Depends: $DEPS
Section: sound
Priority: optional
Homepage: https://github.com/glabSdr/beatloom
Description: Open-source DAW: sample, sequence, arrange
 Beatloom is a pattern-based digital audio workstation written in Rust:
 step sequencer, piano roll, playlist with audio recording and editing,
 and per-track effect chains.
CTRL
mkdir -p "$OUT"
FILE="$OUT/$("${PY:-python3}" "$HERE/release_lib.py" filename "linux-deb-$ARCH" "$VERSION")"
dpkg-deb --root-owner-group -Zxz --build "$PKG" "$FILE" >/dev/null
echo "$FILE"
