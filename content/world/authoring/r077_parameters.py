"""Controls shared by the r077 CLI and authoring layers."""

import argparse

DEFAULT_RELIEF_AMPLITUDE = 1.0
MAX_RELIEF_AMPLITUDE = 2.0
DEFAULT_MEADOW_BUDGET = 3200


def relief_amplitude(argument):
    value = float(argument)
    if not 0 <= value <= MAX_RELIEF_AMPLITUDE:
        raise argparse.ArgumentTypeError(f"must be a finite number from 0 to {MAX_RELIEF_AMPLITUDE:g}")
    return value


def meadow_budget(argument):
    value = int(argument)
    if not 0 <= value <= DEFAULT_MEADOW_BUDGET:
        raise argparse.ArgumentTypeError(f"must be an integer from 0 to {DEFAULT_MEADOW_BUDGET}")
    return value
