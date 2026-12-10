"""Town layout checks across the actual authoring and scene interfaces."""

from collections import defaultdict
import unittest

import numpy as np
import shapely

from r077_glb import Scene
from r077_surface import Surface
from r077_town import _perimeter, add_town, place_town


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
        scene = Scene()
        add_town(scene, surface, town)
        self.assertEqual(len(scene.doc["nodes"]), len(plots) + 1)


if __name__ == "__main__":
    unittest.main()
