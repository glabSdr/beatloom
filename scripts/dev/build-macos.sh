#!/usr/bin/env bash
# macOS universal TEST build, run ON A MAC (the fallback for the Linux cross path, which needs an
# Apple SDK the build machine does not have; see docs/decisions.md "Local test builds, all
# platforms"). NOT a release: no tag, no upload, no version bump.
#
#   scripts/dev/build-macos.sh [N]     # N = the -local.N of the Linux pass to match (default: next)
#
# Produces dist/beatloom-<version>-local.N-macos-universal.tar.gz (Beatloom.app + README-TEST.txt)
# and appends it to dist/SHA256SUMS. Needs Xcode Command Line Tools (xcode-select --install) and
# rustup; adds the two Rust targets itself.
set -euo pipefail
cd "$(dirname "$0")/../.."
[ "$(uname -s)" = Darwin ] || { echo "run this on macOS (on Linux: scripts/dev/build-local.sh with SDKROOT set)" >&2; exit 1; }
VERSION="$(python3 scripts/release/release_lib.py workspace-version)"
mkdir -p dist
N="${1:-$(( $(cat "dist/.local-$VERSION" 2>/dev/null || echo 0) + 1 ))}"
TAG="$VERSION-local.$N"
echo "== Beatloom macOS test build $TAG"
rustup target add x86_64-apple-darwin aarch64-apple-darwin >/dev/null
for t in x86_64-apple-darwin aarch64-apple-darwin; do
  MACOSX_DEPLOYMENT_TARGET=11.0 cargo build --release --locked -p beatloom --features ai --target "$t"
done
NAME="beatloom-$TAG-macos-universal"
STAGE="target/local-dist/$TAG/$NAME"
rm -rf "$STAGE"; mkdir -p "$STAGE"
scripts/dev/macos-app.sh "$TAG" target/x86_64-apple-darwin/release/beatloom target/aarch64-apple-darwin/release/beatloom "$STAGE"
sed -e "s/{{VERSION}}/$TAG/g" -e "s/{{PLATFORM}}/macOS universal/g" scripts/dev/README-TEST.txt > "$STAGE/README-TEST.txt"
file "$STAGE/Beatloom.app/Contents/MacOS/beatloom"
COPYFILE_DISABLE=1 tar -C "$(dirname "$STAGE")" -czf "dist/$NAME.tar.gz" "$NAME"
(cd dist && shasum -a 256 "$NAME.tar.gz" >> SHA256SUMS && shasum -a 256 -c --ignore-missing SHA256SUMS)
echo "dist/$NAME.tar.gz"
