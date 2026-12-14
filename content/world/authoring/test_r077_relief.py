"""The nested physical terrain must preserve contacts and change the surrounding hills."""

import unittest

import numpy as np

from r077_relief import refine_relief, verify_relief
from r077_surface import Surface


class ReliefTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        x = z = np.arange(0.0, 410.0, 10.0)
        zz, xx = np.meshgrid(z, x, indexing="ij")
        mask = (15 < xx) & (xx < 385) & (15 < zz) & (zz < 385)
        water = abs(xx - 80) <= 5
        height = 300 + 18 * np.sin(xx / 58) + 10 * np.cos((zz + 0.3 * xx) / 39)
        clear = np.zeros_like(mask)
        cls.coarse = {"x": x, "z": z, "cell": 10.0, "height": height, "mask": mask,
                      "water": water, "road": clear, "connection": clear, "gateways": {},
                      "flow": np.where(water, 0.5, 0.004), "rain": np.ones_like(height),
                      "rings": [[[15, 15], [385, 15], [385, 385], [15, 385]]]}
        track = [[x0, 200 + np.sin(x0 / 22) * 2.3] for x0 in np.arange(110.3, 309.5, 0.89)]
        street = [[260, 302, 220], [260, 300, 240]]
        town = {"buildings": [], "square": {"x": 258, "z": 225, "radius": 8}, "streets": [street]}
        cave = {"path": [], "summitPath": []}
        cls.land = {"lanes": [track], "sites": [], "district": {"town": town, "cave": cave},
                    "cover": np.where(mask, np.where(water, 5, 1), 0)}
        cls.fine, cls.cover = refine_relief(cls.coarse, cls.land, 77)

    def test_refined_hills_continue_against_exact_routes_banks_and_borders(self):
        evidence = verify_relief(self.coarse, self.fine, self.land)
        replay, cover = refine_relief(self.coarse, self.land, 77)
        np.testing.assert_array_equal(replay["height"], self.fine["height"])
        np.testing.assert_array_equal(cover, self.cover)
        self.assertEqual(self.fine["cell"], 5)
        self.assertEqual(evidence["protectedWalkMaxDeltaMetres"], 0)
        self.assertGreater(evidence["changedDryAreaM2"], 20_000)
        self.assertLess(evidence["heightDeltaMetres"][0], -2)
        self.assertGreater(evidence["heightDeltaMetres"][1], 2)

    def test_amplitude_only_scales_displacement_from_the_nested_original(self):
        flat, flat_cover = refine_relief(self.coarse, self.land, 77, amplitude=0)
        half, half_cover = refine_relief(self.coarse, self.land, 77, amplitude=0.5)
        np.testing.assert_array_equal(flat_cover, self.cover)
        np.testing.assert_array_equal(half_cover, self.cover)
        self.assertEqual(flat["cell"], self.fine["cell"])
        before, zero = Surface(self.coarse, None), Surface(flat, None)
        x = np.arange(30.397, 371.50, 5.3)
        z = np.arange(29.113, 366.70, 5.1)
        xx, zz = np.meshgrid(x, z)
        np.testing.assert_allclose(zero.height_at(xx, zz), before.height_at(xx, zz), rtol=0, atol=1e-10)
        for field in ("height", "height_corners"):
            expected = (self.fine[field] + flat[field]) / 2
            np.testing.assert_allclose(half[field], expected, rtol=0, atol=1e-10)
        self.assertEqual(verify_relief(self.coarse, flat, self.land)["changedDryAreaM2"], 0)

    def test_invalid_fine_corner_in_a_walk_or_water_lock_is_rejected(self):
        fine = self.fine.copy()
        original = self.fine["height_corners"]
        candidate = original.copy()
        fine["height_corners"] = candidate
        # Cuts across the actual path between fine centres despite an untouched height array.
        candidate[41, 46] += 0.8
        with self.assertRaisesRegex(ValueError, "protected walking surface"):
            verify_relief(self.coarse, fine, self.land)
        candidate[:, :] = original
        candidate[50, 17] -= 0.65
        with self.assertRaisesRegex(ValueError, "water, border or halo"):
            verify_relief(self.coarse, fine, self.land)


if __name__ == "__main__":
    unittest.main()
