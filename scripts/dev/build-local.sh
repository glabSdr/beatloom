#!/usr/bin/env bash
# Local TEST builds for manual verification on other machines, for every platform the release
# matrix covers, from ONE Linux x86-64 build machine. NOT a release: no tag, no CI run, no upload,
# no version bump. Artifacts land in dist/ (gitignored).
#
#   scripts/dev/build-local.sh                         # all five platforms
#   scripts/dev/build-local.sh --only linux-x86_64,win-x64
#
# Platforms and how each is built here:
#   linux-x86_64     native cargo build; ldd check; 8 s launch/kill smoke test
#   linux-aarch64    emulated arm64 container (scripts/dev/build-linux-arm64.sh; docker + qemu binfmt)
#   win-x64          cargo-xwin, x86_64-pc-windows-msvc, static CRT
#   win-arm64        cargo-xwin, aarch64-pc-windows-msvc, static CRT
#   macos-universal  cargo-zigbuild x86_64 + aarch64 → llvm-lipo → ldid ad-hoc sign → Beatloom.app.
#                    Needs SDKROOT=<path to MacOSX.sdk> (Apple's SDK, not shipped by zig and not
#                    downloaded by this script); without it the platform is SKIPPED and
#                    scripts/dev/build-macos.sh builds it on a Mac.
# A platform that cannot be built is reported (SKIPPED with the reason, or FAILED) and the others
# still ship. Exit status is non-zero only if a platform FAILED.
#
# Every run is a new build number: beatloom-<version>-local.<N>-<platform>.<ext>. The previous
# run's files move to dist/previous/local.<N-1>/. Release filenames never contain "-local"
# (release_lib.version_from_tag rejects such tags).
#
# Build-machine tooling (not runtime dependencies, see docs/deps.md): the Rust toolchain and the
# GTK/WebKitGTK dev packages; docker with a qemu-aarch64 binfmt handler; cargo-xwin, clang,
# llvm-lib, llvm-objdump; zig + cargo-zigbuild, llvm-lipo, llvm-otool and the ldid image
# (scripts/dev/ldid.Dockerfile, built on first use) for macOS.
set -uo pipefail
cd "$(dirname "$0")/../.."
ROOT="$PWD"
ALL="linux-x86_64 linux-aarch64 win-x64 win-arm64 macos-universal"
WANT="$ALL"
case "${1:-}" in
  --only) WANT="$(echo "${2:?--only needs a list}" | tr ',' ' ')" ;;
  --linux) WANT="linux-x86_64" ;; # kept for the first local-builds pass
  "") ;;
  *) echo "usage: $0 [--only platform,platform]   (platforms: $ALL)" >&2; exit 2 ;;
esac
for p in $WANT; do case " $ALL " in *" $p "*) ;; *) echo "unknown platform: $p" >&2; exit 2 ;; esac; done

VERSION="$(python3 scripts/release/release_lib.py workspace-version)" || exit 1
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
echo "== Beatloom test build $TAG ($WANT)"

# ---- move the previous run's files aside (nothing is deleted) ----
for f in "$DIST"/beatloom-*-local.* "$DIST/SHA256SUMS" "$DIST/TEST-CHECKLIST.md"; do
  [ -e "$f" ] || continue
  mkdir -p "$DIST/previous/local.$PREV"
  mv "$f" "$DIST/previous/local.$PREV/"
done
echo "$N" > "$COUNTER"

STAGE="$ROOT/target/local-dist/$TAG"
rm -rf "$STAGE"; mkdir -p "$STAGE"
render() { sed -e "s/{{VERSION}}/$TAG/g" -e "s/{{PLATFORM}}/$2/g" "$1"; }
die() { echo "  $*" >&2; exit 1; }
first() { for c in "$@"; do command -v "$c" >/dev/null && { command -v "$c"; return 0; }; done; return 1; }
declare -A STATUS

# ---- linux-x86_64 (native) ----
build_linux_x86_64() {
  cargo build --release --locked -p beatloom --features ai || die "cargo build failed"
  local bin="$ROOT/target/release/beatloom" name="beatloom-$TAG-linux-x86_64"
  file "$bin" | grep -q 'ELF 64-bit.*x86-64' || die "not an x86-64 ELF: $(file "$bin")"
  if ldd "$bin" | grep -q 'not found'; then ldd "$bin" | grep 'not found' >&2; die "ldd: missing libraries"; fi
  if [ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ] || command -v xvfb-run >/dev/null; then
    local run=() err="$STAGE/smoke-stderr.txt" code
    [ -z "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ] && run=(xvfb-run -a)
    code=0
    timeout -s TERM 8 "${run[@]}" "$bin" >/dev/null 2>"$err" || code=$?
    # 124 = still running when the timeout killed it: that is the pass condition.
    [ "$code" -eq 124 ] || { cat "$err" >&2; die "smoke: app exited early with $code"; }
    [ -s "$err" ] && { cat "$err" >&2; die "smoke: unexpected stderr"; }
    echo "  smoke: launched, ran 8 s, killed cleanly, no stderr"
  else
    echo "  smoke: SKIPPED (no display and no xvfb-run)"
  fi
  mkdir -p "$STAGE/$name"
  cp "$bin" "$STAGE/$name/beatloom"
  render scripts/dev/README-TEST.txt "Linux x86-64" > "$STAGE/$name/README-TEST.txt"
  tar -C "$STAGE" --owner=0 --group=0 -czf "$DIST/$name.tar.gz" "$name"
}

# ---- linux-aarch64 (emulated arm64 container) ----
build_linux_aarch64() {
  command -v docker >/dev/null || { echo "SKIP: docker not installed"; return 3; }
  [ "$(docker run --rm --platform linux/arm64 ubuntu@sha256:562111b88caa79c71391c0c4d3c2114a7d5c35915c20561fd893cb1e07929e6b uname -m 2>/dev/null)" = aarch64 ] \
    || { echo "SKIP: no qemu-aarch64 binfmt (see scripts/dev/build-linux-arm64.sh)"; return 3; }
  local out="$STAGE/arm64-out" name="beatloom-$TAG-linux-aarch64"
  scripts/dev/build-linux-arm64.sh "$out" || die "container build failed (OOM? retry with JOBS=2)"
  file "$out/beatloom" | grep -q 'ELF 64-bit.*ARM aarch64' || die "not an aarch64 ELF: $(file "$out/beatloom")"
  mkdir -p "$STAGE/$name"
  cp "$out/beatloom" "$STAGE/$name/beatloom"
  render scripts/dev/README-TEST.txt "Linux ARM64" > "$STAGE/$name/README-TEST.txt"
  tar -C "$STAGE" --owner=0 --group=0 -czf "$DIST/$name.tar.gz" "$name"
}

# ---- Windows (cargo-xwin) ----
xwin_shims() {
  local shims="$ROOT/target/xwin-shims" clang
  mkdir -p "$shims"
  clang="$(first clang)" || die "clang missing"
  ln -sf "$(first clang-cl clang)" "$shims/clang-cl"            # clang switches to cl mode by its name
  ln -sf "$(first llvm-lib llvm-lib-20 llvm-lib-19 llvm-lib-18)" "$shims/llvm-lib" || die "llvm-lib missing"
  ln -sf "$(rustc --print sysroot)/lib/rustlib/x86_64-unknown-linux-gnu/bin/rust-lld" "$shims/lld-link"
  # ring compiles aarch64-pc-windows-msvc C code with GNU-mode `clang`, but cargo-xwin's CFLAGS use
  # clang-cl's `/imsvc <dir>`, which GNU mode reads as a file name: rewrite it to -isystem.
  rm -f "$shims/clang"
  cat > "$shims/clang" <<EOF
#!/usr/bin/env bash
args=()
for a in "\$@"; do if [ "\$a" = /imsvc ]; then args+=(-isystem); else args+=("\$a"); fi; done
exec "$clang" "\${args[@]}"
EOF
  chmod +x "$shims/clang"
  echo "$shims"
}

build_windows() { # <arch label> <rust target> <`file` pattern> <platform text>
  local arch="$1" target="$2" pattern="$3" text="$4" shims exe name upper objdump
  command -v cargo-xwin >/dev/null || { echo "SKIP: cargo-xwin missing (cargo install cargo-xwin --locked), or build on Windows with scripts/dev/build-windows.ps1"; return 3; }
  rustup target add "$target" >/dev/null || die "rustup target add $target failed"
  shims="$(xwin_shims)" || exit 1
  upper="$(echo "$target" | tr 'a-z-' 'A-Z_')"
  # Static CRT: the exe must not need the VC++ redistributable (VCRUNTIME140.dll) on a clean machine.
  env PATH="$shims:$PATH" "CARGO_TARGET_${upper}_RUSTFLAGS=-C target-feature=+crt-static" \
    cargo xwin build --release --locked -p beatloom --features ai --target "$target" || die "cargo xwin build failed"
  exe="$ROOT/target/$target/release/beatloom.exe"
  file "$exe" | grep -q "$pattern" || die "unexpected binary: $(file "$exe")"
  [ "$(stat -c %s "$exe")" -gt 1048576 ] || die "exe smaller than 1 MB"
  if objdump="$(first llvm-objdump llvm-objdump-20 llvm-objdump-19 llvm-objdump-18)"; then
    "$objdump" -p "$exe" | grep -qi 'DLL Name: VCRUNTIME' && die "exe imports VCRUNTIME*.dll (crt-static not applied)"
  fi
  name="beatloom-$TAG-win-$arch"
  mkdir -p "$STAGE/$name"
  cp "$exe" "$STAGE/$name/beatloom.exe"
  render scripts/dev/README-TEST.txt "$text" | sed 's/$/\r/' > "$STAGE/$name/README-TEST.txt"
  (cd "$STAGE/$name" && zip -q -X "$DIST/$name.zip" beatloom.exe README-TEST.txt) || die "zip failed"
  [ "$(unzip -Z1 "$DIST/$name.zip" | LC_ALL=C sort | tr '\n' ' ')" = "README-TEST.txt beatloom.exe " ] || die "zip contents wrong"
}
build_win_x64() { build_windows x64 x86_64-pc-windows-msvc 'PE32+ executable.*x86-64' "Windows x64"; }
build_win_arm64() { build_windows arm64 aarch64-pc-windows-msvc 'PE32+ executable.*Aarch64' "Windows ARM64"; }

# ---- macos-universal (zigbuild → llvm-lipo → ldid → .app) ----
build_macos_universal() {
  [ -n "${SDKROOT:-}" ] && [ -d "${SDKROOT:-}/System/Library/Frameworks" ] \
    || { echo "SKIP: no macOS SDK (set SDKROOT=/path/MacOSX.sdk); build on a Mac with scripts/dev/build-macos.sh"; return 3; }
  command -v zig >/dev/null && command -v cargo-zigbuild >/dev/null || { echo "SKIP: zig / cargo-zigbuild missing"; return 3; }
  local t name="beatloom-$TAG-macos-universal"
  for t in x86_64-apple-darwin aarch64-apple-darwin; do
    rustup target add "$t" >/dev/null || die "rustup target add $t failed"
    # Header room for the signature load command ldid adds (without it ldid writes a corrupt file).
    env "CARGO_TARGET_$(echo "$t" | tr 'a-z-' 'A-Z_')_RUSTFLAGS=-C link-arg=-Wl,-headerpad_max_install_names" MACOSX_DEPLOYMENT_TARGET=11.0 \
      cargo zigbuild --release --locked -p beatloom --features ai --target "$t" || die "cargo zigbuild $t failed"
  done
  mkdir -p "$STAGE/$name"
  scripts/dev/macos-app.sh "$TAG" target/x86_64-apple-darwin/release/beatloom target/aarch64-apple-darwin/release/beatloom "$STAGE/$name" || die "bundle/sign failed"
  file "$STAGE/$name/Beatloom.app/Contents/MacOS/beatloom" | grep -q 'Mach-O universal binary with 2 architectures' || die "not a 2-arch universal Mach-O"
  render scripts/dev/README-TEST.txt "macOS universal" > "$STAGE/$name/README-TEST.txt"
  tar -C "$STAGE" --owner=0 --group=0 -czf "$DIST/$name.tar.gz" "$name"
}

for p in $WANT; do
  echo "== $p"
  log="$STAGE/$p.log"
  # Live output on stderr; the log keeps it (its last line is the reason shown for a skip/failure).
  (set -e; "build_${p//-/_}") 2>&1 | tee "$log" >&2; code=${PIPESTATUS[0]}
  out="$(tail -1 "$log")"
  case $code in
    0) STATUS[$p]="BUILT" ;;
    3) STATUS[$p]="SKIPPED (${out#SKIP: })" ;;
    *) STATUS[$p]="FAILED ($out)" ;;
  esac
done

# ---- checklist + checksums ----
render scripts/dev/TEST-CHECKLIST.md "" > "$DIST/TEST-CHECKLIST.md"
(cd "$DIST" && sha256sum beatloom-"$TAG"-* TEST-CHECKLIST.md > SHA256SUMS && sha256sum -c --quiet SHA256SUMS) || { echo "checksums failed" >&2; exit 1; }
echo
echo "== dist/ ($TAG)"
failed=0
for p in $ALL; do
  [ -n "${STATUS[$p]:-}" ] || continue
  printf '  %-16s %s\n' "$p" "${STATUS[$p]}"
  [[ "${STATUS[$p]}" == FAILED* ]] && failed=1
done
(cd "$DIST" && for f in beatloom-"$TAG"-* TEST-CHECKLIST.md SHA256SUMS; do printf '  %-52s %8s\n' "$f" "$(du -h "$f" | cut -f1)"; done)
cat "$DIST/SHA256SUMS"
exit $failed
