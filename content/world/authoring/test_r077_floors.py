"""Independently verify that plank boards and clipped earth meet without gaps."""

import unittest

import numpy as np
import shapely

from check_r077_floors import FloorTerrain, check_floor_geometry, check_floor_seam


def tile(x0, x1, y=0.02, z0=0, z1=1):
    return np.array([[[x0, y, z0], [x1, y, z0], [x1, y, z1]],
                     [[x0, y, z0], [x1, y, z1], [x0, y, z1]]])


class FloorGeometryChecks(unittest.TestCase):
    def setUp(self):
        self.outline = shapely.box(0, 0, 2, 1)
        self.ground = self.outline.buffer(0.2).difference(self.outline)
        self.tiles = [tile(0, 1), tile(1, 2)]

    def check(self, tiles=None, ground=None):
        check_floor_geometry("Fixture", self.outline, .02,
                             self.tiles if tiles is None else tiles,
                             self.ground if ground is None else ground)

    def test_planks_close_exactly_the_terrain_opening(self):
        self.check()

    def test_rejects_missing_board_and_bad_elevation(self):
        with self.assertRaisesRegex(ValueError, "floor leaves a gap"):
            self.check(self.tiles[:1])
        with self.assertRaisesRegex(ValueError, "boards miss the nominal height"):
            self.check([tile(0, 1, -.08), tile(1, 2)])

    def test_rejects_overlap_even_if_the_union_matches(self):
        with self.assertRaisesRegex(ValueError, "overlapping floor tiles"):
            self.check([tile(0, 1.1), tile(1, 2)])

    def test_rejects_earth_through_the_floor_and_cutting_the_exterior(self):
        dirt = shapely.box(.3, .3, .6, .6)
        with self.assertRaisesRegex(ValueError, "retains terrain"):
            self.check(ground=self.ground.union(dirt))
        with self.assertRaisesRegex(ValueError, "cut extends outside"):
            self.check(ground=self.outline.buffer(.2).difference(self.outline.buffer(.07)))

    def test_detects_leftover_terrain_even_below_the_floor(self):
        outside = [tile(-.2, 0, -.2, -.2, 1.2), tile(2, 2.2, -.2, -.2, 1.2),
                   tile(0, 2, -.2, -.2, 0), tile(0, 2, -.2, 1, 1.2)]
        self.check(ground=FloorTerrain(np.concatenate(outside)).around(self.outline))
        buried = tile(.2, .5, -.8, .2, .5)
        with self.assertRaisesRegex(ValueError, "retains terrain"):
            self.check(ground=FloorTerrain(np.concatenate([*outside, buried])).around(self.outline))

    def test_rejects_vertical_daylight_despite_planar_coverage(self):
        def boards_edge(earth):
            edges = [tile(-.2, 0, earth), tile(2, 2.2, earth),
                     tile(0, 2, earth, -.2, 0), tile(0, 2, earth, 1, 1.2)]
            return np.concatenate(edges)

        steep = boards_edge(.02)
        on_edge = shapely.dwithin(self.outline.boundary, shapely.points(steep[:, :, [0, 2]].reshape(-1, 2)), 1e-6)
        np.copyto(steep[:, :, 1], .45, where=~on_edge.reshape(-1, 3))
        self.assertAlmostEqual(check_floor_seam("Fixture", self.outline, .02, steep), 0)
        with self.assertRaisesRegex(ValueError, "vertical gap"):
            check_floor_seam("Fixture", self.outline, .02, boards_edge(.10))
        with self.assertRaisesRegex(ValueError, "open gap"):
            check_floor_seam("Fixture", self.outline, .02, boards_edge(.02)[2:])
