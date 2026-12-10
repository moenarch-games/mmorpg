"""Check woodland grass source placement on an analytical trail shoulder."""

import unittest

import numpy as np
import shapely

from r077_groundcover import GrassProfile
from r077_surface import Surface
from r077_woodland_grass import woodland_grades, woodland_grass_placements


class WoodlandGrassTests(unittest.TestCase):
    def setUp(self):
        axis = np.arange(2.5, 120, 5)
        x, z = np.meshgrid(axis, axis)
        self.grid = {"x": axis, "z": axis, "cell": 5, "height": x * .30 + z * .15,
                     "mask": x > 0, "water": z > 100, "road": (z > 80) & (z < 85)}
        cover = np.where(x < 10, 2, np.where(z > 70, 4, 1))
        self.surface = Surface(self.grid, cover)
        self.surface.corners = self.surface.corners.copy()
        xs, zs = np.meshgrid(np.arange(0, 121, 5), np.arange(0, 121, 5))
        self.surface.corners[:] = xs * .30 + zs * .15
        self.routes = shapely.MultiLineString([[(0, 70), (55, 70), (120, 70)]])
        self.corridor = self.routes.buffer(30).intersection(shapely.box(0, 0, 120, 120)).difference(self.routes.buffer(2))
        self.canopy = [(x, 93, True) for x in range(13, 118, 4)]

    def placements(self, percent, **settings):
        return woodland_grass_placements(self.surface, self.grid, self.corridor, self.routes,
                                         self.canopy, 763, GrassProfile(woodland_cover=percent, **settings))

    def test_exact_fan_grades_keep_a_moderate_plane_but_detect_a_sharp_centre(self):
        grade, dx, dz = woodland_grades(self.surface)
        np.testing.assert_allclose(grade, np.hypot(.30, .15), rtol=0, atol=1e-12)
        np.testing.assert_allclose(dx, .30, rtol=0, atol=1e-12)
        np.testing.assert_allclose(dz, .15, rtol=0, atol=1e-12)
        self.surface.height[10, 10] += 2
        self.assertGreater(woodland_grades(self.surface)[0][10, 10], .68)
        _, ground = self.placements(100)
        for x, z in ((52.5, 52.5), (7.5, 60), (60, 82.5), (60, 70)):
            self.assertFalse(ground.covers(shapely.Point(x, z)))
        self.assertTrue(ground.covers(shapely.Point(60, 60)))

    def test_selection_replays_and_thins_without_moving_surviving_roots(self):
        full, _ = self.placements(100, mix="short")
        thin, _ = self.placements(40, mix="short")
        self.assertEqual(full, self.placements(100, mix="short")[0])
        self.assertEqual(self.placements(100, density=0)[0], {})
        self.assertEqual(self.placements(0)[0], {})
        self.assertEqual(set(full), {"greyhaven-meadow.kit.grass-short"})
        rows = full["greyhaven-meadow.kit.grass-short"]
        subset = thin["greyhaven-meadow.kit.grass-short"]
        self.assertGreater(len(rows), len(subset))
        self.assertGreater(len(subset), 20)
        self.assertTrue(set(map(tuple, subset)) <= set(map(tuple, rows)))
        scaled, _ = self.placements(100, mix="short", patch_scale=1.5)
        np.testing.assert_allclose(np.asarray(scaled["greyhaven-meadow.kit.grass-short"])[:, 4:],
                                   np.asarray(rows)[:, 4:] * 1.5)
        for x, y, z, *_ in rows:
            self.assertAlmostEqual(y, x * .30 + z * .15)


if __name__ == "__main__":
    unittest.main()
