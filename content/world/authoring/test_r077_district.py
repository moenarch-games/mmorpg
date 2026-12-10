"""Exercise the district's 3D walk graph with independently specified route outcomes."""

import copy
import math
import unittest
from unittest.mock import patch

from r077_district import build_district


class DistrictRouteTests(unittest.TestCase):
    def setUp(self):
        self.grid = {"rings": [[[-10, -10], [10, -10], [10, 10], [-10, 10]]]}
        self.land = {"lanes": [[[2, 0], [3, 0], [4, 0]], [[2, 0], [3, 7], [4, 0]]]}
        self.town = {"x": 0, "height": 0, "z": 0, "connection": [2, 0, 0],
                     "streets": [[[0, 0, 0], [1, 0, 0], [2, 0, 0]]],
                     "buildings": [{"id": "hall"}]}
        self.cave = {"roadAnchor": [4, 0.11, 0], "mouth": [4, 0.15, 2],
                     "chamber": [0, -2, 0], "summit": [0, 2, 0],
                     "path": [[4, 0.11, 0], [4, 0.15, 2], [0, -2, 0]]}
        self.residents = [{"id": "steward", "route": [[1, 0, 0], [0, 0, 0]]}]

    def build(self):
        # Stub only placement. The real district assembly, access checks and Dijkstra run.
        with (patch("r077_district.cave_kit", return_value={}),
              patch("r077_district.place_town", return_value=self.town),
              patch("r077_district.place_cave", return_value=self.cave),
              patch("r077_district.place_residents", return_value=self.residents)):
            tracks = [[[x, 0, z] for x, z in line] for line in self.land["lanes"]]
            return build_district(self.grid, self.land, None, tracks, None)

    def test_takes_shorter_haul_branch_and_respects_vertical_separation(self):
        expected = [[0, 0, 0], [1, 0, 0], [2, 0, 0], [3, 0, 0], [4, 0, 0],
                    [4, 0.11, 0], [4, 0.15, 2], [0, -2, 0]]
        district = self.build()
        self.assertEqual(district["townToChamber"], expected)
        self.assertEqual(district["townToChamberMetres"],
                         round(sum(math.dist(a, b) for a, b in zip(expected, expected[1:])), 1))
        self.assertEqual(district, self.build())

    def test_rejects_an_approach_moved_off_its_exact_track_station(self):
        cave = copy.deepcopy(self.cave)
        for anchor in ([4.01, 0.11, 0], [4, 0.4, 0]):
            with self.subTest(anchor=anchor):
                self.cave = {**cave, "roadAnchor": anchor, "path": [anchor, *cave["path"][1:]]}
                with self.assertRaisesRegex(ValueError, "Access path misses its haul track"):
                    self.build()

    def test_rejects_a_chamber_endpoint_missing_from_the_path(self):
        self.cave["chamber"] = [0, -2.05, 0]
        with self.assertRaisesRegex(ValueError, "not connected"):
            self.build()


if __name__ == "__main__":
    unittest.main()
