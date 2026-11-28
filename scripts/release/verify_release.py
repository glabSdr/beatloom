#!/usr/bin/env python3
"""Verify a published release over HTTP; exit 1 on any problem (the release job then fails).

    python3 scripts/release/verify_release.py --manifest <url or file> [--expect-version X.Y.Z]

For every asset in the manifest: GET returns 200, Content-Type is exactly the one the release
uploads, and the SHA-256 of the downloaded bytes equals the manifest's. SHA256SUMS next to the
assets must list the same hashes, and the manifest itself must be served as application/json.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import sys
import urllib.request

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from release_lib import ARTIFACTS, content_type  # noqa: E402


def fetch(url: str) -> tuple[int, str, bytes]:
    req = urllib.request.Request(url, headers={"Cache-Control": "no-cache"})
    try:
        with urllib.request.urlopen(req, timeout=120) as r:
            return r.status, r.headers.get("Content-Type", ""), r.read()
    except urllib.error.HTTPError as e:
        return e.code, e.headers.get("Content-Type", ""), b""


def same_type(got: str, want: str) -> bool:
    norm = lambda t: t.replace(" ", "").lower()  # noqa: E731
    return norm(got) == norm(want)


def verify(manifest_src: str, expect_version: str | None = None) -> list[str]:
    errors: list[str] = []
    if manifest_src.startswith(("http://", "https://")):
        status, ctype, body = fetch(manifest_src)
        if status != 200:
            return [f"manifest {manifest_src}: HTTP {status}"]
        if not same_type(ctype, content_type(".json")):
            errors.append(f"manifest content-type {ctype!r}, want application/json")
        m = json.loads(body)
    else:
        with open(manifest_src, encoding="utf-8") as f:
            m = json.load(f)
    if expect_version and m.get("version") != expect_version:
        errors.append(f"manifest version {m.get('version')!r}, want {expect_version!r}")
    assets = m.get("assets", {})
    keys = {a.key for a in ARTIFACTS}
    if set(assets) != keys:
        errors.append(f"manifest asset keys {sorted(assets)} != {sorted(keys)}")
    sums_url = None
    for key, a in sorted(assets.items()):
        url = a["url"]
        status, ctype, body = fetch(url)
        if status != 200:
            errors.append(f"{key}: HTTP {status} for {url}")
            continue
        if not same_type(ctype, content_type(url)):
            errors.append(f"{key}: content-type {ctype!r}, want {content_type(url)!r}")
        digest = hashlib.sha256(body).hexdigest()
        if digest != a["sha256"]:
            errors.append(f"{key}: sha256 {digest} != manifest {a['sha256']}")
        if a.get("size") and len(body) != a["size"]:
            errors.append(f"{key}: size {len(body)} != manifest {a['size']}")
        sums_url = url.rsplit("/", 1)[0] + "/SHA256SUMS"
    if sums_url:
        status, ctype, body = fetch(sums_url)
        if status != 200:
            errors.append(f"SHA256SUMS: HTTP {status}")
        else:
            listed = dict(reversed(line.split(None, 1)) for line in body.decode().splitlines() if line.strip())
            for key, a in assets.items():
                name = a["url"].rsplit("/", 1)[-1]
                if listed.get(name, "").strip() != a["sha256"]:
                    errors.append(f"SHA256SUMS entry for {name} does not match the manifest")
    return errors


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--manifest", required=True)
    ap.add_argument("--expect-version")
    a = ap.parse_args()
    errors = verify(a.manifest, a.expect_version)
    for e in errors:
        print(f"FAIL {e}")
    if errors:
        sys.exit(1)
    print("release verified: every asset 200, correct content-type, matching sha256")


if __name__ == "__main__":
    main()
