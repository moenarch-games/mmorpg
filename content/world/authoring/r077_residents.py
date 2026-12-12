"""Exploratory town residents: visible review figures and street-bound routines."""

from collections import defaultdict
import heapq
import hashlib
import re
import math

import numpy as np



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
        rig, outfit = OUTFITS[role]
        bundle = f'humanoid.ranger.{rig}'
        model = f'characters/{bundle}/{bundle}.outfit.{outfit}.gltf'
        residents.append({'id': ident, 'name': assigned.get(building['id'], names[name_index]), 'role': role,
                          'rig': rig, 'model': model, 'dialogue': dialogue, 'route': [list(p) for p in path]})
    return residents


# Asset Tooling's published dressed composites include the body, hair, clothing and
# their original materials. These are review casting choices, not canonical outfits.
OUTFITS = {
    'Smith': ('female', 'tanner'),
    'Quarry worker': ('male', 'farmer'),
    'Charcoal burner': ('male', 'farmer'),
    'Woodcutter': ('male', 'farmer'),
    'Carter': ('male', 'innkeeper'),
    'Storekeeper': ('male', 'innkeeper'),
    'Steward': ('male', 'innkeeper'),
    'Resident': ('male', 'farmer'),
}


def add_residents(scene, residents):
    """Place published dressed figures under individually addressable resident nodes."""
    for resident in residents:
        scene.model(resident['model'], resident['id'], translation=resident['route'][0])
