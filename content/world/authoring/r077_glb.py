"""Indexed, vertex-coloured geometry and tiled GPU instances for the r077 review GLB."""
from collections import defaultdict
import json
import struct

import numpy as np


def linear(rgb):
    rgb = np.asarray(rgb, dtype=float)
    return np.where(rgb <= 0.04045, rgb / 12.92, ((rgb + 0.055) / 1.055) ** 2.4)


class Scene:
    """The subset of binary glTF used by the review scene: indexed colours and shared meshes."""

    def __init__(self):
        self.binary = bytearray()
        self.doc = {
            "asset": {"version": "2.0", "generator": "MMORPG r077 candidate"},
            "scene": 0,
            "scenes": [{"name": "r077 wooded quarry and coppice candidate", "nodes": []}],
            "nodes": [], "meshes": [], "accessors": [], "bufferViews": [],
            "materials": [
                {"name": "Matte surfaces", "pbrMetallicRoughness": {
                    "metallicFactor": 0, "roughnessFactor": 0.96}},
                {"name": "Water", "pbrMetallicRoughness": {
                    "metallicFactor": 0, "roughnessFactor": 0.27}},
            ],
        }

    def accessor(self, values, dtype, kind, component, target=None):
        values = np.asarray(values, dtype=dtype)
        self.binary.extend(bytes(-len(self.binary) % 4))
        view = {"buffer": 0, "byteOffset": len(self.binary), "byteLength": values.nbytes}
        if target is not None:
            view["target"] = target
        self.binary.extend(values.tobytes())
        accessor = {"bufferView": len(self.doc["bufferViews"]), "componentType": component,
                    "count": len(values), "type": kind}
        self.doc["bufferViews"].append(view)
        if kind != "VEC4" and component == 5126:
            accessor["min"] = values.min(0).tolist()
            accessor["max"] = values.max(0).tolist()
        self.doc["accessors"].append(accessor)
        return len(self.doc["accessors"]) - 1

    def mesh(self, name, vertices, faces, colours, material=0):
        if not len(faces):
            return None
        faces = np.asarray(faces, dtype=np.intp)
        vertices = np.asarray(vertices, dtype=float)
        colours = np.broadcast_to(colours, vertices.shape)
        used, indices = np.unique(faces.ravel(), return_inverse=True)
        positions = vertices[used]
        faces = indices.reshape(-1, 3)
        p = positions[faces]
        cross = np.cross(p[:, 1] - p[:, 0], p[:, 2] - p[:, 0])
        normals = np.zeros_like(positions)
        for column in faces.T:
            np.add.at(normals, column, cross)
        lengths = np.linalg.norm(normals, axis=1)
        normals[lengths == 0] = (0, 1, 0)
        normals /= np.where(lengths > 0, lengths, 1)[:, None]
        rgb = np.rint(np.clip(linear(colours[used]), 0, 1) * 65535).astype("<u2")
        rgba = np.c_[rgb, np.full(len(rgb), 65535, dtype="<u2")]
        primitive = {"attributes": {
            "POSITION": self.accessor(positions, "<f4", "VEC3", 5126, 34962),
            "NORMAL": self.accessor(normals, "<f4", "VEC3", 5126, 34962),
            "COLOR_0": self.accessor(rgba, "<u2", "VEC4", 5123, 34962),
        }, "indices": self.accessor(indices, "<u4", "SCALAR", 5125, 34963), "material": material}
        self.doc["accessors"][primitive["attributes"]["COLOR_0"]]["normalized"] = True
        self.doc["meshes"].append({"name": name, "primitives": [primitive]})
        return len(self.doc["meshes"]) - 1

    def node(self, name, mesh, **fields):
        if mesh is None:
            return
        self.doc["scenes"][0]["nodes"].append(len(self.doc["nodes"]))
        self.doc["nodes"].append({"name": name, "mesh": mesh, **fields})

    def instances(self, name, mesh, placements):
        # Split GPU instance groups by 512 m blocks so a viewer can cull distant groups.
        groups = defaultdict(list)
        for x, y, z, yaw, sx, sy, sz in placements:
            groups[int(np.floor(x / 512)), int(np.floor(z / 512))].append((x, y, z, yaw, sx, sy, sz))
        for (ix, iz), values in sorted(groups.items()):
            values = np.asarray(values)
            if len(values) == 1:
                x, y, z, yaw, sx, sy, sz = values[0]
                self.node(name, mesh, translation=[x, y, z],
                          rotation=[0, np.sin(yaw / 2), 0, np.cos(yaw / 2)], scale=[sx, sy, sz])
                continue
            origin = np.array([ix * 512, 0, iz * 512])
            offsets = values[:, :3] - origin
            zeros = np.zeros(len(values))
            yaw = values[:, 3] * 0.5
            rotations = np.c_[zeros, np.sin(yaw), zeros, np.cos(yaw)]
            attributes = {
                "TRANSLATION": self.accessor(offsets, "<f4", "VEC3", 5126, 34962),
                "ROTATION": self.accessor(rotations, "<f4", "VEC4", 5126, 34962),
                "SCALE": self.accessor(values[:, 4:], "<f4", "VEC3", 5126, 34962),
            }
            extension = "EXT_mesh_gpu_instancing"
            self.doc["extensionsUsed"] = self.doc["extensionsRequired"] = [extension]
            self.node(f"{name} / {ix}, {iz}", mesh, translation=origin.tolist(),
                      extensions={extension: {"attributes": attributes}})

    def write(self, path):
        self.binary.extend(bytes(-len(self.binary) % 4))
        self.doc["buffers"] = [{"byteLength": len(self.binary)}]
        document = json.dumps(self.doc, ensure_ascii=False, separators=(",", ":"), allow_nan=False).encode()
        document += b" " * (-len(document) % 4)
        with path.open("wb") as stream:
            stream.write(struct.pack("<4sII", b"glTF", 2, 28 + len(document) + len(self.binary)))
            stream.write(struct.pack("<I4s", len(document), b"JSON"))
            stream.write(document)
            stream.write(struct.pack("<I4s", len(self.binary), b"BIN\x00"))
            stream.write(self.binary)


class Geometry:
    def __init__(self):
        self.vertices = []
        self.faces = []
        self.colours = []

    def add(self, vertices, faces, colour):
        offset = len(self.vertices)
        vertices = np.asarray(vertices, dtype=float)
        self.vertices.extend(vertices)
        self.faces.extend(np.asarray(faces) + offset)
        self.colours.extend(np.broadcast_to(colour, vertices.shape))

    def quad(self, vertices, colour):
        self.add(vertices, [[0, 1, 2], [0, 2, 3]], colour)

    def mesh(self, scene, name):
        return scene.mesh(name, self.vertices, self.faces, self.colours)
