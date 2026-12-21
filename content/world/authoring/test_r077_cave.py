"""Exercise the exported entrance and walk surfaces on synthetic atlas relief."""

import unittest

import numpy as np
import shapely

from r077_cave import add_cave, footprint, place_cave
from r077_surface import Surface
from r077_kit import SCATTER, add_hill_scrub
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
        self.batches = {}

    def model_instances(self, path, name, placements):
        self.batches[path] = placements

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
        kit = {"modules": [{"part": "entrance", "asset": "tunnel.gltf", "offset": [0, 0, 4.0], "yaw": np.pi},
                           {"part": "chamber", "asset": "room.gltf", "offset": [0, 0, 13.8], "yaw": np.pi}],
               "stations": np.linspace(0, 13.8, 57), "floor": np.zeros(57), "headroom": 2.8,
               "mouthWidth": 4, "chamberWidth": 12,
               "cutout": np.array([[-2, 0], [2, 0], [2, 18], [-2, 18], [-2, 0]])}
        cave = place_cave(grid, land, surface, town, kit)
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
        support = add_cave(scene, surface, cave)
        counts = add_hill_scrub(scene, support, cave, 77)
        self.assertTrue(any("bush" in key for key in counts))
        self.assertTrue(any("outcrop" in key for key in counts))
        trails = shapely.MultiLineString([np.asarray(cave[key])[:, [0, 2]] for key in ("path", "summitPath")])
        radii = {asset: r for _, asset, r in SCATTER}
        for path, group in scene.batches.items():
            asset = path.split("/")[-2]
            for x0, y0, z0, _, scale, _, _ in group:
                self.assertGreater(trails.distance(shapely.Point(x0, z0)), radii[asset] * scale + 1.34)
                low, high = np.array([x0, y0 - 0.01, z0]), np.array([x0, y0 + scale, z0])
                self.assertTrue(len(intersections(low, high, support)))

        self.assertEqual(scene.materials, {"cave-01 hillside": "forest", "Summit grass": "grass",
                                          "cave-01 approach": "path", "cave-01 summit footpath": "path"})
        roof = scene.parts["cave-01 hillside"]
        approach = scene.parts["cave-01 approach"]
        self.assertNotIn("cave-01 approach and floor", scene.parts)
        self.assertEqual(scene.models["cave-01 module entrance"][0], "tunnel.gltf")
        self.assertEqual(scene.models["cave-01 module chamber"][0], "room.gltf")
        lantern_path, lantern = scene.models["cave-01 lantern post"]
        self.assertIn("settlement.props.lantern-post", lantern_path)
        camp_posts = [transform for name, (_, transform) in scene.models.items() if "survey post" in name]
        self.assertEqual(len(camp_posts), 3)
        route = np.asarray(cave["path"])
        delta = np.diff(route[cave["mouthIndex"]:], axis=0)
        self.assertTrue(np.allclose(delta[:, 1], 0))
        feet = route[cave["mouthIndex"]]
        self.assertTrue(len(intersections(feet - [0, 0.02, 0], feet + [0, 0.02, 0], approach)))

        terrain_scene = MeshReader()
        full_grid = {**grid, "mask": np.ones_like(water), "slope": np.zeros_like(x)}
        surface.add_terrain(terrain_scene, full_grid, [cave["terrainCutout"]])
        terrain = terrain_scene.parts["Atlas relief"]
        for feet in route[cave["mouthIndex"] + 2:]:
            self.assertFalse(len(intersections(feet - [0, 1, 0], feet + [0, 1, 0], terrain)))
            self.assertFalse(len(intersections(feet + [0, 0.02, 0], feet + [0, 2.4, 0], roof)))

        track_line = shapely.LineString(route[:, [0, 2]])
        for post in camp_posts:
            x, _, z = post["translation"]
            self.assertGreater(track_line.distance(shapely.Point(x, z)), 0.6 + 1.12 * post["scale"][0])
        x, _, z = lantern["translation"]
        self.assertGreater(track_line.distance(shapely.Point(x, z)), 0.6 + 0.71 * lantern["scale"][0])
        summit = np.asarray(cave["summit"])
        self.assertTrue(len(intersections(summit - [0, 0.01, 0], summit + [0, 0.01, 0], roof)))
        trail = scene.parts["cave-01 summit footpath"]
        for feet in np.asarray(cave["summitPath"])[5::11]:
            self.assertTrue(len(intersections(feet - [0, 0.18, 0], feet + [0, 0.12, 0], trail)))
