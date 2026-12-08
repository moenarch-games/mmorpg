#!/usr/bin/env python3
"""Authoring source: Greyhaven Outpost's ground in the art direction (#1737).

Style rollout, first area (Atlas 6.3.i1737): the Outpost gets the Wolfrun ruins' treatment
(`wolfrun_ruins.py`, #1693) through the same data, no new system and no new asset. The ground
reads lived-in (`docs/ART_DIRECTION.md`, Foliage style): the lanes and their trodden edges are
bare (`LANE_EDGE`), a dry, short verge starts beyond them, and the backs of the houses and the
palisade's foot are lush with the meadow kit's tall grass and clumps; the brook's banks grow
tall grass, the yards patches of short grass, and hart's-tongue and polypody from the old-growth
kit sit in the shade at the wall feet and on the banks, with a few pebbles at the lanes' edges.
Flowers are the colour accents, in small drifts at the house fronts and in the yards, never a
carpet. The market square stays bare, and round every resident's, guard's and quest-giver's post
only short grass grows (`CLEAR`, `SHORT`), so characters' feet and the stalls read.

The grass is ground detail (drawn within 60 m, rooted on the drawn surface), and it is the
ruins' frame's largest cost, so the Outpost keeps a card budget (`BUDGET`): every density is
thinned by one factor until the cards fit, so the walls, verges and banks stay the lushest.
Nothing here collides; no spawn, path, quest spot or building moves.

1. Export the site's ground, lanes, brook and bodies (the same arguments as `SITE` and `HALF`):

       cargo run -p mmorpg-scenery --example export-site-context -- \\
           --centre 0,2000 --half 4500,4500 > artifacts/outpost-style/site.json

2. `python3 content/greyhaven/authoring/outpost_ground.py` writes
   `content/greyhaven/dressing/outpost-ground.json` and prints the counts per kind.

Units are centimetres in the zone frame; yaw is written as 65 536 per turn.
"""
import collections
import json
import math
import pathlib

ROOT = pathlib.Path(__file__).resolve().parents[3]
CONTEXT = ROOT / 'artifacts/outpost-style/site.json'
SPAWNS = ROOT / 'content/greyhaven/spawns/greyhaven-outpost.json'
OUT = ROOT / 'content/greyhaven/dressing/outpost-ground.json'
UNITS = 100

# Inside the palisade and its foot (x0, z0, x1, z1 in units): the walls run at x = ±32 m and
# z = -10 m and 50 m.
COVER = (-3500, -1300, 3500, 5300)
PALISADE = (-3150, -900, 3100, 4950)
# The market square in front of the stalls: trodden, like the lanes.
MARKET = (1700, 2300, 3100, 3200)
# The meadow kit's cards within this many (the ruins' precinct draws about 800).
BUDGET = 1100
# Metres from a lane's edge that stay bare.
LANE_EDGE = 2.6
# Metres round each resident's, guard's and quest-giver's post that stay clear, and within which
# only short grass grows, so tall grass never stands between the camera and their feet.
CLEAR, SHORT = 1.2, 4.0

COVER_STEP = 80
FLOOR_STEP = 130
MEADOW = 'greyhaven-meadow.kit.'
OLD_GROWTH = 'greyhaven-old-growth.kit.'
GRASS_LUSH = ['grass-tall', 'grass-clump', 'grass-tall', 'grass-clump', 'grass-short']
GRASS_OPEN = ['grass-short', 'grass-clump', 'grass-short', 'grass-dry']
GRASS_EDGE = ['grass-dry', 'grass-short', 'grass-dry']
FLOWERS = ['flowers-yellow', 'flowers-white', 'flowers-mixed', 'flowers-red', 'flowers-white']
FERNS = ['fern-hartstongue', 'fern-polypody', 'fern-hartstongue-small', 'fern-polypody']
TINT = [-4, 0, 4]


def mix(*values):
    """A stable 64-bit hash of integers (splitmix64 steps), as `wolfrun_ruins.py`."""
    h = 0x9E3779B97F4A7C15
    for v in values:
        h = (h ^ (v & 0xFFFFFFFFFFFFFFFF)) * 0xBF58476D1CE4E5B9 & 0xFFFFFFFFFFFFFFFF
        h = (h ^ (h >> 27)) * 0x94D049BB133111EB & 0xFFFFFFFFFFFFFFFF
        h ^= h >> 31
    return h


def unit(*values):
    return mix(*values) / 2 ** 64


def noise(x, z, cell, seed):
    """Smooth value noise in [0, 1] over cells of `cell` units."""
    gx, gz = x / cell, z / cell
    ix, iz = math.floor(gx), math.floor(gz)
    fx, fz = gx - ix, gz - iz
    sx, sz = fx * fx * (3 - 2 * fx), fz * fz * (3 - 2 * fz)
    corner = lambda a, b: unit(seed, ix + a, iz + b)
    top = corner(0, 0) + (corner(1, 0) - corner(0, 0)) * sx
    bottom = corner(0, 1) + (corner(1, 1) - corner(0, 1)) * sx
    return top + (bottom - top) * sz


def context():
    if not CONTEXT.exists():
        raise SystemExit(f'{CONTEXT} is missing; export the site context first (see the docstring)')
    return json.loads(CONTEXT.read_text())


class Site:
    def __init__(self, site):
        self.site = site
        # Standing things: buildings, the palisade, props; not the basin's rim relief (tall
        # bodies outside the walls) and not the bridge deck, which the brook's banks meet.
        self.boxes = sorted({(b['centre'][0], b['centre'][2], b['half'][0], b['half'][2])
                             for b in site['bodies']
                             if b['half'][1] < 600 and b['id'] not in (680, 681, 682)
                             and inside(b['centre'][0], b['centre'][2], COVER, 300)})
        self.brook = site['brook']
        spawns = json.loads(SPAWNS.read_text())
        self.posts = [tuple(person['at']) for group in spawns['npcs'] for person in group['people']]

    def index(self, x, z):
        s = self.site
        column = round((x - s['origin'][0]) / s['step'])
        row = round((z - s['origin'][1]) / s['step'])
        if not (0 <= column < s['columns'] and 0 <= row < s['rows']):
            raise SystemExit('the site context does not cover the Outpost; widen HALF')
        return row * s['columns'] + column

    def surface(self, x, z):
        return self.site['surface'][self.index(x, z)]

    def road(self, x, z):
        """Metres to the nearest lane's edge (0 on a lane)."""
        return self.site['road'][self.index(x, z)] / UNITS

    def wall(self, x, z):
        """Metres to the nearest standing footprint (negative inside one)."""
        best = math.inf
        for bx, bz, hx, hz in self.boxes:
            ox, oz = abs(x - bx) - hx, abs(z - bz) - hz
            if ox <= 0 and oz <= 0:
                return -1
            best = min(best, math.hypot(max(ox, 0), max(oz, 0)) / UNITS)
        return best

    def brook_distance(self, x, z):
        """Metres to the brook's course line."""
        best = math.inf
        for (ax, az), (bx, bz) in zip(self.brook, self.brook[1:]):
            dx, dz = bx - ax, bz - az
            t = max(0, min(1, ((x - ax) * dx + (z - az) * dz) / (dx * dx + dz * dz)))
            best = min(best, math.hypot(x - ax - t * dx, z - az - t * dz))
        return best / UNITS

    def post(self, x, z):
        """Metres to the nearest resident's, guard's or quest-giver's post."""
        return min(math.hypot(x - px, z - pz) for px, pz in self.posts) / UNITS


def inside(x, z, rect, margin=0):
    x0, z0, x1, z1 = rect
    return x0 - margin <= x <= x1 + margin and z0 - margin <= z <= z1 + margin


def cover_candidates(site):
    """Every grid point that may take a card, with its density (0–1) and its grass pool."""
    x0, z0, x1, z1 = COVER
    out = []
    for i in range((x1 - x0) // COVER_STEP + 1):
        for j in range((z1 - z0) // COVER_STEP + 1):
            x = x0 + i * COVER_STEP + round((unit(1, i, j) - 0.5) * COVER_STEP * 0.9)
            z = z0 + j * COVER_STEP + round((unit(2, i, j) - 0.5) * COVER_STEP * 0.9)
            road, wall = site.road(x, z), site.wall(x, z)
            # The lanes and their trodden edges stay bare (ground detail keeps 2.5 m off a lane's
            # edge everywhere, `terrain_patch`'s test), as do the market square, the brook's
            # channel, every footprint and the palisade's outside beyond its foot.
            if road <= LANE_EDGE or inside(x, z, MARKET) or wall < 0.15:
                continue
            if not inside(x, z, PALISADE) and wall > 2.5 or site.surface(x, z) < -45:
                continue
            brook, post = site.brook_distance(x, z), site.post(x, z)
            if post < CLEAR:
                continue
            patch = noise(x, z, 420, 7)
            if brook < 6.0:
                density, pool = 0.35 + 0.35 * patch, GRASS_LUSH
            elif wall < 1.4:
                # The walls' feet: lush away from the lanes (the backs of the houses and the
                # palisade), a tidier fringe where a lane passes the door.
                density, pool = (0.75, GRASS_LUSH) if road > 4.5 else (0.35, GRASS_OPEN)
            elif road < LANE_EDGE + 1.5:
                density, pool = 0.2, GRASS_EDGE
            else:
                density, pool = 0.1 + 0.5 * patch ** 1.6, GRASS_OPEN
            if post < SHORT:
                density, pool = min(density, 0.2), GRASS_EDGE
            # Flowers in small drifts: at the house fronts nearest the lanes and in the yards.
            front = wall < 1.4 and road < 5.5
            flower = (pool is not GRASS_EDGE and brook >= 6.0
                      and noise(x, z, 300, 11) > (0.5 if front else 0.66))
            out.append((i, j, x, z, density, pool, flower, post < SHORT))
    return out


def ground_cover(site):
    candidates = cover_candidates(site)
    # Thin every density by one factor so the cards fit the budget: the walls, verges and banks
    # stay the lushest, the yards' patches stay patches.
    def picked(k):
        return [c for c in candidates if unit(3, c[0], c[1]) < c[4] * k]
    low, high = 0.0, 1.0
    if len(picked(1.0)) > BUDGET:
        for _ in range(30):
            mid = (low + high) / 2
            low, high = (mid, high) if len(picked(mid)) <= BUDGET else (low, mid)
    else:
        low = 1.0
    out = []
    for i, j, x, z, _, pool, flower, near_post in picked(low):
        if flower and unit(4, i, j) < 0.5:
            kind, scale = FLOWERS[mix(5, i, j) % len(FLOWERS)], 800 + int(unit(6, i, j) * 400)
        else:
            kind, scale = pool[mix(5, i, j) % len(pool)], 650 + int(unit(6, i, j) * 450)
            if near_post:
                scale = min(scale, 750)
        out.append({'id': f'outpost-ground:cover:{i}:{j}', 'asset': MEADOW + kind,
                    'position': [x, 0, z], 'yaw': mix(7, i, j) % 65536,
                    'scale': [scale] * 3, 'groundDetail': True})
    return out


def forest_floor(site):
    """Ferns in the shade at the wall feet away from the lanes and on the brook's banks, and a
    few pebbles at the lanes' edges."""
    x0, z0, x1, z1 = COVER
    out = []
    for i in range((x1 - x0) // FLOOR_STEP + 1):
        for j in range((z1 - z0) // FLOOR_STEP + 1):
            x = x0 + i * FLOOR_STEP + round((unit(21, i, j) - 0.5) * FLOOR_STEP * 0.9)
            z = z0 + j * FLOOR_STEP + round((unit(22, i, j) - 0.5) * FLOOR_STEP * 0.9)
            road, wall = site.road(x, z), site.wall(x, z)
            brook, post = site.brook_distance(x, z), site.post(x, z)
            if wall < 0.2 or post < SHORT or site.surface(x, z) < -45 or inside(x, z, MARKET):
                continue
            if not inside(x, z, PALISADE) and wall > 1.5:
                continue
            fern = 0
            if road > 3.0 and wall < 1.2:
                fern = 0.45
            if 3.0 < brook < 5.5 and road > 1.5:
                fern = max(fern, 0.2)
            if unit(24, i, j) < fern:
                kind = FERNS[mix(25, i, j) % len(FERNS)]
                out.append({'id': f'outpost-ground:floor:{i}:{j}', 'asset': OLD_GROWTH + kind,
                            'position': [x, site.surface(x, z), z],
                            'yaw': mix(28, i, j) % 65536,
                            'scale': [800 + int(unit(27, i, j) * 400)] * 3,
                            'cull': 'Scatter', 'tint': TINT[mix(29, i, j) % 3]})
            elif 0.2 < road < 1.2 and unit(32, i, j) < 0.08:
                out.append({'id': f'outpost-ground:floor:{i}:{j}', 'asset': OLD_GROWTH + 'pebbles',
                            'position': [x, site.surface(x, z), z],
                            'yaw': mix(35, i, j) % 65536,
                            'scale': [800 + int(unit(34, i, j) * 300)] * 3, 'cull': 'Scatter'})
    return out


def write(placed):
    lines = ['{', '  "version": 1,', '  "area": "outpost-ground",', '  "placements": [']
    lines += ['    ' + json.dumps(p, separators=(',', ':')) + (',' if i + 1 < len(placed) else '')
              for i, p in enumerate(placed)]
    lines += ['  ]', '}']
    OUT.write_text('\n'.join(lines) + '\n')
    counts = collections.Counter(p['asset'].rsplit('.', 1)[1] for p in placed)
    print(f'Wrote {len(placed)} placements into {OUT.relative_to(ROOT)}: '
          + ', '.join(f'{kind} {count}' for kind, count in sorted(counts.items())))


if __name__ == '__main__':
    site = Site(context())
    write(ground_cover(site) + forest_floor(site))
