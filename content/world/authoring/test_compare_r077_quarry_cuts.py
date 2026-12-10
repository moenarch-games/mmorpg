from copy import deepcopy
import unittest

import shapely

from compare_r077_quarry_cuts import checked_cuts


class QuarryReplayTests(unittest.TestCase):
    def setUp(self):
        self.baseline = {
            "region": "r077",
            "referenceElevationMetres": 0,
            "ringsCm": [[[-1000, -1000], [3000, -1000], [3000, 3000], [-1000, 3000]]],
            "terrain": {
                "origin": [0, 0],
                "rows": 4,
                "columns": 4,
                "step": 500,
                "heights": [[10_000] * 4 for _ in range(4)],
                "cornerHeights": [[10_000] * 5 for _ in range(5)],
            },
        }
        self.candidate = deepcopy(self.baseline)
        self.quarries = [{"id": "quarry-01", "x": 10, "z": 15, "yaw": 0, "radius": 30}]
        self.routes = shapely.LineString([(-5, 15), (30, 15)]).buffer(2.45)
        self.region = shapely.box(-10, -10, 30, 30)
        self.water = shapely.STRtree([])

    def cut(self, field, row, column, centimetres):
        self.candidate["terrain"][field][row][column] -= centimetres

    def compare(self):
        return checked_cuts(self.baseline, self.candidate, self.quarries, self.routes, self.region, self.water, 6)

    def test_integrates_centres_and_corners_over_their_fan_support(self):
        self.cut("heights", 1, 2, 300)
        self.cut("cornerHeights", 1, 2, 150)
        cut = self.compare()["quarry-01"]
        self.assertEqual(cut["changedSamples"], 2)
        self.assertEqual(cut["depth"], 3)
        self.assertAlmostEqual(cut["volume"], 50)

    def test_rejects_fill(self):
        self.cut("heights", 1, 1, -1)
        with self.assertRaisesRegex(ValueError, "added fill"):
            self.compare()

    def test_depth_allows_only_the_centimetre_rounding_error(self):
        self.cut("heights", 1, 1, 601)
        self.assertAlmostEqual(self.compare()["quarry-01"]["depth"], 6.01)
        self.cut("heights", 1, 1, 1)
        with self.assertRaisesRegex(ValueError, "exceeds the requested maximum"):
            self.compare()

    def test_rejects_cuts_downhill_of_the_working(self):
        self.quarries[0]["z"] = 10
        self.cut("heights", 3, 1, 200)
        with self.assertRaisesRegex(ValueError, "outside the quarry envelopes"):
            self.compare()

    def test_rejects_corner_whose_fan_reaches_a_surveyed_route(self):
        self.cut("cornerHeights", 3, 1, 200)
        with self.assertRaisesRegex(ValueError, "reaches a surveyed route"):
            self.compare()

    def test_rejects_fan_overlapping_atlas_water(self):
        self.water = shapely.STRtree([shapely.box(9, 2, 12, 4)])
        self.cut("heights", 1, 2, 100)
        with self.assertRaisesRegex(ValueError, "reaches atlas water"):
            self.compare()


if __name__ == "__main__":
    unittest.main()
