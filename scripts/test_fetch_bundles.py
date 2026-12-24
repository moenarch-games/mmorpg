#!/usr/bin/env python3
"""Hermetic tests of fetch-bundles.sh's authenticated fallback (#1975), with a stubbed curl:
`python3 -m unittest scripts/test_fetch_bundles.py`."""
from __future__ import annotations

import hashlib
import io
import json
import os
import shutil
import subprocess
import tarfile
import tempfile
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent
REPOSITORY = "example/assets"
API = f"https://api.github.com/repos/{REPOSITORY}/releases"
TOKEN = "test-token"

# Answers a URL from the directory STUB_RESPONSES as GitHub would: the public downloads are down,
# and the API serves only requests that carry the token in their --config file.
CURL = r'''#!/usr/bin/env python3
import os, sys, urllib.parse
from pathlib import Path
args = sys.argv[1:]
url, out = args[-1], args[args.index("-o") + 1]
with open(os.environ["STUB_LOG"], "a") as log:
    log.write(url + "\n")
config = Path(args[args.index("--config") + 1]).read_text() if "--config" in args else ""
response = Path(os.environ["STUB_RESPONSES"], urllib.parse.quote(url, safe=""))
if 'header = "Authorization: Bearer test-token"' not in config or not response.is_file():
    sys.exit(22)
Path(out).write_bytes(response.read_bytes())
'''


class AuthenticatedFallback(unittest.TestCase):
    def setUp(self) -> None:
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.work = Path(temporary.name)
        self.root = self.work / "root"
        (self.root / "scripts/lib").mkdir(parents=True)
        for script in ("fetch-bundles.sh", "lib/github-release.sh"):
            shutil.copy(SCRIPTS / script, self.root / "scripts" / script)
        self.log = self.work / "curl.log"
        self.responses = self.work / "responses"
        self.responses.mkdir()
        curl = self.work / "bin/curl"
        curl.parent.mkdir()
        curl.write_text(CURL)
        curl.chmod(0o755)
        (self.work / "tmp").mkdir()

    def respond(self, url: str, body: bytes) -> None:
        (self.responses / url.replace(":", "%3A").replace("/", "%2F")).write_bytes(body)

    def publish(self, tag: str, files: dict[str, bytes]) -> None:
        """Publishes release `tag` with `files` on the stubbed API."""
        assets = []
        for number, (name, body) in enumerate(files.items(), start=101):
            assets.append({"id": number, "name": name, "digest": f"sha256:{hashlib.sha256(body).hexdigest()}"})
            self.respond(f"{API}/assets/{number}", body)
        self.respond(f"{API}/tags/{tag}", json.dumps({"assets": assets}).encode())

    def fetch(self, bundle: dict[str, str], token: str | None = TOKEN) -> subprocess.CompletedProcess[str]:
        manifest = {"repository": REPOSITORY, "bundles": [bundle]}
        (self.root / "scripts/bundles.json").write_text(json.dumps(manifest))
        env = {key: value for key, value in os.environ.items() if key not in ("GH_TOKEN", "GITHUB_TOKEN")}
        env |= {
            "PATH": f"{self.work / 'bin'}:{env['PATH']}",
            "TMPDIR": str(self.work / "tmp"),
            "STUB_LOG": str(self.log),
            "STUB_RESPONSES": str(self.responses),
        }
        if token:
            env["GH_TOKEN"] = token
        return subprocess.run(
            ["bash", str(self.root / "scripts/fetch-bundles.sh")], env=env, text=True, capture_output=True, timeout=60
        )

    def test_archive_is_fetched_through_the_api(self) -> None:
        archive = io.BytesIO()
        with tarfile.open(fileobj=archive, mode="w") as tar:
            entry = tarfile.TarInfo("manifest.json")
            entry.size = 2
            tar.addfile(entry, io.BytesIO(b"{}"))
        self.publish("demo-kit", {"export.ref.json": b'{"ref": 1}', "demo.tar": archive.getvalue()})

        result = self.fetch({"dest": "scenery/demo.kit", "release": "demo-kit", "archive": "demo"})

        self.assertEqual(result.returncode, 0, result.stderr)
        dest = self.root / "web/public/scenery/demo.kit"
        self.assertEqual((dest / "manifest.json").read_bytes(), b"{}")
        self.assertEqual((dest / "export.ref.json").read_bytes(), b'{"ref": 1}')
        self.assertEqual((dest / "RELEASE").read_text(), "demo-kit\n")
        public = f"https://github.com/{REPOSITORY}/releases/download/demo-kit"
        # The public URL comes first for each file, and the release is described once.
        self.assertEqual(
            self.log.read_text().splitlines(),
            [
                f"{public}/export.ref.json",
                f"{API}/tags/demo-kit",
                f"{API}/assets/101",
                f"{public}/demo.tar",
                f"{API}/assets/102",
            ],
        )

    def test_files_are_fetched_through_the_api(self) -> None:
        files = {"body.glb": b"body", "index.json": b"[]"}
        self.publish("demo-figure", files)

        result = self.fetch({"dest": "characters/demo.figure", "release": "demo-figure"})

        self.assertEqual(result.returncode, 0, result.stderr)
        dest = self.root / "web/public/characters/demo.figure"
        self.assertEqual({name: (dest / name).read_bytes() for name in files}, files)

    def test_without_a_token_the_failed_download_fails(self) -> None:
        self.publish("demo-kit", {"export.ref.json": b"{}"})

        result = self.fetch({"dest": "scenery/demo.kit", "release": "demo-kit", "archive": "demo"}, token=None)

        self.assertNotEqual(result.returncode, 0)
        self.assertFalse((self.root / "web/public/scenery/demo.kit").exists())


if __name__ == "__main__":
    unittest.main()
