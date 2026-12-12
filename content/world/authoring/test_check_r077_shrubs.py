"""Verify that the bank check rejects deliberately corrupted patch receipts."""

import unittest

import numpy as np
from shapely import box

from check_r077_shrubs import check_streamside_patches


class StreamsideShrubCheckTests(unittest.TestCase):
    def setUp(self):
        self.water = box(0, 0, 6, 24)
        self.alders = [{"position": [10, 4, 8]}]
        self.positions = [[10, 4, 11], [13, 4, 12]]
        self.placements = [(np.array(position), 1.0) for position in self.positions]
        self.patch = {"alder": [10, 8], "positions": self.positions}

    def test_counts_only_rendered_members_of_the_bank_patch(self):
        extra = (np.array([36, 4, 12]), 1.0)
        self.assertEqual(check_streamside_patches([self.patch], [*self.placements, extra], self.alders, self.water), 2)

    def test_rejects_moved_or_duplicated_receipt_positions(self):
        for patches in ([self.patch, self.patch],
                        [{**self.patch, "positions": [[10, 3.8, 11], self.positions[1]]}]):
            with self.assertRaisesRegex(ValueError, "exported placements"):
                check_streamside_patches(patches, self.placements, self.alders, self.water)

    def test_rejects_unknown_and_distant_alders(self):
        with self.assertRaisesRegex(ValueError, "lacks its fitted alder"):
            check_streamside_patches([{**self.patch, "alder": [11, 8]}], self.placements, self.alders, self.water)
        with self.assertRaisesRegex(ValueError, "beyond its fitted alder"):
            check_streamside_patches([{**self.patch, "alder": [10, 30]}], self.placements,
                                    [{"position": [10, 4, 30]}], self.water)

    def test_rejects_a_crown_crossing_the_waterline_and_a_remote_patch(self):
        for x in (6.6, 24):
            position = [x, 4, 11]
            alder = [{"position": [x + 2, 4, 8]}]
            patch = {"alder": [x + 2, 8], "positions": [position]}
            with self.assertRaisesRegex(ValueError, "leaves the dry bank"):
                check_streamside_patches([patch], [(np.array(position), 1.0)], alder, self.water)


if __name__ == "__main__":
    unittest.main()
