"""Exploratory town residents: visible review figures and street-bound routines."""

from collections import defaultdict
import heapq
import hashlib
import re
import math

import numpy as np

from r077_glb import Geometry
from r077_scene import box, tube


def _key(point):
    return tuple(float(v) for v in point)


def street_route(streets, start, end):
    graph = defaultdict(list)
    for street in streets:
        for a, b in zip(street, street[1:]):
            a, b = _key(a), _key(b)
            length = math.dist(a, b)
            if length:
                graph[a].append((b, length))
                graph[b].append((a, length))
    start, end = _key(start), _key(end)
    pending, distance, previous = [(0.0, start)], {start: 0.0}, {}
    while pending:
        cost, here = heapq.heappop(pending)
        if cost != distance[here]:
            continue
        if here == end:
            path = [here]
            while here != start:
                here = previous[here]
                path.append(here)
            return list(reversed(path))
        for there, length in sorted(graph[here]):
            candidate = cost + length
            if candidate < distance.get(there, math.inf):
                distance[there], previous[there] = candidate, here
                heapq.heappush(pending, (candidate, there))
    raise ValueError('Town door and square are not connected by streets')


def _dry(grid, surface, route):
    water = np.asarray(grid['water'], dtype=bool)
    for a, b in zip(route, route[1:]):
        count = max(2, math.ceil(math.dist(a, b) / (surface.cell / 3)) + 1)
        points = np.linspace(a, b, count)
        r, c, _, _ = surface.cell_position(points[:, 0], points[:, 2])
        if np.any(water[r, c]):
            return False
    return True


def _direction(dx, dz):
    return ('east' if dx > 0 else 'west') if abs(dx) > abs(dz) else ('south' if dz > 0 else 'north')


def place_residents(grid, land, surface, town, cave):
    """Place review residents on the door-to-square street graph, with return paths reversible."""
    square = town['square']
    end = [square['x'], square['y'], square['z']]
    quarry = next((site for site in land['sites'] if site['kind'] == 'quarry'), None)
    quarry_direction = _direction(quarry['x'] - square['x'], quarry['z'] - square['z']) if quarry else None
    cave_direction = None
    if cave and 'mouth' in cave:
        cave_direction = _direction(cave['mouth'][0] - square['x'], cave['mouth'][2] - square['z'])
    roles = {
        'forge': ('Smith', 'The forge stands by this street. The crews bring stone from the quarry; charcoal supplies the forge.'),
        'hall': ('Steward', 'The hall is along this street. Follow the haul track out of town towards the workings.'),
        'storehouse': ('Storekeeper', 'The storehouse holds supplies for the working crews.'),
        'house': ('Resident', 'The square is a good place to meet people and find the haul track.'),
    }
    residents = []
    for building in town['buildings']:
        kind = building['kind']
        if kind not in roles:
            continue
        path = street_route(town['streets'], building['door'], end)
        if len(path) < 2 or not _dry(grid, surface, path):
            continue
        role, dialogue = roles[kind]
        household = {
            'house-02': ('Quarry worker', 'I dress stone at the quarry and bring finished blocks back along the haul track.'),
            'house-04': ('Charcoal burner', 'I tend the charcoal workings in the woods. The forge needs a steady supply of fuel.'),
            'house-05': ('Woodcutter', 'I cut coppice for the charcoal burners and leave the stools to grow again.'),
            'house-06': ('Carter', 'I carry stone and supplies between the workings, storehouse and town along the haul tracks.'),
        }
        if building['id'] in household:
            role, dialogue = household[building['id']]
        if kind == 'storehouse' and quarry_direction:
            dialogue += f' A quarry lies {quarry_direction} of town.'
        if kind == 'hall' and cave_direction:
            dialogue += f' The cave and hill lie {cave_direction} of the square.'
        building_id = re.sub(r'[^a-z0-9_]+', '_', building['id'].lower()).strip('_')
        ident = 'resident_' + building_id
        names = ('Alden', 'Bryn', 'Cora', 'Dara', 'Edwin', 'Faye', 'Gareth', 'Hilda',
                 'Ivor', 'Jory', 'Mara', 'Nell', 'Orin', 'Rowan', 'Tessa', 'Wren')
        name_index = int.from_bytes(hashlib.sha256(building['id'].encode()).digest()[:4], 'big') % len(names)
        assigned = {'forge-01': 'Cora', 'house-02': 'Orin', 'storehouse-03': 'Rowan',
                    'house-04': 'Faye', 'house-05': 'Edwin', 'house-06': 'Nell', 'hall-07': 'Dara'}
        residents.append({'id': ident, 'name': assigned.get(building['id'], names[name_index]), 'role': role,
                          'dialogue': dialogue, 'route': [list(p) for p in path]})
    return residents


def _figure(role):
    shape = Geometry()
    tunics = {'Smith': (0.33, 0.30, 0.27), 'Steward': (0.35, 0.35, 0.42),
              'Storekeeper': (0.43, 0.37, 0.26), 'Resident': (0.32, 0.40, 0.31),
              'Quarry worker': (.40, .37, .31), 'Charcoal burner': (.25, .31, .29),
              'Woodcutter': (.34, .41, .26), 'Carter': (.34, .35, .45)}
    cloth = tunics[role]
    skin, dark = (0.68, 0.48, 0.35), (0.22, 0.19, 0.17)
    # Tapered layered body and limbs keep the figures legible at walking scale.
    tube(shape, (0, .79, 0), (0, 1.38, 0), .20, .24, cloth, sides=8)
    tube(shape, (0, 1.38, 0), (0, 1.48, 0), .24, .12, cloth, sides=8)
    tube(shape, (0, 1.47, 0), (0, 1.55, 0), .07, .07, skin, sides=8)
    from r077_scene import lobe
    lobe(shape, (0, 1.67, 0), (.135, .16, .12), skin, np.random.default_rng(42))
    tube(shape, (0, 1.76, -.015), (0, 1.82, -.015), .13, .09, dark, sides=8)
    # Front-facing features sit just proud of the low-poly face.
    for side in (-1, 1):
        box(shape, (side * .055, 1.69, .113), (.026, .022, .024), dark)
        box(shape, (side * .055, 1.726, .109), (.045, .012, .018), dark)
    box(shape, (0, 1.65, .125), (.028, .045, .036), (0.73, .50, .36))
    box(shape, (0, 1.611, .111), (.054, .012, .018), (0.34, .20, .17))
    box(shape, (0, .85, .01), (.39, .075, .32), dark)
    box(shape, (0, .85, .177), (.07, .065, .035), (.69, .57, .36))
    for side in (-1, 1):
        tube(shape, (side * .12, .78, 0), (side * .13, .12, 0), .10, .075, dark)
        box(shape, (side * .13, .08, .04), (.16, .16, .30), dark)
        tube(shape, (side * .24, 1.34, 0), (side * .33, .91, 0), .09, .06, cloth)
        tube(shape, (side * .33, .91, 0), (side * .33, .84, 0), .06, .05, skin)
    if role == 'Smith':
        box(shape, (0, 1.01, .17), (.34, .57, .035), (0.33, .22, .15))
        box(shape, (.23, .79, .10), (.10, .34, .10), (0.35, .23, .13))
        box(shape, (.23, .61, .10), (.24, .10, .12), (0.39, .39, .37))
    elif role == 'Storekeeper':
        box(shape, (.28, .87, .04), (.23, .29, .15), (0.44, .29, .16))
        tube(shape, (0, 1.79, 0), (0, 1.86, 0), .18, .12, (0.43, .32, .20), sides=8)
    elif role == 'Steward':
        tube(shape, (0, 1.80, 0), (0, 1.88, 0), .18, .11, dark, sides=8)
        box(shape, (-.30, 1.01, .08), (.16, .25, .055), (0.72, .63, .42))
    elif role == 'Quarry worker':
        box(shape, (.28, .85, .06), (.11, .43, .11), (.39, .27, .16))
        box(shape, (.28, .65, .06), (.30, .11, .13), (.43, .43, .41))
        box(shape, (0, 1.02, .16), (.33, .46, .025), (.47, .39, .29))
    elif role == 'Charcoal burner':
        tube(shape, (0, 1.79, 0), (0, 1.88, 0), .18, .10, (.24, .24, .21), sides=8)
        box(shape, (.28, .88, .04), (.20, .28, .17), (.28, .23, .17))
    elif role == 'Woodcutter':
        box(shape, (.28, .89, .04), (.09, .43, .09), (.40, .27, .15))
        box(shape, (.31, .69, .04), (.22, .12, .09), (.46, .47, .43))
    elif role == 'Carter':
        box(shape, (0, 1.24, .15), (.38, .11, .04), (.65, .54, .33))
        tube(shape, (0, 1.79, 0), (0, 1.86, 0), .19, .13, (.38, .30, .21), sides=8)
    return shape


def add_residents(scene, residents):
    """Create one addressable world-positioned glTF node per resident."""
    meshes = {}
    for resident in residents:
        role = resident['role']
        if role not in meshes:
            meshes[role] = _figure(role).mesh(scene, f'{role} figure')
        scene.node(resident['id'], meshes[role], translation=resident['route'][0])
