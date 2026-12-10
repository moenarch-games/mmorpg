"""Place published rock and undergrowth models around working edges."""
import numpy as np


# Game-space exclusion radii, including the complete textured canopies (metres).
SCATTER = (
    ("limestone-rocks.kit", "limestone-rocks.kit.outcrop-1", 7.1),
    ("limestone-rocks.kit", "limestone-rocks.kit.outcrop-2", 5.6),
    ("limestone-rocks.kit", "limestone-rocks.kit.scree-1", 4.3),
    ("limestone-rocks.kit", "limestone-rocks.kit.scree-2", 2.7),
    ("greyhaven.nature", "greyhaven.nature.bush.1", 1.0),
    ("greyhaven.nature", "greyhaven.nature.bush.2", 1.2),
    ("greyhaven.nature", "greyhaven.nature.bush.3", 0.8),
)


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


def add_kit(scene, surface, grid, land, seed):
    rng = np.random.default_rng(seed)
    placements = [[] for _ in SCATTER]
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
            footprint = SCATTER[variant][2] * size
            if distance < radius + footprint or not _clear(x, z, paths, 3 + footprint):
                continue
            if any(np.hypot(x - cx, z - cz) < radius + footprint for cx, cz, radius in clearings):
                continue
            if any(np.hypot(x - px, z - pz) < footprint + other for px, pz, other in occupied):
                continue
            occupied.append((x, z, footprint))
            y = float(surface.height_at(x, z)) - (0.25 if variant < 4 else 0.03)
            placements[variant].append((x, y, z, rng.uniform(-np.pi, np.pi), size, size, size))
    for (bundle, asset, _), batch in zip(SCATTER, placements):
        scene.model_instances(f"scenery/{bundle}/scenes/{asset}/default.gltf", asset, batch)
    return sum(map(len, placements))
