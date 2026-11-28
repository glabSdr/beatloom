"""Shared release facts: the artifact matrix, content types and version rules.

Single source of truth for the packaging scripts, the manifest writer, the post-publish
verifier and the site builder. Standard library only.
"""

from __future__ import annotations

import hashlib
import os
import re
import sys
from dataclasses import dataclass

ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
TOKENS = os.path.join(ROOT, "crates", "app", "assets", "tokens.css")


@dataclass(frozen=True)
class Artifact:
    key: str           # manifest key
    os: str            # shown in the downloads table
    arch: str
    pattern: str       # file name, {v} = version
    platform: str      # detection family: windows | macos | linux
    cpu: str           # detection arch: x64 | arm64 | any
    preferred: bool    # recommended row for its platform/cpu (Linux: .deb)

    def filename(self, version: str) -> str:
        return self.pattern.format(v=version)


# Exactly seven artifacts per release, in table order.
ARTIFACTS: list[Artifact] = [
    Artifact("windows-x64", "Windows", "x86-64", "beatloom-{v}-x64-setup.exe", "windows", "x64", True),
    Artifact("windows-arm64", "Windows", "ARM64", "beatloom-{v}-arm64-setup.exe", "windows", "arm64", True),
    Artifact("macos-universal", "macOS", "Apple Silicon + Intel", "Beatloom-{v}-universal.dmg", "macos", "any", True),
    Artifact("linux-deb-amd64", "Linux (.deb)", "x86-64", "beatloom_{v}_amd64.deb", "linux", "x64", True),
    Artifact("linux-deb-arm64", "Linux (.deb)", "ARM64", "beatloom_{v}_arm64.deb", "linux", "arm64", True),
    Artifact("linux-rpm-x86_64", "Linux (.rpm)", "x86-64", "beatloom-{v}-x86_64.rpm", "linux", "x64", False),
    Artifact("linux-rpm-aarch64", "Linux (.rpm)", "ARM64", "beatloom-{v}-aarch64.rpm", "linux", "arm64", False),
]

# Explicit Content-Type per extension (S3 would default to binary/octet-stream).
CONTENT_TYPES: dict[str, str] = {
    ".html": "text/html; charset=utf-8",
    ".css": "text/css; charset=utf-8",
    ".js": "application/javascript",
    ".svg": "image/svg+xml",
    ".png": "image/png",
    ".webp": "image/webp",
    ".json": "application/json",
    ".woff2": "font/woff2",
    ".txt": "text/plain; charset=utf-8",
    ".exe": "application/vnd.microsoft.portable-executable",
    ".deb": "application/vnd.debian.binary-package",
    ".rpm": "application/x-rpm",
    ".dmg": "application/x-apple-diskimage",
    "SHA256SUMS": "text/plain; charset=utf-8",
}

CACHE_IMMUTABLE = "public, max-age=31536000, immutable"
CACHE_NO_CACHE = "no-cache"

_SEMVER = re.compile(r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-([0-9A-Za-z.-]+))?$")


def content_type(name: str) -> str:
    if name.endswith("SHA256SUMS"):
        return CONTENT_TYPES["SHA256SUMS"]
    for ext, ct in CONTENT_TYPES.items():
        if ext.startswith(".") and name.endswith(ext):
            return ct
    return "application/octet-stream"


def version_from_tag(tag: str) -> str:
    """`v1.2.3` / `refs/tags/v1.2.3-beta.1` → `1.2.3` / `1.2.3-beta.1`; anything else is an error."""
    t = tag.rsplit("/", 1)[-1]
    if not t.startswith("v") or not _SEMVER.match(t[1:]):
        raise ValueError(f"not a release tag: {tag!r} (expected v<major>.<minor>.<patch>[-pre])")
    if "local" in t.lower():
        # scripts/dev/build-local.sh names test builds <version>-local.N; they are never released.
        raise ValueError(f"not a release tag: {tag!r} (\"local\" marks a local test build)")
    return t[1:]


def is_prerelease(version: str) -> bool:
    m = _SEMVER.match(version)
    if not m:
        raise ValueError(f"bad version {version!r}")
    return m.group(4) is not None


def version_key(version: str) -> tuple:
    """Sort key: semver precedence (a pre-release sorts before its release)."""
    m = _SEMVER.match(version)
    if not m:
        raise ValueError(f"bad version {version!r}")
    pre = m.group(4)
    pre_key: tuple = (1,) if pre is None else (0, tuple((0, int(p)) if p.isdigit() else (1, p) for p in pre.split(".")))
    return (int(m.group(1)), int(m.group(2)), int(m.group(3)), pre_key)


def sha256_file(path: str) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def human_size(n: int) -> str:
    for unit in ("B", "KB", "MB", "GB"):
        if n < 1024 or unit == "GB":
            return f"{n:.0f} {unit}" if unit == "B" else f"{n:.1f} {unit}"
        n /= 1024
    return f"{n} B"


def token(name: str, css: str | None = None) -> str:
    """A colour token from the app's tokens.css (the single source of truth)."""
    css = css if css is not None else open(TOKENS, encoding="utf-8").read()
    m = re.search(rf"--bl-{name}:\s*(#[0-9A-Fa-f]{{6}})", css)
    if not m:
        raise SystemExit(f"token {name} not found in tokens.css")
    return m.group(1)


LOGO = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect x="1.5" y="1.5" width="21" height="21" rx="5" fill="{panel}" stroke="{accent_dim}"/><path d="M7 16V8M12 18V6M17 14v-4" stroke="{accent}" stroke-width="2" stroke-linecap="round"/></svg>"""


def logo_svg() -> str:
    """The Beatloom mark, coloured from the design tokens (site favicon, Linux icon)."""
    css = open(TOKENS, encoding="utf-8").read()
    return LOGO.format(panel=token("bg-panel", css), accent=token("accent", css), accent_dim=token("accent-dim", css))


def workspace_version() -> str:
    text = open(os.path.join(ROOT, "Cargo.toml"), encoding="utf-8").read()
    ws = text.split("[workspace.package]", 1)[1]
    return re.search(r'^version\s*=\s*"([^"]+)"', ws, re.M).group(1)


if __name__ == "__main__":
    # Small CLI for the shell packaging scripts.
    cmd = sys.argv[1] if len(sys.argv) > 1 else ""
    if cmd == "logo":
        print(logo_svg())
    elif cmd == "version-from-tag":
        print(version_from_tag(sys.argv[2]))
    elif cmd == "workspace-version":
        print(workspace_version())
    elif cmd == "filename":
        key, version = sys.argv[2], sys.argv[3]
        print(next(a for a in ARTIFACTS if a.key == key).filename(version))
    else:
        raise SystemExit("usage: release_lib.py logo | version-from-tag <tag> | workspace-version | filename <key> <version>")

