#!/usr/bin/env python3
"""Authoring source: Stillwater Lake's banks in the art direction (#1750).

Style rollout, second area (Atlas 6.3.i1750): the lake gets the Wolfrun ruins' and the Outpost's
treatment (`wolfrun_ruins.py`, `outpost_ground.py`) through the same data, no new system and no
new asset. Calm and reflective (`docs/ART_DIRECTION.md`): the banks are lush and wet at the
waterline, with the meadow kit's tall grass and clumps standing in a broken fringe at the water
(never a ring: patches of it, gaps where the shore stones and the dock meet the water), short
grass behind, thinning to dry patches on the open east slope; hart's-tongue and polypody from the
old-growth kit in the shade of the bank trees, mossy stones and pebbles at the water's edge and a
few small drifts of white and yellow flowers on the sunny east and south banks. The ridge path
along the west shore and the dock's landward end stay trodden bare. The fringe stays low enough
that the shore reads in the water from across the lake.

The grass is ground detail (drawn within 60 m, rooted on the drawn surface), except within
`FRINGE` metres of the water: ground detail keeps 2.5 m off every lake (`world_dressing::
ground_details`, so recipe meadows never grow into one), so the wet fringe is placed like the
ferns, as scatter (also drawn within 60 m) on the drawn surface interpolated from the site
context. The lake's views already carry the reflection pass, so the banks keep a card budget
(`BUDGET`): every density is thinned by one factor until the cards fit, so the water's edge stays
the lushest. Nothing here
collides; no spawn, path, quest spot or tree moves, and nothing stands in the water (the reeds
are `mmorpg_presentation::brook`'s).

1. Export the site's ground, roads, water and bodies (the same arguments as `CENTRE` and `HALF`):

       cargo run -p mmorpg-scenery --example export-site-context -- \\
           --centre -8700,-5400 --half 4200,3600 > artifacts/stillwater-style/site.json

2. `python3 content/greyhaven/authoring/stillwater_shore.py` writes
   `content/greyhaven/dressing/stillwater-shore.json` and prints the counts per kind.

Units are centimetres in the zone frame; yaw is written as 65 536 per turn.
"""
import collections
import json
import math
import pathlib

from dressing import context, footprint_distance, write_placements
from meadow_cover import mix, noise, thin, unit

ROOT = pathlib.Path(__file__).resolve().parents[3]
CONTEXT = ROOT / 'artifacts/stillwater-style/site.json'
NATURE = ROOT / 'content/greyhaven/dressing/nature.json'
OUT = ROOT / 'content/greyhaven/dressing/stillwater-shore.json'
UNITS = 100

# The lake (`greyhaven_vale::lake`): its centre, and its surface 0.15 m over the terrace.
CENTRE = (-8700, -5400)
HALF = (4200, 3600)
SURFACE = 1115
# The bank band: metres from the water's edge that take cover.
BANK = 7.5
# The meadow kit's cards within this many (the Outpost has 1,100, the ruins' precinct 809).
BUDGET = 1000
# Metres from the water of the wet fringe, the lushest, tallest grass.
WET = 2.2
# Metres from the water within which cards are scatter rather than ground detail.
FRINGE = 2.6
# Metres from a path's edge that stay bare.
PATH_EDGE = 2.6
# The dock's landward end (x, z in units) and the trodden ground round it (metres).
DOCK_LANDING = (-8700, -7720)
LANDING = 3.0

COVER_STEP = 55
FLOOR_STEP = 110
MEADOW = 'greyhaven-meadow.kit.'
OLD_GROWTH = 'greyhaven-old-growth.kit.'
GRASS_WET = ['grass-tall', 'grass-clump', 'grass-tall', 'grass-clump', 'grass-tall']
GRASS_BANK = ['grass-clump', 'grass-short', 'grass-tall', 'grass-short']
GRASS_OPEN = ['grass-short', 'grass-dry', 'grass-short', 'grass-clump']
FLOWERS = ['flowers-white', 'flowers-yellow', 'flowers-white', 'flowers-mixed']
FERNS = ['fern-hartstongue', 'fern-polypody', 'fern-hartstongue-small', 'fern-polypody']
TINT = [-4, 0, 4]


class Site:
    def __init__(self, site):
        self.site = site
        # Standing things: the shore stones, the dock, the trunks and props; not the shrine's
        # and the cave's bodies under the lake and the bank.
        self.boxes = sorted({(b['centre'][0], b['centre'][2], b['half'][0], b['half'][2])
                             for b in site['bodies']
                             if b['centre'][1] + b['half'][1] > self.surface(b['centre'][0], b['centre'][2]) + 20})
        nature = json.loads(NATURE.read_text())['placements']
        x0, z0 = CENTRE[0] - HALF[0], CENTRE[1] - HALF[1]
        x1, z1 = CENTRE[0] + HALF[0], CENTRE[1] + HALF[1]
        self.trees = [tuple(p['position'][0::2]) for p in nature
                      if '.tree.' in p['asset']
                      and x0 <= p['position'][0] <= x1 and z0 <= p['position'][2] <= z1]

    def index(self, x, z):
        s = self.site
        column = round((x - s['origin'][0]) / s['step'])
        row = round((z - s['origin'][1]) / s['step'])
        column = min(max(column, 0), s['columns'] - 1)
        row = min(max(row, 0), s['rows'] - 1)
        return row * s['columns'] + column

    def surface(self, x, z):
        return self.site['surface'][self.index(x, z)]

    def ground(self, x, z):
        """The drawn surface at (x, z), interpolated between the 1 m samples."""
        s = self.site
        u = (x - s['origin'][0]) / s['step']
        v = (z - s['origin'][1]) / s['step']
        c, r = math.floor(u), math.floor(v)
        fu, fv = u - c, v - r
        at = lambda dc, dr: self.site['surface'][
            min(max(r + dr, 0), s['rows'] - 1) * s['columns'] + min(max(c + dc, 0), s['columns'] - 1)]
        top = at(0, 0) + (at(1, 0) - at(0, 0)) * fu
        bottom = at(0, 1) + (at(1, 1) - at(0, 1)) * fu
        return round(top + (bottom - top) * fv)

    def path(self, x, z):
        """Metres to the nearest path's edge (0 on a path)."""
        return self.site['road'][self.index(x, z)] / UNITS

    def water(self, x, z):
        """Metres to the nearest water (0 in it)."""
        return self.site['water'][self.index(x, z)] / UNITS

    def wet(self, x, z):
        """Whether the drawn ground here is under the lake's surface or just at it."""
        return self.water(x, z) == 0 and self.surface(x, z) < SURFACE + 5

    def standing(self, x, z):
        """Metres to the nearest standing footprint (negative inside one)."""
        return footprint_distance(self.boxes, x, z)

    def shade(self, x, z):
        """Metres to the nearest bank tree's trunk."""
        return min((math.hypot(x - tx, z - tz) for tx, tz in self.trees), default=math.inf) / UNITS


def landing(x, z):
    return math.hypot(x - DOCK_LANDING[0], z - DOCK_LANDING[1]) / UNITS


def bank(site, x, z):
    """Metres from the water's edge if (x, z) is open bank ground, else None."""
    # Outside the water's ellipse the ground is dry even where it lies below the lake's surface
    # (the shelf runs on under the south bank); only the ellipse's last 0.3 m is kept clear.
    water = site.water(x, z)
    if site.wet(x, z) or water < 0.3 and site.surface(x, z) < SURFACE + 3:
        return None
    if water > BANK or site.path(x, z) <= PATH_EDGE or landing(x, z) < LANDING:
        return None
    if site.standing(x, z) < 0.2:
        return None
    return water


def cover_candidates(site):
    """Every grid point that may take a card, with its density (0–1) and its grass pool."""
    x0, z0 = CENTRE[0] - HALF[0], CENTRE[1] - HALF[1]
    out = []
    for i in range(2 * HALF[0] // COVER_STEP + 1):
        for j in range(2 * HALF[1] // COVER_STEP + 1):
            x = x0 + i * COVER_STEP + round((unit(1, i, j) - 0.5) * COVER_STEP * 0.9)
            z = z0 + j * COVER_STEP + round((unit(2, i, j) - 0.5) * COVER_STEP * 0.9)
            water = bank(site, x, z)
            if water is None:
                continue
            # The fringe at the water breaks into patches, so stones and open water meet the
            # bank between them and the shore keeps its line in the reflection.
            patch = noise(x, z, 380, 7)
            if water < WET:
                density, pool = (0.95 if patch > 0.36 else 0.15), GRASS_WET
            elif water < 4.5:
                density, pool = 0.3 + 0.4 * patch, GRASS_BANK
            else:
                density, pool = 0.05 + 0.35 * patch ** 1.8, GRASS_OPEN
            # Under the bank trees the grass gives way to ferns (`forest_floor`).
            if site.shade(x, z) < 2.5:
                density *= 0.4
            sunny = x > -7600 or z > -4000
            flower = WET <= water < 6.0 and sunny and noise(x, z, 320, 11) > 0.68
            out.append((i, j, x, z, density, pool, flower, water))
    return out


def ground_cover(site):
    out = []
    for i, j, x, z, _, pool, flower, water in thin(cover_candidates(site), BUDGET):
        if flower and unit(4, i, j) < 0.55:
            kind, scale = FLOWERS[mix(5, i, j) % len(FLOWERS)], 750 + int(unit(6, i, j) * 350)
        else:
            kind = pool[mix(5, i, j) % len(pool)]
            # The wet fringe stands taller, about knee height; the bank behind it lower.
            scale = (950 if water < WET else 650) + int(unit(6, i, j) * 450)
        entry = {'id': f'stillwater-shore:cover:{i}:{j}', 'asset': MEADOW + kind,
                 'position': [x, 0, z], 'yaw': mix(7, i, j) % 65536, 'scale': [scale] * 3}
        if water < FRINGE:
            entry['id'] = f'stillwater-shore:fringe:{i}:{j}'
            entry['position'][1] = site.ground(x, z)
            entry['cull'] = 'Scatter'
        else:
            entry['groundDetail'] = True
        out.append(entry)
    return out


def forest_floor(site):
    """Ferns in the bank trees' shade, mossy stones and pebbles at the water's edge and a few
    mossy branches under the trees."""
    x0, z0 = CENTRE[0] - HALF[0], CENTRE[1] - HALF[1]
    out = []
    for i in range(2 * HALF[0] // FLOOR_STEP + 1):
        for j in range(2 * HALF[1] // FLOOR_STEP + 1):
            x = x0 + i * FLOOR_STEP + round((unit(21, i, j) - 0.5) * FLOOR_STEP * 0.9)
            z = z0 + j * FLOOR_STEP + round((unit(22, i, j) - 0.5) * FLOOR_STEP * 0.9)
            water = bank(site, x, z)
            if water is None:
                continue
            shade = site.shade(x, z)
            y = site.ground(x, z)
            placed = None
            if shade < 4.5 and water > 1.0 and unit(24, i, j) < 0.5:
                placed = (FERNS[mix(25, i, j) % len(FERNS)], 800 + int(unit(27, i, j) * 450))
            elif water < 1.2 and unit(31, i, j) < 0.16 and noise(x, z, 400, 33) > 0.45:
                kind = 'stones-mossy' if unit(32, i, j) < 0.45 else 'pebbles'
                placed = (kind, 800 + int(unit(34, i, j) * 350))
            elif 1.0 < shade < 5.0 and unit(36, i, j) < 0.04:
                placed = ('branches-mossy', 850 + int(unit(37, i, j) * 300))
            if placed:
                kind, scale = placed
                entry = {'id': f'stillwater-shore:floor:{i}:{j}', 'asset': OLD_GROWTH + kind,
                         'position': [x, y, z], 'yaw': mix(28, i, j) % 65536,
                         'scale': [scale] * 3, 'cull': 'Scatter'}
                if kind.startswith('fern'):
                    entry['tint'] = TINT[mix(29, i, j) % 3]
                out.append(entry)
    return out


def write(placed):
    write_placements(OUT, 'stillwater-shore', placed)
    counts = collections.Counter(p['asset'].rsplit('.', 1)[1] for p in placed)
    print(f'Wrote {len(placed)} placements into {OUT.relative_to(ROOT)}: '
          + ', '.join(f'{kind} {count}' for kind, count in sorted(counts.items())))


if __name__ == '__main__':
    site = Site(context(CONTEXT))
    write(ground_cover(site) + forest_floor(site))
