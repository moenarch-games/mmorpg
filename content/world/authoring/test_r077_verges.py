"""Check the actual placed meadow instances against an analytical inclined site."""

from base64 import b64decode
from collections import defaultdict
import json
import unittest
from unittest.mock import patch

import numpy as np
from shapely import LineString, Point, Polygon

from r077_groundcover import GrassProfile, fit_scaled_patches, terrain_grass_field
from r077_surface import Surface
from r077_verges import add_verges, meadow_placements, meadow_swath_coordinates, verge_placements


def collect_placements(scene, *args, **kwargs):
    batches, _ground = verge_placements(*args, **kwargs)
    scene.rows = batches
    return {key: len(rows) for key, rows in batches.items()}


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

    def test_cli_and_graph_numeric_scales_serialize_identically(self):
        surface = Surface(self.grid, None)
        region = Polygon(self.grid["rings"][0])
        def field_text(scale):
            field, _ = terrain_grass_field(surface, region, {}, GrassProfile(patch_scale=scale))
            return json.dumps(field)
        self.assertEqual(field_text(1), field_text(1.0))

    def test_quarry_regrades_sites_without_rerolling_the_verge_budget(self):
        baseline, _ = verge_placements(self.surface, self.grid, self.land, 73, budget=70)
        height = self.grid["height"].copy()
        height[11:14, 11:15] -= 3
        edited = {**self.grid, "height": height,
                  "before_quarry": (self.surface.height, self.surface.corners)}
        final, _ = verge_placements(Surface(edited, None), edited, self.land, 73, budget=70)
        roots = lambda batches: {k: [row[:1] + row[2:] for row in rows] for k, rows in batches.items()}
        self.assertEqual(roots(baseline), roots(final))
        self.assertNotEqual(baseline, final)

    def test_patch_roots_follow_ground_and_leave_water_and_access_clear(self):
        grid, land, surface, Scene = self.grid, self.land, self.surface, self.Scene
        first, replay = Scene(), Scene()
        counts = collect_placements(first, surface, grid, land, 73)
        self.assertEqual(counts, collect_placements(replay, surface, grid, land, 73))
        self.assertEqual(first.rows, replay.rows)
        self.assertGreater(sum(counts.values()), 40)
        thin, absent = Scene(), Scene()
        reduced = collect_placements(thin, surface, grid, land, 73, budget=18)
        self.assertEqual(sum(reduced.values()), 18)
        for path, rows in thin.rows.items():
            self.assertTrue(all(row in first.rows[path] for row in rows))
        self.assertEqual(collect_placements(absent, surface, grid, land, 73, budget=0), {})
        self.assertFalse(absent.rows)
        reserved = Scene()
        original_rows = [(path, tuple(row)) for path, rows in first.rows.items() for row in rows]
        _, (reserve_x, _, reserve_z, *_rest) = original_rows[0]
        collect_placements(reserved, surface, grid, land, 73, extra_clearings=[[reserve_x, reserve_z, 2]])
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
        default = collect_placements(original, *common, budget=42)
        reduced = collect_placements(lower, *common, budget=42, profile=GrassProfile(density=0.5))
        enriched = collect_placements(fuller, *common, budget=42, profile=GrassProfile(density=2))
        mix = collect_placements(tall, *common, budget=42, profile=GrassProfile(mix="tall", flowers_enabled=False))
        self.assertEqual(collect_placements(empty, *common, budget=42, profile=GrassProfile(density=0)), {})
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
        short = collect_placements(sparse, *base, profile=GrassProfile(mix="short", flowers_enabled=False))
        mixed = collect_placements(flowering, *base, profile=GrassProfile(mix="short"))
        self.assertEqual(list(short), ["greyhaven-meadow.kit.grass-short"])
        self.assertTrue(any("flowers-" in name for name in mixed))
        self.assertEqual(sum(mixed.values()), sum(short.values()))
        with patch("r077_verges.published_patch_radii", return_value={"greyhaven-meadow.kit.grass-short": 1.1}):
            collect_placements(scaled, *base, profile=GrassProfile(mix="short", flowers_enabled=False, patch_scale=1.5))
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
        for fields in ({"density": float("nan")}, {"mix": "random"}, {"patch_scale": 0},
                       {"flowers_enabled": 1}, {"woodland_cover": 1.5}, {"hillside_cover": 101}):
            with self.subTest(fields=fields), self.assertRaises(ValueError):
                GrassProfile(**fields)


    def test_grass_coverage_is_deterministic_and_only_flowers_use_glb_instances(self):
        grid = {**self.grid, "height": self.grid["height"] * 0.3}
        surface = Surface(grid, None)
        scene, replay = self.Scene(), self.Scene()
        profile = GrassProfile(mix="tall")
        kwargs = {"profile": profile, "extra_paths": [[[0, 60], [110, 60]]]}
        args = (surface, grid, self.land, 73)
        flowers, field, counts, overlay = add_verges(scene, *args, **kwargs)
        self.assertIsNone(overlay)
        self.assertEqual((flowers, field, counts, overlay), add_verges(replay, *args, **kwargs))
        self.assertTrue(scene.rows)
        self.assertTrue(all(".flowers-" in source for source in scene.rows))
        self.assertEqual(list(counts), ["tall"])
        self.assertTrue(field["tiles"])
        covered = 0
        for tile in field["tiles"]:
            n, size = tile["samples"], tile["size"]
            heights = np.frombuffer(b64decode(tile["heights"]), "<f4").reshape(n, n)
            rgba = np.frombuffer(b64decode(tile["coverage"]), np.uint8).reshape(n, n, 4)
            self.assertFalse(np.any(rgba[..., [0, 2, 3]]))
            span = np.linspace(0, size, n)
            x, z = np.meshgrid(tile["x"] + span, tile["z"] + span)
            np.testing.assert_allclose(heights, surface.height_at(x, z), atol=1e-6)
            active = rgba[..., 1] > 0
            self.assertTrue(np.all(x[active] < 95))
            self.assertTrue(np.all(abs(z[active] - 60) > 1.5))
            covered += int(active.sum())
        self.assertGreater(covered, counts["tall"])
        empty, no_tiles, no_counts, _ = add_verges(self.Scene(), *args, profile=GrassProfile(density=0))
        self.assertEqual((empty, no_tiles["tiles"], no_counts), ({}, [], {}))


    def test_hay_meadow_has_cut_and_standing_grass_and_preserves_verges(self):
        meadow = {"footprint": [[10, 70], [85, 70], [85, 110], [10, 110]], "yaw": 0,
                  "haystacks": [{"footprint": [[35, 85], [40, 85], [40, 90], [35, 90]]}]}
        profile = GrassProfile()
        original, _ = verge_placements(self.surface, self.grid, self.land, 73)
        grass, ground = meadow_placements(self.surface, meadow, 73, profile)
        self.assertEqual((grass, ground), meadow_placements(self.surface, meadow, 73, profile))
        self.assertEqual(original, verge_placements(self.surface, self.grid, self.land, 73)[0])
        self.assertTrue(any("grass-short" in key for key in grass))
        self.assertTrue(any("grass-tall" in key for key in grass))
        for rows in grass.values():
            for x, y, z, *_ in rows:
                self.assertTrue(ground.contains(Point(x, z)))
                self.assertAlmostEqual(y, self.surface.height_at(x, z))
        _, field, counts, _ = add_verges(self.Scene(), self.surface, self.grid, self.land, 73, meadow=meadow)
        self.assertTrue(field["tiles"])
        self.assertGreater(counts["tall"], 0)
        self.assertGreater(counts["short"], 0)

    def test_woodland_grass_follows_a_steep_plane_and_cuts_the_whole_path_width(self):
        x, z = np.meshgrid(self.grid["x"], self.grid["z"])
        cx, cz = np.meshgrid(np.arange(0, 121, 5), np.arange(0, 121, 5))
        grid = {**self.grid, "height": 20 + 0.4 * x + 0.1 * z, "height_corners": 20 + 0.4 * cx + 0.1 * cz,
                "mask": np.ones_like(x, dtype=bool), "road": np.zeros_like(x, dtype=bool)}
        surface = Surface(grid, np.ones_like(x, dtype=int))
        args = (surface, grid, self.land, 73)
        default = add_verges(self.Scene(), *args)
        self.assertEqual(default[1]["tiles"], [])
        flowers, field, counts, _ = add_verges(self.Scene(), *args, profile=GrassProfile(woodland_cover=100, mix="short"))
        self.assertEqual(flowers, {})
        self.assertGreater(counts["short"], 0)
        self.assertEqual(field["woodlandSamplesBySpecies"], counts)
        road = LineString([(10, 50), (115, 50)])
        for tile in field["tiles"]:
            heights = np.frombuffer(b64decode(tile["heights"]), "<f4").reshape(21, 21)
            rgba = np.frombuffer(b64decode(tile["coverage"]), np.uint8).reshape(21, 21, 4)
            zz, xx = np.where(rgba[..., 0])
            px, pz = tile["x"] + xx * 0.5, tile["z"] + zz * 0.5
            np.testing.assert_allclose(heights[zz, xx], 20 + 0.4 * px + 0.1 * pz, atol=1e-5)
            for a, b in zip(px, pz):
                distance = road.distance(Point(a, b))
                self.assertGreater(distance, 2.6 + np.sqrt(0.5))
                self.assertLess(distance, 30)
                self.assertLess(a, 95)

    def test_swaths_follow_contours_and_stay_continuous(self):
        meadow = {"footprint": [[-30, -30], [30, -30], [30, 30], [-30, 30]], "yaw": 0.6}

        class Plane:
            def height_at(self, x, z):
                return 0.12 * np.asarray(x) + 0.08 * np.asarray(z)

        class Hill:
            def height_at(self, x, z):
                x, z = np.asarray(x), np.asarray(z)
                return 0.12 * x + 0.08 * z + 0.001 * (x * x + z * z)

        # An isohypse of the plane must stay in the same swath.
        t = np.linspace(-20, 20, 81)
        coordinates = meadow_swath_coordinates(Plane(), meadow, 0.08 * t, -0.12 * t)
        np.testing.assert_allclose(coordinates, 0, atol=1e-12)
        # A smooth hill varies continuously, including across tile boundaries.
        coordinates = meadow_swath_coordinates(Hill(), meadow, t, 3 * np.ones_like(t))
        self.assertLess(np.max(np.abs(np.diff(coordinates))), 0.8)
        # On flat terrain the configured local X direction is the strip tangent.
        class Flat:
            def height_at(self, x, z):
                return np.zeros_like(np.asarray(x))
        coordinates = meadow_swath_coordinates(Flat(), meadow, np.cos(.6) * t, -np.sin(.6) * t)
        np.testing.assert_allclose(coordinates, 0, atol=1e-12)

    def test_meadow_access_remains_clear_and_density_is_configurable(self):
        meadow = {"footprint": [[10, 70], [85, 70], [85, 110], [10, 110]],
                  "path": [[10, 0, 90], [70, 0, 90]], "pathWidth": 2.4, "yaw": 0}
        full, ground = meadow_placements(self.surface, meadow, 73, GrassProfile())
        thin, _ = meadow_placements(self.surface, meadow, 73, GrassProfile(density=0.5))
        self.assertLess(sum(map(len, thin.values())), sum(map(len, full.values())))
        self.assertTrue(ground.disjoint(LineString([(10, 90), (70, 90)])))
        for rows in full.values():
            for x, _, z, *_ in rows:
                self.assertGreater(LineString([(10, 90), (70, 90)]).distance(Point(x, z)), 1.99)

    def test_mown_share_changes_field_species_without_rerolling_verges(self):
        meadow = {"footprint": [[10, 70], [85, 70], [85, 110], [10, 110]], "yaw": 0}
        before, _ = verge_placements(self.surface, self.grid, self.land, 73)
        samples = []
        for share in (0, 40, 100):
            batches, _ = meadow_placements(self.surface, {**meadow, "mownPercent": share}, 73, GrassProfile())
            cut = sum(len(rows) for key, rows in batches.items() if key.endswith(("short", "dry")))
            standing = sum(len(rows) for key, rows in batches.items() if key.endswith(("tall", "clump")))
            samples.append((cut, standing))
        self.assertEqual(samples[0][0], 0)
        self.assertEqual(samples[2][1], 0)
        self.assertLess(samples[0][0], samples[1][0])
        self.assertLess(samples[1][0], samples[2][0])
        self.assertGreater(samples[0][1], samples[1][1])
        self.assertGreater(samples[1][1], samples[2][1])
        self.assertEqual(before, verge_placements(self.surface, self.grid, self.land, 73)[0])

    def test_native_field_kernel_and_tile_edges_share_exact_samples(self):
        surface = self.surface
        centre = [10, surface.height_at(10, 10), 10, 0, 1, 1, 1]
        grass = {"greyhaven-meadow.kit.grass-short": [centre]}
        field, _ = terrain_grass_field(surface, Polygon([(0, 0), (20, 0), (20, 20), (0, 20)]),
                                       grass, GrassProfile())
        tiles = {(tile["x"], tile["z"]): tile for tile in field["tiles"]}

        def coverage(x, z):
            tile = tiles[x, z]
            n = tile["samples"]
            return np.frombuffer(b64decode(tile["coverage"]), np.uint8).reshape(n, n, 4)

        np.testing.assert_array_equal(coverage(0, 0)[:, -1], coverage(10, 0)[:, 0])
        np.testing.assert_array_equal(coverage(0, 0)[-1], coverage(0, 10)[0])
        np.testing.assert_array_equal(coverage(10, 10)[0, 0], [230, 0, 0, 0])

        # Analytic samples of the production kernel, with positive half-up rounding.
        tile = coverage(10, 10)
        step = 10 / 20
        for k, expected in ((1, 171), (2, 47), (3, 0)):
            self.assertEqual(tile[0, k, 0], expected, f"sample {k * step} m from the card root")
