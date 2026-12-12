"""Exercise the worker's terrain-to-dress state boundary without a whole atlas bake."""

from io import StringIO
import json
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from r077_groundcover import GrassProfile
from r077_workflow_worker import serve


class WorkflowWorkerTests(unittest.TestCase):
    def test_dress_uses_prepared_terrain_and_its_own_resolved_bundle_root(self):
        base, overlay = Path("base-public"), Path("overlay-public").resolve()
        args = SimpleNamespace(out=Path("protocol-artifacts"), public=base, asset_tooling=Path("asset-tooling"))
        terrain = SimpleNamespace(metrics=lambda: {"terrainSha256": "digest"})
        published = {"houseOutputs": [], "sha256": {"region.glb": "scene"},
                     "scene": {"treeInstances": 15, "understoryInstances": 8, "vergePatchesByAsset": {"flowers-white": 1},
                               "grassSamplesBySpecies": {"short": 2}, "grassFieldTiles": 1, "grownConifers": [{}],
                               "forestFloorInstances": 120, "woodlandSamplesBySpecies": {"short": 1},
                               "hillsideSamplesBySpecies": {"short": 1},
                               "grownTrees": [{"routeDetail": {"distance": 10}}],
                               "grownWoodlandByLod": {"lod1": 10, "lod2": 14},
                               "woodlandStands": {"removedStems": 3}, "riparianAlders": [{}, {}],
                               "streamsideShrubPatches": [{"positions": [[0, 0, 0], [1, 0, 1]]}],
                               "waterBed": {"triangles": 5, "maxDepthMetres": 2.4}}}
        layout = {"kind": "terrain", "worksSeed": 77, "reliefAmplitude": 0.5, "quarryCutDepth": 4.5,
                  "waterBedDepth": 2.4, "shorelineTrim": 10}
        dress = {"kind": "dress", "vegetationSeed": 733177, "meadowBudget": 3, "public": str(overlay),
                 "grownTrees": True, "settlementTreeBudget": 3, "grownShrubs": True, "shrubBudget": 20,
                 "coniferDetailBudget": 32, "broadleafDetailBudget": 128, "grownWoodlandCover": 75, "oldGrowthDetailReach": 220, "forestFloorBudget": 1200,
                 "standVariation": 80, "alderCover": 95, "streamsideShrubShare": 40,
                 "houseRoof": "slate", "houseAttachment": "side-porch", "longhouseLength": "12m",
                 "houseEntry": "family", "houseFloor": "planks", "houseFoundation": "stepped", "furnishHouses": True,
                 "hamletSize": 2, "houseHearth": True,
                 "furnitureSeed": 8372, "woodlandGrassCover": 80, "hillsideGrassCover": 75, "groundEcology": 100}
        requests = [dress, layout, {**dress, "woodlandGrassCover": 101}, dress, {**layout, "reliefAmplitude": 9}, dress]
        response_lines = StringIO()
        with (patch("r077_workflow_worker.prepare_candidate", return_value=terrain) as prepare,
              patch("r077_workflow_worker.publish_candidate", return_value=published) as publish):
            self.assertEqual(0, serve(args, map(json.dumps, requests), response_lines))
        responses = [json.loads(line) for line in response_lines.getvalue().splitlines()]
        self.assertEqual([False, True, False, True, False, False], [row["ok"] for row in responses])
        self.assertEqual(responses[1]["metrics"]["terrainSha256"], "digest")
        self.assertIn("Woodland grass cover", responses[2]["error"])
        self.assertNotIn("hayMeadow", responses[3]["metrics"])
        self.assertEqual(responses[3]["metrics"]["flowerPatches"], 1)
        self.assertEqual(responses[3]["metrics"]["grownConifers"], 1)
        self.assertEqual(responses[3]["metrics"]["grownRouteBroadleaves"], 1)
        self.assertEqual(responses[3]["metrics"]["grownWoodlandByLod"], {"lod1": 10, "lod2": 14})
        self.assertEqual(responses[3]["metrics"]["woodlandStands"], {"removedStems": 3})
        self.assertEqual(responses[3]["metrics"]["riparianAlders"], 2)
        self.assertEqual(responses[3]["metrics"]["streamsideShrubs"], 2)
        self.assertEqual(responses[3]["metrics"]["waterBed"], {"triangles": 5, "maxDepthMetres": 2.4})
        self.assertEqual(responses[3]["metrics"]["forestFloorInstances"], 120)
        self.assertEqual(responses[3]["metrics"]["grassSamplesBySpecies"], {"short": 2})
        self.assertEqual(responses[3]["metrics"]["woodlandSamplesBySpecies"], {"short": 1})
        self.assertEqual(responses[3]["metrics"]["hillsideSamplesBySpecies"], {"short": 1})
        prepare.assert_called_once_with(77, 0.5, base, quarry_cut_depth=4.5, water_bed_depth=2.4, shoreline_trim=10.0)
        publish.assert_called_once_with(terrain, Path(args.out).resolve(), overlay, args.asset_tooling, 733177, 3,
                                        hamlet_size=2, kitchen_garden=False, garden_beds=4, garden_bed_source="published",
                                        garden_crop_seed=1402, hay_meadow=False, haystacks=3, haystack_source="published",
                                        meadow_size=1, mown_percent=40, house_form="mixed", house_seed=1402, house_roof="slate",
                                        house_attachment="side-porch", house_entry="family", house_floor="planks", longhouse_length="12m",
                                        house_foundation="stepped", furnish_houses=True, house_hearth=True,
                                        workroom_use="empty", furniture_seed=8372,
                                        enable_grown_trees=True, settlement_tree_budget=3,
                                        enable_grown_shrubs=True, woodland_density=100, shrub_budget=20, streamside_shrub_share=40,
                                        fenced_yards=True, include_tower=True, include_hut=True,
                                        conifer_share=25, conifer_budget=32, broadleaf_budget=128,
                                        grown_woodland_cover=75, stand_variation=80, alder_cover=95,
                                        old_growth_detail_reach=220, fern_density=100, forest_floor_budget=1200,
                                        grass_profile=GrassProfile(woodland_cover=80, hillside_cover=75, ground_ecology=100))

    def test_dress_defaults_grown_woodland_cover_and_rejects_invalid_values(self):
        args = SimpleNamespace(out=Path("protocol-artifacts"), public=Path("base-public"), asset_tooling=Path("asset-tooling"))
        terrain = SimpleNamespace(metrics=lambda: {"terrainSha256": "digest"})
        published = {"houseOutputs": [], "sha256": {},
                     "scene": {"treeInstances": 15, "understoryInstances": 8, "vergePatchesByAsset": {},
                               "grassSamplesBySpecies": {}, "grassFieldTiles": 1, "grownWoodlandByLod": {}}}
        dress = {"kind": "dress", "vegetationSeed": 733177, "meadowBudget": 3, "public": "base-public"}
        invalid = [-1, 0.5, 101, "80", True]
        requests = [{"kind": "terrain", "worksSeed": 77, "reliefAmplitude": 0.5},
                    *({**dress, "grownWoodlandCover": value} for value in invalid),
                    dress, {**dress, "grownWoodlandCover": 100}]
        lines = StringIO()
        with (patch("r077_workflow_worker.prepare_candidate", return_value=terrain),
              patch("r077_workflow_worker.publish_candidate", return_value=published) as publish):
            self.assertEqual(0, serve(args, map(json.dumps, requests), lines))
        rows = [json.loads(line) for line in lines.getvalue().splitlines()]
        self.assertEqual([True, *([False] * len(invalid)), True, True], [row["ok"] for row in rows])
        for row in rows[1:-2]:
            self.assertIn("Grown woodland cover", row["error"])
        self.assertNotIn("grownWoodlandByLod", rows[-2]["metrics"])
        self.assertEqual(rows[-1]["metrics"]["grownWoodlandByLod"], {})
        self.assertEqual([0, 100], [call.kwargs["grown_woodland_cover"] for call in publish.call_args_list])

    def test_dress_rejects_non_integer_or_out_of_range_streamside_shares(self):
        args = SimpleNamespace(out=Path("protocol-artifacts"), public=Path("base-public"), asset_tooling=Path("asset-tooling"))
        terrain = SimpleNamespace(metrics=lambda: {"terrainSha256": "digest"})
        dress = {"kind": "dress", "vegetationSeed": 733177, "meadowBudget": 3, "public": "base-public"}
        invalid = [-1, 101, 2.5, True, "40"]
        requests = [{"kind": "terrain", "worksSeed": 77, "reliefAmplitude": 0.5},
                    *({**dress, "streamsideShrubShare": value} for value in invalid)]
        lines = StringIO()
        with (patch("r077_workflow_worker.prepare_candidate", return_value=terrain),
              patch("r077_workflow_worker.publish_candidate") as publish):
            self.assertEqual(0, serve(args, map(json.dumps, requests), lines))
        rows = [json.loads(line) for line in lines.getvalue().splitlines()]
        self.assertEqual([True, *([False] * len(invalid))], [row["ok"] for row in rows])
        self.assertTrue(all("Streamside shrub share" in row["error"] for row in rows[1:]))
        publish.assert_not_called()

    def test_dress_forwards_hay_meadow_controls_and_rejects_invalid_settings(self):
        args = SimpleNamespace(out=Path("protocol-artifacts"), public=Path("base-public"), asset_tooling=Path("asset-tooling"))
        terrain = SimpleNamespace(metrics=lambda: {"terrainSha256": "digest"})
        meadow = {"size": [40, 30]}
        published = {"houseOutputs": [], "sha256": {},
                     "scene": {"hayMeadow": meadow, "treeInstances": 15, "understoryInstances": 8,
                               "vergePatchesByAsset": {}, "grassSamplesBySpecies": {}, "grassFieldTiles": 1}}
        dress = {"kind": "dress", "vegetationSeed": 733177, "meadowBudget": 3, "public": "base-public",
                 "hayMeadow": True, "haystacks": 5, "meadowSize": 1.25, "mownPercent": 0, "haystackSource": "rebuilt"}
        requests = [{"kind": "terrain", "worksSeed": 77, "reliefAmplitude": 0.5},
                    {**dress, "haystacks": 2.5}, {**dress, "meadowSize": 1.5},
                    {**dress, "hayMeadow": "true"}, {**dress, "mownPercent": 101}, dress, {**dress, "mownPercent": 100}]
        lines = StringIO()
        with (patch("r077_workflow_worker.prepare_candidate", return_value=terrain),
              patch("r077_workflow_worker.publish_candidate", return_value=published) as publish):
            self.assertEqual(0, serve(args, map(json.dumps, requests), lines))
        rows = [json.loads(line) for line in lines.getvalue().splitlines()]
        self.assertEqual([True, False, False, False, False, True, True], [row["ok"] for row in rows])
        self.assertIn("Haystacks", rows[1]["error"])
        self.assertIn("Meadow size scale", rows[2]["error"])
        self.assertIn("hayMeadow", rows[3]["error"])
        self.assertIn("Mown area", rows[4]["error"])
        self.assertEqual(rows[5]["metrics"]["hayMeadow"], meadow)
        self.assertEqual(rows[6]["metrics"]["hayMeadow"], meadow)
        self.assertEqual([0, 100], [call.kwargs["mown_percent"] for call in publish.call_args_list])
        self.assertTrue(publish.call_args.kwargs["hay_meadow"])
        self.assertEqual(publish.call_args.kwargs["haystacks"], 5)
        self.assertEqual(publish.call_args.kwargs["haystack_source"], "rebuilt")
        self.assertEqual(publish.call_args.kwargs["meadow_size"], 1.25)

    def test_garden_forwards_the_rebuilt_bed_source_and_crop_seed(self):
        args = SimpleNamespace(out=Path("protocol-artifacts"), public=Path("base-public"), asset_tooling=Path("asset-tooling"))
        terrain = SimpleNamespace(metrics=lambda: {"terrainSha256": "digest"})
        published = {"houseOutputs": [], "sha256": {},
                     "scene": {"kitchenGarden": {"beds": []}, "treeInstances": 15, "understoryInstances": 8,
                               "vergePatchesByAsset": {}, "grassSamplesBySpecies": {}, "grassFieldTiles": 1}}
        dress = {"kind": "dress", "vegetationSeed": 733177, "meadowBudget": 3, "public": "base-public",
                 "hamletSize": 1, "kitchenGarden": True, "gardenBedSource": "rebuilt", "gardenCropSeed": 23}
        requests = [{"kind": "terrain", "worksSeed": 77, "reliefAmplitude": 0.5},
                    {**dress, "gardenCropSeed": -1}, dress]
        lines = StringIO()
        with (patch("r077_workflow_worker.prepare_candidate", return_value=terrain),
              patch("r077_workflow_worker.publish_candidate", return_value=published) as publish):
            self.assertEqual(0, serve(args, map(json.dumps, requests), lines))
        rows = [json.loads(line) for line in lines.getvalue().splitlines()]
        self.assertEqual([True, False, True], [row["ok"] for row in rows])
        self.assertIn("Crop seed", rows[1]["error"])
        publish.assert_called_once()
        self.assertEqual(publish.call_args.kwargs["garden_bed_source"], "rebuilt")
        self.assertEqual(publish.call_args.kwargs["garden_crop_seed"], 23)

    def test_garden_rejects_missing_house_before_scene_dressing(self):
        args = SimpleNamespace(out=Path("protocol-artifacts"), public=Path("base-public"), asset_tooling=Path("asset-tooling"))
        terrain = SimpleNamespace(metrics=lambda: {"terrainSha256": "digest"})
        requests = [{"kind": "terrain", "worksSeed": 77, "reliefAmplitude": 0.5},
                    {"kind": "dress", "vegetationSeed": 733177, "meadowBudget": 3, "public": "base-public",
                     "hamletSize": 0, "kitchenGarden": True, "gardenBeds": 6}]
        lines = StringIO()
        with (patch("r077_workflow_worker.prepare_candidate", return_value=terrain),
              patch("r077_workflow_worker.publish_candidate") as publish):
            self.assertEqual(0, serve(args, map(json.dumps, requests), lines))
        self.assertIn("at least one fitted hamlet house", json.loads(lines.getvalue().splitlines()[-1])["error"])
        publish.assert_not_called()


if __name__ == "__main__":
    unittest.main()
