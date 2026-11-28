#!/usr/bin/env bash
# Upload the built site (dist/site) to the bucket root. Needs BUCKET and the aws CLI.
#   scripts/release/deploy_site.sh <site dir>
# Hashed assets first (cached for a year), index.html last (no-cache), each with an explicit
# Content-Type. Old hashed assets are kept, so a page cached before a deploy, or a deploy
# interrupted half-way, still finds every file it references.
set -euo pipefail
SITE="$1"
: "${BUCKET:?}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ct() { "${PY:-python3}" -c 'import sys; sys.path.insert(0, sys.argv[1]); from release_lib import content_type; print(content_type(sys.argv[2]))' "$HERE" "$1"; }
cd "$SITE"
find assets -type f | sort | while read -r f; do
  aws s3 cp "$f" "s3://$BUCKET/$f" --content-type "$(ct "$f")" --cache-control "public, max-age=31536000, immutable" --only-show-errors
done
aws s3 cp index.html "s3://$BUCKET/index.html" --content-type "$(ct index.html)" --cache-control "no-cache" --only-show-errors
echo "site deployed to s3://$BUCKET/"
