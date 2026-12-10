"""Check production tree placements, terrain anchors and route exclusions."""

import unittest
from pathlib import PurePosixPath

import numpy as np

from r077_scene import scatter_woodland, woodland_metadata
from r077_surface import Surface


class TreePlacements:
    def __init__(self):
        self.batches = []

    def model_instances(self, path, name, placements):
        self.batches.append((PurePosixPath(path), name, placements.tolist()))


class WoodlandTests(unittest.TestCase):
    def test_existing_tree_lods_are_grounded_and_respect_clearings(self):
        axis = np.arange(5., 200., 10.)
        x, z = np.meshgrid(axis, axis)
        height = 300 + 0.02 * x - 0.015 * z
        water = (x <= 20) & (z > 130)
        road = (z > 44) & (z < 54)
        cover = np.where(water, 5, np.where(x < 50, 4, np.where(x > 160, 3, 1)))
        grid = {"x": axis, "z": axis, "cell": 10., "height": height, "slope": np.ones_like(x),
                "water": water, "road": road, "mask": np.ones(x.shape, dtype=bool),
                "rings": [[[0, 0], [200, 0], [200, 200], [0, 200]]]}
        track = [(95, z) for z in range(200)]
        workings = [{"x": 141, "z": 111, "radius": 19}]
        clearing = [(42, 91, 13)]
        surface = Surface(grid, cover)
        first, replay = TreePlacements(), TreePlacements()
        for scene in (first, replay):
            counts = scatter_woodland(scene, surface, grid, workings, track, np.random.default_rng(70), clearing)
            self.assertEqual(sum(counts.values()), sum(len(batch) for _, _, batch in scene.batches))
        self.assertEqual(first.batches, replay.batches)
        metadata = woodland_metadata(counts)
        self.assertEqual(metadata['treeInstances'], sum(metadata['treesByType'].values()))
        self.assertEqual(metadata['understoryInstances'], sum(metadata['understoryByType'].values()))
        self.assertTrue(all(not name.startswith('Understory ') for name in metadata['treesByType']))
        self.assertTrue(all(name.startswith('Understory ') for name in metadata['understoryByType']))
        self.assertGreater(metadata['understoryInstances'], 0)
        self.assertEqual({path.stem for path, _, _ in first.batches if "greyhaven.nature" in path.parts},
                         {"lod1", "cards"})
        self.assertTrue({'greyhaven.nature.tree.broadleaf', 'greyhaven.nature.tree.conifer'}.issubset(
            {path.parent.name for path, _, _ in first.batches}))
        canopy_only = TreePlacements()
        scatter_woodland(canopy_only, surface, grid, workings, track, np.random.default_rng(70), clearing, understory=False)
        self.assertEqual([b for b in first.batches if not b[1].startswith('Understory')], canopy_only.batches)
        self.assertIn("Coppice broadleaf", counts)
        self.assertIn("Wet woodland broadleaf", counts)
        for path, _, batch in first.batches:
            x, y, z, _, size, _, _ = np.asarray(batch).T
            np.testing.assert_allclose(y, surface.height_at(x, z))
            r, c, _, _ = surface.cell_position(x, z)
            self.assertFalse(water[r, c].any() or road[r, c].any())
            is_fern = 'fern-' in path.parent.name
            is_old = 'ancient-' in path.parent.name
            footprint = 1 if is_fern else (12.5 * size if is_old else 4.7 * size)
            route = 6 if is_fern else 3.19 + footprint
            self.assertTrue(np.all(np.abs(x - 95) >= route))
            self.assertTrue(np.all(np.hypot(x - 141, z - 111) >= 19 + footprint))
            self.assertTrue(np.all(np.hypot(x - 42, z - 91) >= 13 + footprint))
            if path.stem == "lod1" and not is_fern:
                self.assertTrue(np.all(np.abs(x - 95) <= 22))
