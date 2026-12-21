"""Vary the structure of the ordinary mixed woodland around fitted landmarks."""

from pathlib import Path
import sys

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "greyhaven" / "authoring"))
from meadow_cover import noise, unit


def _transition(values, low, high):
    weight = np.clip((values - low) / (high - low), 0, 1)
    return weight * weight * (3 - 2 * weight)


def shape_stands(batches, surface, slope, reserved, seed, strength):
    """Keep the original roots and crown fit while opening gaps and varying size.

    The seed defines the same patches and per-stem ranks at every strength.
    Increasing the strength can only thin the population or shrink a crown.
    Return removed stem positions so the understory can use the revised canopy.
    """
    removed = set()
    smaller = 0
    for key, placements in batches.items():
        if key[0] not in ("Broadleaf", "Conifer"):
            continue
        indices = [i for i, (x, _, z, *_) in enumerate(placements) if (x, z) not in reserved]
        if not indices:
            continue
        x, z = placements[indices][:, [0, 2]].T
        maturity = np.fromiter((0.72 * noise(px, pz, 85, seed)
                                + 0.28 * noise(px, pz, 31, seed + 1)
                                for px, pz in zip(x, z)), float, count=len(x))

        # A separate, finer field breaks up the canopy. Steep sites hold fewer
        # stems inside an opening, while continuous forest keeps its original spacing.
        glade = np.fromiter((0.66 * noise(px, pz, 42, seed + 2)
                             + 0.34 * noise(px, pz, 17, seed + 3)
                             for px, pz in zip(x, z)), float, count=len(x))
        grade = _transition(surface.sample_field(slope, x, z), 11, 34)
        opening = _transition(glade, 0.55, 0.82)
        rank = np.fromiter((unit(seed + 4, round(px * 1000), round(pz * 1000))
                            for px, pz in zip(x, z)), float, count=len(x))
        survives = rank >= strength * opening * (0.68 + 0.26 * grade)
        removed.update(zip(x[~survives], z[~survives]))
        relative_size = 1 - 0.46 * strength * (1 - _transition(maturity, 0.23, 0.63))

        keep = np.ones(len(placements), dtype=bool)
        keep[indices] = survives
        sized = placements.copy()
        sized[indices, 4:] *= relative_size[:, None]
        batches[key] = sized[keep]
        smaller += int(np.count_nonzero(survives & (relative_size <= 0.90)))
    return removed, {"removedStems": len(removed), "treesAtLeastTenPercentSmaller": smaller}
