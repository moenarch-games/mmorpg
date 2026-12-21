"""Exercise the hillside comparison using independently packed saved fields."""

from base64 import b64encode
import hashlib
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

import numpy as np

from compare_r077_hillside_grass import compare


class HillsideComparisonTests(unittest.TestCase):
    def setUp(self):
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)

    def bake(self, name, changed, *, hillside=0, steep=False):
        directory = self.root / name
        directory.mkdir()
        terrain = {
            "origin": [250, 250], "step": 500, "rows": 2, "columns": 12,
            "heights": [[0] * 12 for _ in range(2)], "cornerHeights": [[0] * 13 for _ in range(3)],
        }
        if steep:
            terrain["heights"][0][8] = 175
        route = [[0, 0, 0], [0, 0, 10]]
        tiles = []
        for x, samples in changed.items():
            cover = np.zeros((21, 21, 4), dtype=np.uint8)
            for column, strength in samples:
                cover[1, column, 0] = strength
            tiles.append({"x": x, "z": 0, "size": 10, "samples": 21,
                          "coverage": b64encode(cover.tobytes()).decode()})
        sources = {"short": 1} if hillside else {}
        field = {"version": 1, "species": ["short", "tall", "clump", "dry"], "patchScale": 1,
                 "hillsideSamplesBySpecies": sources, "tiles": tiles}
        payloads = {"terrain.json": {"terrain": terrain}, "tracks.json": [route],
                    "district.json": {"cave": {"path": route, "summitPath": route}}, "grass-field.json": field,
                    "region.glb": hillside, "house-01.glb": "stable"}
        manifest = {}
        for file, payload in payloads.items():
            blob = json.dumps(payload).encode()
            (directory / file).write_bytes(blob)
            manifest[file] = hashlib.sha256(blob).hexdigest()
        report = {"atlasSource": "test", "seeds": {"scenery": 784},
                  "parameters": {"groundcover": {"hillsideGrassCover": hillside}},
                  "scene": {"vergePatchesByAsset": {}, "grassSamplesBySpecies": {"short": 1 + bool(hillside)},
                            "hillsideSamplesBySpecies": sources}, "sha256": manifest}
        (directory / "candidate.json").write_text(json.dumps(report))
        return directory

    def test_same_sample_at_two_tile_edges_counts_once(self):
        before = self.bake("zero", {0: [(2, 20)]})
        after = self.bake("full", {0: [(2, 20)], 30: [(20, 10)], 40: [(0, 10)]}, hillside=100)
        result = compare(before, after)
        self.assertEqual(result["addedLatticePoints"], 1)
        self.assertEqual(result["addedTiles"], 2)
        self.assertEqual(result["minimumChangedDistanceMetres"], 40)
        self.assertEqual(result["hillsideSamplesBySpecies"], {"short": 1})

    def test_coverage_decrease_is_rejected(self):
        before = self.bake("zero", {0: [(2, 20)]})
        after = self.bake("full", {0: [(2, 19)], 40: [(5, 10)]}, hillside=100)
        with self.assertRaisesRegex(ValueError, "coverage decreased"):
            compare(before, after)

    def test_change_near_routes_is_rejected(self):
        before = self.bake("zero", {0: [(2, 20)]})
        after = self.bake("full", {0: [(2, 20), (10, 10)], 40: [(5, 10)]}, hillside=100)
        with self.assertRaisesRegex(ValueError, "route corridor"):
            compare(before, after)

    def test_steep_terrain_cell_is_rejected(self):
        before = self.bake("zero", {0: [(2, 20)]}, steep=True)
        after = self.bake("full", {0: [(2, 20)], 40: [(5, 10)]}, hillside=100, steep=True)
        with self.assertRaisesRegex(ValueError, "steeper"):
            compare(before, after)

    def test_changed_house_digest_is_rejected(self):
        before = self.bake("zero", {0: [(2, 20)]})
        after = self.bake("full", {0: [(2, 20)], 40: [(5, 10)]}, hillside=100)
        (after / "house-01.glb").write_bytes(b"edited")
        with self.assertRaisesRegex(ValueError, "manifest digest"):
            compare(before, after)


if __name__ == "__main__":
    unittest.main()
