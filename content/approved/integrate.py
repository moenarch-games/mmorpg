#!/usr/bin/env python3
"""Integrates one exact approved Production Studio revision of an LOD figure (#1436).

The figure is asset-tooling's dressed male Ranger LOD candidate (`production-candidate-v1`,
asset-tooling#896): one welded LOD0 GLB and index-only levels over its vertices. A reviewer
approved one exact revision in the Production Studio; this tool turns those bytes into the game's
integration content, and nothing else:

1. verifies the candidate manifest and the three level GLBs against the SHA-256s the approval
   binds (`--manifest-sha256`), and the candidate's geometry sources against the fetched bundles
   the clients dress the figure from (`web/public/characters`);
2. proves the levels are index-only: every level's vertex attributes, skins and morph targets are
   byte for byte LOD0's, and only its index accessors differ;
3. writes `levels.bin`, the levels' index arrays (all the game ships of `lod1.glb` and
   `lod2.glb`), and `integration.json`, the record both clients read: the studio revision, the
   candidate's hashes, the switch distances, the composition it replaces and each garment
   primitive's material zone, read from the library garment it was welded from.

`--check` re-derives both files and fails unless the committed ones are identical. Standard
library only:

  uv run content/approved/integrate.py --candidate DIR --task 1 --revision 3 --identity SHA \
      --approved-by ACTOR --manifest-sha256 SHA --source-url URL [--check]
"""
from __future__ import annotations

import argparse
import hashlib
import json
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OUT = Path(__file__).resolve().parent / "humanoid.ranger.male.dressed"
CHARACTERS = ROOT / "web/public/characters"
MAGIC = b"MMLODIX1"
COMPONENT = {5120: ("b", 1), 5121: ("B", 1), 5122: ("h", 2), 5123: ("H", 2), 5125: ("I", 4), 5126: ("f", 4)}
WIDTH = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def read_glb(data: bytes) -> tuple[dict, bytes]:
    if data[:4] != b"glTF":
        raise SystemExit("not a GLB")
    length = struct.unpack_from("<I", data, 12)[0]
    document = json.loads(data[20 : 20 + length])
    at = 20 + length
    binary = data[at + 8 : at + 8 + struct.unpack_from("<I", data, at)[0]]
    return document, binary


def accessor_bytes(document: dict, binary: bytes, index: int) -> bytes:
    """The accessor's elements, tightly packed: what a level must share with LOD0."""
    accessor = document["accessors"][index]
    _, size = COMPONENT[accessor["componentType"]]
    element = size * WIDTH[accessor["type"]]
    if "bufferView" in accessor:
        view = document["bufferViews"][accessor["bufferView"]]
        stride = view.get("byteStride", element)
        start = view.get("byteOffset", 0) + accessor.get("byteOffset", 0)
        elements = [binary[start + i * stride : start + i * stride + element] for i in range(accessor["count"])]
    else:
        elements = [bytes(element)] * accessor["count"]
    sparse = accessor.get("sparse")
    if sparse:
        # A sparse accessor (the morph targets): its listed elements replace the base's.
        where, values = sparse["indices"], sparse["values"]
        code, width = COMPONENT[where["componentType"]]
        view = document["bufferViews"][where["bufferView"]]
        at = view.get("byteOffset", 0) + where.get("byteOffset", 0)
        listed = struct.unpack_from(f"<{sparse['count']}{code}", binary, at)
        view = document["bufferViews"][values["bufferView"]]
        at = view.get("byteOffset", 0) + values.get("byteOffset", 0)
        for k, i in enumerate(listed):
            elements[i] = binary[at + k * element : at + (k + 1) * element]
    return b"".join(elements)


def indices(document: dict, binary: bytes, index: int) -> list[int]:
    accessor = document["accessors"][index]
    code, _ = COMPONENT[accessor["componentType"]]
    raw = accessor_bytes(document, binary, index)
    return list(struct.unpack(f"<{accessor['count']}{code}", raw))


def primitives(document: dict) -> list[tuple[str, dict]]:
    """Every primitive in mesh order, with its node's name (each mesh is drawn by one node, or shared)."""
    owner = {}
    for node in document["nodes"]:
        if "mesh" in node:
            owner.setdefault(node["mesh"], node["name"])
    return [(owner[m], p) for m, mesh in enumerate(document["meshes"]) for p in mesh["primitives"]]


def mesh_nodes(document: dict) -> list[dict]:
    return [node for node in document["nodes"] if "mesh" in node]


def same_vertices(lod0: tuple[dict, bytes], level: tuple[dict, bytes], name: str) -> None:
    """Fails unless `level` differs from LOD0 only in its index accessors."""
    (d0, b0), (d1, b1) = lod0, level
    if [n.get("name") for n in d0["nodes"]] != [n.get("name") for n in d1["nodes"]]:
        raise SystemExit(f"{name}: its nodes are not LOD0's")
    for s0, s1 in zip(d0["skins"], d1["skins"], strict=True):
        if s0["joints"] != s1["joints"] or accessor_bytes(d0, b0, s0["inverseBindMatrices"]) != accessor_bytes(d1, b1, s1["inverseBindMatrices"]):
            raise SystemExit(f"{name}: a skin differs from LOD0's")
    for (node0, p0), (node1, p1) in zip(primitives(d0), primitives(d1), strict=True):
        if node0 != node1 or p0.get("material") != p1.get("material") or sorted(p0["attributes"]) != sorted(p1["attributes"]):
            raise SystemExit(f"{name}: primitive of {node0} is not LOD0's")
        for attribute, accessor in p0["attributes"].items():
            if accessor_bytes(d0, b0, accessor) != accessor_bytes(d1, b1, p1["attributes"][attribute]):
                raise SystemExit(f"{name}: {node0} {attribute} differs from LOD0's")
        for t0, t1 in zip(p0.get("targets", []), p1.get("targets", []), strict=True):
            for attribute, accessor in t0.items():
                if accessor_bytes(d0, b0, accessor) != accessor_bytes(d1, b1, t1[attribute]):
                    raise SystemExit(f"{name}: {node0} morph {attribute} differs from LOD0's")


def bundle_file(sha: str) -> Path | None:
    for path in CHARACTERS.rglob("*"):
        if path.is_file() and path.stat().st_size < 64 << 20 and sha256(path.read_bytes()) == sha:
            return path
    return None


def zones(document: dict, garments: dict[str, Path]) -> dict[str, list[str]]:
    """Per candidate garment node (`<mesh id>/<node>`), its primitives' material zones in order: the
    welded candidate merges materials that look alike (cloth and leather), the library garment
    it was welded from names them. Index counts must agree, primitive by primitive."""
    out: dict[str, list[str]] = {}
    for node, mesh in ((n["name"], document["meshes"][n["mesh"]]) for n in mesh_nodes(document) if "/" in n["name"]):
        garment, source_node = node.split("/", 1)
        source = json.loads(garments[garment].read_text())
        found = next((n for n in source["nodes"] if n.get("name") == source_node and "mesh" in n), None)
        if found is None:
            raise SystemExit(f"{garment} has no node {source_node}")
        source_primitives = source["meshes"][found["mesh"]]["primitives"]
        if len(source_primitives) != len(mesh["primitives"]):
            raise SystemExit(f"{node}: {len(mesh['primitives'])} primitives, the library garment {len(source_primitives)}")
        for ours, theirs in zip(mesh["primitives"], source_primitives):
            if document["accessors"][ours["indices"]]["count"] != source["accessors"][theirs["indices"]]["count"]:
                raise SystemExit(f"{node}: a primitive's triangles differ from the library garment's")
        out[node] = [source["materials"][p["material"]]["name"] for p in source_primitives]
    return out


def levels_bin(levels: list[list[list[int]]]) -> bytes:
    """`MMLODIX1`, u32 levels, u32 primitives, u32 index counts (level-major), then u16 indices."""
    count = len(levels[0])
    out = bytearray(MAGIC + struct.pack("<II", len(levels), count))
    for level in levels:
        out += struct.pack(f"<{count}I", *(len(each) for each in level))
    for level in levels:
        for each in level:
            if max(each, default=0) > 0xFFFF:
                raise SystemExit("a level index does not fit 16 bits")
            out += struct.pack(f"<{len(each)}H", *each)
    return bytes(out)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--candidate", type=Path, required=True, help="folder with candidate.json and the level GLBs")
    parser.add_argument("--manifest-sha256", required=True, help="the candidate manifest the studio revision binds")
    parser.add_argument("--task", type=int, required=True)
    parser.add_argument("--revision", type=int, required=True)
    parser.add_argument("--identity", required=True, help="the approved revision's review identity")
    parser.add_argument("--approved-by", required=True, help="the reviewer actor the studio recorded")
    parser.add_argument("--source-url", required=True, help="where fetch-bundles.sh downloads the candidate files")
    parser.add_argument("--check", action="store_true", help="fail unless the committed files are what this derives")
    args = parser.parse_args()

    manifest_bytes = (args.candidate / "candidate.json").read_bytes()
    if sha256(manifest_bytes) != args.manifest_sha256:
        raise SystemExit("candidate.json is not the approved manifest")
    manifest = json.loads(manifest_bytes)
    artifacts = {a["path"]: a for a in manifest["artifacts"]}
    files = {}
    for lod in manifest["lods"]:
        data = (args.candidate / lod["path"]).read_bytes()
        if sha256(data) != artifacts[lod["path"]]["sha256"] or len(data) != artifacts[lod["path"]]["byteLength"]:
            raise SystemExit(f"{lod['path']} is not the approved artifact")
        files[lod["level"]] = (lod, read_glb(data), data)
    lod0 = files[0][1]
    for level in sorted(files)[1:]:
        same_vertices(lod0, files[level][1], files[level][0]["path"])

    # The geometry sources must be the bundles both clients dress from.
    garments: dict[str, Path] = {}
    sources = []
    for source in manifest["sources"]:
        if source["role"] not in ("body-gltf", "body-buffer", "garment-gltf", "garment-buffer"):
            continue
        path = bundle_file(source["sha256"])
        if path is None:
            raise SystemExit(f"the fetched bundles have no {source['role']} {source['sha256']} (run scripts/fetch-bundles.sh)")
        relative = path.relative_to(CHARACTERS).as_posix()
        sources.append({"role": source["role"], "path": relative, "sha256": source["sha256"]})
        if source["role"] == "garment-gltf":
            garments[path.parent.name.removeprefix("humanoid-clothing.")] = path
    zone_map = zones(lod0[0], garments)

    level_indices = [
        [indices(files[level][1][0], files[level][1][1], p["indices"]) for _, p in primitives(files[level][1][0])]
        for level in sorted(files)[1:]
    ]
    for level, (lod, _, _) in zip(level_indices, (files[l] for l in sorted(files)[1:])):
        if sum(len(each) for each in level) // 3 != lod["triangles"]:
            raise SystemExit(f"{lod['path']}: its triangles are not the manifest's")
    binary = levels_bin(level_indices)
    body_nodes = [n["name"] for n in mesh_nodes(lod0[0]) if "/" not in n["name"]]
    body_gltf = next(source["path"] for source in sources if source["role"] == "body-gltf")
    figure_regions = [n["name"] for n in mesh_nodes(json.loads((CHARACTERS / body_gltf).read_text()))]
    record = {
        "schema": "mmorpg-approved-figure/1",
        "asset": manifest["logicalAssetId"],
        "studio": {
            "project": "mmorpg",
            "task": args.task,
            "revision": args.revision,
            "identity": args.identity,
            "approvedBy": args.approved_by,
        },
        "candidate": {
            "manifestSha256": args.manifest_sha256,
            "candidateSha256": manifest["candidateSha256"],
            "producer": f"{manifest['producer']['repository']}@{manifest['producer']['revision']}",
            "sourceUrl": args.source_url,
        },
        "lod0": {"path": "lod0.glb", "sha256": artifacts["lod0.glb"]["sha256"], "bytes": artifacts["lod0.glb"]["byteLength"]},
        "levels": [
            {
                "artifact": files[l][0]["path"],
                "sha256": artifacts[files[l][0]["path"]]["sha256"],
                "switchDistanceM": files[l][0]["switchDistanceM"],
                "triangles": files[l][0]["triangles"],
            }
            for l in sorted(files)[1:]
        ],
        "lod0Triangles": files[0][0]["triangles"],
        "lod0Vertices": files[0][0]["vertices"],
        "cameraFovDegrees": manifest["profile"]["config"]["camera"]["fovDegrees"],
        "indices": {"path": "levels.bin", "sha256": sha256(binary), "bytes": len(binary)},
        "figure": "humanoid.body.male",
        "garments": sorted(
            ({"mesh": garment, "entry": path.parent.name, "variant": path.stem} for garment, path in garments.items()),
            key=lambda garment: garment["mesh"],
        ),
        "body": body_nodes,
        "hidden": sorted(region for region in figure_regions if region not in body_nodes),
        "zones": zone_map,
        "sources": sources,
    }
    text = json.dumps(record, indent=2) + "\n"
    if args.check:
        stale = [name for name, data in (("levels.bin", binary), ("integration.json", text.encode())) if (OUT / name).read_bytes() != data]
        if stale:
            raise SystemExit(f"stale: {', '.join(stale)}; rerun without --check")
        print("the integration content is what the approved revision derives")
        return 0
    OUT.mkdir(parents=True, exist_ok=True)
    (OUT / "levels.bin").write_bytes(binary)
    (OUT / "integration.json").write_text(text)
    print(f"wrote {OUT / 'levels.bin'} ({len(binary)} bytes) and integration.json")
    return 0


if __name__ == "__main__":
    sys.exit(main())
