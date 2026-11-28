"""Release pipeline tests (stdlib unittest): python3 -m unittest discover -s scripts/release/tests"""

from __future__ import annotations

import functools
import http.server
import json
import os
import re
import shutil
import sys
import tempfile
import threading
import unittest


def write(path: str, text: str) -> None:
    with open(path, "w", encoding="utf-8") as f:
        f.write(text)


def read(path: str) -> str:
    with open(path, encoding="utf-8") as f:
        return f.read()

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))

import build_site  # noqa: E402
import manifest as mf  # noqa: E402
import verify_release  # noqa: E402
from release_lib import ARTIFACTS, content_type, is_prerelease, version_from_tag, version_key  # noqa: E402


def fake_artifacts(folder: str, version: str) -> None:
    os.makedirs(folder, exist_ok=True)
    for i, a in enumerate(ARTIFACTS):
        with open(os.path.join(folder, a.filename(version)), "wb") as f:
            f.write(f"{a.key} payload {i}".encode() * (i + 1))


class Typed(http.server.SimpleHTTPRequestHandler):
    """Static server with the release's explicit Content-Types (like the S3 uploads)."""

    def guess_type(self, path):
        return content_type(str(path))

    def log_message(self, *a):
        pass


class Server:
    def __init__(self, root: str):
        self.httpd = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Typed, directory=root))
        self.url = f"http://127.0.0.1:{self.httpd.server_address[1]}"
        threading.Thread(target=self.httpd.serve_forever, daemon=True).start()

    def close(self):
        self.httpd.shutdown()
        self.httpd.server_close()


class Versions(unittest.TestCase):
    def test_tags(self):
        self.assertEqual(version_from_tag("v0.1.0"), "0.1.0")
        self.assertEqual(version_from_tag("refs/tags/v0.2.0-beta.1"), "0.2.0-beta.1")
        for bad in ["0.1.0", "v1", "v1.2", "v01.2.3", "release-1.0.0", "v1.2.3+meta", "v0.1.0-local.1", "refs/tags/v0.3.0-LOCAL.2"]:
            with self.assertRaises(ValueError, msg=bad):
                version_from_tag(bad)
        self.assertTrue(is_prerelease("0.2.0-beta.1"))
        self.assertFalse(is_prerelease("0.2.0"))

    def test_ordering_and_promotion(self):
        self.assertLess(version_key("0.2.0-beta.1"), version_key("0.2.0"))
        self.assertLess(version_key("0.2.0-beta.2"), version_key("0.2.0-beta.10"))
        self.assertLess(version_key("0.9.9"), version_key("0.10.0"))
        self.assertTrue(mf.should_promote("0.1.0", None), "first release")
        self.assertTrue(mf.should_promote("0.1.1", {"version": "0.1.0"}))
        self.assertFalse(mf.should_promote("0.1.0", {"version": "0.1.1"}), "an older release never moves latest back")
        self.assertFalse(mf.should_promote("0.1.1", {"version": "0.1.1"}))
        self.assertFalse(mf.should_promote("0.2.0-beta.1", {"version": "0.1.1"}), "pre-releases never become latest")


class ManifestAndSite(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp()

    def tearDown(self):
        shutil.rmtree(self.tmp)

    def test_exactly_seven_artifacts_and_consistent_sums(self):
        art = os.path.join(self.tmp, "art")
        fake_artifacts(art, "0.1.0")
        entries = mf.collect("0.1.0", art)
        self.assertEqual(len(entries), 7)
        m = mf.manifest("0.1.0", "https://example.test/", entries, released="2026-11-28T00:00:00Z")
        self.assertEqual(m["assets"]["windows-x64"]["url"], "https://example.test/releases/0.1.0/beatloom-0.1.0-x64-setup.exe")
        sums = mf.sha256sums(entries)
        for key, name, sha, size in entries:
            self.assertIn(f"{sha}  {name}\n", sums)
            self.assertEqual(m["assets"][key]["sha256"], sha)
        # A missing or an unexpected file refuses the release.
        os.remove(os.path.join(art, "beatloom_0.1.0_arm64.deb"))
        with self.assertRaises(SystemExit):
            mf.collect("0.1.0", art)
        fake_artifacts(art, "0.1.0")
        open(os.path.join(art, "stray.zip"), "w").close()
        with self.assertRaises(SystemExit):
            mf.collect("0.1.0", art)

    def test_site_rows_match_sha256sums_and_work_without_js(self):
        art = os.path.join(self.tmp, "art")
        fake_artifacts(art, "0.3.0")
        entries = mf.collect("0.3.0", art)
        path = os.path.join(self.tmp, "latest.json")
        write(path, json.dumps(mf.manifest("0.3.0", "https://example.test", entries, released="2026-11-28T10:00:00Z")))
        out = os.path.join(self.tmp, "site")
        build_site.build(out, None, path)
        page = read(os.path.join(out, "index.html"))
        rows = re.findall(r'<tr data-asset="([^"]+)".*?<a class="file" href="([^"]+)">([^<]+)</a>.*?title="([0-9a-f]{64})"', page)
        self.assertEqual(len(rows), 7, "one row per artifact")
        sums = {name: sha for _, name, sha, _ in entries}
        for key, href, name, sha in rows:
            self.assertEqual(sha, sums[name], f"{key}: table checksum = SHA256SUMS")
            self.assertTrue(href.endswith("/releases/0.3.0/" + name))
        self.assertIn('id="version-badge" title="Latest release">v0.3.0<', page, "baked version without JS")
        self.assertIn("released 2026-11-28", page)
        self.assertNotRegex(page, r"\{\{[A-Z_]+\}\}")

    def test_missing_manifest_falls_back_to_the_baked_version(self):
        out = os.path.join(self.tmp, "site")
        r = build_site.build(out, None, os.path.join(self.tmp, "nope.json"))
        page = read(os.path.join(out, "index.html"))
        self.assertIn(f">v{r['version']}<", page)
        self.assertIn(f"/releases/{r['version']}/beatloom_{r['version']}_amd64.deb", page)
        self.assertNotIn("<img src=\"assets/screenshots", page, "no screenshots on disk: no images")


class SiteLinks(unittest.TestCase):
    """Link checker over the BUILT site: local references exist, release links are immutable paths."""

    def test_every_local_reference_resolves(self):
        out = tempfile.mkdtemp()
        try:
            r = build_site.build(out, None, None)
            page = read(os.path.join(out, "index.html"))
            refs = re.findall(r'(?:href|src)="([^"]+)"', page)
            self.assertTrue(refs)
            ids = set(re.findall(r'id="([^"]+)"', page))
            for ref in refs:
                if ref.startswith("#"):
                    self.assertIn(ref[1:], ids, f"dangling anchor {ref}")
                elif ref.startswith(("https://", "http://")):
                    self.assertRegex(ref, r"^https://(github\.com/glabSdr/beatloom|rustup\.rs)", f"unexpected external link {ref}")
                elif ref.startswith("/releases/"):
                    self.assertRegex(ref, rf"^/releases/{re.escape(r['version'])}/[^/]+$", "immutable version path")
                else:
                    self.assertTrue(os.path.isfile(os.path.join(out, ref)), f"missing file {ref}")
            # The script fetches only the manifest.
            self.assertEqual(re.findall(r'fetch\("([^"]+)"', page), ["/releases/latest.json"])
        finally:
            shutil.rmtree(out)


class Verify(unittest.TestCase):
    def setUp(self):
        self.root = tempfile.mkdtemp()
        rel = os.path.join(self.root, "releases", "0.1.0")
        fake_artifacts(rel, "0.1.0")
        self.server = Server(self.root)
        entries = mf.collect("0.1.0", rel)
        write(os.path.join(rel, "SHA256SUMS"), mf.sha256sums(entries))
        self.m = mf.manifest("0.1.0", self.server.url, entries)
        write(os.path.join(self.root, "releases", "latest.json"), json.dumps(self.m))
        self.rel = rel

    def tearDown(self):
        self.server.close()
        shutil.rmtree(self.root)

    def test_a_correct_release_verifies(self):
        self.assertEqual(verify_release.verify(self.server.url + "/releases/latest.json", "0.1.0"), [])

    def test_corrupt_missing_or_mistyped_files_fail(self):
        name = ARTIFACTS[3].filename("0.1.0")
        with open(os.path.join(self.rel, name), "ab") as f:
            f.write(b"tampered")
        errs = verify_release.verify(self.server.url + "/releases/latest.json")
        self.assertTrue(any("sha256" in e for e in errs), errs)
        os.remove(os.path.join(self.rel, ARTIFACTS[0].filename("0.1.0")))
        errs = verify_release.verify(self.server.url + "/releases/latest.json")
        self.assertTrue(any("HTTP 404" in e for e in errs), errs)
        self.assertTrue(verify_release.verify(self.server.url + "/releases/latest.json", "9.9.9"))

    def test_content_types_are_explicit(self):
        self.assertEqual(content_type("index.html"), "text/html; charset=utf-8")
        self.assertEqual(content_type("site.abc.css"), "text/css; charset=utf-8")
        self.assertEqual(content_type("latest.json"), "application/json")
        self.assertEqual(content_type("logo.svg"), "image/svg+xml")
        self.assertEqual(content_type("x.woff2"), "font/woff2")
        self.assertEqual(content_type("releases/0.1.0/SHA256SUMS"), "text/plain; charset=utf-8")
        self.assertEqual(content_type("a.dmg"), "application/x-apple-diskimage")


if __name__ == "__main__":
    unittest.main()
