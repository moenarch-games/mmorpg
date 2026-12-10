"""Small analytical walks exercise the independent exported-hamlet checker."""

import unittest

import numpy as np

from check_r077_district import VerticalHits
from check_r077_hamlet import check_access, check_house_geometry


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


class HouseGeometryChecks(unittest.TestCase):
    def setUp(self):
        self.item = {"node": "Hamlet test house", "position": [0, 0, 0], "yaw": 0, "approach": [0, 0.1, 3.22]}
        self.hinge = [-0.58, 0.01, 2.88]
        self.walls = np.array([[-3, -3], [3, 3]])
        self.roof = np.array([[[-4, 4, -4], [-4, 4, 4], [4, 4, 4]],
                              [[-4, 4, -4], [4, 4, 4], [4, 4, -4]]])
        self.closed_leaf = np.array([[[-0.58, 0, 2.88], [0.58, 0, 2.88], [0.58, 2.18, 2.88]],
                                     [[-0.58, 0, 2.88], [0.58, 2.18, 2.88], [-0.58, 2.18, 2.88]]])

    def check_geometry(self, triangles):
        check_house_geometry(self.item, triangles, self.hinge, self.walls, VerticalHits)

    def test_open_door_and_covered_rooms(self):
        self.check_geometry(self.roof)

    def test_closed_leaf_blocks_walk_body(self):
        with self.assertRaisesRegex(ValueError, "blocks the generated doorway"):
            self.check_geometry(np.concatenate((self.roof, self.closed_leaf)))

    def test_missing_roof_bay_leaves_room_exposed(self):
        with self.assertRaisesRegex(ValueError, "roof leaves a gap"):
            self.check_geometry(self.roof[:1])

    def test_walk_must_end_at_door(self):
        self.item["approach"][0] += 0.8
        with self.assertRaisesRegex(ValueError, "misses the generated doorway"):
            self.check_geometry(self.roof)
