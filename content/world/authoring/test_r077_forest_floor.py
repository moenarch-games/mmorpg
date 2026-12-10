"""Check forest-floor coverage along separated sections of a walking route."""

import unittest

import numpy as np
import shapely

from r077_forest_floor import PIECES, scatter_forest_floor
import test_r077_woodland as woodland_fixtures


class ForestFloorRouteTests(unittest.TestCase):
    def test_budget_reaches_multiple_route_sectors_and_replays(self):
        fixture = woodland_fixtures.WoodlandTests()
        fixture.setUp()
        surface, grid, _, lanes = fixture.args
        canopy = np.array([(x, z, 0) for z in range(12, 190, 8) for x in (82, 108)])
        bounds = {piece: {"min": [-0.3, -0.02, -0.3], "max": [0.3, 0.5, 0.3]}
                  for piece in PIECES}

        def grow(budget):
            specimens = []
            scene = woodland_fixtures.TreePlacements()
            counts = scatter_forest_floor(
                scene, surface, grid, shapely.box(0, 0, 200, 200), canopy, lanes,
                np.empty((0, 3)), lambda x, z, radius: np.ones(np.shape(x), dtype=bool),
                None, np.random.default_rng(42), budget, bounds, specimens,
            )
            return counts, specimens

        counts, placements = grow(24)
        self.assertEqual(len(placements), 24)
        self.assertEqual(sum(counts.values()), 24)
        self.assertEqual(grow(24), (counts, placements))
        self.assertEqual(grow(8)[1], placements[:8])
        sectors = {int(item["position"][2] // 32) for item in placements}
        self.assertGreaterEqual(len(sectors), 4)
        self.assertTrue(all(item["routeDistance"] >= 3.2 + item["footprintRadius"]
                            for item in placements))


if __name__ == "__main__":
    unittest.main()
