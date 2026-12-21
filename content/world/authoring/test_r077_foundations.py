"""Check terrain-fitted depths against analytical and piecewise planar terrain."""

from math import pi
import unittest

import numpy as np
import shapely

from r077_foundations import FootingFitError, fit_foundation_parts
from r077_surface import Surface


def _surface(heights, corners):
    rows, cols = heights.shape
    return Surface(
        {"cell": 1.0, "x": np.arange(cols) + 0.5, "z": np.arange(rows) + 0.5,
         "height": heights, "height_corners": corners},
        None,
    )


def _part(family, name, position, yaw=0, **extra):
    return {"name": name, "path": f"buildings/outpost.kit/scenes/outpost.kit.{family}-050/default.gltf",
            "position": position, "yaw": yaw, **extra}


class FoundationsTest(unittest.TestCase):
    def test_plane_with_part_and_house_transforms(self):
        z, x = np.indices((6, 6))
        surface = _surface(1 + 0.2 * (x[:-1, :-1] + 0.5) + 0.4 * (z[:-1, :-1] + 0.5),
                           1 + 0.2 * x + 0.4 * z)
        corner = _part("foundation-corner", "corner", [1, 0.2, 0], pi / 2, scale=[0.4, 0.5, 0.5])
        half = _part("foundation-half", "half", [0.2, 0, 0])
        roof = _part("roof", "roof", [0, 0, 0])
        other = {**half, "path": f"other/{half['path']}"}
        fitted, evidence = fit_foundation_parts(
            surface, [3, 2.2, 3], pi / 2, [2, 2, 3], [corner, half, roof, other],
            {corner["path"]: shapely.box(-0.5, 0, 0.5, 0.5),
             half["path"]: shapely.box(-0.5, -0.08, 0.5, 0.08)},
            {"foundation-corner": (1.5, 0.5, 1.0), "foundation-half": (0.5, 1.0)},
        )
        self.assertEqual(fitted, [
            {**corner, "path": corner["path"].replace("-050", "-100")}, half, roof, other,
        ])
        self.assertTrue(corner["path"].endswith("-050/default.gltf"))
        self.assertEqual([item["name"] for item in evidence], ["corner", "half"])
        self.assertEqual(evidence[0]["depthMetres"], 1.0)
        self.assertAlmostEqual(evidence[0]["groundMin"], 1.68)
        self.assertAlmostEqual(evidence[0]["buriedMetres"], 0.08)
        self.assertAlmostEqual(evidence[1]["groundMin"], 2.192)

    def test_finds_interior_low_point_between_footprint_samples(self):
        heights = np.full((3, 3), 1.0)
        heights[1, 1] = 0.05
        surface = _surface(heights, np.ones((4, 4)))
        foundation = _part("foundation", "downhill", [1, 0, 1.5])
        hull = shapely.box(0.4, -0.3, 1.4, 0.3)
        samples = np.asarray(hull.exterior.coords) + [1, 1.5]
        self.assertTrue(np.all(surface.height_at(samples[:, 0], samples[:, 1]) > 0.50))
        self.assertGreater(surface.height_at(1.9, 1.5), 0.53)
        fitted, evidence = fit_foundation_parts(
            surface, [0, 1, 0], 0, [1, 1, 1], [foundation], {foundation["path"]: hull},
            {"foundation": (0.5, 1.0, 1.5)},
        )
        self.assertTrue(fitted[0]["path"].endswith("-100/default.gltf"))
        self.assertAlmostEqual(evidence[0]["groundMin"], 0.05)
        self.assertAlmostEqual(evidence[0]["buriedMetres"], 0.05)

    def test_rejects_lot_when_stock_cannot_bury_the_bottom(self):
        surface = _surface(np.ones((3, 3)), np.ones((4, 4)))
        chimney = _part("foundation-chimney", "chimney", [1, 0, 1])
        with self.assertRaisesRegex(FootingFitError, "chimney has no permitted"):
            fit_foundation_parts(
                surface, [0, 2, 0], 0, [1, 1, 1], [chimney],
                {chimney["path"]: shapely.box(0, 0, 0.5, 0.5)}, {"foundation-chimney": (0.5, 1.0)},
            )
