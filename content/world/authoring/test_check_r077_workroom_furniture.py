# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2", "shapely>=2.1,<3"]
# ///
"""Exercise workroom stations using independently placed mesh triangles."""

from math import pi
import unittest

import numpy as np
from shapely import Polygon

from check_r077_furnish import check_workroom_furniture
from r077_settlement_props import settlement_prop_model


class WorkroomFurnitureTest(unittest.TestCase):
    def setUp(self):
        # The house faces +X. The side workroom extends along world -Z.
        self.item = {
            "node": "Test House", "position": [100, 8, 200], "yaw": pi / 2,
            "floor": {"elevation": 8.02, "wallInset": 0.32},
            "workroom": {
                "side": "right", "passage": [100, 8, 197],
                "footprint": [(97, 197), (103, 197), (103, 193), (97, 193)],
            },
            "parts": [
                {"name": "furniture-loom", "path": settlement_prop_model("loom", "rebuilt"),
                 "position": [5, 0.02, -1.5], "yaw": 0, "access": [5, -0.82]},
                {"name": "furniture-spinning-wheel", "path": settlement_prop_model("spinning-wheel", "rebuilt"),
                 "position": [5, 0.02, 1.5], "yaw": -pi / 2, "access": [4.37, 1.5]},
            ],
        }
        self.board = Polygon([(97.32, 199), (102.68, 199), (102.68, 193.32), (97.32, 193.32)])
        self.meshes = {
            "furniture-loom": self.box((98.208, 8.02, 194.080), (98.767, 10.099, 195.920)),
            "furniture-spinning-wheel": self.box((101.047, 8.02, 194.834), (102, 9.120, 195.220)),
        }

    @staticmethod
    def box(low, high):
        x, y, z = low
        X, Y, Z = high
        vertices = np.array([(x, y, z), (X, y, z), (X, y, Z), (x, y, Z),
                             (x, Y, z), (X, Y, z), (X, Y, Z), (x, Y, Z)])
        return vertices[[[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7],
                         [0, 5, 1], [0, 4, 5], [2, 7, 3], [2, 6, 7],
                         [0, 3, 7], [0, 7, 4], [1, 5, 6], [1, 6, 2]]]

    def triangle_parts(self, name, *, child):
        self.assertEqual(name, self.item["node"])
        yield self.meshes[child.removeprefix(f"{name} / ")]

    def check(self):
        return check_workroom_furniture(self, self.item, self.board)

    def test_returns_use_targets_for_the_rotated_machines(self):
        targets = self.check()
        np.testing.assert_allclose([(p.x, p.y) for p in targets], [(99.18, 195), (101.5, 195.63)])

    def test_rejects_lifted_baked_geometry_even_with_unchanged_placement(self):
        self.meshes["furniture-loom"] += [0, 0.08, 0]
        with self.assertRaisesRegex(ValueError, "board contact"):
            self.check()

    def test_rejects_baked_shrinkage_even_with_unit_scale_in_receipt(self):
        wheel = self.meshes["furniture-spinning-wheel"]
        wheel[:, :, 1] = 8.02 + (wheel[:, :, 1] - 8.02) * 0.8
        with self.assertRaisesRegex(ValueError, "true-scale"):
            self.check()

    def test_rejects_a_use_target_behind_the_machine(self):
        self.item["parts"][1]["access"] = [5.6, 1.5]
        with self.assertRaisesRegex(ValueError, "in front"):
            self.check()

    def test_rejects_a_station_on_the_connected_domestic_boards(self):
        loom = self.item["parts"][0]
        loom["position"][0] = 2.5
        self.meshes["furniture-loom"] += [0, 0, 2.5]
        with self.assertRaisesRegex(ValueError, "outside the workroom floor"):
            self.check()

    def test_rejects_intersecting_workroom_stations(self):
        loom = self.item["parts"][0]
        loom["position"][2] = 1.5
        loom["access"][1] = 2.18
        self.meshes["furniture-loom"] += [3, 0, 0]
        with self.assertRaisesRegex(ValueError, "crowds another workroom station"):
            self.check()

    def test_rejects_an_overlap_with_a_domestic_piece(self):
        self.item["parts"].append({"name": "furniture-chair"})
        self.meshes["furniture-chair"] = self.box((98.5, 8.02, 195), (99, 9.02, 195.5))
        with self.assertRaisesRegex(ValueError, "overlaps domestic furniture"):
            self.check()

    def test_rejects_a_station_in_the_internal_door_passage(self):
        loom = self.item["parts"][0]
        loom["position"][2] = 0
        loom["position"][0] = 4.3
        self.meshes["furniture-loom"] += [1.5, 0, 0.7]
        with self.assertRaisesRegex(ValueError, "door passage"):
            self.check()


if __name__ == "__main__":
    unittest.main()
