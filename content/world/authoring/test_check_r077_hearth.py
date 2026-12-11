# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2", "shapely>=2.1,<3"]
# ///
"""Check hearth alignment against exported anchors."""

import unittest

from shapely import Point, box

from check_r077_furnish import _check_hearth


class HearthTest(unittest.TestCase):
    def setUp(self):
        self.item = {"node": "House", "yaw": 0, "parts": [
            {"name": "chimney-1", "path": "scenes/outpost.kit.chimney/default.gltf"},
        ]}
        self.hearth = {"name": "furniture-hearth", "yaw": 0}
        self.points = {"fire": [0, 0.4, -2.4], "flue": [0, 2.6, -2.525], "smoke": [0, 4, -3.2]}

    def anchors(self, building, name, *, child):
        return [self.points[name]]

    def check(self):
        _check_hearth(self, self.item, self.hearth, box(-0.5, -2.98, 0.5, -2.1),
                      Point(0, -1.7), box(-3, -3, 3, 3))

    def test_smoke_must_align_with_exported_flue(self):
        self.check()
        self.points["smoke"][0] += 0.3
        with self.assertRaisesRegex(ValueError, "align"):
            self.check()

    def test_smoke_cannot_be_an_unconnected_anchor_further_outside(self):
        self.points["smoke"][2] -= 2
        with self.assertRaisesRegex(ValueError, "align"):
            self.check()

    def test_hearth_must_face_into_room(self):
        self.hearth["yaw"] = 3.141592653589793
        with self.assertRaisesRegex(ValueError, "face inward"):
            self.check()


if __name__ == "__main__":
    unittest.main()
