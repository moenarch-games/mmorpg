"""Check the actual placed meadow instances against an analytical inclined site."""

from collections import defaultdict
import unittest
from unittest.mock import patch

import numpy as np
from shapely import LineString, Point, Polygon

from r077_groundcover import GrassProfile, fit_scaled_patches
from r077_surface import Surface
from r077_verges import add_verges


class VergeTests(unittest.TestCase):
    def setUp(self):
        axis = np.arange(2.5, 120, 5)
        x, z = np.meshgrid(axis, axis)
        grid = {"x": axis, "z": axis, "cell": 5, "height": 20 + x * 0.06 - z * 0.04,
                "water": x > 95, "rings": [[[0, 0], [120, 0], [120, 120], [0, 120]]]}
        paths = [[10, 0, 50], [83, 0, 50]]
        lot = {"x": 45, "z": 59, "yaw": 0, "width": 10, "depth": 7}
        land = {"sites": [{"x": 103, "z": 85, "radius": 4}], "lanes": [[[10, 50], [115, 50]]],
                "district": {"town": {"x": 30, "z": 50, "square": {"radius": 5},
                                      "buildings": [lot], "streets": [paths]},
                             "cave": {"path": paths, "summitPath": paths, "clearings": [[14, 53, 5]]}}}
        surface = Surface(grid, None)

        class Scene:
            def __init__(self):
                self.rows = defaultdict(list)

            def model_instances(self, path, name, placements):
                self.rows[path].extend(placements.tolist())

        self.grid, self.land, self.surface, self.Scene = grid, land, surface, Scene

    def test_patch_roots_follow_ground_and_leave_water_and_access_clear(self):
        grid, land, surface, Scene = self.grid, self.land, self.surface, self.Scene
        first, replay = Scene(), Scene()
        counts = add_verges(first, surface, grid, land, 73)
        self.assertEqual(counts, add_verges(replay, surface, grid, land, 73))
        self.assertEqual(first.rows, replay.rows)
        self.assertGreater(sum(counts.values()), 40)
        thin, absent = Scene(), Scene()
        reduced = add_verges(thin, surface, grid, land, 73, budget=18)
        self.assertEqual(sum(reduced.values()), 18)
        for path, rows in thin.rows.items():
            self.assertTrue(all(row in first.rows[path] for row in rows))
        self.assertEqual(add_verges(absent, surface, grid, land, 73, budget=0), {})
        self.assertFalse(absent.rows)
        reserved = Scene()
        original_rows = [(path, tuple(row)) for path, rows in first.rows.items() for row in rows]
        _, (reserve_x, _, reserve_z, *_rest) = original_rows[0]
        add_verges(reserved, surface, grid, land, 73, extra_clearings=[[reserve_x, reserve_z, 2]])
        survivors = {(path, tuple(row)) for path, rows in reserved.rows.items() for row in rows}
        expect = {(path, row) for path, row in original_rows if np.hypot(row[0] - reserve_x, row[2] - reserve_z) > 3.6}
        self.assertEqual(survivors, expect)
        yard = Polygon([(40, 55.5), (50, 55.5), (50, 62.5), (40, 62.5)])
        road = LineString([(10, 50), (115, 50)])
        for rows in first.rows.values():
            for px, y, pz, yaw, sx, sy, sz in rows:
                point = Point(px, pz)
                self.assertLess(px, 95 - 1.59)
                self.assertGreater(yard.distance(point), 1.59)
                self.assertGreater(road.distance(point), 2.6 + 1.59)
                self.assertGreater(point.distance(Point(30, 50)), 5 + 1.59)
                self.assertAlmostEqual(y, 20 + px * 0.06 - pz * 0.04)

    def test_controls_change_population_and_asset_mix_without_rerolling_the_field(self):
        grid, land, surface, Scene = self.grid, self.land, self.surface, self.Scene
        original, lower, fuller, tall, empty = [Scene() for _ in range(5)]
        common = (surface, grid, land, 73)
        default = add_verges(original, *common, budget=42)
        reduced = add_verges(lower, *common, budget=42, profile=GrassProfile(density=0.5))
        enriched = add_verges(fuller, *common, budget=42, profile=GrassProfile(density=2))
        mix = add_verges(tall, *common, budget=42, profile=GrassProfile(mix="tall", flowers_enabled=False))
        self.assertEqual(add_verges(empty, *common, budget=42, profile=GrassProfile(density=0)), {})
        self.assertEqual(sum(default.values()), 42)
        self.assertEqual(sum(reduced.values()), 21)
        self.assertEqual(sum(enriched.values()), 42)
        self.assertEqual(list(mix), ["greyhaven-meadow.kit.grass-tall"])

        def roots(scene):
            return {(px, pz) for rows in scene.rows.values() for px, _, pz, *_ in rows}

        self.assertTrue(roots(lower) < roots(original))
        self.assertNotEqual(roots(fuller), roots(original))
        self.assertEqual(roots(tall), roots(original))
        self.assertFalse(roots(empty))

    def test_flower_switch_is_independent_and_scaled_patches_are_uniform(self):
        grid = {**self.grid, "height": self.grid["height"] * 0.3}
        surface = Surface(grid, None)
        sparse, flowering, scaled = self.Scene(), self.Scene(), self.Scene()
        base = (surface, grid, self.land, 73)
        short = add_verges(sparse, *base, profile=GrassProfile(mix="short", flowers_enabled=False))
        mixed = add_verges(flowering, *base, profile=GrassProfile(mix="short"))
        self.assertEqual(list(short), ["greyhaven-meadow.kit.grass-short"])
        self.assertTrue(any("flowers-" in name for name in mixed))
        self.assertEqual(sum(mixed.values()), sum(short.values()))
        with patch("r077_verges.published_patch_radii", return_value={"greyhaven-meadow.kit.grass-short": 1.1}):
            add_verges(scaled, *base, profile=GrassProfile(mix="short", flowers_enabled=False, patch_scale=1.5))
        old = {(row[0], row[2]): row for values in sparse.rows.values() for row in values}
        rows = [row for values in scaled.rows.values() for row in values]
        self.assertGreater(len(rows), 20)
        walls = Polygon([(40, 55.5), (50, 55.5), (50, 62.5), (40, 62.5)])
        for row in rows:
            root = row[0], row[2]
            self.assertGreaterEqual(walls.distance(Point(root)), 1.0 + 1.1 * row[4])
            self.assertEqual(old[root][:4], row[:4])
            self.assertEqual([axis * 1.5 for axis in old[root][4:]], row[4:])

    def test_scaled_envelope_rejects_a_bank_and_a_steep_shoulder(self):
        class Ground:
            def height_at(self, x, z):
                return np.maximum(x - 6, 0) * 0.6

        ground = Ground()
        habitat = Polygon([(0, 0), (10, 0), (10, 10), (0, 10)])
        patches = [{"position": [x, 0, 500], "asset": "test", "scale": [1000] * 3}
                   for x in (100, 400, 560)]
        radii = {"test": 0.8}
        self.assertEqual(fit_scaled_patches(ground, habitat, patches, radii, 1.5), [patches[1]])
        self.assertEqual(fit_scaled_patches(ground, habitat, patches, radii, 0.5), patches)

    def test_profile_rejects_out_of_domain_controls(self):
        for fields in ({"density": float("nan")}, {"mix": "random"}, {"patch_scale": 0}, {"flowers_enabled": 1}):
            with self.subTest(fields=fields), self.assertRaises(ValueError):
                GrassProfile(**fields)
