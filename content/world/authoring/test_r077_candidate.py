"""Corrupt an analytical dry route to exercise the exported-layout verifier."""

import unittest
from copy import deepcopy
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

import numpy as np

import atlas
from r077_candidate import check_junctions, check_layout


class CandidateChecks(unittest.TestCase):
    def setUp(self):
        coords = np.arange(7, dtype=float) * 10
        inside = np.ones((7, 7), bool)
        road = np.zeros_like(inside)
        road[3, 0] = True
        self.grid = {"mask": inside, "water": np.zeros_like(inside), "road": road,
                     "route_ids": ["trade"], "height": np.zeros(inside.shape),
                     "x": coords, "z": coords, "cell": 10}
        self.layout = {"cover": inside.astype(int), "connections": [{"kind": "atlas-road", "x": 0, "z": 30}],
                       "sites": [{"kind": "quarry", "x": 20, "z": 30, "radius": 4},
                                 {"kind": "charcoal", "x": 50, "z": 30, "radius": 4}],
                       "lanes": [[[x, 30] for x in range(0, 51, 10)]]}

    def test_flat_connected_lane(self):
        self.assertEqual(check_layout(self.grid, self.layout)["uniqueTrackMetres"], 50)

    def test_missing_last_branch(self):
        layout = deepcopy(self.layout)
        layout["lanes"][0].pop()
        with self.assertRaisesRegex(ValueError, "Disconnected working"):
            check_layout(self.grid, layout)

    def test_steep_graded_track(self):
        self.grid["height"][3, 4] = 4
        with self.assertRaisesRegex(ValueError, "grade"):
            check_layout(self.grid, self.layout)

    def test_flooded_track(self):
        self.grid["water"][3, 4] = True
        self.layout["cover"][3, 4] = 5
        with self.assertRaisesRegex(ValueError, "enters atlas water"):
            check_layout(self.grid, self.layout)


class AtlasSourceChecks(unittest.TestCase):
    def test_workflow_editor_files_are_independent_of_atlas_geography(self):
        with TemporaryDirectory() as temporary:
            world = Path(temporary)
            with patch.object(atlas, "WORLD", world), patch.object(atlas, "EXPORT", world / "export"):
                source = world / "atlas.json"
                source.write_text('{"seed": 1}')
                original = atlas.source_digest()
                recipes = world / "authoring"
                recipes.mkdir()
                (recipes / "r077.workflow.json").write_text('{"terrainAmplitude": 2}')
                self.assertEqual(original, atlas.source_digest())
                source.write_text('{"seed": 2}')
                self.assertNotEqual(original, atlas.source_digest())


class JunctionChecks(unittest.TestCase):
    def test_accidental_crossing_before_declared_join(self):
        first = [[0, 0], [10, 0], [20, 0]]
        routed = [first, [[2, 4], [10, 0]]]
        with self.assertRaisesRegex(ValueError, "changed their junctions"):
            check_junctions(routed, [first, [[2, 4], [6, -1], [10, 0]]])
