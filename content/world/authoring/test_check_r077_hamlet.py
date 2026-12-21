"""Small analytical walks exercise the independent exported-hamlet checker."""

import unittest

import numpy as np
import shapely

from check_r077_district import VerticalHits
from check_r077_floors import FloorTerrain
from check_r077_foundations import check_foundation_contact
from check_r077_hamlet import (_check_porch_contacts, check_access, check_house_geometry, check_recessed_entry,
                                check_workroom_access)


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


class PorchContactChecks(unittest.TestCase):
    def test_posts_must_touch_the_roof_and_their_own_footings(self):
        def pad(x, y, width):
            return np.array([[[x - width, y, -.2], [x + width, y, -.2], [x + width, y, .2]],
                             [[x - width, y, -.2], [x + width, y, .2], [x - width, y, .2]]])

        roof = np.array([[[-1, 3, -1], [1, 4, -1], [1, 4, 1]],
                         [[-1, 3, -1], [1, 4, 1], [-1, 3, 1]]])
        post = np.concatenate((pad(0, 0, .1), pad(0, 3.5, .1)))
        footing = pad(0, 0, .13)
        _check_porch_contacts("fixture", roof, [post], [footing], VerticalHits)
        # Shift the entire supported post to a higher part of the roof. Its
        # top still lies inside the roof projection but leaves a visible gap.
        shift = np.array([.5, 0, 0])
        with self.assertRaisesRegex(ValueError, "does not meet the roof"):
            _check_porch_contacts("fixture", roof, [post + shift], [footing + shift], VerticalHits)
        with self.assertRaisesRegex(ValueError, "not seated on its footing"):
            _check_porch_contacts("fixture", roof, [post], [footing + shift], VerticalHits)


class FoundationContactChecks(unittest.TestCase):
    def test_baked_height_and_entire_terrain_projection_are_checked(self):
        stone = np.array([[[0, 0, 0], [1, 0, 0], [1, -.5, .2]],
                          [[0, 0, 0], [1, -.5, .2], [0, -.5, .2]]])
        land = np.array([[[0, -.3, 0], [1, -.2, 0], [1, -.2, 1]],
                         [[0, -.3, 0], [1, -.2, 1], [0, -.3, 1]]])

        def verify(surface, depth=.5, surveyed=-.3):
            return check_foundation_contact("fixture", stone, FloorTerrain(surface),
                                            top=0, nominal_depth=depth, ground_min=surveyed)

        self.assertAlmostEqual(verify(land), .20)
        with self.assertRaisesRegex(ValueError, "stands outside|extends outside"):
            verify(land[1:])
        with self.assertRaisesRegex(ValueError, "exposed"):
            verify(land - [0, .24, 0])
        with self.assertRaisesRegex(ValueError, "authored footing height"):
            verify(land, depth=1)
        with self.assertRaisesRegex(ValueError, "disagrees with its baked terrain"):
            verify(land, surveyed=-.35)


class RecessedEntryChecks(unittest.TestCase):
    def setUp(self):
        def quad(a, b, c, d):
            return np.array([[a, b, c], [a, c, d]])

        self.roof = quad([-1, 3, 0], [1, 3, 0], [1, 3, 1.3], [-1, 3, 1.3])
        self.sides = np.concatenate([quad([x, 0, 0], [x, 3, 0], [x, 3, 1], [x, 0, 1]) for x in (-1, 1)])
        self.blocker = quad([-1, 0, .55], [1, 0, .55], [1, 2, .55], [-1, 2, .55])
        self.floor = quad([-.6, .065, -.1], [.6, .065, -.1], [.6, .065, 1.2], [-.6, .065, 1.2])
        self.hinge = [-.58, .01, -.12]
        self.item = {"node": "Test", "position": [0, 0, 0], "yaw": 0,
                     "entry": {"mouth": [0, 0, 1], "threshold": [0, 0, 0], "depth": 1,
                               "footprint": [[-1, 0], [1, 0], [1, 1], [-1, 1]]},
                     "enclosedFootprint": [[-2, -2], [2, -2], [2, 1], [1, 1],
                                           [1, 0], [-1, 0], [-1, 1], [-2, 1]],
                     "walkFromRoad": [[0, 0, z] for z in [3, 1, .8, .6, .4, .2, 0]]}

    def check_recess(self, *meshes, floor=None):
        check_recessed_entry(self.item, np.concatenate(meshes), self.hinge, [[-2, -2], [2, 1]],
                             VerticalHits(self.floor if floor is None else floor), VerticalHits)

    def test_covered_walk_reaches_its_inset_threshold(self):
        self.check_recess(self.roof, self.sides)
        self.item["walkFromRoad"].pop()
        with self.assertRaisesRegex(ValueError, "stops before the inset threshold"):
            self.check_recess(self.roof, self.sides)

    def test_rejects_vertical_barrier_under_the_roof(self):
        with self.assertRaisesRegex(ValueError, "blocked along the walking route"):
            self.check_recess(self.roof, self.sides, self.blocker)

    def test_rejects_missing_roof_or_approach_surface(self):
        with self.assertRaisesRegex(ValueError, "lacks a roof"):
            self.check_recess(self.sides)
        with self.assertRaisesRegex(ValueError, "lacks a supported walking surface"):
            self.check_recess(self.roof, self.sides, floor=self.floor + [0, 0, 2])


class WorkroomTraversalChecks(unittest.TestCase):
    def setUp(self):
        main = shapely.box(-2, -2, 1.68, 2)
        room = shapely.box(2, -2, 4.68, 1.68)
        self.neck = shapely.box(1.68, -1.6, 2, -0.4)
        self.floor = main.union(room).union(self.neck)
        self.item = {"node": "Test", "yaw": 0, "floor": {"threshold": [0, 0, 2.12], "elevation": 0.02},
                     "workroom": {"footprint": list(shapely.box(2, -2.32, 5, 2).exterior.coords)}}
        self.walls = np.concatenate([self.partition(-2, -1.6), self.partition(-0.4, 2)])

    @staticmethod
    def partition(start, end, bottom=0, top=2.7):
        a, b, c, d = [2, bottom, start], [2, top, start], [2, top, end], [2, bottom, end]
        return np.array([[a, b, c], [a, c, d]])

    def test_reaches_room_across_planked_opening(self):
        check_workroom_access(self.item, self.walls, self.floor)

    def test_rejects_vertical_wall_across_portal(self):
        blocked = np.concatenate([self.walls, self.partition(-1.6, -0.4)])
        with self.assertRaisesRegex(ValueError, "cannot reach the workroom"):
            check_workroom_access(self.item, blocked, self.floor)

    def test_rejects_header_below_standing_clearance(self):
        blocked = np.concatenate([self.walls, self.partition(-1.6, -0.4, bottom=1.85)])
        with self.assertRaisesRegex(ValueError, "cannot reach the workroom"):
            check_workroom_access(self.item, blocked, self.floor)

    def test_rejects_detached_room_floor(self):
        with self.assertRaisesRegex(ValueError, "cannot reach the workroom"):
            check_workroom_access(self.item, self.walls, self.floor.difference(self.neck))
