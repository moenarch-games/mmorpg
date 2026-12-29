"""Streamside pockets stay put when an unrelated alder joins or leaves the bank."""

import unittest

import numpy as np
import shapely

from r077_shrubs import streamside_candidates


class StreamsidePocketTests(unittest.TestCase):
    def setUp(self):
        self.water = shapely.box(0, 0, 200, 10)
        self.alders = [(20.0, 18.0), (60.5, 22.0), (110.0, 16.5), (150.25, 25.0)]

    def pockets(self, alders):
        roots, centers, candidates, draws = streamside_candidates(alders, self.water, 8, np.random.default_rng(5))
        return {tuple(root): (center, members, {key: value[i] for key, value in draws.items()})
                for i, (root, center, members) in enumerate(zip(roots, centers, candidates))}

    def test_losing_one_alder_leaves_the_other_pockets_unchanged(self):
        every, fewer = self.pockets(self.alders), self.pockets(self.alders[1:])
        self.assertEqual(set(fewer), set(every) - {self.alders[0]})
        for root, (center, members, draws) in fewer.items():
            np.testing.assert_array_equal(center, every[root][0])
            np.testing.assert_array_equal(members, every[root][1])
            for key, value in draws.items():
                np.testing.assert_array_equal(value, every[root][2][key])

    def test_pocket_order_ignores_the_input_order(self):
        roots = streamside_candidates(self.alders, self.water, 8, np.random.default_rng(5))[0]
        shuffled = streamside_candidates(self.alders[::-1], self.water, 8, np.random.default_rng(5))[0]
        np.testing.assert_array_equal(roots, shuffled)

    def test_alders_beyond_reach_or_in_water_are_skipped(self):
        roots = streamside_candidates([(50, 5), (50, 60), (90, 20)], self.water, 4, np.random.default_rng(1))[0]
        np.testing.assert_array_equal(roots, [[90, 20]])


if __name__ == "__main__":
    unittest.main()
