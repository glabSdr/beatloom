#!/usr/bin/env bash
# Local TEST builds for manual verification on other machines. NOT a release:
# no tag, no CI run, no upload, no version bump. Artifacts land in dist/ (gitignored).
#
#   scripts/dev/build-local.sh            # Linux x86-64 + Windows x64 (cross, via cargo-xwin)
#   scripts/dev/build-local.sh --linux    # Linux only (build Windows on the machine itself with
#                                         # scripts/dev/build-windows.ps1)
#
# Every run is a new build number: beatloom-<version>-local.<N>-<platform>.<ext>. The previous
# run's files move to dist/previous/local.<N-1>/. Release filenames never contain "-local"
# (release_lib.version_from_tag rejects such tags).
#
# Build-machine tooling (not runtime dependencies, see docs/deps.md):
#   Linux:   the Rust toolchain (cc, pkg-config, GTK/WebKitGTK dev packages as for `cargo build`)
#   Windows: rustup target x86_64-pc-windows-msvc, cargo-xwin (downloads the Windows SDK + CRT
#            on first use, ~1 GB in ~/.cache/cargo-xwin), clang (used as clang-cl), llvm-lib.
#            lld-link is rustup's bundled rust-lld, so no system lld is needed.
set -euo pipefail
cd "$(dirname "$0")/../.."
ROOT="$PWD"
WANT_WIN=1
case "${1:-}" in --linux) WANT_WIN=0 ;; "") ;; *) echo "usage: $0 [--linux]" >&2; exit 2 ;; esac

VERSION="$(python3 scripts/release/release_lib.py workspace-version)"
DIST="$ROOT/dist"
mkdir -p "$DIST"

# ---- build number: one more than the last local build of this version ----
COUNTER="$DIST/.local-$VERSION"
PREV="$(cat "$COUNTER" 2>/dev/null || echo 0)"
for f in "$DIST"/beatloom-"$VERSION"-local.*; do
  [ -e "$f" ] || continue
  n="${f##*-local.}"; n="${n%%-*}"
  [[ "$n" =~ ^[0-9]+$ ]] && [ "$n" -gt "$PREV" ] && PREV="$n"
done
N=$((PREV + 1))
TAG="$VERSION-local.$N"
echo "== Beatloom test build $TAG"

# ---- move the previous run's files aside (nothing is deleted) ----
OLD=("$DIST"/beatloom-*-local.* "$DIST/SHA256SUMS" "$DIST/TEST-CHECKLIST.md")
for f in "${OLD[@]}"; do
  [ -e "$f" ] || continue
  mkdir -p "$DIST/previous/local.$PREV"
  mv "$f" "$DIST/previous/local.$PREV/"
done
echo "$N" > "$COUNTER"

STAGE="$ROOT/target/local-dist/$TAG"
rm -rf "$STAGE"; mkdir -p "$STAGE"
render() { sed -e "s/{{VERSION}}/$TAG/g" -e "s/{{PLATFORM}}/$2/g" "$1"; }

# ---- L1: Linux x86-64 (native) ----
cargo build --release --locked -p beatloom --features ai
BIN="$ROOT/target/release/beatloom"
file "$BIN" | grep -q 'ELF 64-bit.*x86-64' || { echo "not an x86-64 ELF: $(file "$BIN")" >&2; exit 1; }
if ldd "$BIN" | grep -q 'not found'; then ldd "$BIN" | grep 'not found' >&2; exit 1; fi
if [ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ] || command -v xvfb-run >/dev/null; then
  RUN=(); [ -z "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ] && RUN=(xvfb-run -a)
  ERR="$STAGE/smoke-stderr.txt"
  set +e; timeout -s TERM 8 "${RUN[@]}" "$BIN" >/dev/null 2>"$ERR"; code=$?; set -e
  # 124 = still running when the timeout killed it: that is the pass condition.
  if [ "$code" -ne 124 ]; then echo "smoke: app exited early with $code" >&2; cat "$ERR" >&2; exit 1; fi
  if [ -s "$ERR" ]; then echo "smoke: unexpected stderr:" >&2; cat "$ERR" >&2; exit 1; fi
  echo "smoke: launched, ran 8 s, killed cleanly, no stderr"
else
  echo "smoke: SKIPPED (no display and no xvfb-run)"
fi
LNAME="beatloom-$TAG-linux-x86_64"
mkdir -p "$STAGE/$LNAME"
cp "$BIN" "$STAGE/$LNAME/beatloom"
render scripts/dev/README-TEST.txt "Linux x86-64" > "$STAGE/$LNAME/README-TEST.txt"
tar -C "$STAGE" --owner=0 --group=0 -czf "$DIST/$LNAME.tar.gz" "$LNAME"

# ---- L2: Windows x64 (cross, cargo-xwin) ----
if [ "$WANT_WIN" = 1 ]; then
  command -v cargo-xwin >/dev/null || { echo "cargo-xwin missing: cargo install cargo-xwin --locked (or use --linux and build-windows.ps1)" >&2; exit 1; }
  rustup target add x86_64-pc-windows-msvc >/dev/null
  SHIMS="$ROOT/target/xwin-shims"; mkdir -p "$SHIMS"
  pick() { for c in "$@"; do command -v "$c" >/dev/null && { command -v "$c"; return; }; done; echo "none of: $*" >&2; exit 1; }
  ln -sf "$(pick clang-cl clang)" "$SHIMS/clang-cl"            # clang switches to cl mode by its name
  ln -sf "$(pick llvm-lib llvm-lib-18 llvm-lib-19 llvm-lib-20)" "$SHIMS/llvm-lib"
  ln -sf "$(rustc --print sysroot)/lib/rustlib/x86_64-unknown-linux-gnu/bin/rust-lld" "$SHIMS/lld-link"
  # Static CRT: the exe must not need the VC++ redistributable (VCRUNTIME140.dll) on a clean machine.
  PATH="$SHIMS:$PATH" CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS="-C target-feature=+crt-static" \
    cargo xwin build --release --locked -p beatloom --features ai --target x86_64-pc-windows-msvc
  EXE="$ROOT/target/x86_64-pc-windows-msvc/release/beatloom.exe"
  file "$EXE" | grep -q 'PE32+ executable.*x86-64' || { echo "not a PE32+ x86-64: $(file "$EXE")" >&2; exit 1; }
  [ "$(stat -c %s "$EXE")" -gt 1048576 ] || { echo "exe smaller than 1 MB" >&2; exit 1; }
  if command -v objdump >/dev/null && objdump -p "$EXE" | grep -qi 'VCRUNTIME'; then
    echo "exe still imports VCRUNTIME*.dll (crt-static not applied)" >&2; exit 1
  fi
  WNAME="beatloom-$TAG-win-x64"
  mkdir -p "$STAGE/$WNAME"
  cp "$EXE" "$STAGE/$WNAME/beatloom.exe"
  render scripts/dev/README-TEST.txt "Windows x64" | sed 's/$/\r/' > "$STAGE/$WNAME/README-TEST.txt"
  (cd "$STAGE/$WNAME" && zip -q -X "$DIST/$WNAME.zip" beatloom.exe README-TEST.txt)
  [ "$(unzip -Z1 "$DIST/$WNAME.zip" | LC_ALL=C sort | tr '\n' ' ')" = "README-TEST.txt beatloom.exe " ] || { echo "zip contents wrong" >&2; exit 1; }
fi

# ---- L3: checklist + checksums ----
render scripts/dev/TEST-CHECKLIST.md "" > "$DIST/TEST-CHECKLIST.md"
(cd "$DIST" && sha256sum beatloom-"$TAG"-* TEST-CHECKLIST.md > SHA256SUMS && sha256sum -c --quiet SHA256SUMS)
echo "== dist/ ($TAG)"
(cd "$DIST" && for f in beatloom-"$TAG"-* TEST-CHECKLIST.md SHA256SUMS; do printf '%-48s %8s\n' "$f" "$(du -h "$f" | cut -f1)"; done)
cat "$DIST/SHA256SUMS"
