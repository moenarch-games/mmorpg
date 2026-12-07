#!/usr/bin/env python3
"""Unit tests of the runtime budget decision (#1686): `python3 -m unittest scripts/test_runtime_budget.py`."""
from __future__ import annotations

import sys
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import runtime_budget  # noqa: E402

BUDGETS = {
    "warnRatio": 1.15,
    "sections": {
        "native": {
            "warnRatio": 1.25,
            "scenarios": {
                "tick-64": [{"metric": "tick_ms.p95", "max": 6}],
                "frames": [{"metric": "fps", "min": 30}],
            },
        }
    },
}


def measured(tick: float, fps: float = 40) -> dict:
    return {"tick-64": {"tick_ms.p95": tick}, "frames": {"fps": fps}}


def check(change: dict, main_here: dict | None = None, baseline: dict | None = None) -> dict:
    with mock.patch.object(runtime_budget, "annotate"), mock.patch("sys.stderr"):
        document = {"schema": runtime_budget.VALUES_SCHEMA, "values": baseline} if baseline else None
        return runtime_budget.check(BUDGETS, "native", None, document, same_runner=main_here, measured=change)


class BreachLevel(unittest.TestCase):
    CEILING = {"metric": "tick_ms.p95", "max": 6}
    FLOOR = {"metric": "fps", "min": 30}

    def test_breach_shared_with_main_warns(self):
        self.assertEqual(runtime_budget.breach_level(self.CEILING, 6.03, 5.9, 1.25), "warning")
        self.assertEqual(runtime_budget.breach_level(self.CEILING, 6.5, 6.2, 1.25), "warning")
        self.assertEqual(runtime_budget.breach_level(self.FLOOR, 29, 31, 1.25), "warning")

    def test_breach_caused_by_the_change_fails(self):
        self.assertEqual(runtime_budget.breach_level(self.CEILING, 6.1, 4.0, 1.25), "error")
        self.assertEqual(runtime_budget.breach_level(self.CEILING, 9.0, 6.5, 1.25), "error")
        self.assertEqual(runtime_budget.breach_level(self.FLOOR, 20, 40, 1.25), "error")

    def test_breach_without_main_on_this_runner_fails(self):
        self.assertEqual(runtime_budget.breach_level(self.CEILING, 6.03, None, 1.25), "error")
        self.assertEqual(runtime_budget.breach_level(self.CEILING, 6.03, 0, 1.25), "error")


class Check(unittest.TestCase):
    def test_breach_shared_with_main_is_a_warning(self):
        result = check(measured(6.03), main_here=measured(5.9))
        self.assertEqual(result["errors"], [])
        self.assertEqual(len(result["warnings"]), 1)
        self.assertIn("a slower runner, not this change", result["warnings"][0])

    def test_breach_caused_by_the_change_is_an_error(self):
        result = check(measured(6.1), main_here=measured(4.0))
        self.assertEqual(len(result["errors"]), 1)
        self.assertIn("this change is slower", result["errors"][0])

    def test_floor_breach_follows_the_same_rule(self):
        self.assertEqual(check(measured(3, fps=29), main_here=measured(3, fps=31))["errors"], [])
        self.assertEqual(len(check(measured(3, fps=20), main_here=measured(3, fps=40))["errors"]), 1)

    def test_breach_without_a_same_runner_measurement_is_an_error(self):
        result = check(measured(6.03))
        self.assertEqual(result["errors"], ["native tick-64 tick_ms.p95 = 6.03, above its ceiling 6"])
        result = check(measured(6.03), main_here={"tick-64": {}, "frames": {"fps": 40}})
        self.assertIn("main not measured on this runner", result["errors"][0])

    def test_no_breach_is_unchanged(self):
        for main_here in (None, measured(2.0)):
            self.assertEqual(check(measured(4.0), main_here=main_here), {"values": measured(4.0), "errors": [], "warnings": []})

    def test_regression_without_breach_still_only_warns(self):
        result = check(measured(5.5), main_here=measured(2.0), baseline=measured(4.0))
        self.assertEqual(result["errors"], [])
        self.assertEqual(result["warnings"], ["native tick-64 tick_ms.p95 = 5.5, 1.38x main's 4 (warns beyond 1.25x)"])

    def test_missing_measurement_is_an_error(self):
        result = check({"tick-64": {"tick_ms.p95": None}, "frames": {"fps": 40}})
        self.assertEqual(result["errors"], ["native tick-64 tick_ms.p95: not measured"])


class MedianValues(unittest.TestCase):
    def test_median_per_metric_ignores_missing(self):
        samples = [measured(6.03, 40), measured(5.8, 30), {"tick-64": {"tick_ms.p95": 5.9}, "frames": {"fps": None}}]
        self.assertEqual(runtime_budget.median_values(samples), measured(5.9, 35))


if __name__ == "__main__":
    unittest.main()
