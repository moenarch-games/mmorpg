"""Verify walking-route broadleaf selection and safe fallback fits."""

import unittest

import numpy as np

from r077_broadleaves import GROWN_VARIANTS, HABITATS, plan_broadleaves, plan_grown_woodland
from r077_surface import Surface


class BroadleafPlanTests(unittest.TestCase):
    def setUp(self):
        x = np.arange(5., 105., 10.)
        z = np.arange(5., 35., 10.)
        shape = (len(z), len(x))
        zeros = np.zeros(shape)
        grid = {"x": x, "z": z, "cell": 10., "height": zeros.copy(),
                "mask": np.ones(shape, dtype=bool), "water": zeros.astype(bool),
                "road": zeros.astype(bool), "slope": zeros.copy(),
                "rain": np.broadcast_to(np.linspace(0.1, 0.9, len(x)), shape)}
        grid["slope"][:, 8] = 21
        self.surface = Surface(grid, np.ones(shape, dtype=int))
        self.grid = grid
        self.lanes = [(i, 0) for i in range(101)]
        self.specimens = {variant: {"crownRadius": i + 4.0}
                          for i, variant in enumerate(GROWN_VARIANTS)}

    def plan(self, stems, budget, crown_fit=None):
        rows = np.array([(x, 0, z, 0, 1, 1.4, 1) for x, z in stems])
        before = rows.copy()
        if crown_fit is None:
            crown_fit = lambda rows, radii: np.ones(len(rows), dtype=bool)
        plan = plan_broadleaves(self.surface, self.grid, rows, self.lanes, self.specimens, budget, crown_fit)
        np.testing.assert_array_equal(rows, before)
        return plan

    def test_selects_an_alternate_only_when_both_clearances_hold(self):
        def fit(rows, radii):
            return (rows[:, 0] == 72) & (radii == 5)

        chosen = self.plan([(72, 10), (6, 10), (72, 7), (72, 23)], 6, fit)
        self.assertEqual(chosen, {(72, 10): {"variant": "oak-2", "routeDistance": 10.0,
                                             "habitat": HABITATS[1]}})

    def test_spreads_sectors_and_respects_spacing_with_replayable_prefix(self):
        stems = [(5, 14), (9, 14), (20, 15), (30, 14), (33, 14),
                 (42, 16), (70, 14), (81, 15), (98, 14)]
        all_choices = self.plan(stems, 20)
        prefix = self.plan(stems, 4)
        self.assertEqual(list(prefix.items()), list(all_choices.items())[:4])
        self.assertEqual(list(prefix.items()), list(self.plan(stems[::-1], 4).items()))
        self.assertEqual(list(prefix), [(5, 14), (33, 14), (70, 14), (98, 14)])
        self.assertIn((42, 16), all_choices)
        self.assertNotIn((30, 14), all_choices)
        self.assertNotIn((9, 14), all_choices)
        self.assertTrue(all_choices[(5, 14)]["variant"].startswith("oak"))
        self.assertTrue(all_choices[(81, 15)]["variant"].startswith("oak"))
        self.assertTrue(all_choices[(70, 14)]["variant"].startswith("beech"))

    def test_no_candidates_or_matching_route(self):
        self.assertEqual(self.plan([], 10), {})
        self.assertEqual(self.plan([(4, 14)], 0), {})
        self.assertEqual(self.plan([(4, 23)], 10), {})
        self.assertEqual(self.plan([(4, 14)], 10, lambda rows, radii: np.zeros(len(rows), dtype=bool)), {})
        self.assertIn((4, 22), self.plan([(4, 22)], 10))

    def test_woodland_uses_habitat_and_route_reach_without_moving_stems(self):
        stems = [(12, 12), (74, 12), (85, 23), (22, 105), (44, 5), (52, 23)]
        rows = np.array([(x, 0, z, .2, 1, 1.4, 1) for x, z in stems])
        before = rows.copy()

        def fit(placements, radii):
            return (placements[:, 0] != 52) & ((placements[:, 0] != 85) | (radii == 4))

        def plan(order, cover):
            return plan_grown_woodland(self.surface, self.grid, order, self.lanes,
                                       self.specimens, cover, fit)

        full = plan(rows, 100)
        self.assertTrue(full[(12, 12)][0].startswith("oak"))
        self.assertTrue(full[(74, 12)][0].startswith("beech"))
        self.assertEqual(full[(85, 23)], ("oak", "lod1"))
        self.assertEqual(full[(22, 105)][1], "lod2")
        self.assertNotIn((44, 5), full)
        self.assertNotIn((52, 23), full)
        self.assertEqual(full, plan(rows[::-1], 100))
        self.assertLess(plan(rows, 25).items(), full.items())
        self.assertEqual(plan(rows, 0), {})
        np.testing.assert_array_equal(rows, before)

    def test_woodland_has_no_near_lod_without_routes(self):
        rows = np.array([(5, 0, 7, 0, 1, 1, 1)])
        chosen = plan_grown_woodland(self.surface, self.grid, rows, [], self.specimens, 100,
                                     lambda rows, radii: np.ones(len(rows), dtype=bool))
        self.assertEqual(chosen[(5, 7)][1], "lod2")
