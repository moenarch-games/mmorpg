import unittest

import numpy as np
import shapely

from r077_canopy_cover import CanopyCover
from r077_ground_ecology import GroundEcology
from r077_landscape import ROCK, WET_WOODLAND, WOODLAND
from r077_surface import Surface, add_ground_overlay
from test_r077_surface import MeshReader


class GroundEcologyTests(unittest.TestCase):
    def field(self, grade=0, cover=WOODLAND):
        axes = np.arange(-8, 9) * 5.
        x, z = np.meshgrid(axes, axes)
        grid = {"x": axes, "z": axes, "cell": 5., "height": grade * x,
                "mask": np.ones_like(x, dtype=bool), "rain": np.full_like(x, 0.6)}
        return Surface(grid, np.full_like(x, cover, dtype=np.uint8)), grid

    def test_sun_and_shade_respond_to_the_same_crown_used_for_grass(self):
        surface, grid = self.field()
        samples = np.array([[0, 0, 0], [1, 0, 0], [10, 0, 0]])
        sun = GroundEcology(surface, grid, CanopyCover(), [], seed=17, strength=1.)
        shade = GroundEcology(surface, grid, CanopyCover([(0, 0, 4, 3, 0)]), [], seed=17, strength=1.)
        open_tint, open_grass = sun.at_vertices(surface, samples)
        shade_tint, shade_grass = shade.at_vertices(surface, samples)
        self.assertTrue(np.all(shade_grass[:2] < open_grass[:2]))
        self.assertTrue(np.all(shade_tint[:2] < open_tint[:2]))
        self.assertEqual(open_grass[2], shade_grass[2])
        np.testing.assert_array_equal(open_tint[2], shade_tint[2])
        np.testing.assert_array_equal(shade.at_vertices(surface, samples[::-1])[1], shade_grass[::-1])

    def test_wet_and_steep_terrain_favours_litter_and_quarry_keeps_its_material(self):
        point = np.zeros((1, 3))

        def at_origin(grade, cover):
            surface, grid = self.field(grade, cover)
            ecology = GroundEcology(surface, grid, CanopyCover(), [], seed=17, strength=1.)
            return ecology.at_vertices(surface, point)

        _, flat = at_origin(0, WOODLAND)
        _, wet = at_origin(0, WET_WOODLAND)
        _, steep = at_origin(0.7, WOODLAND)
        rock_tint, rock = at_origin(0, ROCK)
        self.assertGreater(flat[0], wet[0])
        self.assertEqual(0, steep[0])
        self.assertEqual(0, rock[0])
        np.testing.assert_array_equal(rock_tint[0], [1, 1, 1])

    def test_route_setback_and_interior_triangle_exclusion(self):
        surface, grid = self.field()
        reserve = shapely.box(-10, -1, 10, 1)
        ecology = GroundEcology(surface, grid, CanopyCover(), [reserve], seed=17, strength=1.)
        samples = np.array([[0, 0, 0], [0, 0, 1.01], [0, 0, 5.]])
        _, grass = ecology.at_vertices(surface, samples)
        self.assertEqual(0, grass[0])
        self.assertLess(grass[1], 0.001)
        self.assertGreater(grass[2], 0.1)

        # All three vertices of the first triangle miss the track, but its
        # interior crosses it. Fully painted vertex data cannot leak through.
        vertices = np.array([[-2., 0, -2], [2, 0, -2], [2, 0, 2],
                             [-2., 0, 4], [2, 0, 4], [2, 0, 6]])
        faces = np.array([[0, 1, 2], [3, 4, 5]])
        reader = MeshReader()
        add_ground_overlay(reader, "grass", "grass", vertices, faces, np.ones_like(vertices),
                           np.ones_like(vertices), np.ones(len(vertices)), exclusions=reserve)
        emitted = shapely.polygons(reader.parts["grass"][:, :, [0, 2]])
        self.assertEqual(len(emitted), 1)
        self.assertTrue(shapely.disjoint(reserve, emitted).all())
