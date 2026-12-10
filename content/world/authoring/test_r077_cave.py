"""Exercise the exported entrance and walk surfaces on synthetic atlas relief."""

import unittest

import numpy as np
import shapely

from r077_cave import add_cave, footprint, place_cave
from r077_surface import Surface
from test_r077_surface import MeshReader


def intersections(start, end, triangles):
    """Return the ray fractions where this segment meets any emitted triangle."""
    direction = end - start
    edge1 = triangles[:, 1] - triangles[:, 0]
    edge2 = triangles[:, 2] - triangles[:, 0]
    crossed = np.cross(direction, edge2)
    det = np.einsum("ij,ij->i", edge1, crossed)
    offset = start - triangles[:, 0]
    tol = 1e-8
    nonparallel = np.abs(det) > tol
    divisor = np.where(nonparallel, det, 1)
    u = np.einsum("ij,ij->i", offset, crossed) / divisor
    cross = np.cross(offset, edge1)
    v = (cross @ direction) / divisor
    t = np.einsum("ij,ij->i", edge2, cross) / divisor
    hit = nonparallel & (u >= -tol) & (v >= -tol) & (u + v <= 1 + tol) & (t >= -tol) & (t <= 1 + tol)
    return t[hit]


class CaveMeshReader(MeshReader):
    def __init__(self):
        super().__init__()
        self.models = {}

    def group(self, name, **transform):
        return name

    def model(self, path, name, **transform):
        self.models[name] = (path, transform)


class CaveTests(unittest.TestCase):
    def test_enterable_arch_chamber_and_connected_summit(self):
        coords = np.arange(0., 201., 10.)
        x, z = np.meshgrid(coords, coords)
        water = (x > 145) & (z > 130)
        cover = np.where(water, 5, 1)
        grid = {"x": coords, "z": coords, "cell": 10., "height": 295 + 0.02 * x + 0.005 * z,
                "water": water, "rings": [[[0, 0], [200, 0], [200, 200], [0, 200]]]}
        track = [[65., float(z)] for z in range(25, 167)]
        land = {"lanes": [track], "sites": [], "cover": cover}
        town = {"clearings": [[48., 66., 16.]]}
        surface = Surface(grid, cover)
        cave = place_cave(grid, land, surface, town)
        self.assertIn(cave["roadAnchor"][::2], track)
        self.assertEqual(cave["path"][cave["mouthIndex"]], cave["mouth"])
        self.assertIn(cave["summitPath"][0], cave["path"])
        self.assertEqual(cave["summitPath"][-1], cave["summit"])
        self.assertGreater(cave["summit"][1] - cave["mouth"][1], 8)
        steps = np.diff(np.asarray(cave["summitPath"])[:, [0, 2]], axis=0)
        steps /= np.linalg.norm(steps, axis=1)[:, None]
        bend = np.arccos(np.clip(np.einsum("ij,ij->i", steps[:-1], steps[1:]), -1, 1))
        self.assertLess(float(np.degrees(bend.max())), 12)
        hill = footprint(cave["mouth"][::2], cave["direction"])
        self.assertTrue(shapely.Polygon(grid["rings"][0]).contains(hill))
        self.assertGreater(hill.distance(shapely.LineString(track)), 6)
        self.assertGreater(hill.distance(shapely.Point(*town["clearings"][0][:2])), 16)
        water_cells = shapely.box(x[water] - 5, z[water] - 5, x[water] + 5, z[water] + 5)
        self.assertFalse(shapely.intersects(hill, water_cells).any())

        scene = CaveMeshReader()
        add_cave(scene, surface, cave)
        roof = scene.parts["cave-01 hillside"]
        walls = scene.parts["cave-01 arch and chamber"]
        floor = scene.parts["cave-01 approach and floor"]
        ledges = scene.parts["cave-01 limestone ledges and mineral seams"]
        solids = np.vstack([roof, walls, ledges])
        lantern_path, lantern = scene.models["cave-01 lantern post"]
        self.assertIn("settlement.props.lantern-post", lantern_path)
        camp_posts = [transform for name, (_, transform) in scene.models.items() if "survey post" in name]
        self.assertEqual(len(camp_posts), 3)
        route = np.asarray(cave["path"])
        east, south = cave["direction"]
        right = np.array([south, 0, -east])
        for lateral in (-0.60, 0, 0.60):
            for height in (0.27, 1.0, 1.65):
                walking_band = route + right * lateral + [0, height, 0]
                for start, end in zip(walking_band[:-1], walking_band[1:]):
                    self.assertFalse(len(intersections(start, end, solids)))
        # Check the conservative imported prop envelopes at their actual local transforms.
        track_line = shapely.LineString(route[:, [0, 2]])
        for post in camp_posts:
            x, _, z = post["translation"]
            self.assertGreater(track_line.distance(shapely.Point(x, z)), 0.6 + 1.12 * post["scale"][0])
        x, _, z = lantern["translation"]
        self.assertGreater(track_line.distance(shapely.Point(x, z)), 0.6 + 0.71 * lantern["scale"][0])
        eye = route[cave["mouthIndex"] + 17] + [0, 1.65, 0]
        self.assertFalse(len(intersections(eye, np.asarray(cave["lantern"]), solids)))
        for feet in np.asarray(cave["path"])[cave["mouthIndex"]:]:
            self.assertTrue(len(intersections(feet - [0, 0.02, 0], feet + [0, 0.02, 0], floor)))
            self.assertFalse(len(intersections(feet + [0, 0.01, 0], feet + [0, 3.39, 0], solids)))
            self.assertTrue(len(intersections(feet + [0, 3.39, 0], feet + [0, 5.32, 0], walls)))
        summit = np.asarray(cave["summit"])
        self.assertTrue(len(intersections(summit - [0, 0.01, 0], summit + [0, 0.01, 0], roof)))
        trail = scene.parts["cave-01 summit footpath"]
        for feet in np.asarray(cave["summitPath"])[5::11]:
            self.assertTrue(len(intersections(feet - [0, 0.18, 0], feet + [0, 0.12, 0], trail)))
