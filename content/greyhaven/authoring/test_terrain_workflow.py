# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2", "pillow>=10.1"]
# ///
"""Focused host regressions. Run with uv run content/greyhaven/authoring/test_terrain_workflow.py."""

import json
from pathlib import Path
import tempfile
import unittest

from terrain_candidate import Refused, read_captured_fixture, sha256
from terrain_workflow import artifact, resolve


class TerrainWorkflowTest(unittest.TestCase):
    def test_captured_fixture_checks_digest_and_scope(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "fixture.json"
            snapshot = {
                "format": "mmorpg.greyhaven.geography-fixture",
                "version": 1,
                "subject": {"name": "Delving Heights", "margin": 20_000},
                "protection": {"height": [2]},
            }
            canonical = json.dumps(snapshot, sort_keys=True, separators=(",", ":")).encode()
            snapshot["fingerprint"] = sha256(canonical)
            path.write_text(json.dumps(snapshot))
            self.assertEqual(read_captured_fixture(path, "Delving Heights", 200), path.read_bytes())
            with self.assertRaises(Refused):
                read_captured_fixture(path, "Delving Heights", 100)
            snapshot["protection"]["height"] = [0]
            path.write_text(json.dumps(snapshot))
            with self.assertRaises(Refused):
                read_captured_fixture(path, "Delving Heights", 200)

    def test_reuse_checks_header_and_body(self):
        with tempfile.TemporaryDirectory() as temp:
            out, previous = (Path(temp) / name for name in ("next", "previous"))
            out.mkdir()
            (previous / "coarse").mkdir(parents=True)
            header = previous / "coarse" / "amplified.json"
            body = previous / "coarse" / "amplified.bin"
            header.write_text("{}")
            body.write_bytes(b"height grid")
            ref = artifact(previous, "coarse")
            for path in (header, body):
                original = path.read_bytes()
                path.write_bytes(b"changed")
                with self.assertRaisesRegex(Refused, "missing or changed coarse artifact"):
                    resolve(ref, "coarse", out, previous)
                self.assertFalse((out / "coarse").exists())
                path.write_bytes(original)
            resolve(ref, "coarse", out, previous)
            self.assertEqual(artifact(out, "coarse"), ref)


if __name__ == "__main__":
    unittest.main()
