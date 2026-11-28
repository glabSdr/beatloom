#!/usr/bin/env python3
"""Write SHA256SUMS and latest.json for a release, and decide whether latest.json may move.

    python3 scripts/release/manifest.py --version 0.1.0 --dir dist/artifacts \\
        --base-url https://<bucket-site> --out dist/publish [--current <latest.json path or URL>]

* Requires exactly the seven expected artifacts (a partial release is refused).
* `promote` (printed as `promote=true|false`, also appended to $GITHUB_OUTPUT) is true only for
  a stable version newer than the currently published one: pre-releases and older versions
  never move the mutable pointer.
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
import os
import sys
import urllib.request

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from release_lib import ARTIFACTS, is_prerelease, sha256_file, version_key  # noqa: E402


def collect(version: str, folder: str) -> list[tuple[str, str, str, int]]:
    """(key, filename, sha256, size) for every artifact; errors on missing or extra files."""
    expected = {a.filename(version): a.key for a in ARTIFACTS}
    present = {f for f in os.listdir(folder) if not f.startswith(".")}
    missing = sorted(set(expected) - present)
    extra = sorted(present - set(expected))
    if missing or extra:
        raise SystemExit(f"artifact set mismatch: missing {missing}, unexpected {extra}")
    out = []
    for a in ARTIFACTS:
        name = a.filename(version)
        path = os.path.join(folder, name)
        out.append((a.key, name, sha256_file(path), os.path.getsize(path)))
    return out


def sha256sums(entries) -> str:
    return "".join(f"{sha}  {name}\n" for _, name, sha, _ in entries)


def manifest(version: str, base_url: str, entries, released: str | None = None) -> dict:
    base = base_url.rstrip("/")
    return {
        "version": version,
        "released": released or dt.datetime.now(dt.timezone.utc).replace(microsecond=0).isoformat().replace("+00:00", "Z"),
        "assets": {key: {"url": f"{base}/releases/{version}/{name}", "sha256": sha, "size": size} for key, name, sha, size in entries},
    }


def should_promote(version: str, current: dict | None) -> bool:
    if is_prerelease(version):
        return False
    if not current or not current.get("version"):
        return True
    try:
        return version_key(version) > version_key(current["version"])
    except ValueError:
        return True


def load(src: str | None) -> dict | None:
    if not src:
        return None
    try:
        if src.startswith(("http://", "https://")):
            with urllib.request.urlopen(src, timeout=20) as r:
                return json.load(r)
        with open(src, encoding="utf-8") as f:
            return json.load(f)
    except Exception:
        return None


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--version", required=True)
    ap.add_argument("--dir", required=True)
    ap.add_argument("--base-url", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--current")
    a = ap.parse_args()
    entries = collect(a.version, a.dir)
    os.makedirs(a.out, exist_ok=True)
    with open(os.path.join(a.out, "SHA256SUMS"), "w", encoding="utf-8", newline="\n") as f:
        f.write(sha256sums(entries))
    m = manifest(a.version, a.base_url, entries)
    with open(os.path.join(a.out, "latest.json"), "w", encoding="utf-8") as f:
        json.dump(m, f, indent=2)
        f.write("\n")
    promote = should_promote(a.version, load(a.current))
    print(f"promote={'true' if promote else 'false'}")
    if os.environ.get("GITHUB_OUTPUT"):
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as f:
            f.write(f"promote={'true' if promote else 'false'}\n")


if __name__ == "__main__":
    main()
