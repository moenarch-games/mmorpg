"""Small analytical walks exercise the independent exported-hamlet checker."""

import unittest
from check_r077_hamlet import check_access


class HamletWalkChecks(unittest.TestCase):
    def setUp(self):
        self.road = [[[0, 0, 0], [1, 0, 0]]]
        start, bend, door = [1, 0, 0], [1, 0, 2], [2, 0.1, 2]
        self.plan = {"connection": start, "paths": [[start, bend], [bend, door]], "maxGradePercent": 10,
                     "structures": [{"approach": door, "walkFromRoad": [start, bend, door]}]}

    def test_connected_sloping_branch(self):
        self.assertAlmostEqual(check_access(self.plan, self.road), 10)

    def test_jump_to_doors_cannot_replace_the_walk(self):
        self.plan["structures"][0]["walkFromRoad"].pop(1)
        with self.assertRaisesRegex(ValueError, "tour leaves"):
            check_access(self.plan, self.road)

    def test_detached_island_is_rejected(self):
        self.plan["paths"].append([[20, 1, 30], [20, 1, 31]])
        with self.assertRaisesRegex(ValueError, "disconnected"):
            check_access(self.plan, self.road)

    def test_access_does_not_connect_through_a_different_elevation(self):
        with self.assertRaisesRegex(ValueError, "haul network"):
            check_access(self.plan, [[[1, 6, 0], [1, 6, 1]]])
