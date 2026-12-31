"""Town layout checks across the actual authoring and scene interfaces."""

from collections import defaultdict
import unittest

import numpy as np
import shapely

from r077_glb import Scene
from r077_surface import Surface
from r077_town import _perimeter, add_town, place_town


class RecordingScene(Scene):
    def __init__(self):
        super().__init__()
        self.groups = []
        self.models = []

    def group(self, name, **transform):
        self.groups.append((name, transform))
        return len(self.groups) - 1

    def model(self, path, name, **transform):
        self.models.append((path, name, transform))


class TownTests(unittest.TestCase):
    def test_town_links_every_door_and_square_to_the_haul_track(self):
        x = z = np.arange(0.0, 310.0, 10.0)
        zz, xx = np.meshgrid(z, x, indexing="ij")
        grid = {"x": x, "z": z, "cell": 10.0, "height": 300 + 0.02 * (xx + zz),
                "mask": np.ones(xx.shape, dtype=bool), "water": zz > 210}
        track = [[u, 116.0] for u in range(35, 261)]
        land = {"lanes": [track], "sites": [{"x": 75, "z": 225, "radius": 15}]}
        surface = Surface(grid, None)
        town = place_town(grid, land, surface)
        self.assertEqual(town, place_town(grid, land, surface))
        start = tuple(town["connection"])
        self.assertIn([start[0], start[2]], track)
        graph = defaultdict(set)
        for path in town["streets"]:
            for a, b in zip(map(tuple, path), map(tuple, path[1:])):
                graph[a].add(b)
                graph[b].add(a)
        pending, visited = [start], {start}
        while pending:
            neighbours = graph[pending.pop()] - visited
            pending.extend(neighbours)
            visited.update(neighbours)
        square = town["square"]
        self.assertIn((square["x"], square["y"], square["z"]), visited)
        plots = []
        for building in town["buildings"]:
            self.assertIn(tuple(building["door"]), visited)
            plot = shapely.Polygon(_perimeter(building["x"], building["z"], building["yaw"],
                                               building["width"], building["depth"]))
            self.assertLess(plot.bounds[3], 215)
            self.assertFalse(any(plot.intersects(other) for other in plots))
            plots.append(plot)
        self.assertEqual({building["kind"] for building in town["buildings"]},
                         {"forge", "hall", "storehouse", "house"})
        scene = RecordingScene()
        add_town(scene, surface, town)
        self.assertEqual(len(scene.groups), len(plots))
        self.assertEqual([node["name"] for node in scene.doc["nodes"]], ["Town streets", "Town stone square"])
        self.assertEqual([entry["node"] for entry in scene.bindings if entry.get("material")], ["Town streets"])
        for i, building in enumerate(town["buildings"]):
            name, transform = scene.groups[i]
            self.assertEqual(name, f"Town {building['id']}")
            self.assertEqual(transform["translation"], [building["x"], building["height"], building["z"]])
            models = [path for path, _, t in scene.models if t['parent'] == i]
            if building["kind"] == "hall":
                self.assertIn("kits/greyhaven.inn/scenes/greyhaven.inn.shell/default.gltf", models)
            else:
                self.assertIn("buildings/outpost.kit/scenes/outpost.kit.wall-door/default.gltf", models)
            self.assertTrue(all(path.startswith(("buildings/", "kits/")) and path.endswith(".gltf") for path in models))


if __name__ == "__main__":
    unittest.main()
