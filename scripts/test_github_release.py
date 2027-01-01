#!/usr/bin/env python3
"""Hermetic test of lib/github-release.sh's token fallback (#2125), which CI rarely takes itself, with a stubbed curl:
`python3 -m unittest scripts/test_github_release.py`."""
from __future__ import annotations

import os
import subprocess
import tempfile
import unittest
from pathlib import Path

LIBRARY = Path(__file__).resolve().parent / "lib/github-release.sh"

# Answers only the job's own token, as GitHub does when CI_TOKEN has expired.
CURL = r'''#!/usr/bin/env python3
import sys
from pathlib import Path
args = sys.argv[1:]
if 'header = "Authorization: Bearer own"' not in Path(args[args.index("--config") + 1]).read_text():
    sys.exit(22)
Path(args[args.index("-o") + 1]).write_text("{}")
'''


class GithubRelease(unittest.TestCase):
    def read(self, **tokens: str) -> tuple[subprocess.CompletedProcess[str], bool]:
        with tempfile.TemporaryDirectory() as work:
            curl, out = Path(work, "curl"), Path(work, "release.json")
            curl.write_text(CURL)
            curl.chmod(0o755)
            env = {key: value for key, value in os.environ.items() if key not in ("GH_TOKEN", "GITHUB_TOKEN")}
            script = 'source "$1"; github_release_json example/tool/releases/latest "$2"'
            result = subprocess.run(
                ["bash", "-c", script, "test", str(LIBRARY), str(out)],
                env=env | {"PATH": f"{work}:{env['PATH']}"} | tokens, text=True, capture_output=True, timeout=60,
            )
            return result, out.is_file()

    def test_a_refused_token_gives_way_to_the_jobs_own(self) -> None:
        result, written = self.read(GH_TOKEN="expired")
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse(written)
        result, written = self.read(GH_TOKEN="expired", GITHUB_TOKEN="own")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue(written)
        self.assertIn("Has the CI_TOKEN secret expired?", result.stderr)


if __name__ == "__main__":
    unittest.main()
