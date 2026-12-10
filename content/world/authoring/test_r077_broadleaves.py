"""Verify walking-route broadleaf selection and safe fallback fits."""

import unittest

import numpy as np

from r077_broadleaves import GROWN_VARIANTS, HABITATS, plan_broadleaves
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
