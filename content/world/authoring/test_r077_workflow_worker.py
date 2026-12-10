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
                               "grassSamplesBySpecies": {"short": 2}, "grassFieldTiles": 1}}
        layout = {"kind": "terrain", "worksSeed": 77, "reliefAmplitude": 0.5}
        dress = {"kind": "dress", "vegetationSeed": 733177, "meadowBudget": 3, "public": str(overlay),
                 "grownShrubs": True, "shrubBudget": 20, "houseRoof": "slate", "houseAttachment": "side-porch", "houseEntry": "family", "houseFloor": "planks"}
        requests = [dress, layout, dress, {**layout, "reliefAmplitude": 9}, dress]
        response_lines = StringIO()
        with (patch("r077_workflow_worker.prepare_candidate", return_value=terrain) as prepare,
              patch("r077_workflow_worker.publish_candidate", return_value=published) as publish):
            self.assertEqual(0, serve(args, map(json.dumps, requests), response_lines))
        responses = [json.loads(line) for line in response_lines.getvalue().splitlines()]
        self.assertEqual([False, True, True, False, False], [row["ok"] for row in responses])
        self.assertEqual(responses[1]["metrics"]["terrainSha256"], "digest")
        self.assertEqual(responses[2]["metrics"]["flowerPatches"], 1)
        self.assertEqual(responses[2]["metrics"]["grassSamplesBySpecies"], {"short": 2})
        prepare.assert_called_once_with(77, 0.5, base)
        publish.assert_called_once_with(terrain, Path(args.out).resolve(), overlay, args.asset_tooling, 733177, 3,
                                        hamlet_size=0, house_form="mixed", house_seed=1402, house_roof="slate",
                                        house_attachment="side-porch", house_entry="family", house_floor="planks", enable_grown_trees=False,
                                        enable_grown_shrubs=True, woodland_density=100, shrub_budget=20,
                                        fenced_yards=True, include_tower=True, include_hut=True,
                                        conifer_share=25, fern_density=100, grass_profile=GrassProfile())


if __name__ == "__main__":
    unittest.main()
