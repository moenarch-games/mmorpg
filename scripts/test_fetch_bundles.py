#!/usr/bin/env python3
"""Hermetic tests of fetch-bundles.sh's authenticated fallback (#1975) and pins, with a stubbed curl:
`python3 -m unittest scripts/test_fetch_bundles.py`."""
from __future__ import annotations

import hashlib
import io
import itertools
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
KIT = {"dest": "scenery/demo.kit", "release": "demo-kit", "archive": "demo"}
FIGURE = {"dest": "characters/demo.figure", "release": "demo-figure"}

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


class FetchBundles(unittest.TestCase):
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
        self.asset_ids = itertools.count(101)

    def respond(self, url: str, body: bytes) -> None:
        (self.responses / url.replace(":", "%3A").replace("/", "%2F")).write_bytes(body)

    def publish(self, tag: str, files: dict[str, bytes]) -> None:
        """Publishes release `tag` with `files` on the stubbed API."""
        assets = []
        for name, body in files.items():
            number = next(self.asset_ids)
            assets.append({"id": number, "name": name, "digest": f"sha256:{hashlib.sha256(body).hexdigest()}"})
            self.respond(f"{API}/assets/{number}", body)
        self.respond(f"{API}/tags/{tag}", json.dumps({"assets": assets}).encode())

    def fetch(
        self, bundle: dict[str, str], token: str | None = TOKEN, own_token: str | None = None, pins: list[dict[str, str]] | None = None, args: tuple[str, ...] = (),
        repository: str = REPOSITORY,
    ) -> subprocess.CompletedProcess[str]:
        manifest = {"repository": repository, "bundles": [bundle]}
        (self.root / "scripts/bundles.json").write_text(json.dumps(manifest))
        (self.root / "scripts/bundles.pin.json").write_text(json.dumps({"pins": pins or []}))
        env = {key: value for key, value in os.environ.items() if key not in ("GH_TOKEN", "GITHUB_TOKEN")}
        env |= {
            "PATH": f"{self.work / 'bin'}:{env['PATH']}",
            "TMPDIR": str(self.work / "tmp"),
            "STUB_LOG": str(self.log),
            "STUB_RESPONSES": str(self.responses),
        }
        if token:
            env["GH_TOKEN"] = token
        if own_token:
            env["GITHUB_TOKEN"] = own_token
        return subprocess.run(
            ["bash", str(self.root / "scripts/fetch-bundles.sh"), *args], env=env, text=True, capture_output=True, timeout=60
        )

    def archive(self, manifest: bytes) -> bytes:
        """A bundle tar holding `manifest`."""
        archive = io.BytesIO()
        with tarfile.open(fileobj=archive, mode="w") as tar:
            entry = tarfile.TarInfo("manifest.json")
            entry.size = len(manifest)
            tar.addfile(entry, io.BytesIO(manifest))
        return archive.getvalue()

    def pin(self, tar: bytes, version: str = "demo-kit-v1") -> dict[str, str]:
        url = f"https://github.com/{REPOSITORY}/releases/download/{version}/demo.tar"
        return {"release": "demo-kit", "tarUrl": url, "tarSha256": hashlib.sha256(tar).hexdigest()}

    def test_a_pinned_bundle_ignores_what_the_rolling_release_holds(self) -> None:
        first, second = self.archive(b'{"build": 1}'), self.archive(b'{"build": 2}')
        self.publish("demo-kit-v1", {"demo.tar": first})
        self.publish("demo-kit-v2", {"demo.tar": second})
        self.publish("demo-kit", {"export.ref.json": b"{}", "demo.tar": second})
        manifest = self.root / "web/public/scenery/demo.kit/manifest.json"

        result = self.fetch(KIT, pins=[self.pin(first)])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(manifest.read_bytes(), b'{"build": 1}')
        self.assertNotIn("/demo-kit/", self.log.read_text())

        # The copy is the pinned build, so nothing is asked again; a moved pin replaces it.
        self.log.write_text("")
        self.assertEqual(self.fetch(KIT, pins=[self.pin(first)]).returncode, 0)
        self.assertEqual(self.log.read_text(), "")
        self.assertEqual(self.fetch(KIT, pins=[self.pin(second, "demo-kit-v2")]).returncode, 0)
        self.assertEqual(manifest.read_bytes(), b'{"build": 2}')

    def test_a_refused_token_gives_way_to_the_jobs_own(self) -> None:
        self.publish("demo-figure", {"export.ref.json": b"{}", "model.bin": b"figure"})
        self.assertNotEqual(self.fetch(FIGURE, token="expired").returncode, 0)
        result = self.fetch(FIGURE, token="expired", own_token=TOKEN)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("Has the CI_TOKEN secret expired?", result.stderr)
        self.assertEqual((self.root / "web/public/characters/demo.figure/model.bin").read_bytes(), b"figure")

    def test_a_bundle_and_its_pin_come_from_the_repository_it_names(self) -> None:
        tar = self.archive(b'{"build": 1}')
        self.publish("demo-kit", {"export.ref.json": b"{}", "demo.tar": tar})
        self.publish("demo-kit-v1", {"demo.tar": tar})
        bundle = {"dest": "scenery/demo.kit", "release": "demo-kit", "archive": "demo", "repository": REPOSITORY}
        for pins in ([], [self.pin(tar)]):
            with self.subTest(pins=pins):
                result = self.fetch(bundle, pins=pins, repository="someone/else")
                self.assertEqual(result.returncode, 0, result.stderr)
        del bundle["repository"]
        result = self.fetch(bundle, pins=[self.pin(tar)], repository="someone/else")
        self.assertIn("unexpected pin", result.stderr)

    def test_a_pinned_bundle_with_other_content_is_refused(self) -> None:
        self.publish("demo-kit-v1", {"demo.tar": self.archive(b'{"build": 2}')})

        result = self.fetch(KIT, pins=[self.pin(self.archive(b'{"build": 1}'))])

        self.assertNotEqual(result.returncode, 0)
        self.assertIn("demo-kit-v1/demo.tar is not the build scripts/bundles.pin.json pins", result.stderr)
        self.assertFalse((self.root / "web/public/scenery/demo.kit").exists())

    def test_a_pin_must_name_a_version_of_a_listed_bundle(self) -> None:
        tar = self.archive(b"{}")
        for pin in (self.pin(tar, "demo-kit"), self.pin(tar) | {"release": "other-kit"}, self.pin(tar) | {"tarSha256": "0"}):
            result = self.fetch(KIT, pins=[pin])
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("bundles.pin.json", result.stderr)
        self.assertFalse(self.log.exists())

    def pin_files(self, version: str, files: dict[str, bytes], listed: dict[str, bytes] | None = None) -> dict[str, str]:
        """Publishes `files` as `version` of the figure, whose SHA256SUMS lists them (or `listed`), and pins it."""
        lines = [f"{hashlib.sha256(body).hexdigest()}  {name}\n" for name, body in sorted((listed or files).items())]
        sums = "".join(lines).encode()
        self.publish(version, files | {"SHA256SUMS": sums})
        url = f"https://github.com/{REPOSITORY}/releases/download/{version}/SHA256SUMS"
        return {"release": "demo-figure", "filesUrl": url, "filesSha256": hashlib.sha256(sums).hexdigest()}

    def test_pinned_files_are_checked_and_ignore_what_the_rolling_release_holds(self) -> None:
        files = {"body.glb": b"body", "index.json": b"[1]"}
        first = self.pin_files("demo-figure-v1", files | {"figure.tar": b"tar", "figure.tar.sha256": b"sum"})
        second = self.pin_files("demo-figure-v2", {"body.glb": b"body", "index.json": b"[2]", "new.bin": b"new"})
        self.publish("demo-figure", {"body.glb": b"live"})
        dest = self.root / "web/public/characters/demo.figure"
        record = ("DIGESTS", "PIN", "RELEASE")

        result = self.fetch(FIGURE, pins=[first])
        self.assertEqual(result.returncode, 0, result.stderr)
        # The review tar is left out, as from the rolling release.
        self.assertEqual({path.name: path.read_bytes() for path in dest.iterdir() if path.name not in record}, files)
        self.assertEqual((dest / "RELEASE").read_text(), "demo-figure-v1\n")
        body = hashlib.sha256(b"body").hexdigest()
        self.assertEqual((dest / "DIGESTS").read_text().splitlines()[0], f"body.glb {body}")

        # The copy is the pinned build, so nothing is asked again; a moved pin downloads what differs.
        self.log.write_text("")
        self.assertEqual(self.fetch(FIGURE, pins=[first]).returncode, 0)
        self.assertEqual(self.log.read_text(), "")
        result = self.fetch(FIGURE, pins=[second])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(((dest / "index.json").read_bytes(), (dest / "new.bin").read_bytes()), (b"[2]", b"new"))
        self.assertNotIn("demo-figure-v2/body.glb", self.log.read_text())
        self.assertNotIn("/demo-figure/", self.log.read_text())

    def test_a_pinned_file_or_list_with_other_content_is_refused(self) -> None:
        dest = self.root / "web/public/characters/demo.figure"
        good = self.pin_files("demo-figure-v1", {"body.glb": b"body", "index.json": b"[]"})
        self.assertEqual(self.fetch(FIGURE, pins=[good]).returncode, 0)

        changed = self.pin_files("demo-figure-v2", {"body.glb": b"other"}, listed={"body.glb": b"new body"})
        result = self.fetch(FIGURE, pins=[changed])
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("demo-figure-v2/body.glb is not the file the release lists", result.stderr)

        result = self.fetch(FIGURE, pins=[changed | {"filesSha256": good["filesSha256"]}])
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("demo-figure-v2/SHA256SUMS is not the build scripts/bundles.pin.json pins", result.stderr)

        missing = self.pin_files("demo-figure-v3", {"body.glb": b"body"}, listed={"body.glb": b"body", "gone.bin": b""})
        self.assertNotEqual(self.fetch(FIGURE, pins=[missing]).returncode, 0)
        outside = self.pin_files("demo-figure-v4", {"body.glb": b"body"}, listed={"../body.glb": b"body"})
        self.assertIn("unexpected SHA256SUMS line", self.fetch(FIGURE, pins=[outside]).stderr)
        # The copy of the last good build stays as it was.
        self.assertEqual((dest / "body.glb").read_bytes(), b"body")
        self.assertEqual((dest / "RELEASE").read_text(), "demo-figure-v1\n")

    def test_a_pin_must_be_of_the_kind_its_bundle_is_fetched_by(self) -> None:
        files = self.pin_files("demo-figure-v1", {"body.glb": b"body"})
        cases = [
            (FIGURE, files | {"filesUrl": files["filesUrl"].replace("SHA256SUMS", "body.glb")}),
            (FIGURE, files | {"filesUrl": files["filesUrl"].replace("demo-figure-v1", "demo-figure")}),
            (FIGURE, files | {"tarSha256": files["filesSha256"]}),
            (KIT | {"release": "demo-figure"}, files),
            (FIGURE | {"release": "demo-kit"}, self.pin(b"")),
        ]
        for bundle, pin in cases:
            result = self.fetch(bundle, pins=[pin])
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("bundles.pin.json", result.stderr)
        self.assertFalse(self.log.exists())

    def test_archive_is_fetched_through_the_api(self) -> None:
        self.publish("demo-kit", {"export.ref.json": b'{"ref": 1}', "demo.tar": self.archive(b"{}")})

        result = self.fetch(KIT)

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

        result = self.fetch(FIGURE)

        self.assertEqual(result.returncode, 0, result.stderr)
        dest = self.root / "web/public/characters/demo.figure"
        self.assertEqual({name: (dest / name).read_bytes() for name in files}, files)

    def test_unpinned_files_follow_the_rolling_release_and_a_pin_can_come_and_go(self) -> None:
        dest = self.root / "web/public/characters/demo.figure"
        self.publish("demo-figure", {"body.glb": b"body", "index.json": b"[1]"})
        self.assertEqual(self.fetch(FIGURE).returncode, 0)

        # An upload that changes one file is followed, and only that file is downloaded.
        self.publish("demo-figure", {"body.glb": b"body", "index.json": b"[2]"})
        self.log.write_text("")
        result = self.fetch(FIGURE)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((dest / "index.json").read_bytes(), b"[2]")
        self.assertNotIn("body.glb", self.log.read_text())
        self.assertFalse((dest / "PIN").exists())

        pin = self.pin_files("demo-figure-v1", {"body.glb": b"body", "index.json": b"[1]"})
        self.assertEqual(self.fetch(FIGURE, pins=[pin]).returncode, 0)
        self.assertEqual((dest / "index.json").read_bytes(), b"[1]")
        self.assertEqual(self.fetch(FIGURE).returncode, 0)
        self.assertEqual((dest / "index.json").read_bytes(), b"[2]")
        self.assertFalse((dest / "PIN").exists())

        # A file that is not what the release's digests say is refused, and the copy stays.
        self.publish("demo-figure", {"body.glb": b"new"})
        asset = json.loads((self.responses / f"{API}/tags/demo-figure".replace(":", "%3A").replace("/", "%2F")).read_bytes())["assets"][0]
        self.respond(f"{API}/assets/{asset['id']}", b"broken")
        result = self.fetch(FIGURE)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("demo-figure/body.glb is not the file the release lists", result.stderr)
        self.assertEqual((dest / "index.json").read_bytes(), b"[2]")

    def test_live_prints_the_published_checksum_of_what_no_pin_covers(self) -> None:
        tar = self.archive(b"{}")
        digest = hashlib.sha256(tar).hexdigest()
        self.publish("demo-kit", {"demo.tar": tar, "demo.tar.sha256": f"{digest}  demo.tar\n".encode()})
        result = self.fetch(KIT, args=("--live",))
        self.assertEqual((result.returncode, result.stdout), (0, f"demo-kit {digest} web/public/scenery/demo.kit\n"), result.stderr)
        self.assertNotIn("demo.tar\n", self.log.read_text())

        # A new upload of one file changes the line of a bundle that is published file by file.
        self.publish("demo-figure", {"body.glb": b"1"})
        first = self.fetch(FIGURE, args=("--live",))
        self.publish("demo-figure", {"body.glb": b"2"})
        second = self.fetch(FIGURE, args=("--live",))
        self.assertEqual((first.returncode, second.returncode), (0, 0), first.stderr + second.stderr)
        self.assertRegex(first.stdout, r"^demo-figure [0-9a-f]{64} web/public/characters/demo\.figure\n$")
        self.assertNotEqual(first.stdout, second.stdout)

        # The pin file covers a pinned bundle. What cannot be read is an error, never an empty answer.
        pinned = self.fetch(KIT, pins=[self.pin(tar)], args=("--live",))
        self.assertEqual((pinned.returncode, pinned.stdout), (0, ""))
        for files in ({"demo.tar": tar}, {"demo.tar.sha256": b"<html>"}):
            self.publish("demo-kit", files)
            self.assertNotEqual(self.fetch(KIT, args=("--live",)).returncode, 0)
        self.assertNotEqual(self.fetch(FIGURE | {"release": "gone"}, args=("--live",)).returncode, 0)
        self.assertFalse((self.root / "web").exists())

    def test_without_a_token_the_failed_download_fails(self) -> None:
        self.publish("demo-kit", {"export.ref.json": b"{}"})

        result = self.fetch(KIT, token=None)

        self.assertNotEqual(result.returncode, 0)
        self.assertFalse((self.root / "web/public/scenery/demo.kit").exists())


if __name__ == "__main__":
    unittest.main()
