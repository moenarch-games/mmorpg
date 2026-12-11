"""Controls shared by the r077 CLI and authoring layers."""

import argparse

DEFAULT_RELIEF_AMPLITUDE = 1.0
MAX_RELIEF_AMPLITUDE = 2.0
MAX_QUARRY_CUT_DEPTH = 6.0
MAX_WATER_BED_DEPTH = 3.0
MAX_SHORELINE_TRIM_METRES = 10.0
DEFAULT_MEADOW_BUDGET = 3200
GARDEN_BED_COUNTS = (2, 4, 6)
DEFAULT_CROP_SEED = 1402
HAYSTACK_COUNTS = range(1, 6)
DEFAULT_HAYSTACKS = 3
DEFAULT_MEADOW_SIZE = 1.0
DEFAULT_MOWN_PERCENT = 40
MAX_CONIFER_DETAIL = 64
MAX_BROADLEAF_DETAIL = 192
MAX_OLD_GROWTH_DETAIL_REACH = 1000
MAX_FOREST_FLOOR = 2400
MAX_WOODLAND_GRASS_SOURCES = 12000
MAX_HILLSIDE_GRASS_SOURCES = 12000
MAX_WOODLAND_GRASS_GRADE = 0.68
WOODLAND_GRASS_REACH = 30.0
MAX_HAMLET_FOOTING = 1.50
LONGHOUSE_LENGTHS = {"8m": 8, "10m": 10, "12m": 12}
DEFAULT_LONGHOUSE_LENGTH = "10m"


def longhouse_metres(value):
    if not isinstance(value, str) or value not in LONGHOUSE_LENGTHS:
        raise ValueError("Choose a longhouse length of 8, 10 or 12 metres")
    return LONGHOUSE_LENGTHS[value]


def relief_amplitude(argument):
    value = float(argument)
    if not 0 <= value <= MAX_RELIEF_AMPLITUDE:
        raise argparse.ArgumentTypeError(f"must be a finite number from 0 to {MAX_RELIEF_AMPLITUDE:g}")
    return value


def quarry_cut_depth(argument):
    value = float(argument)
    if not 0 <= value <= MAX_QUARRY_CUT_DEPTH:
        raise argparse.ArgumentTypeError(f"Quarry cut depth must be a finite number from 0 to {MAX_QUARRY_CUT_DEPTH:g}")
    return value


def water_bed_depth(argument):
    value = float(argument)
    if not 0 <= value <= MAX_WATER_BED_DEPTH:
        raise argparse.ArgumentTypeError(f"Water bed depth must be a finite number from 0 to {MAX_WATER_BED_DEPTH:g}")
    return value


def shoreline_trim(argument):
    value = float(argument)
    if not 0 <= value <= MAX_SHORELINE_TRIM_METRES:
        raise argparse.ArgumentTypeError(
            f"Shoreline trim must be a finite number from 0 to {MAX_SHORELINE_TRIM_METRES:g}"
        )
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


def settlement_tree_budget(argument):
    return _integer_in_range(argument, 16)


def conifer_detail_budget(argument):
    return _integer_in_range(argument, MAX_CONIFER_DETAIL)


def broadleaf_detail_budget(argument):
    return _integer_in_range(argument, MAX_BROADLEAF_DETAIL)


def old_growth_detail_reach(argument):
    return _integer_in_range(argument, MAX_OLD_GROWTH_DETAIL_REACH)


def forest_floor_budget(argument):
    return _integer_in_range(argument, MAX_FOREST_FLOOR)


def shrub_budget(argument):
    return _integer_in_range(argument, 400)


def percentage(argument):
    return _integer_in_range(argument, 100)


def kitchen_garden_beds(value):
    if type(value) is not int or value not in GARDEN_BED_COUNTS:
        raise ValueError("Choose 2, 4 or 6 kitchen garden beds")
    return value


def haystack_count(value):
    if type(value) is not int or value not in HAYSTACK_COUNTS:
        raise ValueError("Haystacks must be a whole number from 1 to 5")
    return value


def hay_meadow_size(value):
    if type(value) not in (int, float) or not 0.8 <= value <= 1.4:
        raise ValueError("Meadow size scale must be a number from 0.8 to 1.4")
    return value


def hay_meadow_size_argument(argument):
    try:
        return hay_meadow_size(float(argument))
    except ValueError as error:
        raise argparse.ArgumentTypeError("must be a number from 0.8 to 1.4") from error


def settlement_prop_source(value):
    if value not in ("published", "rebuilt"):
        raise ValueError("Choose a published or rebuilt settlement prop source")
    return value


def crop_seed(value):
    if type(value) is not int or not 0 <= value <= 0xffffffff:
        raise ValueError("Crop seed must be a whole number from 0 to 4294967295")
    return value
