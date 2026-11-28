#!/usr/bin/env bash
# Build beatloom-<version>-<arch>.rpm from a release binary (needs rpmbuild: apt install rpm).
#   scripts/release/package-rpm.sh <version> <x86_64|aarch64> <path/to/beatloom> <outdir>
# Requires: rpm's automatic soname dependencies (libwebkit2gtk-4.1.so.0 …, distro-neutral) plus
# an explicit rich dependency on the WebKitGTK 4.1 package as Fedora (webkit2gtk4.1) and
# openSUSE (libwebkit2gtk-4_1-0) name it.
set -euo pipefail
umask 022
VERSION="$1"; ARCH="$2"; BIN="$3"; OUT="$4"
case "$ARCH" in x86_64|aarch64) ;; *) echo "rpm arch must be x86_64 or aarch64" >&2; exit 2;; esac
HERE="$(cd "$(dirname "$0")" && pwd)"
WORK="$(mktemp -d)"; trap 'rm -rf "$WORK"' EXIT
# rpm versions cannot contain '-': 0.2.0-beta.1 → Version 0.2.0~beta.1 (sorts before 0.2.0).
RPMVER="${VERSION/-/\~}"
mkdir -p "$WORK"/{BUILD,RPMS,SOURCES,SPECS,SRPMS}
cp "$BIN" "$WORK/SOURCES/beatloom"
cp "$HERE/beatloom.desktop" "$WORK/SOURCES/"
"${PY:-python3}" "$HERE/release_lib.py" logo > "$WORK/SOURCES/beatloom.svg"
cp "$HERE/../../LICENSE" "$WORK/SOURCES/LICENSE"
cat > "$WORK/SPECS/beatloom.spec" <<SPEC
Name:           beatloom
Version:        $RPMVER
Release:        1
Summary:        Open-source DAW: sample, sequence, arrange
License:        GPL-3.0-only
URL:            https://github.com/glabSdr/beatloom
Requires:       (webkit2gtk4.1 or libwebkit2gtk-4_1-0)
%global debug_package %{nil}
%global __strip /bin/true

%description
Beatloom is a pattern-based digital audio workstation written in Rust: step
sequencer, piano roll, playlist with audio recording and editing, and
per-track effect chains.

%install
install -Dm755 %{_sourcedir}/beatloom %{buildroot}%{_bindir}/beatloom
install -Dm644 %{_sourcedir}/beatloom.desktop %{buildroot}%{_datadir}/applications/beatloom.desktop
install -Dm644 %{_sourcedir}/beatloom.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/beatloom.svg
install -Dm644 %{_sourcedir}/LICENSE %{buildroot}%{_datadir}/licenses/beatloom/LICENSE

%files
%{_bindir}/beatloom
%{_datadir}/applications/beatloom.desktop
%{_datadir}/icons/hicolor/scalable/apps/beatloom.svg
%license %{_datadir}/licenses/beatloom/LICENSE
SPEC
rpmbuild -bb --quiet --define "_topdir $WORK" --target "$ARCH" "$WORK/SPECS/beatloom.spec"
mkdir -p "$OUT"
FILE="$OUT/$("${PY:-python3}" "$HERE/release_lib.py" filename "linux-rpm-$ARCH" "$VERSION")"
cp "$WORK"/RPMS/"$ARCH"/beatloom-*.rpm "$FILE"
rpm -qp --requires "$FILE" | grep -q 'libwebkit2gtk-4.1.so.0' || { echo "error: rpm does not require libwebkit2gtk-4.1" >&2; exit 1; }
echo "$FILE"
