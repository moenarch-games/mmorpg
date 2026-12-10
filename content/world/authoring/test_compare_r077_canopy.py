"""Verify the canopy comparison against real GLBs and district product bytes."""

import hashlib
import json
from pathlib import Path
import tempfile
import unittest

from compare_r077_canopy import compare
from r077_glb import Scene


LEGACY = "scenery/greyhaven.nature/scenes/greyhaven.nature.tree.broadleaf/cards.gltf"
GROWN = "scenery/greyhaven-trees.kit/scenes/greyhaven-trees.kit.beech/lod1.gltf"


class CanopyComparisonTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.before = self.export("before", LEGACY, [])
        self.after = self.export("after", GROWN, [
            {"position": [1, 0, 2], "path": GROWN, "settlementFeatures": ["hayMeadow"]},
        ])

    def export(self, label, model, grown_trees):
        directory = self.root / label
        directory.mkdir()
        scene = Scene()
        mesh = scene.mesh("Tree", [[0, 0, 0], [1, 0, 0], [0, 1, 0]], [[0, 1, 2]], [.4, .5, .2])
        root = scene.group("Tree batch", extras={"publishedScene": model}, children=[1])
        self.assertEqual(root, 0)
        scene.doc["nodes"].append({"name": "Placement", "mesh": mesh, "translation": [1, 0, 2]})
        scene.write(directory / "region.glb")
        (directory / "terrain.json").write_text('{"terrain": []}\n')
        hashes = {name: hashlib.sha256((directory / name).read_bytes()).hexdigest()
                  for name in ("region.glb", "terrain.json")}
        (directory / "candidate.json").write_text(json.dumps({
            "sha256": hashes, "scene": {"grownTrees": grown_trees},
        }))
        return directory

    def test_valid_exports_compare_even_when_regional_glbs_differ(self):
        self.assertNotEqual((self.before / "region.glb").read_bytes(), (self.after / "region.glb").read_bytes())
        self.assertEqual(compare(self.before, self.after, self.root), {
            "stems": 1, "retainedModels": 0, "replacedBroadleaves": 1,
            "instancedTreeTrianglesBeforeCulling": {"baseline": 1, "candidate": 1},
            "placementsByPlace": {"hayMeadow": 1},
        })

    def test_corruption_requires_unchanged_bytes_in_both_exports(self):
        for directory in (self.before, self.after):
            for name in ("terrain.json", "region.glb"):
                with self.subTest(export=directory.name, product=name):
                    file = directory / name
                    original = file.read_bytes()
                    try:
                        # Both manifests still agree about terrain. Even the GLB remains readable.
                        file.write_bytes(original + b"\n")
                        with self.assertRaisesRegex(ValueError, rf"checksum differs for {name}"):
                            compare(self.before, self.after, self.root)
                    finally:
                        file.write_bytes(original)

    def test_route_comparison_counts_only_route_detail_receipts(self):
        routed = self.export("routed", GROWN, [
            {"position": [1, 0, 2], "path": GROWN, "routeDetail": {"habitat": "Moist sheltered woodland"}},
        ])
        self.assertEqual(compare(self.before, routed, self.root, route_details=True)["placementsByHabitat"],
                         {"Moist sheltered woodland": 1})
        with self.assertRaisesRegex(ValueError, "replacement count"):
            compare(self.before, self.after, self.root, route_details=True)

    def test_manifests_cannot_claim_a_file_outside_the_export(self):
        external = self.root / "shared-file"
        external.write_bytes(b"outside")
        for directory in (self.before, self.after):
            file = directory / "candidate.json"
            report = json.loads(file.read_text())
            report["sha256"]["../shared-file"] = hashlib.sha256(external.read_bytes()).hexdigest()
            file.write_text(json.dumps(report))
        with self.assertRaisesRegex(ValueError, "must be a file in the district export"):
            compare(self.before, self.after, self.root)

    def test_regional_scene_must_have_a_digest(self):
        for directory in (self.before, self.after):
            file = directory / "candidate.json"
            report = json.loads(file.read_text())
            del report["sha256"]["region.glb"]
            file.write_text(json.dumps(report))
        with self.assertRaisesRegex(ValueError, r"missing region\.glb"):
            compare(self.before, self.after, self.root)
