#!/usr/bin/env bash
# Publish a release to S3 (run by the release workflow's publish job, after every artifact job
# succeeded). Needs: aws CLI with write credentials, BUCKET, SITE_URL (the bucket's public base
# URL), VERSION, PROMOTE (true|false), and the directories below.
#   scripts/release/publish.sh <artifacts dir> <publish dir with SHA256SUMS + latest.json>
#
# 1. /releases/<v>/ is immutable: if its SHA256SUMS already exists, the release fails.
# 2. Artifacts upload with explicit Content-Type and immutable caching; SHA256SUMS last (it marks
#    the version as complete).
# 3. latest.json moves only when PROMOTE=true, atomically: upload to a temp key, then a
#    server-side copy onto releases/latest.json (S3 replaces an object in one step).
# 4. verify_release.py downloads everything the manifest points at; any mismatch fails the job.
set -euo pipefail
umask 022
ART="$1"; PUB="$2"
: "${BUCKET:?}" "${SITE_URL:?}" "${VERSION:?}" "${PROMOTE:?}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ct() { "${PY:-python3}" -c 'import sys; sys.path.insert(0, sys.argv[1]); from release_lib import content_type; print(content_type(sys.argv[2]))' "$HERE" "$1"; }
IMMUTABLE="public, max-age=31536000, immutable"
PREFIX="releases/$VERSION"

if aws s3api head-object --bucket "$BUCKET" --key "$PREFIX/SHA256SUMS" >/dev/null 2>&1; then
  echo "error: $PREFIX already published; releases are immutable — bump the version" >&2
  exit 1
fi
for f in "$ART"/*; do
  name="$(basename "$f")"
  aws s3 cp "$f" "s3://$BUCKET/$PREFIX/$name" --content-type "$(ct "$name")" --cache-control "$IMMUTABLE" --only-show-errors
done
aws s3 cp "$PUB/SHA256SUMS" "s3://$BUCKET/$PREFIX/SHA256SUMS" --content-type "$(ct SHA256SUMS)" --cache-control "$IMMUTABLE" --only-show-errors
# The version's own manifest, kept immutably next to its files (also used for verification).
aws s3 cp "$PUB/latest.json" "s3://$BUCKET/$PREFIX/manifest.json" --content-type "application/json" --cache-control "$IMMUTABLE" --only-show-errors

"${PY:-python3}" "$HERE/verify_release.py" --manifest "$SITE_URL/$PREFIX/manifest.json" --expect-version "$VERSION"

if [ "$PROMOTE" = "true" ]; then
  TMP="releases/latest.json.tmp-${GITHUB_RUN_ID:-local}"
  aws s3 cp "$PUB/latest.json" "s3://$BUCKET/$TMP" --content-type "application/json" --cache-control "no-cache" --only-show-errors
  aws s3 cp "s3://$BUCKET/$TMP" "s3://$BUCKET/releases/latest.json" --metadata-directive REPLACE \
    --content-type "application/json" --cache-control "no-cache" --only-show-errors
  aws s3 rm "s3://$BUCKET/$TMP" --only-show-errors
  "${PY:-python3}" "$HERE/verify_release.py" --manifest "$SITE_URL/releases/latest.json" --expect-version "$VERSION"
else
  echo "latest.json not moved (pre-release, or not newer than the published version)"
fi
