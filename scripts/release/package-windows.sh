#!/usr/bin/env bash
# Build beatloom-<version>-<x64|arm64>-setup.exe with NSIS (run in Git Bash on the Windows runner).
#   scripts/release/package-windows.sh <version> <x64|arm64> <path/to/beatloom.exe> <outdir>
set -euo pipefail
umask 022
VERSION="$1"; ARCH="$2"; EXE="$3"; OUT="$4"
case "$ARCH" in x64|arm64) ;; *) echo "arch must be x64 or arm64" >&2; exit 2;; esac
HERE="$(cd "$(dirname "$0")" && pwd)"
MAKENSIS="$(command -v makensis || true)"
[ -z "$MAKENSIS" ] && [ -x "/c/Program Files (x86)/NSIS/makensis.exe" ] && MAKENSIS="/c/Program Files (x86)/NSIS/makensis.exe"
[ -z "$MAKENSIS" ] && { echo "makensis not found (choco install nsis)" >&2; exit 1; }
mkdir -p "$OUT"
NAME="$("${PY:-python3}" "$HERE/release_lib.py" filename "windows-$ARCH" "$VERSION")"
ABS_OUT="$(cd "$OUT" && pwd)"
ABS_EXE="$(cd "$(dirname "$EXE")" && pwd)/$(basename "$EXE")"
to_win() { if command -v cygpath >/dev/null; then cygpath -w "$1"; else echo "$1"; fi; }
cd "$HERE"
"$MAKENSIS" -V2 -DVERSION="$VERSION" -DARCH="$ARCH" -DEXE="$(to_win "$ABS_EXE")" -DOUTFILE="$(to_win "$ABS_OUT/$NAME")" installer.nsi
echo "$ABS_OUT/$NAME"
