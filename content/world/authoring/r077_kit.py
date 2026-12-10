"""Opt-in reuse of authored Greyhaven kit geometry in the r077 review scene.

The review scene supports vertex colours, not the source textures or alpha masks. The
adapter retains source positions, triangles and vertex colours; it does not claim to
reproduce the textured appearance of the source glTF materials.
"""

from pathlib import Path
import hashlib
import json

import numpy as np


ASSETS = (
    ('limestone-rocks.kit', 'limestone-rocks.kit.outcrop-1'),
    ('limestone-rocks.kit', 'limestone-rocks.kit.outcrop-2'),
    ('limestone-rocks.kit', 'limestone-rocks.kit.scree-1'),
    ('limestone-rocks.kit', 'limestone-rocks.kit.scree-2'),
    ('greyhaven.nature', 'greyhaven.nature.bush.1'),
    ('greyhaven.nature', 'greyhaven.nature.bush.2'),
    ('greyhaven.nature', 'greyhaven.nature.bush.3'),
)


def _accessor(doc, buffers, index):
    accessor = doc['accessors'][index]
    if 'sparse' in accessor:
        raise ValueError('Sparse glTF accessors are not supported')
    view = doc['bufferViews'][accessor['bufferView']]
    if 'EXT_meshopt_compression' in view.get('extensions', {}):
        raise ValueError('Compressed glTF buffer views are not supported')
    dtype = {5121: np.dtype('u1'), 5123: np.dtype('<u2'),
             5125: np.dtype('<u4'), 5126: np.dtype('<f4')}[accessor['componentType']]
    width = {'SCALAR': 1, 'VEC3': 3, 'VEC4': 4}[accessor['type']]
    offset = view.get('byteOffset', 0) + accessor.get('byteOffset', 0)
    stride = view.get('byteStride', dtype.itemsize * width)
    values = np.ndarray((accessor['count'], width), dtype=dtype,
                        buffer=buffers[view['buffer']], offset=offset,
                        strides=(stride, dtype.itemsize)).copy()
    if accessor.get('normalized'):
        values = values.astype(float) / np.iinfo(dtype).max
    return values


def _load(path):
    doc = json.loads(path.read_text())
    for node in doc['nodes']:
        if any(k in node for k in ('matrix', 'translation', 'rotation', 'scale')):
            raise ValueError(f'{path}: transformed nodes are not supported')
    resource_root = path.parents[2] / 'resources'
    buffers = []
    for buffer in doc['buffers']:
        file = (path.parent / buffer['uri']).resolve()
        if not file.is_relative_to(resource_root.resolve()):
            raise ValueError(f'{path}: expected a resource in the same asset bundle')
        data = file.read_bytes()
        if len(data) != buffer['byteLength'] or file.stem != hashlib.sha256(data).hexdigest():
            raise ValueError(f'{file}: kit buffer content does not match its reference')
        buffers.append(data)
    vertices, faces, colours = [], [], []
    count = 0
    for mesh in doc['meshes']:
        for primitive in mesh['primitives']:
            if primitive.get('mode', 4) != 4:
                raise ValueError(f'{path}: only triangles are supported')
            # Textured alpha-cutout foliage is cards, not solid geometry; its opaque
            # representation would produce visible rectangular sheets in this scene.
            material = doc.get('materials', [])[primitive['material']]
            if material.get('alphaMode') == 'MASK':
                continue
            positions = _accessor(doc, buffers, primitive['attributes']['POSITION'])
            indices = _accessor(doc, buffers, primitive['indices']).reshape(-1, 3)
            if 'COLOR_0' in primitive['attributes']:
                color = _accessor(doc, buffers, primitive['attributes']['COLOR_0'])[:, :3]
                # glTF vertex colors are linear; Scene.mesh accepts sRGB.
                color = np.where(color <= 0.0031308, 12.92 * color,
                                 1.055 * np.maximum(color, 0) ** (1 / 2.4) - 0.055)
            else:
                color = np.broadcast_to([0.55, 0.54, 0.48], positions.shape)
            if np.all(color > 0.99) and 'limestone-rocks.kit' in str(path):
                # The rock's white vertex colour relies on a texture the scene cannot carry.
                color = np.broadcast_to([0.63, 0.61, 0.56], positions.shape)
            vertices.append(positions)
            faces.append(indices + count)
            colours.append(color)
            count += len(positions)
    if not faces:
        raise ValueError(f'{path}: no supported solid primitives')
    return np.concatenate(vertices), np.concatenate(faces), np.concatenate(colours), buffers


def _clear(x, z, lanes, clearance):
    point = np.array([x, z])
    for lane in lanes:
        line = np.asarray(lane, dtype=float)
        if len(line) < 2:
            continue
        start, delta = line[:-1], np.diff(line, axis=0)
        length2 = np.sum(delta * delta, axis=1)
        t = np.clip(np.sum((point - start) * delta, axis=1) / np.maximum(length2, 1e-12), 0, 1)
        if np.any(np.sum((start + t[:, None] * delta - point) ** 2, axis=1) < clearance ** 2):
            return False
    return True


def add_kit(scene, surface, grid, land, public, seed):
    """Import actual kit meshes and place them at quarries and nearby woodland edges.

    ``public`` is the public directory containing scenery/. Returns asset identities,
    source content hashes and placement counts. Missing/unsupported assets fail explicitly.
    """
    root = Path(public) / 'scenery'
    meshes, identities, radii = [], [], []
    for bundle, name in ASSETS:
        path = root / bundle / 'scenes' / name / 'default.gltf'
        vertices, faces, colours, buffers = _load(path)
        meshes.append(scene.mesh(name, vertices, faces, colours))
        radii.append(float(np.hypot(vertices[:, 0], vertices[:, 2]).max()))
        digest = hashlib.sha256(path.read_bytes())
        for data in buffers:
            digest.update(data)
        identities.append({'id': name, 'sha256': digest.hexdigest(), 'triangles': len(faces)})

    rng = np.random.default_rng(seed)
    placements = [[] for _ in ASSETS]
    cover = np.asarray(land['cover'])
    mask = np.asarray(grid['mask'], dtype=bool)
    road = np.asarray(grid['road'], dtype=bool)
    town, cave = land['district']['town'], land['district']['cave']
    clearings = [*town['clearings'], *cave['clearings']]
    paths = [*land['lanes'], *(np.asarray(line)[:, [0, 2]] for line in
             [*town['streets'], cave['path'], cave['summitPath']] if line)]
    occupied = []
    for site in land['sites']:
        if site['kind'] != 'quarry':
            continue
        radius = float(site['radius'])
        for i in range(90):
            angle = rng.uniform(-np.pi, np.pi)
            distance = rng.uniform(radius * 0.72, radius * 1.8)
            x = site['x'] + np.cos(angle) * distance
            z = site['z'] + np.sin(angle) * distance
            r, c, _, _ = surface.cell_position(x, z)
            r, c = int(r), int(c)
            if not (surface.x0 <= x < surface.x0 + surface.cols * surface.cell and
                    surface.z0 <= z < surface.z0 + surface.rows * surface.cell):
                continue
            if not mask[r, c] or cover[r, c] not in (1, 2, 3) or road[max(0, r-1):r+2, max(0, c-1):c+2].any():
                continue
            variant = i % 4 if cover[r, c] == 2 else 4 + i % 3
            size = rng.uniform(0.65, 1.15) if variant < 4 else rng.uniform(1.1, 1.8)
            footprint = radii[variant] * size
            if distance < radius + footprint or not _clear(x, z, paths, 3 + footprint):
                continue
            if any(np.hypot(x - cx, z - cz) < radius + footprint for cx, cz, radius in clearings):
                continue
            if any(np.hypot(x - px, z - pz) < footprint + other for px, pz, other in occupied):
                continue
            occupied.append((x, z, footprint))
            y = float(surface.height_at(x, z)) - (0.25 if variant < 4 else 0.03)
            placements[variant].append((x, y, z, rng.uniform(-np.pi, np.pi), size, size, size))
    for identity, mesh, batch in zip(identities, meshes, placements):
        scene.instances(identity['id'], mesh, batch)
        identity['instances'] = len(batch)
    return {'assets': identities, 'instances': sum(map(len, placements)),
            'appearance': 'solid geometry and vertex colour; source textures and alpha cards omitted'}
