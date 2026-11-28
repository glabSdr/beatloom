#!/usr/bin/env python3
"""Build the static site into an output directory.

    python3 scripts/release/build_site.py [--manifest latest.json|URL] [--version X.Y.Z] [--out dist/site]

* Design tokens: copies crates/app/assets/tokens.css (the app's single source of truth).
* Asset files get content-hashed names (cached for a year); index.html stays `no-cache`.
* The downloads table is baked from the manifest when one is given (version, URLs, sizes,
  SHA-256), so the page is complete without JavaScript. Without a manifest it bakes the
  Cargo.toml version and the immutable /releases/<version>/ paths.
* Screenshots are included only if their files exist (no broken images).

Standard library only.
"""

from __future__ import annotations

import argparse
import hashlib
import html
import json
import os
import re
import shutil
import struct
import sys
import urllib.request

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from release_lib import ARTIFACTS, human_size  # noqa: E402

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
SITE = os.path.join(ROOT, "site")
TOKENS = os.path.join(ROOT, "crates", "app", "assets", "tokens.css")

# (file in site/assets/screenshots, caption, alt text)
SCREENSHOTS = [
    ("channel-rack.png", "Channel rack with the step sequencer and graph editor", "Beatloom channel rack: synth and sampler channels with programmed steps"),
    ("playlist.png", "Playlist: patterns and audio items on shared tracks", "Beatloom playlist with pattern clips, audio waveforms and the edit cursor"),
    ("fx-chain.png", "A track's effect chain", "Beatloom FX chain editor with EQ, compressor and reverb on a track"),
]

LOGO = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect x="1.5" y="1.5" width="21" height="21" rx="5" fill="{panel}" stroke="{accent_dim}"/><path d="M7 16V8M12 18V6M17 14v-4" stroke="{accent}" stroke-width="2" stroke-linecap="round"/></svg>"""


def workspace_meta() -> dict:
    with open(os.path.join(ROOT, "Cargo.toml"), encoding="utf-8") as f:
        text = f.read()
    ws = text.split("[workspace.package]", 1)[1]
    get = lambda k: re.search(rf'^{k}\s*=\s*"([^"]+)"', ws, re.M).group(1)  # noqa: E731
    return {"version": get("version"), "repository": get("repository")}


def token(css: str, name: str) -> str:
    m = re.search(rf"--bl-{name}:\s*(#[0-9A-Fa-f]{{6}})", css)
    if not m:
        raise SystemExit(f"token {name} not found in tokens.css")
    return m.group(1)


def hashed(out_assets: str, name: str, data: bytes) -> str:
    stem, ext = os.path.splitext(name)
    h = hashlib.sha256(data).hexdigest()[:10]
    fname = f"{stem}.{h}{ext}"
    with open(os.path.join(out_assets, fname), "wb") as f:
        f.write(data)
    return fname


def png_size(data: bytes) -> tuple[int, int] | None:
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        return None
    w, h = struct.unpack(">II", data[16:24])
    return w, h


def load_manifest(src: str | None) -> dict | None:
    if not src:
        return None
    try:
        if re.match(r"^https?://", src):
            with urllib.request.urlopen(src, timeout=20) as r:
                return json.load(r)
        with open(src, encoding="utf-8") as f:
            return json.load(f)
    except Exception as e:  # a missing manifest is not fatal: bake the fallback version
        print(f"note: no manifest ({e}); baking the Cargo.toml version", file=sys.stderr)
        return None


def rows(version: str, manifest: dict | None) -> str:
    assets = (manifest or {}).get("assets", {})
    out = []
    for a in ARTIFACTS:
        m = assets.get(a.key)
        url = m["url"] if m else f"/releases/{version}/{a.filename(version)}"
        fname = url.rsplit("/", 1)[-1]
        size = human_size(m["size"]) if m and m.get("size") else "—"
        sha = m["sha256"] if m else ""
        sha_cell = f'<span class="sha" title="{sha}">{sha[:12]}…</span>' if sha else '<span class="sha" title="See SHA256SUMS">see SHA256SUMS</span>'
        label = f"{a.os.split(' (')[0]} {a.arch}" if a.platform != "macos" else "macOS"
        out.append(
            f'          <tr data-asset="{a.key}" data-platform="{a.platform}" data-cpu="{a.cpu}" data-preferred="{str(a.preferred).lower()}" data-label="{html.escape(label)}">'
            f"<td>{html.escape(a.os)}</td><td>{html.escape(a.arch)}</td>"
            f'<td><a class="file" href="{html.escape(url)}">{html.escape(fname)}</a></td>'
            f'<td class="size">{size}</td><td>{sha_cell}</td></tr>'
        )
    return "\n".join(out)


def screenshots(out_assets: str) -> str:
    figs = []
    os.makedirs(os.path.join(out_assets, "screenshots"), exist_ok=True)
    for fname, caption, alt in SCREENSHOTS:
        src = os.path.join(SITE, "assets", "screenshots", fname)
        if not os.path.isfile(src):
            continue
        data = open(src, "rb").read()
        name = hashed(os.path.join(out_assets, "screenshots"), fname, data)
        dims = png_size(data)
        wh = f' width="{dims[0]}" height="{dims[1]}"' if dims else ""
        figs.append(f'      <figure><img src="assets/screenshots/{name}" alt="{html.escape(alt)}" loading="lazy" decoding="async"{wh}><figcaption>{html.escape(caption)}</figcaption></figure>')
    if not figs:
        return '    <p>Screenshots will appear here with the next site update. Until then, the <a href="#features">feature list</a> describes each view.</p>'
    return '    <div class="shots">\n' + "\n".join(figs) + "\n    </div>"


def build(out: str, version: str | None, manifest_src: str | None) -> dict:
    meta = workspace_meta()
    manifest = load_manifest(manifest_src)
    version = (manifest or {}).get("version") or version or meta["version"]
    released = (manifest or {}).get("released", "")[:10]
    repo = meta["repository"]

    if os.path.isdir(out):
        shutil.rmtree(out)
    assets = os.path.join(out, "assets")
    os.makedirs(assets)
    tokens = open(TOKENS, "rb").read()
    tcss = tokens.decode()
    logo = LOGO.format(panel=token(tcss, "bg-panel"), accent=token(tcss, "accent"), accent_dim=token(tcss, "accent-dim")).encode()
    files = {
        "TOKENS_CSS": hashed(assets, "tokens.css", tokens),
        "SITE_CSS": hashed(assets, "site.css", open(os.path.join(SITE, "assets", "site.css"), "rb").read()),
        "LOGO": hashed(assets, "logo.svg", logo),
    }
    page = open(os.path.join(SITE, "index.html"), encoding="utf-8").read()
    values = {
        **files,
        "VERSION": html.escape(version),
        "RELEASED_SUFFIX": f", released {released}" if released else "",
        "RELEASED_SUFFIX_DL": f" (released {released})" if released else "",
        "REPO": repo,
        "REPO_SHORT": re.sub(r"^https?://", "", repo),
        "SUMS_HREF": f"/releases/{version}/SHA256SUMS",
        "HERO_HREF": "#downloads",
        "HERO_LABEL": "Download Beatloom",
        "DOWNLOAD_ROWS": rows(version, manifest),
        "SCREENSHOTS": screenshots(assets),
    }
    for k, v in values.items():
        page = page.replace("{{" + k + "}}", v)
    left = re.findall(r"\{\{[A-Z_]+\}\}", page)
    if left:
        raise SystemExit(f"unfilled placeholders: {left}")
    with open(os.path.join(out, "index.html"), "w", encoding="utf-8") as f:
        f.write(page)
    return {"version": version, "files": files}


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--out", default=os.path.join(ROOT, "dist", "site"))
    ap.add_argument("--version")
    ap.add_argument("--manifest", help="latest.json path or URL (optional)")
    a = ap.parse_args()
    r = build(a.out, a.version, a.manifest)
    print(f"site built in {a.out} (version {r['version']})")


if __name__ == "__main__":
    main()
