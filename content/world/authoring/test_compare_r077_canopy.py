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
OLD_OAK = "scenery/greyhaven-old-growth.kit/scenes/greyhaven-old-growth.kit.ancient-oak/lod2.gltf"
DETAIL_OAK = OLD_OAK.replace("/lod2.gltf", "/lod1.gltf")
DETAIL_BEECH = DETAIL_OAK.replace("ancient-oak", "ancient-beech")


class CanopyComparisonTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.before = self.export("before", LEGACY, [])
        self.after = self.export("after", GROWN, [
            {"position": [1, 0, 2], "path": GROWN, "settlementFeatures": ["hayMeadow"]},
        ])

    def export(self, label, model, grown_trees, *, scale=None, old_growth_detail=None):
        directory = self.root / label
        directory.mkdir()
        scene = Scene()
        mesh = scene.mesh("Tree", [[0, 0, 0], [1, 0, 0], [0, 1, 0]], [[0, 1, 2]], [.4, .5, .2])
        root = scene.group("Tree batch", extras={"publishedScene": model}, children=[1])
        self.assertEqual(root, 0)
        placement = {"name": "Placement", "mesh": mesh, "translation": [1, 0, 2]}
        if scale is not None:
            placement["scale"] = scale
        scene.doc["nodes"].append(placement)
        scene.write(directory / "region.glb")
        (directory / "terrain.json").write_text('{"terrain": []}\n')
        hashes = {name: hashlib.sha256((directory / name).read_bytes()).hexdigest()
                  for name in ("region.glb", "terrain.json")}
        receipt = {"grownTrees": grown_trees}
        if old_growth_detail is not None:
            receipt["oldGrowthDetailBySpecies"] = old_growth_detail
        (directory / "candidate.json").write_text(json.dumps({"sha256": hashes, "scene": receipt}))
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

    def test_old_growth_detail_preserves_stems(self):
        baseline = self.export("old-growth-baseline", OLD_OAK, [], scale=[2, 1.5, 2])
        candidate = self.export("old-growth-detail", DETAIL_OAK, [], scale=[2, 1.5, 2],
                                old_growth_detail={"ancient-oak": 1})
        self.assertEqual(compare(baseline, candidate, self.root, old_growth_detail=True), {
            "stems": 1, "retainedModels": 0, "replacedOldGrowth": 1,
            "instancedTreeTrianglesBeforeCulling": {"baseline": 1, "candidate": 1},
            "oldGrowthDetailBySpecies": {"ancient-oak": 1},
        })

    def test_active_old_growth_detail_may_keep_all_stems_at_lod2(self):
        baseline = self.export("old-growth-baseline", OLD_OAK, [])
        candidate = self.export("old-growth-empty", OLD_OAK, [], old_growth_detail={})
        report = compare(baseline, candidate, self.root, old_growth_detail=True)
        self.assertEqual(report["retainedModels"], 1)
        self.assertEqual(report["oldGrowthDetailBySpecies"], {})

    def test_old_growth_detail_rejects_another_species_or_kit(self):
        baseline = self.export("old-growth-baseline", OLD_OAK, [])
        for index, wrong_model in enumerate((DETAIL_BEECH, GROWN)):
            with self.subTest(model=wrong_model):
                candidate = self.export(f"wrong-model-{index}", wrong_model, [],
                                        old_growth_detail={"ancient-oak": 1})
                with self.assertRaisesRegex(ValueError, "same-species old-growth LOD upgrade"):
                    compare(baseline, candidate, self.root, old_growth_detail=True)

    def test_old_growth_comparison_rejects_a_baseline_with_lod1(self):
        baseline = self.export("old-growth-baseline", DETAIL_OAK, [])
        candidate = self.export("old-growth-detail", DETAIL_OAK, [], old_growth_detail={})
        with self.assertRaisesRegex(ValueError, "Baseline old growth must use lod2"):
            compare(baseline, candidate, self.root, old_growth_detail=True)

    def test_old_growth_detail_rejects_changed_vertical_scale(self):
        baseline = self.export("old-growth-baseline", OLD_OAK, [])
        for index, (model, receipt) in enumerate(((OLD_OAK, {}), (DETAIL_OAK, {"ancient-oak": 1}))):
            with self.subTest(model=model):
                candidate = self.export(f"changed-scale-{index}", model, [], scale=[1, 1.1, 1],
                                        old_growth_detail=receipt)
                with self.assertRaisesRegex(ValueError, "changed transform"):
                    compare(baseline, candidate, self.root, old_growth_detail=True)

    def test_old_growth_detail_rejects_missing_or_inaccurate_counts(self):
        baseline = self.export("old-growth-baseline", OLD_OAK, [])
        for index, receipt in enumerate((None, {}, {"ancient-oak": 2}, {"ancient-oak": True},
                                         {"ancient-oak": 1, "ancient-beech": 0})):
            with self.subTest(receipt=receipt):
                candidate = self.export(f"wrong-count-{index}", DETAIL_OAK, [], old_growth_detail=receipt)
                with self.assertRaisesRegex(ValueError, "oldGrowthDetailBySpecies"):
                    compare(baseline, candidate, self.root, old_growth_detail=True)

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
