"""Checks for fixed haul-track junctions and rejected terrain conflicts."""

import unittest

import numpy as np
from shapely import LineString, Point

from r077_scene import add_tracks
from r077_surface import Surface
from r077_tracks import fit_tracks, track_taper


class TrackTests(unittest.TestCase):
    @staticmethod
    def grid():
        x = z = np.arange(0.0, 210.0, 10.0)
        zz, xx = np.meshgrid(z, x, indexing="ij")
        return {"x": x, "z": z, "cell": 10.0, "height": 300 + 0.04 * (xx + zz),
                "mask": np.ones(xx.shape, dtype=bool), "water": np.zeros(xx.shape, dtype=bool),
                "rings": [[[10, 10], [190, 10], [190, 190], [10, 190]]]}

    def test_suppresses_zigzags_with_ends_and_junctions_fixed(self):
        raw = [[x, 80 + (x // 10 % 2) * 10] for x in range(10, 181, 10)]
        join = raw[8]
        side = [[90, 150], [90, 120], join]
        site = raw[12]
        land = {"lanes": [raw, side], "sites": [{"x": site[0], "z": site[1]}],
                "connections": [{"x": raw[0][0], "z": raw[0][1], "kind": "greyhaven-boundary"}]}
        grid = self.grid()
        fitted = fit_tracks(grid, land)
        self.assertEqual(fitted, fit_tracks(grid, land))
        self.assertEqual(fitted[0][0], raw[0])
        self.assertEqual(fitted[0][-1], raw[-1])
        self.assertEqual(fitted[1][-1], join)
        self.assertIn(join, fitted[0])
        self.assertIn(site, fitted[0])
        main = np.asarray(fitted[0])
        directions = np.diff(main, axis=0)
        self.assertLessEqual(np.linalg.norm(directions, axis=1).max(), 1)
        headings = np.rad2deg(np.arctan2(directions[:, 1], directions[:, 0]))
        self.assertLess(np.abs(np.diff(headings)).max(), 15)
        taper = track_taper(main, {tuple(raw[0])})
        self.assertEqual(taper[0], 0)
        self.assertEqual(taper[-1], 1)

    def test_disturbed_road_fades_at_shoulders_and_ends_but_meets_at_a_junction(self):
        class TrackSurface:
            def mesh(self, name, vertices, faces, colours, *, alpha):
                self.rows = np.array(vertices).reshape(-1, 9, 3)
                self.cover = alpha.reshape(-1, 9)
                return 0

            def node(self, name, mesh, **fields):
                self.fields = fields

        scene = TrackSurface()
        surface = Surface(self.grid(), None)
        add_tracks(scene, surface, [[[10, 40], [40, 40]], [[25, 55], [25, 40]]], [])
        self.assertTrue(scene.fields["extras"]["terrainOverlay"])
        xy = scene.rows[:, 4][:, [0, 2]]
        for point, expected in (([10, 40], 0), ([40, 40], 0), ([25, 55], 0), ([25, 40], 1)):
            at_point = np.all(np.isclose(xy, point), axis=1)
            self.assertTrue(at_point.any())
            np.testing.assert_array_equal(scene.cover[at_point, 4], expected)
        self.assertTrue(np.all(scene.cover[:, [0, -1]] == 0))
        self.assertTrue(np.any((scene.cover[:, 4] > 0) & (scene.cover[:, 4] < 1)))

    def test_acute_merge_does_not_cross_before_the_junction(self):
        x = z = np.arange(-30.0, 291.0, 10.0)
        zz, xx = np.meshgrid(z, x, indexing="ij")
        grid = {"x": x, "z": z, "cell": 10.0, "height": 300 + 0.04 * (xx + zz),
                "mask": np.ones(xx.shape, dtype=bool), "water": np.zeros(xx.shape, dtype=bool)}
        trunk = [[175, z0] for z0 in range(-5, 176, 10)]
        trunk += [[i, i] for i in range(185, 236, 10)]
        branch = [[155, z0] for z0 in range(105, 156, 10)] + [[165, 165], [175, 175]]
        first, second = map(LineString, fit_tracks(grid, {"lanes": [trunk, branch]}))
        self.assertTrue(first.is_simple)
        self.assertTrue(second.is_simple)
        self.assertEqual(first.intersection(second), Point(175, 175))

    def test_reports_impossible_grade_and_water(self):
        land = {"lanes": [[[40, 100], [50, 100], [60, 100], [70, 100]]]}
        grid = self.grid()
        grid["height"] += grid["x"] * 0.3
        with self.assertRaisesRegex(ValueError, "No dry, grade-constrained haul spline"):
            fit_tracks(grid, land)
        grid = self.grid()
        grid["water"][10, 5] = True
        with self.assertRaisesRegex(ValueError, "No dry, grade-constrained haul spline"):
            fit_tracks(grid, land)


if __name__ == "__main__":
    unittest.main()
