"""Check fitted optional hamlet access and published placements on an analytical hillside."""

from collections import defaultdict
from hashlib import sha256
import json
from os import environ
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

import numpy as np
import shapely

from r077_glb import Scene
from check_r077_district import ReviewMesh, VerticalHits
from check_r077_floors import FloorTerrain, check_house_floor
from check_r077_foundations import check_house_foundations
from check_r077_hamlet import _check_workroom_enclosure, _workroom_geometry, check_workroom_access
from r077_hamlet import MAX_GRADE, add_hamlet, export_houses, place_hamlet
from r077_house import (FLOOR_TILE, WORKROOM_PREFIX, house_entrance_hinge, house_requests, plan_houses,
                        primary_door)
from r077_house_asset import replay_house
from r077_surface import Surface


REPO = Path(__file__).resolve().parents[3]
PUBLIC = Path(environ.get("MMORPG_R077_TEST_PUBLIC", REPO / "web/public"))
ASSET_TOOLING = Path(environ.get("MMORPG_ASSET_TOOLING", REPO.parent / "asset-tooling"))


@unittest.skipUnless((ASSET_TOOLING / "scripts/build-outpost-house.ts").is_file(), "requires Asset Tooling's Outpost planner")
class LonghouseBayTest(unittest.TestCase):
    def test_workroom_requires_planks(self):
        with self.assertRaisesRegex(ValueError, "timber planks"):
            house_requests("mixed", 1402, 1, attachment="side-workroom")

    def test_longhouse_bays_resize_floor_and_roof_in_a_mixed_hamlet(self):
        requests = [house_requests("mixed", 1402, 2, attachment="side-porch", floor="planks",
                                   longhouse_length=length) for length in ("8m", "10m", "12m")]
        self.assertEqual(len(requests), 3)
        self.assertTrue(all(pair[1] == requests[0][1] for pair in requests))
        plans = plan_houses(ASSET_TOOLING, [pair[0] for pair in requests])
        for bays, result in zip((4, 5, 6), plans, strict=True):
            plan = result["plan"]
            footings = [part["translation"][0] for part in plan["foundations"] if "attachment" not in part]
            self.assertEqual(max(footings) - min(footings), 2 * bays)
            self.assertEqual(sum(part["key"] == "outpost.kit.roof-wide" for part in plan["items"]), bays)
            self.assertEqual(len(plan["floor"]["tiles"]), 14 * bays)
            self.assertEqual(len(plan["steps"]), 1)


@unittest.skipUnless((PUBLIC / "buildings/outpost.kit/manifest.json").is_file(), "requires published Outpost bundle")
class HamletTest(unittest.TestCase):
    def setUp(self):
        x = z = np.arange(2.5, 245.0, 5.0)
        zz, xx = np.meshgrid(z, x, indexing="ij")
        inside = np.ones_like(xx, dtype=bool)
        grid = {"x": x, "z": z, "cell": 5.0, "height": 300 + 0.02 * xx - 0.025 * zz,
                "mask": inside, "water": xx > 168,
                "rings": [[[0, 0], [240, 0], [240, 240], [0, 240]]]}
        track = [[x0, 113.0] for x0 in range(25, 197)]
        land = {"lanes": [track], "sites": [{"kind": "quarry", "x": 27, "z": 94, "radius": 15}],
                "district": {"town": {"clearings": [[89, 84, 16]]}, "cave": {"clearings": [[77, 51, 18]]}}}
        self.grid, self.land, self.track, self.surface = grid, land, track, Surface(grid, None)

    def test_house_cluster_uses_a_dry_spur_from_the_haul_track(self):
        grid, land, track, surface = self.grid, self.land, self.track, self.surface
        hamlet = place_hamlet(grid, land, surface, 3, public=PUBLIC, asset_tooling=ASSET_TOOLING)
        self.assertEqual(hamlet, place_hamlet(grid, land, surface, 3, public=PUBLIC, asset_tooling=ASSET_TOOLING))
        self.assertEqual([x["kind"] for x in hamlet["structures"]], ["house", "house", "house", "hut", "tower"])
        houses = hamlet["structures"][:3]
        self.assertEqual([lot["houseForm"] for lot in houses], ["longhouse", "gabled", "cottage"])
        self.assertEqual(len({round(shapely.Polygon(lot["footprint"]).area, 1) for lot in houses}), 3)
        self.assertGreater(len(hamlet["fences"]), 15)
        start = tuple(hamlet["connection"])
        self.assertIn([start[0], start[2]], track)
        graph = defaultdict(set)
        for path in hamlet["paths"]:
            for a, b in zip(map(tuple, path), map(tuple, path[1:])):
                self.assertLessEqual(abs(a[1] - b[1]) / np.hypot(a[0] - b[0], a[2] - b[2]), MAX_GRADE)
                graph[a].add(b)
                graph[b].add(a)
        pending, visited = [start], {start}
        while pending:
            neighbours = graph[pending.pop()] - visited
            pending.extend(neighbours)
            visited.update(neighbours)
        self.assertEqual(len(visited), len(graph))
        roads = shapely.LineString(track).buffer(2.45)
        plots = []
        for lot in hamlet["structures"]:
            footprint = shapely.Polygon(lot["footprint"])
            self.assertLess(footprint.bounds[2], 170)
            self.assertTrue(roads.disjoint(footprint))
            self.assertTrue(all(footprint.disjoint(other) for other in plots))
            self.assertIn(tuple(lot["approach"]), visited)
            plots.append(footprint)
        scene = Scene()
        add_hamlet(scene, surface, hamlet)
        node_names = {node["name"] for node in scene.doc["nodes"]}
        self.assertIn(hamlet["trackNode"], node_names)
        self.assertTrue(all(f["node"] in node_names for f in hamlet["fences"]))
        self.assertTrue(any("corner-tower" in part["path"] for part in scene.bindings))
        self.assertTrue(any(part["node"].startswith("Hamlet hut-01 / roof-slate") for part in scene.bindings))
        self.assertEqual(sum("wall-door" in part["path"] for part in scene.bindings), 4)

        house_only = place_hamlet(grid, land, surface, 1, public=PUBLIC, asset_tooling=ASSET_TOOLING, fenced_yards=False, include_tower=False, include_hut=False)
        self.assertEqual([x["kind"] for x in house_only["structures"]], ["house"])
        self.assertFalse(house_only["fences"])
        self.assertEqual(len(house_only["paths"]), 2)
        trunk, porch = house_only["paths"]
        self.assertEqual(trunk[-1], porch[0])
        self.assertEqual(porch[-1], house_only["structures"][0]["approach"])
        slate = place_hamlet(grid, land, surface, 1, public=PUBLIC, asset_tooling=ASSET_TOOLING,
                             house_roof="slate", fenced_yards=False, include_tower=False, include_hut=False)
        self.assertEqual(slate["paths"], house_only["paths"])
        for original, edited in zip(house_only["structures"][0]["parts"], slate["structures"][0]["parts"]):
            self.assertEqual({k: v for k, v in original.items() if k != "path"},
                             {k: v for k, v in edited.items() if k != "path"})
            if original["path"] != edited["path"]:
                self.assertIn("/outpost.kit.roof", original["path"])
        bare = Scene()
        add_hamlet(bare, surface, house_only)
        self.assertFalse(any("fence" in part["path"] or "tower" in part["path"] for part in bare.bindings))
        for seed in range(3):
            alternate = place_hamlet(grid, land, surface, 3, public=PUBLIC, asset_tooling=ASSET_TOOLING, house_form="gabled", house_seed=seed)
            self.assertTrue(all(lot["houseForm"] == "gabled" for lot in alternate["structures"][:3]))
        changed = place_hamlet(grid, land, surface, 1, public=PUBLIC, asset_tooling=ASSET_TOOLING, house_form="longhouse", house_seed=7)
        self.assertNotEqual(changed["structures"][0]["parts"], house_only["structures"][0]["parts"])


    def test_side_porch_adds_an_offset_projection_without_moving_the_entrance(self):
        base = place_hamlet(self.grid, self.land, self.surface, 3, public=PUBLIC, asset_tooling=ASSET_TOOLING)
        extended = place_hamlet(self.grid, self.land, self.surface, 3, public=PUBLIC, asset_tooling=ASSET_TOOLING,
                                house_attachment="side-porch")
        for original, house in zip(base["structures"][:3], extended["structures"][:3]):
            self.assertEqual(house["houseAttachment"], "side-porch")
            outline = shapely.Polygon(house["footprint"])
            self.assertTrue(outline.is_valid)
            self.assertGreater(outline.convex_hull.area - outline.area, 1)
            porch = shapely.Polygon(house["porchFootprint"])
            self.assertTrue(outline.buffer(1e-6).covers(porch))
            self.assertLess(porch.area, 9.0)
            self.assertGreater(outline.area, shapely.Polygon(original["footprint"]).area + 2)
            self.assertEqual([part for part in house["parts"] if not part["name"].startswith("porch-")],
                             original["parts"])
            porch_roof, = [part for part in house["parts"] if part["name"].startswith("porch-roof")]
            self.assertLess(porch_roof["scale"][2], 1)
            self.assertEqual(sum(part["name"].startswith("porch-footing") for part in house["parts"]), 2)
            x, _, z = house["approach"]
            self.assertTrue(outline.buffer(.5).covers(shapely.Point(x, z)))

    def test_family_entry_keeps_the_longhouse_flush_and_walks_into_the_gabled_recess(self):
        fit = dict(public=PUBLIC, asset_tooling=ASSET_TOOLING, house_attachment="side-porch")
        baseline = place_hamlet(self.grid, self.land, self.surface, 2, **fit)
        family = place_hamlet(self.grid, self.land, self.surface, 2, house_entry="family", **fit)
        first, gabled = family["structures"][:2]
        self.assertNotIn("entry", first)
        self.assertEqual(first["parts"], baseline["structures"][0]["parts"])
        self.assertEqual(gabled["houseEntry"], "recessed")
        self.assertEqual(gabled["houseAttachment"], "side-porch")
        entry = gabled["entry"]
        self.assertAlmostEqual(np.linalg.norm(np.asarray(entry["mouth"])[[0, 2]]
                                              - np.asarray(entry["threshold"])[[0, 2]]), 1.0)
        np.testing.assert_allclose(np.asarray(gabled["approach"])[[0, 2]], np.asarray(entry["threshold"])[[0, 2]])
        self.assertIn(entry["mouth"], family["paths"][2][:-1])
        self.assertEqual(family["paths"][2][-1], gabled["approach"])
        full = shapely.Polygon(gabled["footprint"])
        recess = shapely.Polygon(entry["footprint"])
        self.assertTrue(full.buffer(1e-6).covers(recess))
        self.assertLess(shapely.Polygon(gabled["enclosedFootprint"]).intersection(recess).area, 1e-6)

    @unittest.skipUnless((PUBLIC / FLOOR_TILE).is_file()
                         and (ASSET_TOOLING / "scripts/compose-published-scene.ts").is_file(),
                         "requires staged floor tiles and the Asset Tooling published composer")
    def test_enclosed_workrooms_fit_and_are_reachable_in_the_exported_mesh(self):
        options = dict(public=PUBLIC, asset_tooling=ASSET_TOOLING, house_floor="planks", house_entry="family",
                       include_tower=False, include_hut=False)
        baseline = place_hamlet(self.grid, self.land, self.surface, 2, **options)
        hamlet = place_hamlet(self.grid, self.land, self.surface, 2, **options, house_attachment="side-workroom",
                              house_foundation="stepped")
        scene = Scene()
        terrain = Surface(self.grid, np.zeros_like(self.grid["height"], dtype=int))
        grid = {**self.grid, "slope": np.zeros_like(self.grid["height"])}
        terrain.add_terrain(scene, grid, floors=[house["floor"] for house in hamlet["structures"]])
        add_hamlet(scene, self.surface, hamlet)

        with TemporaryDirectory() as output:
            stage = Path(output)
            scene.compose(stage / "region.glb", PUBLIC, ASSET_TOOLING)
            exported = ReviewMesh(stage / "region.glb")
            ground = exported.triangles("Atlas relief")
            terrain_index = FloorTerrain(ground)
            for original, house in zip(baseline["structures"], hamlet["structures"], strict=True):
                name = house["node"]
                self.assertEqual(primary_door(original["parts"]), primary_door(house["parts"]))
                self.assertEqual(house["houseAttachment"], "side-workroom")
                self.assertTrue(shapely.Polygon(house["enclosedFootprint"]).buffer(1e-8).covers(
                    shapely.Polygon(house["workroom"]["footprint"])))
                walls = np.asarray([part["position"][::2] for part in house["parts"]
                                    if "foundation" in part["path"] and "chimney" not in part["path"]
                                    and not part["name"].startswith(WORKROOM_PREFIX)])
                hull, roof, wall_mesh, footings = _workroom_geometry(exported, house)
                self.assertLess(hull.hausdorff_distance(shapely.Polygon(house["footprint"])), 0.025)
                _check_workroom_enclosure(house, walls, roof, wall_mesh, footings, VerticalHits(ground), VerticalHits)
                hinge = house_entrance_hinge(exported, name, house["parts"])
                boards = check_house_floor(exported, house, hinge, walls, terrain_index, VerticalHits)
                check_workroom_access(house, exported.triangles(name), boards)
                self.assertEqual(check_house_foundations(exported, house, terrain_index), len(house["foundations"]))
            downloads = export_houses(stage, hamlet, PUBLIC, ASSET_TOOLING)
            recipe_path = stage / downloads[0]["recipe"]
            recipe = json.loads(recipe_path.read_text())
            self.assertEqual(recipe["attachment"], "side-workroom")
            self.assertEqual(recipe["workroom"]["side"], hamlet["structures"][0]["workroom"]["side"])
            replayed = stage / "replayed.glb"
            self.assertEqual(replay_house(recipe_path, replayed, PUBLIC, ASSET_TOOLING),
                             downloads[0]["sha256"][downloads[0]["glb"]])

    @unittest.skipUnless((ASSET_TOOLING / "scripts/compose-published-scene.ts").is_file(),
                         "requires the Asset Tooling published composer")
    def test_house_download_replays_the_fitted_parts_in_a_local_frame(self):
        hamlet = place_hamlet(self.grid, self.land, self.surface, 2, public=PUBLIC, asset_tooling=ASSET_TOOLING)
        regional = Scene()
        add_hamlet(regional, self.surface, hamlet)
        with TemporaryDirectory() as output:
            stage = Path(output)
            regional.compose(stage / "region.glb", PUBLIC, ASSET_TOOLING)
            files = export_houses(stage, hamlet, PUBLIC, ASSET_TOOLING)
            self.assertEqual(len(files), 2)
            self.assertEqual(files, export_houses(stage, hamlet, PUBLIC, ASSET_TOOLING))
            for product, house in zip(files, hamlet["structures"]):
                for name, digest in product["sha256"].items():
                    self.assertEqual(sha256((stage / name).read_bytes()).hexdigest(), digest)
                asset = ReviewMesh(stage / product["glb"])
                recipe = json.loads((stage / product["recipe"]).read_text())
                self.assertEqual(set(asset.nodes), {house["node"]})
                self.assertEqual(recipe["parts"], house["parts"])
                self.assertEqual(recipe["frame"]["entranceFaces"], "+Z")
                self.assertEqual(recipe["model"]["sha256"], product["sha256"][product["glb"]])
                self.assertGreater(len(asset.doc["images"]), 0)
                self.assertLess(float(np.abs(asset.triangles(house["node"])).max()), 8)

            product = files[0]
            recipe_path = stage / product["recipe"]
            original = stage / product["glb"]
            replayed = stage / "replayed.glb"
            self.assertEqual(replay_house(recipe_path, replayed, PUBLIC, ASSET_TOOLING),
                             product["sha256"][product["glb"]])
            self.assertEqual(replayed.read_bytes(), original.read_bytes())
            with self.assertRaises(FileExistsError):
                replay_house(recipe_path, replayed, PUBLIC, ASSET_TOOLING)

            edited_recipe = stage / "edited.recipe.json"
            recipe = json.loads(recipe_path.read_text())
            chimney, = [part for part in recipe["parts"] if "/outpost.kit.chimney/" in part["path"]]
            chimney["position"][1] += 0.4
            edited_recipe.write_text(json.dumps(recipe))
            shifted = stage / "shifted.glb"
            replay_house(edited_recipe, shifted, PUBLIC, ASSET_TOOLING)
            self.assertNotEqual(shifted.read_bytes(), original.read_bytes())

            failed = stage / "invalid.glb"
            source = next(entry for entry in recipe["sources"] if entry["path"] == chimney["path"])
            source["sha256"] = "0" * 64
            edited_recipe.write_text(json.dumps(recipe))
            with self.assertRaisesRegex(ValueError, "Published sources differ"):
                replay_house(edited_recipe, failed, PUBLIC, ASSET_TOOLING)
            self.assertFalse(failed.exists())

            chimney["path"] = "../../published-scene.gltf"
            edited_recipe.write_text(json.dumps(recipe))
            with self.assertRaisesRegex(ValueError, "pinned Outpost kit scene"):
                replay_house(edited_recipe, failed, PUBLIC, ASSET_TOOLING)
            self.assertFalse(failed.exists())

            chimney["path"] = source["path"]
            chimney["yaw"] = float("nan")
            edited_recipe.write_text(json.dumps(recipe))
            with self.assertRaisesRegex(ValueError, "finite XYZ position and yaw"):
                replay_house(edited_recipe, failed, PUBLIC, ASSET_TOOLING)

            recipe["frame"]["up"] = "+Z"
            edited_recipe.write_text(json.dumps(recipe))
            with self.assertRaisesRegex(ValueError, "Expected the r077 house frame"):
                replay_house(edited_recipe, failed, PUBLIC, ASSET_TOOLING)
            self.assertFalse(failed.exists())



if __name__ == "__main__":
    unittest.main()
