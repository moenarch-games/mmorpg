#!/usr/bin/env python3
"""Authoring source: the overgrown Wolfrun ruins, a showcase of the integrated art (#1693).

Owner request 2026-12-07 (Atlas 6.1.i1693): one small part of Wolfrun Woods at full power,
cinematic ruins in a forest. The site is the clearing in the woods' southern half, between the
trunk rows at z 37 m and 56 m and east of the hunter's cache: an old tomb precinct reclaimed by
the forest. A sealed mausoleum faces east down a processional way between broken columns and
fallen drums to a round-arched gate; broken memorial walls run between the old trunks along the
north and south, which have grown up against and through them. Moss lies on the stone and the
shady ground, ivy climbs the walls, columns and the tomb's corners and creeps over the corners'
ground, and the meadow kit's grass and flowers and a few bed stones cover the ground as ground
detail ([`ground_cover`]): thick at the stone's feet and round the trunks, thin on the way.
Everything stands on the zone's ground as the site context reports it.

The standing stone (monuments kit and the shrine kit's arch and stump) is solid:
each piece has its own collider from `FIRST_COLLIDER`, which `collision.py` generates from the
art. The moss and ivy are walk-through and have none. No creature spawn, path, quest spot or tree
moves; the trunks are the woods' own colliders, unchanged.

1. Export the site's ground and bodies (the same arguments as `SITE` and `HALF`):

       cargo run -p mmorpg-scenery --example export-site-context -- \\
           --centre -9500,4700 --half 2200,1600 > artifacts/wolfrun-ruins/site.json

2. `python3 content/greyhaven/authoring/wolfrun_ruins.py` writes
   `content/greyhaven/dressing/wolfrun-ruins.json`.
3. `python3 content/greyhaven/authoring/collision.py` generates the stone's colliders; review
   its diff.

Units are centimetres in the zone frame; yaw is degrees here (a piece's +Z, its front, turns
toward +X), written as 65 536 per turn.
"""
import json
import math
import pathlib

ROOT = pathlib.Path(__file__).resolve().parents[3]
CONTEXT = ROOT / 'artifacts/wolfrun-ruins/site.json'
OUT = ROOT / 'content/greyhaven/dressing/wolfrun-ruins.json'
SITE = (-9500, 4700)
HALF = (2200, 1600)
FIRST_COLLIDER = 65400
UNITS = 100

# The processional way's axis: from the gate in the east to the tomb's door in the west.
AXIS_Z = 4760
TOMB_X = -10200
GATE_X = -8450

# Each solid piece's footprint half extents (metres, in its own frame) for the ground under it.
FOOTPRINTS = {
    'monuments.kit.mausoleum-sealed': (2.5, 3.15),
    'monuments.kit.memorial-wall': (2.17, 0.38),
    'monuments.kit.broken-column': (0.76, 0.76),
    'monuments.kit.column-drum': (0.45, 0.45),
    'monuments.kit.statue': (0.53, 0.53),
    'monuments.kit.obelisk': (0.96, 0.96),
    'monuments.kit.urn': (0.38, 0.38),
    'shrine.kit.arch': (2.02, 0.37),
    'shrine.kit.pillar-broken': (0.4, 0.4),
}

# The solid stone: (id, asset, (x, z), yaw, scale, sink in cm below the lowest ground, tilt).
# Tilt is (pitch, roll) in degrees about the piece's own X then Z: a column drum on its side.
STONE = [
    # The tomb, its door to the east.
    ('wolfrun-ruins-tomb', 'monuments.kit.mausoleum-sealed', (TOMB_X, AXIS_Z), 90, (1000, 1000, 1000), 0, None),
    ('wolfrun-ruins-urn-north', 'monuments.kit.urn', (-9800, 4420), 90, (1000, 1000, 1000), 4, None),
    ('wolfrun-ruins-urn-south', 'monuments.kit.urn', (-9790, 5110), 80, (1000, 880, 1000), 6, None),
    # The colonnade: two standing columns each side, the north-east one fallen into drums.
    ('wolfrun-ruins-column-1', 'monuments.kit.broken-column', (-9560, 4370), 0, (1000, 1000, 1000), 6, None),
    ('wolfrun-ruins-column-2', 'monuments.kit.broken-column', (-9560, 5150), 180, (1000, 1080, 1000), 6, None),
    ('wolfrun-ruins-column-3', 'monuments.kit.broken-column', (-9120, 5160), 90, (1000, 840, 1000), 8, None),
    ('wolfrun-ruins-column-4-stump', 'shrine.kit.pillar-broken', (-9120, 4370), 20, (1150, 620, 1150), 10, None),
    ('wolfrun-ruins-drum-1', 'monuments.kit.column-drum', (-8960, 4070), 30, (1000, 1000, 1000), -40, (0, 90)),
    ('wolfrun-ruins-drum-2', 'monuments.kit.column-drum', (-8750, 3980), 70, (1000, 1000, 1000), -40, (0, 88)),
    ('wolfrun-ruins-drum-3', 'monuments.kit.column-drum', (-9330, 4180), 10, (1000, 1000, 1000), 4, None),
    ('wolfrun-ruins-drum-4', 'monuments.kit.column-drum', (-8880, 5390), 125, (1000, 1000, 1000), -40, (0, 90)),
    ('wolfrun-ruins-drum-5', 'monuments.kit.column-drum', (-9640, 5380), 40, (1000, 900, 1000), 6, None),
    # Drums rolled across the way's edges and an urn toppled beside the tomb.
    ('wolfrun-ruins-fallen-way', 'monuments.kit.column-drum', (-9330, 5040), 300, (1000, 700, 1000), -36, (0, 90)),
    ('wolfrun-ruins-fallen-tomb', 'monuments.kit.urn', (-10700, 4420), 150, (1000, 1000, 1000), -33, (0, 86)),
    # The north wall between the old trunks, broken into three lengths, and its fallen stones.
    ('wolfrun-ruins-wall-north-1', 'monuments.kit.memorial-wall', (-9880, 3880), 2, (1000, 1000, 1000), 8, None),
    ('wolfrun-ruins-wall-north-2', 'monuments.kit.memorial-wall', (-9420, 3990), -4, (900, 760, 1000), 8, None),
    ('wolfrun-ruins-wall-north-3', 'monuments.kit.memorial-wall', (-10600, 4120), 88, (800, 900, 1000), 8, None),
    ('wolfrun-ruins-fallen-north', 'monuments.kit.column-drum', (-9180, 3960), 40, (1050, 1000, 1050), -38, (0, 92)),
    # The south wall, lower and more ruined, under the southern trunks.
    ('wolfrun-ruins-wall-south-1', 'monuments.kit.memorial-wall', (-9800, 5520), 178, (1000, 880, 1000), 8, None),
    ('wolfrun-ruins-wall-south-2', 'monuments.kit.memorial-wall', (-9350, 5470), 185, (700, 600, 1000), 10, None),
    ('wolfrun-ruins-fallen-south', 'monuments.kit.column-drum', (-9050, 5420), 200, (1000, 900, 1000), -36, (0, 89)),
    # The precinct's monuments: a weathered statue watching the way, an obelisk by the trees.
    ('wolfrun-ruins-statue', 'monuments.kit.statue', (-9900, 4150), 20, (1000, 1000, 1000), 6, None),
    ('wolfrun-ruins-obelisk', 'monuments.kit.obelisk', (-10350, 5350), 70, (1000, 1000, 1000), 8, None),
    # The gate: a round arch on the way's axis, two stubs of its wall either side.
    ('wolfrun-ruins-gate', 'shrine.kit.arch', (GATE_X, AXIS_Z), 90, (1000, 1000, 1000), 10, None),
    ('wolfrun-ruins-gate-wall-north', 'monuments.kit.memorial-wall', (GATE_X, 4300), 90, (520, 820, 1000), 8, None),
    ('wolfrun-ruins-gate-wall-south', 'monuments.kit.memorial-wall', (GATE_X, 5230), 90, (560, 700, 1000), 8, None),
]

# The walk-through growth: (id, asset, parent id or None, (x, y, z) offset in metres in the
# parent's frame (or world centimetres on the ground without a parent), yaw in degrees relative
# to the parent's, scale, cull).
GROWTH = [
    # Ivy up the tomb's front corners and over its back wall, creeping out along its foot.
    # A corner piece's +Z and +X faces are its block's: the body's front-right corner as it
    # stands, the front-left turned a quarter back.
    ('wolfrun-ruins-ivy-tomb-corner-north', 'ivy.kit.corner-wrap', 'wolfrun-ruins-tomb', (1.96, 0.27, 1.66), 0, (1000, 1100, 1000), None),
    ('wolfrun-ruins-ivy-tomb-corner-south', 'ivy.kit.corner-wrap', 'wolfrun-ruins-tomb', (-1.96, 0.27, 1.66), -90, (1000, 950, 1000), None),
    ('wolfrun-ruins-ivy-tomb-back', 'ivy.kit.curtain', 'wolfrun-ruins-tomb', (0.6, 3.0, -2.36), 180, (1300, 1000, 1000), None),
    ('wolfrun-ruins-ivy-tomb-side', 'ivy.kit.wall-patch', 'wolfrun-ruins-tomb', (1.96, 0.27, -0.9), 90, (1000, 1200, 1000), None),
    ('wolfrun-ruins-ivy-tomb-creeper', 'ivy.kit.ground-creeper', 'wolfrun-ruins-tomb', (-2.8, 0.0, 3.9), 0, (900, 1000, 800), 'Mid'),
    ('wolfrun-ruins-moss-tomb-step', 'moss.kit.step-strip', 'wolfrun-ruins-tomb', (-0.9, 0.27, 1.66), 0, (1600, 1000, 1000), 'Near'),
    ('wolfrun-ruins-moss-tomb-step-2', 'moss.kit.step-strip', 'wolfrun-ruins-tomb', (1.0, 0.27, 1.66), 0, (1300, 1000, 1000), 'Near'),
    ('wolfrun-ruins-moss-tomb-ring', 'moss.kit.ground-mat', 'wolfrun-ruins-tomb', (-1.6, 0.0, -3.9), 10, (1200, 1000, 1000), 'Mid'),
    # The north wall: ivy over its face and top, moss on its broken top, creepers at its foot.
    ('wolfrun-ruins-ivy-wall-north-1', 'ivy.kit.wall-patch', 'wolfrun-ruins-wall-north-1', (-0.7, 0.0, 0.39), 0, (1000, 1000, 1000), None),
    ('wolfrun-ruins-ivy-wall-north-1-top', 'ivy.kit.curtain', 'wolfrun-ruins-wall-north-1', (1.2, 2.05, 0.38), 0, (1000, 900, 1000), None),
    ('wolfrun-ruins-moss-wall-north-1-top', 'moss.kit.top-cap', 'wolfrun-ruins-wall-north-1', (-1.1, 2.12, 0.0), 90, (900, 1000, 900), 'Mid'),
    ('wolfrun-ruins-ivy-wall-north-1-foot', 'ivy.kit.ground-creeper', 'wolfrun-ruins-wall-north-1', (0.3, 0.0, 1.55), 0, (800, 1000, 700), 'Mid'),
    ('wolfrun-ruins-ivy-wall-north-2', 'ivy.kit.runner', 'wolfrun-ruins-wall-north-2', (0.9, 0.0, 0.39), 0, (1100, 1100, 1000), 'Mid'),
    ('wolfrun-ruins-moss-wall-north-2-edge', 'moss.kit.edge-drape', 'wolfrun-ruins-wall-north-2', (-0.6, 1.64, 0.38), 0, (1000, 1000, 1000), 'Mid'),
    ('wolfrun-ruins-ivy-wall-north-3', 'ivy.kit.wall-patch', 'wolfrun-ruins-wall-north-3', (0.2, 0.0, 0.39), 0, (800, 1000, 1000), None),
    # The south wall.
    ('wolfrun-ruins-ivy-wall-south-1', 'ivy.kit.curtain', 'wolfrun-ruins-wall-south-1', (-0.8, 1.85, 0.38), 0, (1100, 900, 1000), None),
    ('wolfrun-ruins-moss-wall-south-1-top', 'moss.kit.top-cap', 'wolfrun-ruins-wall-south-1', (0.9, 1.88, 0.0), 90, (900, 1000, 900), 'Mid'),
    ('wolfrun-ruins-ivy-wall-south-1-foot', 'ivy.kit.ground-creeper', 'wolfrun-ruins-wall-south-1', (0.6, 0.0, 1.5), 0, (900, 1000, 700), 'Mid'),
    ('wolfrun-ruins-ivy-wall-south-2', 'ivy.kit.wall-patch', 'wolfrun-ruins-wall-south-2', (0.0, 0.0, 0.39), 0, (700, 700, 1000), 'Mid'),
    # The columns: ivy wound up the north-west and south-east shafts, moss round their feet.
    ('wolfrun-ruins-ivy-column-1', 'ivy.kit.column-wrap', 'wolfrun-ruins-column-1', (0.0, 1.02, 0.0), 0, (1250, 1000, 1250), None),
    ('wolfrun-ruins-ivy-column-3', 'ivy.kit.column-wrap', 'wolfrun-ruins-column-3', (0.0, 1.02, 0.0), 160, (1250, 850, 1250), None),
    ('wolfrun-ruins-ivy-column-2-pedestal', 'ivy.kit.pedestal-patch', 'wolfrun-ruins-column-2', (0.0, 0.0, 0.77), 0, (1100, 900, 1000), 'Mid'),
    ('wolfrun-ruins-moss-column-1-foot', 'moss.kit.foot-ring', 'wolfrun-ruins-column-1', (0.0, 0.0, 0.0), 0, (1500, 1000, 2200), 'Near'),
    ('wolfrun-ruins-moss-column-2-foot', 'moss.kit.foot-ring', 'wolfrun-ruins-column-2', (0.0, 0.0, 0.0), 0, (1500, 1000, 2200), 'Near'),
    ('wolfrun-ruins-moss-column-3-foot', 'moss.kit.foot-ring', 'wolfrun-ruins-column-3', (0.0, 0.0, 0.0), 90, (1500, 1000, 2200), 'Near'),
    # The statue, the obelisk and the urns.
    ('wolfrun-ruins-moss-statue-foot', 'moss.kit.foot-ring', 'wolfrun-ruins-statue', (0.0, 0.0, 0.0), 0, (1200, 1000, 1800), 'Near'),
    ('wolfrun-ruins-ivy-statue', 'ivy.kit.pedestal-patch', 'wolfrun-ruins-statue', (0.0, 0.0, -0.54), 180, (1000, 1000, 1000), 'Mid'),
    ('wolfrun-ruins-ivy-obelisk', 'ivy.kit.runner', 'wolfrun-ruins-obelisk', (0.3, 0.0, 0.97), 0, (1300, 1600, 1000), 'Mid'),
    ('wolfrun-ruins-moss-obelisk-foot', 'moss.kit.foot-ring', 'wolfrun-ruins-obelisk', (0.0, 0.0, 0.0), 0, (1700, 1000, 2600), 'Near'),
    ('wolfrun-ruins-moss-urn-foot', 'moss.kit.foot-ring', 'wolfrun-ruins-urn-north', (0.0, 0.0, 0.0), 0, (900, 1000, 1200), 'Near'),
    # The gate: ivy up its jambs, moss on the stubs.
    ('wolfrun-ruins-ivy-gate-north', 'ivy.kit.runner', 'wolfrun-ruins-gate', (-1.6, 0.0, 0.38), 0, (1200, 1700, 1000), 'Mid'),
    ('wolfrun-ruins-ivy-gate-south', 'ivy.kit.wall-patch', 'wolfrun-ruins-gate', (1.6, 0.0, -0.38), 180, (400, 1250, 1000), None),
    ('wolfrun-ruins-moss-gate-wall', 'moss.kit.top-cap', 'wolfrun-ruins-gate-wall-north', (0.0, 1.76, 0.0), 90, (700, 1000, 700), 'Near'),
    ('wolfrun-ruins-ivy-gate-wall-south', 'ivy.kit.curtain', 'wolfrun-ruins-gate-wall-south', (0.0, 1.48, 0.38), 0, (900, 800, 1000), 'Mid'),
    ('wolfrun-ruins-moss-drums', 'moss.kit.scatter', 'wolfrun-ruins-drum-1', (0.6, 0.0, 0.2), 0, (1100, 1000, 1000), 'Near'),
    # The fallen stone's moss and creepers.
    ('wolfrun-ruins-moss-drum-4', 'moss.kit.scatter', 'wolfrun-ruins-drum-4', (0.5, 0.0, 0.4), 0, (1000, 1000, 1000), 'Near'),
    ('wolfrun-ruins-moss-fallen-way', 'moss.kit.foot-ring', 'wolfrun-ruins-fallen-way', (0.0, 0.0, 0.0), 0, (1800, 1000, 2400), 'Near'),
    ('wolfrun-ruins-ivy-fallen-tomb', 'ivy.kit.ground-creeper', 'wolfrun-ruins-fallen-tomb', (0.3, 0.0, 1.6), 0, (800, 1000, 700), 'Mid'),
    ('wolfrun-ruins-moss-fallen-north', 'moss.kit.scatter', 'wolfrun-ruins-fallen-north', (-0.4, 0.0, 0.9), 0, (1100, 1000, 1000), 'Near'),
    # Shady ground in the precinct and under the trunks.
    ('wolfrun-ruins-moss-ground-1', 'moss.kit.ground-mat', None, (-10050, 0, 4250), 20, (1300, 1000, 1200), 'Mid'),
    ('wolfrun-ruins-moss-ground-2', 'moss.kit.ground-mat', None, (-9700, 0, 5300), 110, (1200, 1000, 1200), 'Mid'),
    ('wolfrun-ruins-moss-ground-3', 'moss.kit.scatter', None, (-9300, 0, 4500), 60, (1300, 1000, 1300), 'Mid'),
    ('wolfrun-ruins-moss-ground-4', 'moss.kit.scatter', None, (-9000, 0, 5150), 200, (1200, 1000, 1200), 'Mid'),
    ('wolfrun-ruins-moss-ground-5', 'moss.kit.ground-mat', None, (-9675, 0, 3790), 0, (1100, 1000, 1000), 'Mid'),
    ('wolfrun-ruins-moss-ground-6', 'moss.kit.ground-mat', None, (-9300, 0, 5620), 160, (1100, 1000, 1000), 'Mid'),
    ('wolfrun-ruins-moss-ground-7', 'moss.kit.scatter', None, (-10500, 0, 4500), 80, (1200, 1000, 1200), 'Mid'),
    ('wolfrun-ruins-moss-ground-8', 'moss.kit.scatter', None, (-8600, 0, 4400), 250, (1000, 1000, 1000), 'Mid'),
    ('wolfrun-ruins-ivy-ground-1', 'ivy.kit.ground-creeper', None, (-10100, 0, 3810), 180, (900, 1000, 800), 'Mid'),
    ('wolfrun-ruins-ivy-ground-2', 'ivy.kit.ground-creeper', None, (-8560, 0, 5650), 200, (800, 1000, 700), 'Mid'),
    # Creepers closing the precinct's corners and the gaps in its walls. (The woods' bushes are
    # the scenery's own, one placement per prop, so the ruins add none.)
    ('wolfrun-ruins-ivy-ground-3', 'ivy.kit.ground-creeper', None, (-10480, 0, 3950), 40, (1000, 1000, 900), 'Mid'),
    ('wolfrun-ruins-ivy-ground-4', 'ivy.kit.ground-creeper', None, (-10520, 0, 5480), 250, (900, 1000, 800), 'Mid'),
    ('wolfrun-ruins-ivy-ground-5', 'ivy.kit.ground-creeper', None, (-9550, 0, 5720), 190, (900, 1000, 800), 'Mid'),
    ('wolfrun-ruins-ivy-ground-6', 'ivy.kit.ground-creeper', None, (-8640, 0, 4060), 10, (800, 1000, 700), 'Mid'),
]


def context():
    if not CONTEXT.exists():
        raise SystemExit(f'{CONTEXT} is missing; export the site context first (see the docstring)')
    return json.loads(CONTEXT.read_text())


def sample(site, x, z):
    """The physical ground and the drawn surface at a point, units."""
    column = round((x - site['origin'][0]) / site['step'])
    row = round((z - site['origin'][1]) / site['step'])
    if not (0 <= column < site['columns'] and 0 <= row < site['rows']):
        raise SystemExit('the site context does not cover the ruins; widen HALF')
    index = row * site['columns'] + column
    return site['ground'][index], site['surface'][index]


def lowest(site, centre, half_extents, yaw):
    """The lowest ground or drawn surface under a footprint, units."""
    c, s = math.cos(math.radians(yaw)), math.sin(math.radians(yaw))
    hx, hz = half_extents
    low = None
    steps = 6
    for i in range(steps + 1):
        for j in range(steps + 1):
            x, z = -hx + 2 * hx * i / steps, -hz + 2 * hz * j / steps
            height = min(sample(site, centre[0] + (c * x + s * z) * UNITS,
                                centre[1] + (-s * x + c * z) * UNITS))
            low = height if low is None else min(low, height)
    return low


def yaw_units(degrees):
    return round(degrees % 360 / 360 * 65536) % 65536


def placements(site):
    out, frames = [], {}
    collider = FIRST_COLLIDER
    for name, asset, (x, z), yaw, scale, sink, tilt in STONE:
        half = FOOTPRINTS[asset]
        foot = lowest(site, (x, z), (half[0] * scale[0] / 1000, half[1] * scale[2] / 1000), yaw)
        placed = {'id': name, 'asset': asset, 'position': [x, foot - sink, z],
                  'yaw': yaw_units(yaw), 'scale': list(scale), 'collider': collider}
        collider += 1
        if tilt:
            placed['tilt'] = [round(t / 360 * 65536) for t in tilt]
        out.append(placed)
        frames[name] = (placed['position'], yaw, scale)
    for name, asset, parent, offset, yaw, scale, cull in GROWTH:
        if parent is None:
            x, _, z = offset
            position = [x, sample(site, x, z)[1], z]
            degrees = yaw
        else:
            (px, py, pz), parent_yaw, parent_scale = frames[parent]
            ox, oy, oz = (o * s / 1000 for o, s in zip(offset, parent_scale))
            c, s = math.cos(math.radians(parent_yaw)), math.sin(math.radians(parent_yaw))
            x = px + round((c * ox + s * oz) * UNITS)
            z = pz + round((-s * ox + c * oz) * UNITS)
            # Growth on the ground beside a piece stands on that ground, not the piece's foot.
            y = py + round(oy * UNITS) if oy > 0 else sample(site, x, z)[1]
            position = [x, y, z]
            degrees = parent_yaw + yaw
        placed = {'id': name, 'asset': asset, 'position': position, 'yaw': yaw_units(degrees),
                  'scale': list(scale)}
        if cull:
            placed['cull'] = cull
        out.append(placed)
    return out + ground_cover(site)


# --- Ground cover ------------------------------------------------------------------------------
# The meadow kit's grass and flowers and the river stones' bed stones as ground detail (drawn
# within 60 m, rooted on the drawn surface): clumped by a noise field, thick at the feet of the
# stone and the trunks, thin and dry on the trodden way, with flowers in the sunny middle.
COVER = (-11000, 3650, -7650, 5850)  # x0, z0, x1, z1 in units
COVER_STEP = 70
GRASS_SHADE = ['greyhaven-meadow.kit.grass-clump', 'greyhaven-meadow.kit.grass-tall',
               'greyhaven-meadow.kit.grass-short', 'greyhaven-meadow.kit.grass-clump']
GRASS_OPEN = ['greyhaven-meadow.kit.grass-short', 'greyhaven-meadow.kit.grass-clump',
              'greyhaven-meadow.kit.grass-short',
              'greyhaven-meadow.kit.grass-tall']
GRASS_WAY = ['greyhaven-meadow.kit.grass-dry', 'greyhaven-meadow.kit.grass-short']
FLOWERS = ['greyhaven-meadow.kit.flowers-white', 'greyhaven-meadow.kit.flowers-yellow',
           'greyhaven-meadow.kit.flowers-mixed', 'greyhaven-meadow.kit.flowers-white']
STONES = ['river-stones.kit.bed-1', 'river-stones.kit.bed-2']


def mix(*values):
    """A stable 64-bit hash of integers (splitmix64 steps)."""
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


def obstacles(site):
    """The stone's footprints (oriented boxes, metres) and the trunks (circles, units)."""
    boxes = []
    for _, asset, (x, z), yaw, scale, _, tilt in STONE:
        hx, hz = FOOTPRINTS[asset]
        if tilt:  # a drum or urn on its side lies along its own X
            hx, hz = 1.1, 0.55
        boxes.append((x, z, math.radians(yaw), hx * scale[0] / 1000, hz * scale[2] / 1000))
    trunks = [(b['centre'][0], b['centre'][2], b['half'][0]) for b in site['bodies']
              if b['half'][0] == b['half'][2] and b['half'][0] < 70 and b['half'][1] == 250]
    return boxes, trunks


def clearance(boxes, trunks, x, z):
    """Metres from (x, z) to the nearest stone footprint and to the nearest trunk's bark."""
    stone = math.inf
    for bx, bz, turn, hx, hz in boxes:
        dx, dz = (x - bx) / UNITS, (z - bz) / UNITS
        c, s = math.cos(turn), math.sin(turn)
        # Into the piece's frame: the inverse of +Z turning toward +X.
        lx, lz = c * dx - s * dz, s * dx + c * dz
        ox, oz = max(abs(lx) - hx, 0), max(abs(lz) - hz, 0)
        inside = abs(lx) <= hx and abs(lz) <= hz
        stone = min(stone, -1 if inside else math.hypot(ox, oz))
    bark = min((math.hypot(x - tx, z - tz) - r) / UNITS for tx, tz, r in trunks) if trunks else math.inf
    return stone, bark


def ground_cover(site):
    boxes, trunks = obstacles(site)
    x0, z0, x1, z1 = COVER
    out = []
    for i in range((x1 - x0) // COVER_STEP + 1):
        for j in range((z1 - z0) // COVER_STEP + 1):
            x = x0 + i * COVER_STEP + round((unit(1, i, j) - 0.5) * COVER_STEP * 0.9)
            z = z0 + j * COVER_STEP + round((unit(2, i, j) - 0.5) * COVER_STEP * 0.9)
            stone, bark = clearance(boxes, trunks, x, z)
            if stone < 0.12 or bark < 0.2:
                continue
            on_way = abs(z - AXIS_Z) < 140 and TOMB_X + 300 < x < GATE_X + 100
            patch = noise(x, z, 380, 7)
            # Thick where the stone and trunks shelter it, thin on the way, clumped elsewhere.
            density = 0.18 + 0.75 * patch ** 1.6
            if stone < 1.2 or bark < 1.8:
                density = max(density, 0.85)
            if on_way:
                density *= 0.3
            pick = unit(3, i, j)
            if pick > density:
                continue
            kind = unit(4, i, j)
            if stone < 1.6 and kind < 0.05:
                asset, scale = STONES[mix(5, i, j) % 2], 450 + int(unit(6, i, j) * 400)
            elif not on_way and stone > 1.8 and bark > 2.0 and noise(x, z, 260, 11) > 0.62 and kind < 0.45:
                asset, scale = FLOWERS[mix(5, i, j) % len(FLOWERS)], 800 + int(unit(6, i, j) * 400)
            else:
                pool = GRASS_WAY if on_way else GRASS_SHADE if (stone < 1.2 or bark < 1.8) else GRASS_OPEN
                asset = pool[mix(5, i, j) % len(pool)]
                scale = 700 + int(unit(6, i, j) * 450)
            out.append({'id': f'wolfrun-ruins:cover:{i}:{j}', 'asset': asset, 'position': [x, 0, z],
                        'yaw': mix(7, i, j) % 65536, 'scale': [scale] * 3, 'groundDetail': True})
    return out


def write(placed):
    lines = ['{', '  "version": 1,', '  "area": "wolfrun-ruins",', '  "placements": [']
    lines += ['    ' + json.dumps(p, separators=(',', ':')) + (',' if i + 1 < len(placed) else '')
              for i, p in enumerate(placed)]
    lines += ['  ]', '}']
    OUT.write_text('\n'.join(lines) + '\n')
    solid = sum('collider' in p for p in placed)
    print(f'Wrote {len(placed)} placements, colliders {FIRST_COLLIDER}-'
          f'{FIRST_COLLIDER + solid - 1}, into {OUT.relative_to(ROOT)}')


if __name__ == '__main__':
    write(placements(context()))
