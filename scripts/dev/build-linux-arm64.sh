#!/usr/bin/env bash
# Linux ARM64 (aarch64) test build inside an emulated arm64 container — no host cross-linking of
# GTK/WebKitGTK. Slow under qemu (expect 20–60 min cold); the toolchain, registry and target dir
# live in named docker volumes, so later runs are incremental.
#
#   scripts/dev/build-linux-arm64.sh OUT_DIR      # writes OUT_DIR/beatloom (aarch64 ELF)
#
# Build-machine tooling (not runtime dependencies, see docs/deps.md): docker, and a qemu-aarch64
# binfmt handler. If `docker run --platform linux/arm64 $IMAGE uname -m` does not print
# aarch64, register one with:  docker run --privileged --rm tonistiigi/binfmt:qemu-v9.2.2 --install arm64
# (a kernel setting until reboot). On an ARM64 Linux machine, just run `cargo build --release
# --locked -p beatloom --features ai` natively instead.
#
# OOM under qemu: lower JOBS (default 4), e.g. JOBS=2 scripts/dev/build-linux-arm64.sh out/
set -euo pipefail
cd "$(dirname "$0")/../.."
OUT="${1:?usage: $0 OUT_DIR}"
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
# ubuntu:24.04 pinned by its multi-arch index digest: pulling by digest never retags a local
# ubuntu:24.04 (a plain `--platform linux/arm64 ubuntu:24.04` replaces an amd64 image under that tag).
IMAGE="${ARM64_IMAGE:-ubuntu@sha256:562111b88caa79c71391c0c4d3c2114a7d5c35915c20561fd893cb1e07929e6b}"
JOBS="${JOBS:-4}"
docker run --rm --platform linux/arm64 \
  -v "$PWD":/src:ro \
  -v "$OUT":/out \
  -v beatloom-arm64-rustup:/root/.rustup \
  -v beatloom-arm64-cargo:/root/.cargo \
  -v beatloom-arm64-target:/target \
  -e CARGO_TARGET_DIR=/target -e CARGO_BUILD_JOBS="$JOBS" -e HOST_UID="$(id -u)" -e HOST_GID="$(id -g)" \
  -e DEBIAN_FRONTEND=noninteractive \
  "$IMAGE" bash -euo pipefail -c '
    [ "$(uname -m)" = aarch64 ] || { echo "not an arm64 container: $(uname -m)" >&2; exit 1; }
    apt-get update -qq
    # The release workflow'"'"'s Linux package list (release.yml), plus libssl-dev (openssl-sys via the ai
    # feature; preinstalled on the GitHub Ubuntu runners, so release.yml never names it) and curl for rustup.
    apt-get install -y -qq --no-install-recommends curl ca-certificates build-essential pkg-config file \
      libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev libxdo-dev libasound2-dev libssl-dev >/dev/null
    if [ ! -x /root/.cargo/bin/cargo ]; then
      curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable >/dev/null
    fi
    . /root/.cargo/env
    rustc --version
    cd /src
    cargo build --release --locked -p beatloom --features ai
    file /target/release/beatloom
    cp /target/release/beatloom /out/beatloom
    chown "$HOST_UID:$HOST_GID" /out/beatloom
  '
file "$OUT/beatloom" | grep -q 'ELF 64-bit.*ARM aarch64' || { echo "not an aarch64 ELF: $(file "$OUT/beatloom")" >&2; exit 1; }
echo "linux-aarch64: $OUT/beatloom"
