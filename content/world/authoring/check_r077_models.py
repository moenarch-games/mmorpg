"""Compare the composed region with its published inputs using only glTF JSON and file bytes."""

from collections import Counter, defaultdict
from hashlib import sha256
import json
from functools import lru_cache

import numpy as np


def accessor_values(doc, buffers, index, dimension):
    accessor = doc["accessors"][index]
    view = doc["bufferViews"][accessor["bufferView"]]
    offset = view.get("byteOffset", 0) + accessor.get("byteOffset", 0)
    component = {5120: "i1", 5121: "u1", 5122: "<i2", 5123: "<u2",
                 5125: "<u4", 5126: "<f4"}[accessor["componentType"]]
    dtype = np.dtype(component)
    stride = view.get("byteStride", dimension * dtype.itemsize)
    values = np.ndarray((accessor["count"], dimension), dtype, buffers[view.get("buffer", 0)], offset,
                        strides=(stride, dtype.itemsize))
    if accessor.get("normalized"):
        maximum = np.iinfo(dtype).max
        return np.maximum(values.astype(float) / maximum, -1.0)
    return values


def _digest(data):
    return sha256(data).hexdigest()


def _material(doc, primitive, images):
    """Match material roles to image content independently of glTF index renumbering."""
    mat = doc["materials"][primitive["material"]] if "material" in primitive else {}
    pbr = mat.get("pbrMetallicRoughness", {})
    textures = []
    for owner, slot in [(pbr, "baseColorTexture"), (pbr, "metallicRoughnessTexture"),
                        (mat, "normalTexture"), (mat, "emissiveTexture"), (mat, "occlusionTexture")]:
        if slot in owner:
            info = owner[slot]
            texture = doc["textures"][info["index"]]
            source = texture.get("extensions", {}).get("KHR_texture_basisu", texture)["source"]
            sampler = doc["samplers"][texture["sampler"]] if "sampler" in texture else {}
            sampling = (sampler.get("minFilter"), sampler.get("magFilter"),
                        sampler.get("wrapS", 10497), sampler.get("wrapT", 10497))
            textures.append((slot, images[source], info.get("texCoord", 0), sampling,
                             info.get("scale", 1), info.get("strength", 1),
                             json.dumps(info.get("extensions", {}), sort_keys=True)))
    return (mat.get("alphaMode", "OPAQUE"), mat.get("alphaCutoff", 0.5), mat.get("doubleSided", False),
            tuple(pbr.get("baseColorFactor", [1] * 4)), pbr.get("metallicFactor", 1),
            pbr.get("roughnessFactor", 1), tuple(mat.get("emissiveFactor", [0] * 3)), tuple(textures))


def _surface(doc, primitive, images):
    attributes = primitive["attributes"]
    accessors = doc["accessors"]
    indices = primitive.get("indices", attributes["POSITION"])
    return (tuple(sorted(attributes)), accessors[attributes["POSITION"]]["count"], accessors[indices]["count"],
            _material(doc, primitive, images))


def _geometry_hashes(doc, buffers):
    @lru_cache(maxsize=None)
    def digest(index, dimension):
        values = accessor_values(doc, buffers, index, dimension)
        return _digest(values.astype("<f8", copy=False).tobytes())
    return digest


def _draws(doc, roots, images, geometry):
    result = Counter()
    stack = list(roots)
    while stack:
        node = doc["nodes"][stack.pop()]
        stack.extend(node.get("children", []))
        if "mesh" not in node:
            continue
        batch = node.get("extensions", {}).get("EXT_mesh_gpu_instancing")
        count = doc["accessors"][next(iter(batch["attributes"].values()))]["count"] if batch else 1
        joints = len(doc["skins"][node["skin"]]["joints"]) if "skin" in node else 0
        for primitive in doc["meshes"][node["mesh"]]["primitives"]:
            layout = ()
            if geometry is not None:
                layout = (geometry(primitive["attributes"]["POSITION"], 3),
                          geometry(primitive["indices"], 1) if "indices" in primitive else None)
                colour = primitive["attributes"].get("COLOR_0")
                if colour is not None:
                    components = {"VEC3": 3, "VEC4": 4}[doc["accessors"][colour]["type"]]
                    layout += (geometry(colour, components),)
            result[(_surface(doc, primitive, images), joints, layout)] += count
    return result


def _terrain_layer(file):
    bundle = file.parents[2]
    entries = json.loads((bundle / "manifest.json").read_bytes())["assets"]
    entry, = [e for e in entries if e["path"] == file.relative_to(bundle).as_posix()]
    descriptor, = [a for e in entries for a in e["attachments"] if a["name"] == "terrain-descriptor"]
    data = (bundle / descriptor["path"]).read_bytes()
    if _digest(data) != descriptor["sha256"]:
        raise ValueError(f"Different terrain descriptor for {file}")
    layer, = [row for row in json.loads(data)["layers"]
              if (row["key"], row["variant"]) == (entry["key"], entry["variant"])]
    return layer, descriptor["sha256"]


def _check_bound_materials(scene, nodes, transforms, images, signature, tile, sampling=None):
    for node in nodes:
        hint = node["extras"]["publishedMaterial"]
        if hint.get("sampling") != sampling:
            raise ValueError(f"Different published terrain sampling on {node['name']}")
        if hint.get("projection") != "world-xz" or hint.get("tileMetres") != tile:
            raise ValueError(f"Incorrect projection or repeat distance on {node['name']}")
        world = transforms[id(node)]
        for primitive in scene.doc["meshes"][node["mesh"]]["primitives"]:
            if _material(scene.doc, primitive, images) != signature:
                raise ValueError(f"Different published terrain material on {node['name']}")
            attrs = primitive["attributes"]
            uv = scene._values(attrs["TEXCOORD_0"], 2)
            xyz = scene._values(attrs["POSITION"], 3) @ world[:3, :3].T + world[:3, 3]
            expected = xyz[:, [0, 2]] / tile
            if len(xyz) < 3 or uv.shape != expected.shape or not np.allclose(uv, expected, atol=1e-4, rtol=1e-7):
                raise ValueError(f"Terrain UVs disagree with published metre scale on {node['name']}")


def check_published_models(scene, receipt, public):
    """Every selected model must draw the same primitives, texture bindings and skin joint counts."""
    doc = scene.doc
    images = []
    for image in doc.get("images", []):
        view = doc["bufferViews"][image["bufferView"]]
        start = view.get("byteOffset", 0)
        images.append(_digest(scene.binary[start:start + view["byteLength"]]))
    by_path = defaultdict(list)
    materials = defaultdict(list)
    roots = doc["scenes"][doc.get("scene", 0)]["nodes"]
    transforms = {id(node): matrix for root in roots for node, matrix in scene._branch(root, np.identity(4))}
    for i, node in enumerate(doc["nodes"]):
        source = node.get("extras", {}).get("publishedScene")
        if source:
            if id(node) not in transforms:
                raise ValueError(f"Unreachable published placement {source}")
            if "publishedMaterial" in node["extras"]:
                materials[source].append(node)
            else:
                by_path[source].append(i)
    assets = receipt["assets"]
    if not assets or (set(by_path) | set(materials)) != {source["path"] for source in assets}:
        raise ValueError("The scene placements disagree with the published-model receipt")
    baked = _geometry_hashes(doc, [scene.binary])
    for source in assets:
        path = source["path"]
        file = (public / path).resolve()
        data = file.read_bytes()
        if _digest(data) != source["sceneSha256"]:
            raise ValueError(f"{path} differs from its published scene identity")
        model = json.loads(data)
        loaded = {}
        resource_hashes = {}
        for resource in source["resources"]:
            uri = resource["path"]
            loaded[uri] = (file.parent / uri).read_bytes()
            resource_hashes[uri] = _digest(loaded[uri])
            if resource_hashes[uri] != resource["sha256"]:
                raise ValueError(f"Different source resource for {path}: {uri}")
        original_images = [resource_hashes[im["uri"]] for im in model.get("images", [])]
        if len(materials[path]) != source.get("materialBindings", 0):
            raise ValueError(f"Terrain material bindings disagree with the receipt for {path}")
        if materials[path]:
            signatures = {_material(model, primitive, original_images)
                          for mesh in model["meshes"] for primitive in mesh["primitives"]}
            if len(signatures) != 1:
                raise ValueError(f"Ambiguous source terrain material for {path}")
            layer, digest = _terrain_layer(file)
            if source.get("materialDescriptorSha256") != digest or any(
                n["extras"]["publishedMaterial"].get("descriptorSha256") != digest for n in materials[path]
            ):
                raise ValueError(f"Different terrain descriptor identity for {path}")
            _check_bound_materials(scene, materials[path], transforms, images, signatures.pop(),
                                   layer["tileMetres"], layer.get("sampling"))
        # Compressed Ranger sources carry no raw position stream. Their rig, primitive
        # structure and texture bindings can still be checked without the producer decoder.
        plain = "EXT_meshopt_compression" not in model.get("extensionsUsed", [])
        geometry = _geometry_hashes(model, [loaded[b["uri"]] for b in model["buffers"]]) if plain else None
        original = _draws(model, model["scenes"][model.get("scene", 0)]["nodes"],
                          original_images, geometry)
        expected = Counter({key: count * source["instances"] for key, count in original.items()})
        if not original or _draws(doc, by_path[path], images, baked if plain else None) != expected:
            raise ValueError(f"Model geometry, material, skin or placement count differs for {path}")
    return len(assets), len(images)
