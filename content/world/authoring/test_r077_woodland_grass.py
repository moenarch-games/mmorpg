"""Check woodland grass source placement on an analytical trail shoulder."""

import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

import numpy as np
import shapely

from r077_groundcover import GrassProfile
from r077_canopy_cover import CanopyCover
from r077_surface import Surface
from r077_woodland_grass import hillside_grass_placements, woodland_grades, woodland_grass_placements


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
        self.canopy = CanopyCover([(x, 93, 3.5, 6, 0) for x in range(13, 118, 4)])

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

    def test_hillside_openings_match_support_and_reuse_the_same_roots(self):
        forbidden = shapely.box(43, 9, 52, 48)
        reserve = shapely.box(0, 0, 120, 120).difference(self.routes.buffer(30).union(forbidden))
        self.surface.height[3, 5] += 3

        def place(cover):
            return hillside_grass_placements(self.surface, self.grid, reserve, self.canopy, 763,
                                             GrassProfile(hillside_cover=cover, mix="short"))

        full, support, strength = place(100)
        self.assertEqual(full, place(100)[0])
        self.assertEqual(place(0)[0], {})
        self.assertEqual(set(full), {"greyhaven-meadow.kit.grass-short"})
        self.assertTrue(strength.any())
        self.assertFalse(support.covers(shapely.Point(27.5, 17.5)))
        points = lambda batches: {tuple(row) for values in batches.values() for row in values}
        self.assertTrue(points(place(50)[0]) < points(full))
        grade, _, _ = woodland_grades(self.surface)
        for x, y, z, *_ in points(full):
            row, col, _, _ = self.surface.cell_position(x, z)
            self.assertGreater(self.routes.distance(shapely.Point(x, z)), 30)
            self.assertTrue(reserve.contains(shapely.Point(x, z)))
            self.assertLessEqual(grade[row, col], .68)
            self.assertGreater(strength[row, col], 0)
            self.assertAlmostEqual(y, self.surface.height_at(x, z))

    def test_woodland_grass_thins_inside_crowns_with_the_same_seed(self):
        canopy = CanopyCover([(60, 55, 24, 10, 0)])
        profile = GrassProfile(woodland_cover=100, mix="short")

        def place(cover):
            batches, _ = woodland_grass_placements(self.surface, self.grid, self.corridor, self.routes,
                                                    cover, 763, profile)
            return {tuple(row) for values in batches.values() for row in values}

        def inside(row):
            return ((row[0] - 60) / 24) ** 2 + ((row[2] - 55) / 10) ** 2 < 1

        open_woodland, shaded = place(CanopyCover()), place(canopy)
        outside = {row for row in open_woodland if not inside(row)}
        self.assertEqual(outside, {row for row in shaded if not inside(row)})
        self.assertGreater(len(open_woodland - shaded), 10)
        self.assertLessEqual(shaded, open_woodland)


class CanopyCoverTests(unittest.TestCase):
    def test_edges_fade_and_overlaps_compose(self):
        probes_x = np.array([0, 3, 5, 0, 7])
        probes_z = np.array([0, 0, 0, 2, 0])
        single = CanopyCover([(0, 0, 5, 2, 0)])
        double = CanopyCover([(0, 0, 5, 2, 0), (0, 0, 5, 2, 0)])
        # A vertical chord at x=3 in an ellipse of width 10 is 4/5 its centered length.
        expected = np.array([np.exp(-1.7), np.exp(-1.36), 1, 1, 1])
        np.testing.assert_allclose(single.exposure(probes_x, probes_z), expected)
        np.testing.assert_allclose(double.exposure(probes_x, probes_z), expected ** 2)

    def test_foliage_is_measured_through_hierarchy_and_ignores_bark(self):
        import trimesh

        scene = trimesh.Scene()
        # The foliage box is shifted +2 in local X via a parent. The oversized
        # trunk gives a different result if bark is included in the projection.
        scene.graph.update(frame_to="crown pivot", translation=[2, 4, 0])
        for name, extents, parent in (("Leaves", (4, 2, 2), "crown pivot"), ("Bark", (18, 12, 12), "world")):
            mesh = trimesh.creation.box(extents=extents)
            mesh.visual = trimesh.visual.TextureVisuals(material=trimesh.visual.material.PBRMaterial(name=name))
            scene.add_geometry(mesh, node_name=name, geom_name=name, parent_node_name=parent)
        with TemporaryDirectory() as temporary:
            root = Path(temporary)
            for name, data in trimesh.exchange.gltf.export_gltf(scene).items():
                (root / ("lod1.gltf" if name.endswith(".gltf") else name)).write_bytes(data)
            placements = np.array([[10, 42, 30, np.pi / 2, 2, 7, 3]])
            canonical = CanopyCover.from_woodland(root, [("lod1.gltf", placements)])
            distant = CanopyCover.from_woodland(root, [("lod2.gltf", placements)])
            # Local center (2, 0) first doubles in X, then positive yaw puts
            # it four metres north of the stem. The width in X is now six.
            x, z = np.array([10, 13, 10, 10, 14]), np.array([26, 26, 22, 30, 26])
            expected = [np.exp(-1.7), 1, 1, 1, 1]
            np.testing.assert_allclose(canonical.exposure(x, z), expected)
            np.testing.assert_array_equal(distant.exposure(x, z), canonical.exposure(x, z))


if __name__ == "__main__":
    unittest.main()
