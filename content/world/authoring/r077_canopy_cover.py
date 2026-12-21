"""Estimate ground exposure from published, placed foliage crowns."""

from pathlib import Path
from typing import NamedTuple

import numpy as np
import shapely


class TreeExtent(NamedTuple):
    radius: float
    height: float


def tree_extent(path):
    """Measure the complete tree mesh from the published root coordinate frame."""
    import trimesh

    mesh = trimesh.load_scene(path, skip_materials=True, process=False).to_mesh()
    radius = np.linalg.norm(mesh.vertices[:, [0, 2]], axis=1).max(initial=0)
    height = np.ptp(mesh.vertices[:, 1]) if len(mesh.vertices) else 0
    if not np.isfinite((radius, height)).all() or min(radius, height) <= 0:
        raise ValueError(f"Invalid tree extents in {path}")
    return TreeExtent(float(radius), float(height))


def foliage_bounds(path):
    """Measure horizontal foliage extents in tree-root coordinates."""
    import trimesh

    scene = trimesh.load_scene(path, merge_primitives=False, process=False)
    points = []
    for node in scene.graph.nodes_geometry:
        transform, geometry = scene.graph[node]
        mesh = scene.geometry[geometry]
        material = getattr(mesh.visual, "material", None)
        name = (getattr(material, "name", None) or "").lower()
        if any(role in name for role in ("leaves", "foliage", "needles")):
            points.append(trimesh.transform_points(mesh.vertices, transform)[:, [0, 2]])
    if not points:
        raise ValueError(f"No foliage geometry for canopy exposure in {path}")
    vertices = np.concatenate(points)
    bounds = np.array([vertices.min(axis=0), vertices.max(axis=0)])
    if not np.isfinite(bounds).all() or np.any(bounds[0] >= bounds[1]):
        raise ValueError(f"Invalid foliage extents in {path}")
    return bounds


class CanopyCover:
    """Vertical exposure proxy using oriented crown ellipses and a soft edge."""

    @classmethod
    def from_woodland(cls, public, batches):
        bounds_by_model = {}
        ellipses = []
        for path, placements in batches:
            # Use the same leafy source for a specimen at any rendering LOD.
            source = (Path(public) / path).with_name("lod1.gltf")
            if source not in bounds_by_model:
                bounds_by_model[source] = foliage_bounds(source)
            lower, upper = bounds_by_model[source]
            ellipses.append(cls._placed_ellipses(placements, lower, upper))
        return cls(np.concatenate(ellipses) if ellipses else ())

    @staticmethod
    def _placed_ellipses(placements, lower, upper):
        x, _, z, yaw, sx, _, sz = np.asarray(placements).T
        center = (lower + upper) / 2
        radii = (upper - lower) / 2
        cos, sin = np.cos(yaw), np.sin(yaw)
        lx, lz = center[0] * sx, center[1] * sz
        return np.column_stack((x + cos * lx + sin * lz, z - sin * lx + cos * lz,
                                radii[0] * sx, radii[1] * sz, yaw))

    def __init__(self, ellipses=()):
        self.x, self.z, self.rx, self.rz, yaw = np.asarray(ellipses, dtype=float).reshape(-1, 5).T
        self.cos, self.sin = np.cos(yaw), np.sin(yaw)
        # AABB of each rotated ellipse for index lookup, followed by the exact
        # ellipse test in local coordinates for every returned pair.
        dx = np.hypot(self.rx * self.cos, self.rz * self.sin)
        dz = np.hypot(self.rx * self.sin, self.rz * self.cos)
        self.index = shapely.STRtree(shapely.box(self.x - dx, self.z - dz, self.x + dx, self.z + dz))

    def exposure(self, x, z):
        if not len(self.x) or not len(x):
            return np.ones(len(x))
        query, crown = self.index.query(shapely.points(x, z))
        # Canonical pair order makes the floating-point reduction independent
        # of STRtree traversal order.
        order = np.lexsort((crown, query))
        query, crown = query[order], crown[order]
        dx, dz = x[query] - self.x[crown], z[query] - self.z[crown]
        cos, sin = self.cos[crown], self.sin[crown]
        radius_squared = (cos * dx - sin * dz) ** 2 / self.rx[crown] ** 2
        radius_squared += (sin * dx + cos * dz) ** 2 / self.rz[crown] ** 2
        # The normalized vertical chord of an ellipsoid tapers continuously
        # to zero at the crown edge. Overlapping crowns attenuate together.
        chords = np.sqrt(np.maximum(1 - radius_squared, 0))
        return np.exp(-1.7 * np.bincount(query, weights=chords, minlength=len(x)))
