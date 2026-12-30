"""Greyhaven ground dressing shared by the authored outpost and regional bakes."""
import math

MEADOW = 'greyhaven-meadow.kit.'
FLOWERS = ['flowers-yellow', 'flowers-white', 'flowers-mixed', 'flowers-red', 'flowers-white']


def mix(*values):
    """A stable 64-bit hash of integer coordinates and streams."""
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


def thin(candidates, budget):
    """The candidates that take a card, every density (their fifth value) thinned by one factor so the
    cards fit the budget: the walls, verges and banks stay the lushest, the yards' patches stay patches."""
    draws = [(c, unit(3, c[0], c[1])) for c in candidates]

    def picked(k):
        return [c for c, draw in draws if draw < c[4] * k]
    low, high = 0.0, 1.0
    if len(picked(1.0)) > budget:
        for _ in range(30):
            mid = (low + high) / 2
            low, high = (mid, high) if len(picked(mid)) <= budget else (low, mid)
    else:
        low = 1.0
    return picked(low)


def select_meadow_cover(candidates, budget, prefix):
    """Pick meadow patches from weighted site candidates in game centimetres."""
    out = []
    for i, j, x, z, _, pool, flower, near_post in thin(candidates, budget):
        if flower and unit(4, i, j) < 0.5:
            kind, scale = FLOWERS[mix(5, i, j) % len(FLOWERS)], 800 + int(unit(6, i, j) * 400)
        else:
            kind, scale = pool[mix(5, i, j) % len(pool)], 650 + int(unit(6, i, j) * 450)
            if near_post:
                scale = min(scale, 750)
        out.append({'id': f'{prefix}:cover:{i}:{j}', 'asset': MEADOW + kind,
                    'position': [x, 0, z], 'yaw': mix(7, i, j) % 65536,
                    'scale': [scale] * 3, 'groundDetail': True})
    return out
