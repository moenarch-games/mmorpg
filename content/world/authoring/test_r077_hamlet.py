"""Check fitted optional hamlet access and published placements on an analytical hillside."""

from collections import defaultdict
from pathlib import Path
import unittest

import numpy as np
import shapely

from r077_glb import Scene
from r077_hamlet import MAX_GRADE, add_hamlet, place_hamlet
from r077_surface import Surface


PUBLIC = Path(__file__).resolve().parents[3] / "web/public"


@unittest.skipUnless((PUBLIC / "buildings/outpost.kit/manifest.json").is_file(), "requires published Outpost bundle")
class HamletTest(unittest.TestCase):
    def test_house_cluster_uses_a_dry_spur_from_the_haul_track(self):
        x = z = np.arange(2.5, 245.0, 5.0)
        zz, xx = np.meshgrid(z, x, indexing="ij")
        inside = np.ones_like(xx, dtype=bool)
        grid = {"x": x, "z": z, "cell": 5.0, "height": 300 + 0.02 * xx - 0.025 * zz,
                "mask": inside, "water": xx > 168,
                "rings": [[[0, 0], [240, 0], [240, 240], [0, 240]]]}
        track = [[x0, 113.0] for x0 in range(25, 197)]
        land = {"lanes": [track], "sites": [{"kind": "quarry", "x": 27, "z": 94, "radius": 15}],
                "district": {"town": {"clearings": [[89, 84, 16]]}, "cave": {"clearings": [[77, 51, 18]]}}}
        surface = Surface(grid, None)
        hamlet = place_hamlet(grid, land, surface, 3, public=PUBLIC)
        self.assertEqual(hamlet, place_hamlet(grid, land, surface, 3, public=PUBLIC))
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

        house_only = place_hamlet(grid, land, surface, 1, public=PUBLIC, fenced_yards=False, include_tower=False, include_hut=False)
        self.assertEqual([x["kind"] for x in house_only["structures"]], ["house"])
        self.assertFalse(house_only["fences"])
        self.assertEqual(len(house_only["paths"]), 2)
        trunk, porch = house_only["paths"]
        self.assertEqual(trunk[-1], porch[0])
        self.assertEqual(porch[-1], house_only["structures"][0]["approach"])
        bare = Scene()
        add_hamlet(bare, surface, house_only)
        self.assertFalse(any("fence" in part["path"] or "tower" in part["path"] for part in bare.bindings))
        for seed in range(3):
            alternate = place_hamlet(grid, land, surface, 3, public=PUBLIC, house_form="gabled", house_seed=seed)
            self.assertTrue(all(lot["houseForm"] == "gabled" for lot in alternate["structures"][:3]))
        changed = place_hamlet(grid, land, surface, 1, public=PUBLIC, house_form="longhouse", house_seed=7)
        self.assertNotEqual(changed["structures"][0]["parts"], house_only["structures"][0]["parts"])


if __name__ == "__main__":
    unittest.main()
