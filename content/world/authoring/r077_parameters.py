"""Controls shared by the r077 CLI and authoring layers."""

import argparse

DEFAULT_RELIEF_AMPLITUDE = 1.0
MAX_RELIEF_AMPLITUDE = 2.0
DEFAULT_MEADOW_BUDGET = 3200
GARDEN_BED_COUNTS = (2, 4, 6)


def relief_amplitude(argument):
    value = float(argument)
    if not 0 <= value <= MAX_RELIEF_AMPLITUDE:
        raise argparse.ArgumentTypeError(f"must be a finite number from 0 to {MAX_RELIEF_AMPLITUDE:g}")
    return value


def _integer_in_range(argument, maximum):
    value = int(argument)
    if not 0 <= value <= maximum:
        raise argparse.ArgumentTypeError(f"must be an integer from 0 to {maximum}")
    return value


def meadow_budget(argument):
    return _integer_in_range(argument, DEFAULT_MEADOW_BUDGET)


def hamlet_size(argument):
    return _integer_in_range(argument, 3)


def woodland_density(argument):
    return _integer_in_range(argument, 150)


def shrub_budget(argument):
    return _integer_in_range(argument, 400)


def percentage(argument):
    return _integer_in_range(argument, 100)


def kitchen_garden_beds(value):
    if type(value) is not int or value not in GARDEN_BED_COUNTS:
        raise ValueError("Choose 2, 4 or 6 kitchen garden beds")
    return value
