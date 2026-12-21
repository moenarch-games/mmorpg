"""Fit the rendered woodland floor to the survey and the placed foliage."""

import numpy as np
import shapely

from r077_landscape import COPPICE, WET_WOODLAND, WOODLAND
from r077_woodland_grass import woodland_grades
from meadow_cover import noise


def _fade(value, lower, upper):
    t = np.clip((value - lower) / (upper - lower), 0, 1)
    return t * t * (3 - 2 * t)


class GroundEcology:
    def __init__(self, surface, grid, canopy, exclusions, seed, strength):
        self.canopy = canopy
        self.seed = int(seed)
        self.strength = strength
        self.woodland = grid["mask"] & np.isin(surface.cover, (WOODLAND, COPPICE, WET_WOODLAND))
        grade, _, _ = woodland_grades(surface)
        self.grade = grade
        rain = grid["rain"]
        low, high = np.percentile(rain[self.woodland], (10, 90)) if self.woodland.any() else (0, 0)
        rain_index = _fade(rain, low, high) if high > low else np.full_like(rain, 0.5)
        self.moisture = np.maximum(0.52 * rain_index, 0.86 * (surface.cover == WET_WOODLAND))
        self.exclusions = shapely.union_all(exclusions)
        self.exclusion_index = shapely.STRtree(shapely.get_parts(self.exclusions))

    def at_vertices(self, surface, vertices):
        """Return multipliers for the forest texture and weights for the grass scan."""
        tint = np.ones_like(vertices, dtype=float)
        grass = np.zeros(len(vertices))
        x, z = vertices[:, [0, 2]].T
        woodland = surface.sample_field(self.woodland, x, z)
        eligible = woodland > 0.1
        x, z = x[eligible], z[eligible]
        if not len(x):
            return tint, grass
        woodland = woodland[eligible]
        light = self.canopy.exposure(x, z)
        wet = surface.sample_field(self.moisture, x, z)
        grade = surface.sample_field(self.grade, x, z)
        # A painted habitat is only one input. Within it, the same field follows
        # the transplanted crowns and uses two world-metre scales for patch edges.
        patch = np.fromiter((0.7 * noise(px, pz, 21, self.seed + 211)
                             + 0.3 * noise(px, pz, 8, self.seed + 212)
                             for px, pz in zip(x, z)), float, count=len(x))

        # Sunlit litter warms toward olive; damp shade shifts toward cool humus.
        # Preserve the source albedo, normal and roughness maps underneath.
        open_tint = np.array([0.89, 0.99, 0.82])
        canopy_tint = np.array([0.72, 0.87, 0.70])
        wet_tint = np.array([0.65, 0.83, 0.79])
        litter = canopy_tint + (open_tint - canopy_tint) * light[:, None]
        litter += (wet_tint - litter) * wet[:, None]
        litter[:, 0] *= 0.87 + 0.17 * patch
        tint[eligible] = 1 - self.strength * woodland[:, None] * (1 - litter)

        # Fade out before the actual route, building, meadow or working starts.
        # Measure distance to its buffered footprint rather than the atlas road bit.
        fade_distance = 3.5
        distance = np.full(len(x), fade_distance)
        (sample, _), measured = self.exclusion_index.query_nearest(
            shapely.points(x, z), max_distance=fade_distance, all_matches=False, return_distance=True,
        )
        distance[sample] = measured
        # Wet shaded cells retain their mud and litter; gentle bright gaps grow grass.
        opening = _fade(0.57 * light + 0.43 * patch, 0.43, 0.82)
        grass[eligible] = (self.strength * woodland * opening * _fade(distance, 0, fade_distance)
                           * (1 - _fade(grade, 0.23, 0.58)) * (1 - 0.75 * wet))
        return tint, grass
