"""Fit a bent survey channel and measure the rounded bank against the raw cells."""

import unittest

import numpy as np
import shapely
from shapely.geometry import Polygon

from r077_shoreline import MAX_SHORELINE_TRIM_METRES, fit_shoreline, raw_wet_footprint


def channel_grid():
    # A three-cell channel enters from the west border, bends and leaves through the south border.
    coords = np.arange(16) * 10.
    x, z = np.meshgrid(coords, coords)
    col, row = x / 10, z / 10
    water = ((row >= 4) & (row <= 6) & (col <= 9)) | ((col >= 7) & (col <= 9) & (row >= 4))
    outer = [(-5, -5), (155, -5), (155, 155), (-5, 155)]
    return {"x": coords, "z": coords, "cell": 10., "water": water, "rings": [outer]}


class ShorelineFitTests(unittest.TestCase):
    def setUp(self):
        self.grid = channel_grid()
        self.region = Polygon(self.grid["rings"][0])
        self.raw = raw_wet_footprint(self.grid)

    def test_zero_trim_keeps_the_surveyed_cells(self):
        fitted = fit_shoreline(self.grid, 0)
        self.assertTrue(fitted.equals(self.raw))
        self.assertAlmostEqual(fitted.area, self.grid["water"].sum() * 100)

    def test_trim_rounds_interior_corners_within_the_bound(self):
        trim = MAX_SHORELINE_TRIM_METRES
        fitted = fit_shoreline(self.grid, trim)
        self.assertTrue(fitted.is_valid)
        self.assertGreater(fitted.symmetric_difference(self.raw).area, 1)
        # A quadratic corner cut moves the bank by at most radius / (2√2).
        self.assertLessEqual(shapely.hausdorff_distance(fitted, self.raw), trim / (2 * np.sqrt(2)) + 1e-6)
        # Both bends are rounded: the outer corner loses water and the inner corner gains it.
        self.assertTrue(self.raw.covers(shapely.Point(94.5, 35.5)))
        self.assertFalse(fitted.covers(shapely.Point(94.5, 35.5)))
        self.assertTrue(fitted.covers(shapely.Point(64.5, 65.5)))
        self.assertFalse(self.raw.covers(shapely.Point(64.5, 65.5)))
        self.assertTrue(self.region.covers(fitted))

    def test_trim_keeps_the_exact_border_crossings_and_topology(self):
        fitted = fit_shoreline(self.grid, MAX_SHORELINE_TRIM_METRES)
        border = self.region.boundary
        self.assertTrue(self.raw.intersection(border).equals(fitted.intersection(border)))
        self.assertEqual(len(shapely.get_parts(fitted)), len(shapely.get_parts(self.raw)))
        dry_before, dry_after = self.region.difference(self.raw), self.region.difference(fitted)
        self.assertEqual(len(shapely.get_parts(dry_after)), len(shapely.get_parts(dry_before)))
        # Corners inside the border collar keep their survey position.
        collar = border.buffer(5)
        self.assertLess(fitted.symmetric_difference(self.raw).intersection(collar).area, 1e-9)

    def test_trim_outside_the_range_is_refused(self):
        for trim in (-0.1, MAX_SHORELINE_TRIM_METRES + 0.1, True, float("nan")):
            with self.assertRaisesRegex(ValueError, "Shoreline trim"):
                fit_shoreline(self.grid, trim)


if __name__ == "__main__":
    unittest.main()
