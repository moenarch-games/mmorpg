"""Focused checks of the review layout on a small, deliberately split hillside."""

import unittest
from collections import defaultdict

import numpy as np

import r077_landscape as landscape


class LandscapeTests(unittest.TestCase):
    def test_sites_and_haul_tracks_preserve_dry_ground_and_connect(self):
        x = z = np.arange(0.0, 770.0, 10.0)
        yy, xx = np.meshgrid(z, x, indexing="ij")
        mask = (xx >= 20) & (xx <= 740) & (yy >= 20) & (yy <= 740)
        water = (xx >= 370) & (xx <= 390) & (yy <= 540)
        height = 300 + 16 * np.cos(xx / 108) + 22 * np.cos(yy / 135)
        dz, dx = np.gradient(height, 10)
        slope = np.rad2deg(np.arctan(np.hypot(dx, dz)))
        road = (yy == 710) & (xx >= 40) & (xx <= 710)
        grid = {"x": x, "z": z, "cell": 10.0, "mask": mask, "height": height,
                "slope": slope, "water": water, "road": road, "rain": np.full(mask.shape, 0.6),
                "flow": np.where(water, 0.7, 0.005), "connection": (xx == 740) & mask}
        layout = landscape.generate(grid, 77)
        repeat = landscape.generate(grid, 77)
        cover = layout["cover"]
        np.testing.assert_array_equal(cover, repeat.pop("cover"))
        self.assertEqual({key: value for key, value in layout.items() if key != "cover"}, repeat)
        self.assertEqual({site["kind"] for site in layout["sites"]}, {"quarry", "charcoal"})
        self.assertTrue((cover[~mask] == landscape.OUTSIDE).all())
        self.assertTrue((cover[water & mask] == landscape.WATER).all())
        self.assertFalse(np.isin(cover[road], [landscape.ROCK, landscape.COPPICE]).any())
        self.assertIn(landscape.COPPICE, cover)

        graph = defaultdict(set)
        for path in layout["lanes"]:
            for a, b in zip(path, path[1:]):
                a, b = tuple(a), tuple(b)
                graph[a].add(b)
                graph[b].add(a)
                for x0, z0 in (a, b, (a[0], b[1]), (b[0], a[1])):
                    r, c = int(z0 / 10), int(x0 / 10)
                    self.assertTrue(mask[r, c])
                    self.assertFalse(water[r, c])
                self.assertLessEqual(max(abs(a[0] - b[0]), abs(a[1] - b[1])), 10)
        gateway, = layout["connections"]
        self.assertEqual(gateway["kind"], "atlas-road")
        anchor = gateway["x"], gateway["z"]
        self.assertTrue(road[int(anchor[1] / 10), int(anchor[0] / 10)])
        visited, pending = {anchor}, [anchor]
        while pending:
            unseen = graph[pending.pop()] - visited
            pending.extend(unseen)
            visited.update(unseen)
        for site in layout["sites"]:
            self.assertIn((site["x"], site["z"]), visited)
            footprint = np.hypot(xx - site["x"], yy - site["z"]) <= site["radius"]
            self.assertTrue(np.all(mask[footprint] & ~water[footprint] & ~road[footprint]))
            if site["kind"] == "charcoal":
                self.assertLess(float(np.max(slope[footprint])), 11)


if __name__ == "__main__":
    unittest.main()
