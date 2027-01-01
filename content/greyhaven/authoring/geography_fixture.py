# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2", "pillow>=10.1"]
# ///
"""A terrain zone's current geography round one named area as an offline generation fixture (#1393).

    uv run content/greyhaven/authoring/geography_fixture.py --out DIR                  # Delving Heights
    uv run content/greyhaven/authoring/geography_fixture.py --zone isendale --area Tarnwick --margin 4000 --out DIR
    uv run content/greyhaven/authoring/geography_fixture.py --out DIR --area "Southwood" --margin 300
    uv run content/greyhaven/authoring/geography_fixture.py --check DIR                # same bytes again?
    uv run content/greyhaven/authoring/geography_fixture.py --self-test                # the fail-closed rules

Read-only: it exports the fixture twice, compares the bytes and writes DIR/fixture.json (the
fixture), DIR/masks.json (per-layer protection weights in asset-tooling's terrain-patch mask
layout), DIR/report.json (everything but the grids, for reading) and DIR/preview.png. Nothing in
content/ changes, so neither the content revision nor gameplay does (docs/GENERATION_FIXTURE.md).

The zone's own samples come from mmorpg-scenery's `export-geography-fixture` example: the
authoritative 4 m heights, named areas, biomes, the rules that protect each sample, edges, roads,
rivers and gameplay sites. This adds the continent atlas's context (atlas.py's layers: the area's
atlas region, its borders and junctions, the neighbouring regions and atlas rivers), the coarser
scales the zone was made from (region.json's 40 m atlas export, terrain.json's 16 m design
terrain), the seeds of every scale, the manual edits round the area, the protection policy
(generation-protection.json) and input fingerprints. An undeclared source file, a rule the policy
does not classify or two manual edits on one sample stop the export with a conflict report.
"""

from __future__ import annotations

import argparse
import fnmatch
import hashlib
import json
import math
import subprocess
import sys
import tempfile
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[2]
WORLD = REPO / "content" / "world"
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(WORLD / "authoring"))
import atlas  # noqa: E402
import region_design  # noqa: E402
import terrain_zone  # noqa: E402
from terrain_zone import Zone  # noqa: E402

GREYHAVEN = terrain_zone.zone("greyhaven")

FORMAT = "mmorpg.greyhaven.geography-fixture"
# Where each zone's 4 m terrain comes from, with the adopted refinements and before them.
ZONE_TERRAIN = {"greyhaven": ("greyhaven_vale::terrain", "greyhaven_vale::unrefined_terrain"),
                "isendale": ("isendale::terrain_grid", "isendale::unrefined_terrain")}
# The code of each protection class in the class layers; masks.json weighs them 0, 128 and 255.
CLASS_WEIGHT = {"free": 0, "blend": 128, "exact": 255}
# How near (units) a hand placement's ground is protected: one terrain step, so each reaches a sample.
PLACEMENT_UNITS = 400
EXPORTER = ["cargo", "run", "-q", "--release", "--locked", "-p", "mmorpg-scenery",
            "--example", "export-geography-fixture", "--"]
# Every file under the roots must be declared in the policy's `sources`, except in these folders.
UNWATCHED = {"authoring", "export"}


class Refused(Exception):
    """The export stops: the report says why, nothing is written."""


# ---------------------------------------------------------------- the policy


def check_policy(policy: dict, rules: list[str]) -> None:
    """Every rule the export can raise has a known class on every layer; nothing else is named."""
    layers, classes = policy["layers"], policy["classes"]
    problems = []
    for name in rules:
        entry = policy["rules"].get(name)
        if entry is None:
            problems.append(f"rule {name!r} has no protection class: its precedence is undecided")
            continue
        for layer in layers:
            if entry.get(layer) not in classes:
                problems.append(f"rule {name!r} has no known class for {layer}: {entry.get(layer)!r}")
    for name in policy["rules"]:
        if name not in rules:
            problems.append(f"the policy names rule {name!r}, which no export raises")
    for source in policy["sources"]:
        if source.get("rule") is not None and source["rule"] not in policy["rules"]:
            problems.append(f"source {source['path']} names unknown rule {source['rule']!r}")
    if problems:
        raise Refused("protection policy:\n  " + "\n  ".join(problems))


def declared_sources(policy: dict, repo: Path = REPO, zone: Zone = GREYHAVEN) -> list[tuple[Path, dict]]:
    """Every file under the watched roots (the zone's content and the world's) with its
    declaration; an undeclared one stops the export."""
    found, undeclared = [], []
    for root in [repo / "content" / zone.name, repo / "content" / "world"]:
        for path in sorted(root.rglob("*")):
            if not path.is_file() or UNWATCHED & set(path.relative_to(root).parts):
                continue
            rel = path.relative_to(repo).as_posix()
            match = next((s for s in policy["sources"] if fnmatch.fnmatch(rel, s["path"])), None)
            if match is None:
                undeclared.append(rel)
            else:
                found.append((path, match))
    if undeclared:
        raise Refused("undeclared sources: their precedence against generated candidates is undecided "
                      "(declare them in generation-protection.json):\n  " + "\n  ".join(undeclared))
    return found


def classify(policy: dict, names: list[str], bits: np.ndarray) -> tuple[dict, list[dict]]:
    """Each layer's class per sample (0 free, 1 blend, 2 exact: the strictest rule's) and the
    conflicts: samples where two manual edits not ordered by `editPrecedence` claim one layer
    exactly, or where a manual edit changes a layer a lock keeps exact."""
    rank = {name: i for i, name in enumerate(policy["classes"])}
    out = {}
    for layer in policy["layers"]:
        level = np.zeros(bits.shape, np.uint8)
        for index, name in enumerate(names):
            code = rank[policy["rules"][name][layer]]
            if code:
                level = np.where((bits >> index) & 1 == 1, np.maximum(level, code), level)
        out[layer] = level
    conflicts = []
    order = policy.get("editPrecedence", [])
    edits = [(i, n) for i, n in enumerate(names) if policy["rules"][n]["kind"] == "edit"]
    locks = [(i, n) for i, n in enumerate(names) if policy["rules"][n]["kind"] == "lock"]
    exact = rank["exact"]
    for layer in policy["layers"]:
        for a, (i, first) in enumerate(edits):
            if rank[policy["rules"][first][layer]] != exact:
                continue
            claimed = (bits >> i) & 1 == 1
            for j, second in edits[a + 1:] + locks:
                if rank[policy["rules"][second][layer]] != exact:
                    continue
                # A pair the policy orders, an edit and a lock too (#1598), is no conflict.
                if first in order and second in order:
                    continue
                both = claimed & ((bits >> j) & 1 == 1)
                if both.any():
                    conflicts.append({"layer": layer, "rules": [first, second], "samples": int(both.sum()),
                                      "first": int(np.flatnonzero(both)[0])})
    return out, conflicts


# ---------------------------------------------------------------- the zone's export and the atlas


def export_core(area: str, margin: int, *options: str, env: dict | None = None, zone: Zone = GREYHAVEN) -> bytes:
    """The example's export of `zone` with its `options` (`unrefined`, `before=NAME`, `through=NAME`)."""
    arguments = ["--zone", zone.name, area, str(margin), *options]
    result = subprocess.run(EXPORTER + arguments, cwd=REPO, env=env, capture_output=True, timeout=3600)
    if result.returncode != 0:
        raise Refused(f"export-geography-fixture {arguments} failed:\n" + result.stderr.decode(errors="replace"))
    return result.stdout


def window_of(core: dict):
    w = core["window"]
    xs = w["origin"][0] + np.arange(w["columns"]) * w["step"]
    zs = w["origin"][1] + np.arange(w["rows"]) * w["step"]
    return w, xs, zs


def crop(grid: dict, w: dict, margin: int) -> dict:
    """The part of a coarse grid (region.json's or terrain.json's) over the window and margin."""
    step, (ox, oz) = grid["step"], grid["origin"]
    heights = np.array(grid["heights"], dtype=np.int64).reshape(grid["rows"], grid["columns"])
    c0 = max(0, (w["origin"][0] - margin - ox) // step)
    r0 = max(0, (w["origin"][1] - margin - oz) // step)
    c1 = min(grid["columns"] - 1, -(-(w["origin"][0] + (w["columns"] - 1) * w["step"] + margin - ox) // step))
    r1 = min(grid["rows"] - 1, -(-(w["origin"][1] + (w["rows"] - 1) * w["step"] + margin - oz) // step))
    return {"origin": [ox + c0 * step, oz + r0 * step], "step": step,
            "columns": int(c1 - c0 + 1), "rows": int(r1 - r0 + 1),
            "heights": heights[r0:r1 + 1, c0:c1 + 1].reshape(-1).tolist()}


def bilinear(heights: np.ndarray, w: dict, x: float, z: float) -> float:
    """`heights` at `(x, z)`, on the grid `w` (origin, step, columns, rows)."""
    c = min(max((x - w["origin"][0]) / w["step"], 0), w["columns"] - 1.001)
    r = min(max((z - w["origin"][1]) / w["step"], 0), w["rows"] - 1.001)
    c0, r0 = int(c), int(r)
    fc, fr = c - c0, r - r0
    top = heights[r0, c0] * (1 - fc) + heights[r0, c0 + 1] * fc
    bottom = heights[r0 + 1, c0] * (1 - fc) + heights[r0 + 1, c0 + 1] * fc
    return float(top * (1 - fr) + bottom * fr)


def atlas_context(core: dict, layers: dict, region_grid: dict, zone: Zone = GREYHAVEN) -> dict:
    """The subject's atlas region, its borders with their junctions (the shared edge anchors the
    neighbouring regions meet at), the neighbours and the atlas rivers near the window.

    The subject's atlas region is the zone's region of its name; in a zone of one atlas region
    (Isendale: its areas were traced inside r006), that region."""
    name = core["subject"]["name"]
    group = [r for r in layers["regions"]["regions"] if r.get("group") == zone.name]
    matches = [r for r in group if r.get("name") == name] or (group if len(group) == 1 else [])
    if len(matches) != 1:
        raise Refused(f"the atlas has {len(matches)} {zone.title} regions named {name!r}, not one")
    region = matches[0]
    labels = {f["properties"]["id"]: f["properties"]
              for f in json.loads((WORLD / "export" / "world-map.json").read_text())["layers"]["regions"]}
    by_id = {r["id"]: r for r in layers["regions"]["regions"]}
    junctions = {j["id"]: j["at"] for j in layers["borders"]["junctions"]}
    w = core["window"]
    terrain = np.asarray(core["layers"]["height"], float).reshape(w["rows"], w["columns"])
    coarse = np.asarray(region_grid["heights"], float).reshape(region_grid["rows"], region_grid["columns"])

    def ground(x: int, z: int) -> int:
        inside = (w["origin"][0] <= x <= w["origin"][0] + (w["columns"] - 1) * w["step"]
                  and w["origin"][1] <= z <= w["origin"][1] + (w["rows"] - 1) * w["step"])
        return int(round(bilinear(terrain, w, x, z) if inside else bilinear(coarse, region_grid, x, z)))

    borders, neighbours = [], set()
    for border in layers["borders"]["borders"]:
        if region["id"] not in border["regions"]:
            continue
        other = next((r for r in border["regions"] if r != region["id"]), None)
        neighbours.add(other)
        points = [[int(round(x * 100)), int(round(z * 100))] for x, z in border["points"]]
        ends = [junctions[border[k]] for k in ("from", "to") if border.get(k) in junctions]
        borders.append({"id": border["id"], "neighbour": other,
                        "from": border.get("from"), "to": border.get("to"),
                        "anchors": [[int(round(x * 100)), int(round(z * 100))] for x, z in ends],
                        "points": [[x, z, ground(x, z)] for x, z in points]})
    reach =[w["origin"][0] - core["subject"]["margin"], w["origin"][1] - core["subject"]["margin"],
             w["origin"][0] + w["columns"] * w["step"] + core["subject"]["margin"],
             w["origin"][1] + w["rows"] * w["step"] + core["subject"]["margin"]]
    rivers = [{"id": r["id"], "name": r.get("name"), "source": r.get("source"), "mouth": r.get("mouth"),
               "points": [[int(round(x * 100)), int(round(z * 100))] for x, z in r["points"]]}
              for r in layers["water"]["rivers"]
              if any(reach[0] <= x * 100 <= reach[2] and reach[1] <= z * 100 <= reach[3] for x, z in r["points"])]

    def describe(rid):
        props = labels.get(rid, {})
        return {"id": rid, "name": by_id.get(rid, {}).get("name"), "group": by_id.get(rid, {}).get("group"),
                "kingdom": props.get("kingdom"), "biome": props.get("biome")}

    anchor = next(a for a in layers["anchors"]["anchors"] if a["id"] == zone.name)
    # A zone's relief scale (#2096) about its reference elevation, when it has one.
    scale = {"reliefScale": anchor["reliefScale"]} if "reliefScale" in anchor else {}
    return {"region": describe(region["id"]) | {"seed": [region["seed"][0] * 100, region["seed"][1] * 100]},
            "referenceElevation": anchor["referenceElevation"], **scale,
            "neighbours": [describe(rid) for rid in sorted(neighbours)],
            "borders": borders, "rivers": rivers, "source": atlas.source_digest()}


def edit_rules(core: dict, sources: list[tuple[Path, dict]]) -> tuple[list[str], np.ndarray, list[dict]]:
    """The manual edits only the authoring files know about, as extra rule bits on the window:
    hand placements, terrain patches and the atlas's own overrides."""
    w, xs, zs = window_of(core)
    X, Z = np.meshgrid(xs, zs)
    names = ["placement", "terrain-patch", "atlas-height-override", "atlas-biome-override"]
    masks = {n: np.zeros(X.shape, bool) for n in names}
    found = []
    for path, source in sources:
        rule = source.get("rule")
        rel = path.relative_to(REPO).as_posix()
        if rule == "placement":
            for p in json.loads(path.read_text()).get("placements", []):
                x, _, z = p["position"]
                near = (X - x) ** 2 + (Z - z) ** 2 <= PLACEMENT_UNITS ** 2
                if near.any():
                    masks[rule] |= near
                    found.append({"rule": rule, "source": rel, "id": p.get("id"), "at": [x, z]})
        elif rule == "terrain-patch" and path.name == "masks.json":
            m = json.loads(path.read_text())
            (ox, oz), step = m["origin"], m["step"]
            inside = (X >= ox) & (X <= ox + (m["columns"] - 1) * step) & (Z >= oz) & (Z <= oz + (m["rows"] - 1) * step)
            if inside.any():
                masks[rule] |= inside
                found.append({"rule": rule, "source": rel})
        elif rule in ("atlas-height-override", "atlas-biome-override"):
            o = json.loads(path.read_text())
            cell = o["cell"] * 100
            domain = json.loads((WORLD / "atlas.json").read_text())["domain"]
            for column, row, _ in o["cells"]:
                x0, z0 = domain["minX"] * 100 + column * cell, domain["minZ"] * 100 + row * cell
                inside = (X >= x0) & (X < x0 + cell) & (Z >= z0) & (Z < z0 + cell)
                if inside.any():
                    masks[rule] |= inside
                    found.append({"rule": rule, "source": rel, "cell": [column, row]})
    bits = np.zeros(X.shape, np.int64)
    for i, n in enumerate(names):
        bits |= masks[n].astype(np.int64) << i
    return names, bits.reshape(-1), found


# ---------------------------------------------------------------- validation


def validate(core: dict, areas: dict, region: dict, design_terrain: dict) -> dict:
    """Cross-checks against the committed sources, independent of the exporter's own code: the
    window sits on the zone grid that region.json and terrain.json share, the subject is the
    areas.json polygon of that name, and every sampled area ID is the areas.json polygon holding
    the sample (every 9th sample)."""
    w = core["window"]
    zone = core["frame"]["zoneGrid"]
    problems = []
    for name, grid in [("zone grid", zone), ("region.json", region["terrain"]), ("terrain.json", design_terrain)]:
        for axis in (0, 1):
            if (w["origin"][axis] - grid["origin"][axis]) % math.gcd(w["step"], grid["step"]):
                problems.append(f"the window is off {name}'s lattice on axis {axis}")
    subject = next((a for a in areas["areas"] if a["id"] == core["subject"]["area"]), None)
    if subject is None or subject["name"] != core["subject"]["name"] or subject["rings"] != core["subject"]["rings"]:
        problems.append("the subject is not areas.json's polygon of that ID and name")

    def contains(rings, x, z):
        inside = False
        for ring in rings:
            n = len(ring)
            for i in range(n):
                (ax, az), (bx, bz) = ring[i], ring[(i + 1) % n]
                if (az > z) != (bz > z) and x < ax + (z - az) * (bx - ax) / (bz - az):
                    inside = not inside
        return inside

    polygons = [(a["id"], a["rings"]) for a in areas["areas"]]
    checked = mismatched = 0
    for index in range(0, w["columns"] * w["rows"], 9):
        x = w["origin"][0] + (index % w["columns"]) * w["step"]
        z = w["origin"][1] + (index // w["columns"]) * w["step"]
        holders = [aid for aid, rings in polygons if contains(rings, x, z)]
        got = core["layers"]["area"][index]
        checked += 1
        # A sample on a shared border may fall either side; only a sample inside one polygon and
        # outside the others is checked strictly.
        if len(holders) == 1 and got != holders[0] or not holders and got != 0:
            mismatched += 1
    if mismatched > checked // 200:
        problems.append(f"{mismatched} of {checked} sampled area IDs disagree with areas.json")
    if problems:
        raise Refused("validation:\n  " + "\n  ".join(problems))
    return {"areaSamplesChecked": checked, "areaSamplesOnBorders": mismatched}


# ---------------------------------------------------------------- the fixture


def sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def build(area: str, margin: int, unrefined: bool = False,
          zone: Zone = GREYHAVEN) -> tuple[bytes, bytes, dict, np.ndarray, dict]:
    policy = json.loads(zone.policy.read_text())
    sources = declared_sources(policy, zone=zone)
    core = json.loads(export_core(area, margin, *(["unrefined"] if unrefined else []), zone=zone))
    if core.get("format") != "mmorpg.greyhaven.geography-core" or core.get("version") != 1:
        raise Refused(f"unknown core export {core.get('format')!r} {core.get('version')!r}")
    extra_names, extra_bits, edits = edit_rules(core, sources)
    names = [r["name"] for r in core["rules"]] + extra_names
    check_policy(policy, names)
    bits = np.array(core["layers"]["rules"], dtype=np.int64) | (extra_bits << len(core["rules"]))
    classes, conflicts = classify(policy, names, bits)
    if conflicts:
        w = core["window"]
        for c in conflicts:
            i = c.pop("first")
            c["firstAt"] = [w["origin"][0] + (i % w["columns"]) * w["step"], w["origin"][1] + (i // w["columns"]) * w["step"]]
        raise Refused("conflicting hard constraints:\n  " + "\n  ".join(json.dumps(c) for c in conflicts))

    region = zone.load("region.json")
    design_terrain = zone.load("terrain.json")
    areas = zone.load("areas.json")
    validation = validate(core, areas, region, design_terrain)
    layers = atlas.load_layers()
    coarse_margin = max(atlas.ZONE_MARGIN * 100, margin * 100)
    region_grid = dict(region["terrain"], heights=[h for row in region["terrain"]["heights"] for h in row])
    design_grid = dict(design_terrain, heights=[h for row in design_terrain["heights"] for h in row])
    context = atlas_context(core, layers, region_grid, zone)
    # The zone's own noise seed: Greyhaven's region_design.SEED, another zone's design.json `seed`.
    region_seed = zone.load("design.json").get("seed", region_design.SEED)

    inputs = sorted({path.relative_to(REPO).as_posix() for path, _ in sources}
                    | {zone.rel(zone.policy),
                       "content/greyhaven/authoring/geography_fixture.py",
                       "content/greyhaven/authoring/region_design.py",
                       "content/greyhaven/authoring/terrain_zone.py",
                       "content/world/authoring/atlas.py",
                       "crates/mmorpg-scenery/examples/export-geography-fixture.rs",
                       "crates/mmorpg-scenery/src/paint.rs"})
    fingerprints = {rel: sha256(REPO / rel) for rel in inputs}
    layer_codes = {k: v.astype(int).tolist() for k, v in classes.items()}
    w = core["window"]
    protected = {layer: {cls: int((classes[layer] == i).sum()) for i, cls in enumerate(policy["classes"])}
                 for layer in policy["layers"]}
    doc = {
        "format": FORMAT, "version": 1,
        "note": f"Read-only export of {zone.title}'s current geography for offline generation (docs/GENERATION_FIXTURE.md). "
                "Not an editable atlas: content/ stays the authority; a candidate made from this comes back "
                "only through reviewed adoption.",
        "contentRevision": core["contentRevision"],
        "frame": core["frame"],
        "subject": core["subject"] | {"atlasRegion": context["region"]["id"]},
        "window": core["window"],
        "atlas": context,
        "scales": {
            "atlas": {"source": f"{zone.rel(zone.content / 'region.json')} (atlas.py zone-export, 40 m)",
                      **crop(region_grid, w, coarse_margin)},
            "design": {"source": f"{zone.rel(zone.content / 'terrain.json')} (region_design.py, 16 m)",
                       **crop(design_grid, w, coarse_margin)},
            "zone": {"source": f"the zone's terrain before the adopted refinements ({ZONE_TERRAIN[zone.name][1]}, 4 m): layers.height"
                     if unrefined else f"the zone's terrain ({ZONE_TERRAIN[zone.name][0]}, 4 m): layers.height"},
        },
        "seeds": {
            "continent": {"value": layers["atlas"]["seed"], "source": "content/world/atlas.json"},
            "region": {"value": f"{region_seed:#010x}", "source": "content/greyhaven/authoring/region_design.py"
                       if zone == GREYHAVEN else f"{zone.rel(zone.content / 'design.json')} (seed)"},
            "subregion": {"value": core["seeds"], "source": "mmorpg-core greyhaven_vale (terrain::SEED, design.json forests and rockfields)"
                          if zone == GREYHAVEN else f"mmorpg-greyhaven {zone.name} ({zone.rel(zone.content / 'design.json')} forests and rockfields)"},
        },
        "rules": [{"bit": i, "name": n, "kind": policy["rules"][n]["kind"],
                   **{layer: policy["rules"][n][layer] for layer in policy["layers"]},
                   "samples": int(((bits >> i) & 1).sum())} for i, n in enumerate(names)],
        "classes": policy["classes"],
        "biomes": core["biomes"],
        "areas": core["areas"],
        "edges": core["edges"],
        "hydrology": core["hydrology"],
        "roads": core["roads"],
        "sites": core["sites"],
        "edits": edits,
        "layers": {"height": core["layers"]["height"], "area": core["layers"]["area"],
                   "biome": core["layers"]["biome"], "rules": bits.tolist()},
        "protection": layer_codes,
        "checks": core["checks"] | validation | {"protectedSamples": protected, "conflicts": 0},
        "provenance": {"inputs": fingerprints,
                       "exporter": "cargo run -p mmorpg-scenery --example export-geography-fixture",
                       "command": "uv run content/greyhaven/authoring/geography_fixture.py "
                                  + "".join(f"{o} " for o in zone.option()) + f"--area {area!r} --margin {margin}"
                                  + (" --unrefined" if unrefined else "")},
    }
    body = json.dumps(doc, sort_keys=True, separators=(",", ":"))
    doc["fingerprint"] = hashlib.sha256(body.encode()).hexdigest()
    text = (json.dumps(doc, sort_keys=True, separators=(",", ":")) + "\n").encode()
    masks = {"version": 1, "producerRevision": core["contentRevision"], "origin": w["origin"], "step": w["step"],
             "columns": w["columns"], "rows": w["rows"],
             "note": "Protection weights per generation layer: 0 free, 128 blend, 255 exact (generation-protection.json); "
                     "'exclusion' is the exact height protection."}
    for layer in policy["layers"]:
        masks[layer] = [CLASS_WEIGHT[policy["classes"][c]] for c in layer_codes[layer]]
    masks["exclusion"] = masks["height"]
    mask_text = (json.dumps(masks, sort_keys=True, separators=(",", ":")) + "\n").encode()
    return text, mask_text, doc, classes["height"], policy


# ---------------------------------------------------------------- preview and report


def preview(doc: dict, height_class: np.ndarray, path: Path, zone: Zone = GREYHAVEN) -> None:
    """region_design.py's preview of the window's ground, with the protection over it: exact red,
    blend amber; the subject's outline white, its neighbours' grey, atlas borders yellow."""
    w = doc["window"]
    step = w["step"] / 100
    xs = (w["origin"][0] + np.arange(w["columns"]) * w["step"]) / 100
    zs = (w["origin"][1] + np.arange(w["rows"]) * w["step"]) / 100
    X, Z = np.meshgrid(xs, zs)
    H = np.array(doc["layers"]["height"], float).reshape(w["rows"], w["columns"]) / 100
    region = zone.load("region.json")
    # Rivers and roads that name an atlas line take its points (#2082).
    design = region_design.resolve_lines(zone.load("design.json"), region)
    design = dict(design, grid={"origin": [xs[0], zs[0]], "step": step, "columns": w["columns"], "rows": w["rows"]},
                  controls=[])
    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp) / "base.png"
        region_design.preview(design, region, X, Z, H, base)
        img = Image.open(base).convert("RGB")
    scale = img.width / w["columns"]
    overlay = np.zeros((w["rows"], w["columns"], 4), np.uint8)
    hc = height_class.reshape(w["rows"], w["columns"])
    overlay[hc == 2] = (220, 40, 40, 110)
    overlay[hc == 1] = (240, 170, 40, 70)
    layer = Image.fromarray(overlay, "RGBA").resize(img.size, Image.NEAREST)
    img = Image.alpha_composite(img.convert("RGBA"), layer)
    draw = ImageDraw.Draw(img)

    def px(x, z):
        return ((x - w["origin"][0]) / w["step"] * scale, (z - w["origin"][1]) / w["step"] * scale)

    for area in doc["areas"]:
        for ring in area["rings"]:
            draw.line([px(*p) for p in ring + ring[:1]], fill=(170, 170, 170, 255), width=1)
    for ring in doc["subject"]["rings"]:
        draw.line([px(*p) for p in ring + ring[:1]], fill=(255, 255, 255, 255), width=3)
    for border in doc["atlas"]["borders"]:
        draw.line([px(x, z) for x, z, _ in border["points"]], fill=(250, 220, 60, 255), width=2)
        for x, z in border["anchors"]:
            cx, cz = px(x, z)
            draw.ellipse([cx - 5, cz - 5, cx + 5, cz + 5], outline=(250, 220, 60, 255), width=2)
    for site in doc["sites"]:
        cx, cz = px(site["at"][0], site["at"][1])
        colour = (60, 220, 255, 255) if site["kind"] in ("landmark", "npc") else (255, 80, 200, 255)
        if site.get("footprint") is None:
            draw.ellipse([cx - 4, cz - 4, cx + 4, cz + 4], fill=colour)
    draw.text((8, 8), f"{doc['subject']['name']} (area {doc['subject']['area']}, {doc['subject']['atlasRegion']}): "
                      f"exact red, blend amber, atlas borders yellow", fill=(255, 255, 255, 255))
    img.convert("RGB").save(path)


def report(doc: dict) -> str:
    keep = {k: v for k, v in doc.items() if k not in ("layers", "protection", "scales")}
    keep["scales"] = {k: {kk: vv for kk, vv in v.items() if kk != "heights"} for k, v in doc["scales"].items()}
    return json.dumps(keep, indent=2, sort_keys=True) + "\n"


# ---------------------------------------------------------------- the fail-closed rules


def self_test() -> int:
    """The refusals on small synthetic inputs: an unclassified rule, an undeclared source and two
    manual edits claiming one sample."""
    policy = json.loads(GREYHAVEN.policy.read_text())
    failures = []

    def refuses(what, fn):
        try:
            fn()
        except Refused:
            return
        failures.append(what)

    broken = json.loads(json.dumps(policy))
    del broken["rules"]["structure"]
    refuses("a rule without a class", lambda: check_policy(broken, list(policy["rules"])))
    broken = json.loads(json.dumps(policy))
    broken["rules"]["road"]["scatter"] = "maybe"
    refuses("an unknown class", lambda: check_policy(broken, list(policy["rules"])))
    with tempfile.TemporaryDirectory() as tmp:
        repo = Path(tmp)
        (repo / "content" / "greyhaven" / "paint").mkdir(parents=True)
        (repo / "content" / "world").mkdir(parents=True)
        (repo / "content" / "greyhaven" / "paint" / "height.json").write_text("{}")
        declared_sources(policy, repo)
        (repo / "content" / "greyhaven" / "paint" / "erosion.json").write_text("{}")
        refuses("an undeclared source", lambda: declared_sources(policy, repo))
    names = list(policy["rules"])
    bit = {n: 1 << i for i, n in enumerate(names)}
    clean = np.array([bit["painted-height"], bit["structure"], bit["painted-biome"] | bit["road"]], np.int64)
    _, conflicts = classify(policy, names, clean)
    if conflicts:
        failures.append(f"conflicts where there are none: {conflicts}")
    for a, b in [("painted-height", "structure"), ("painted-height", "atlas-height-override"),
                 ("painted-biome", "terrain-patch")]:
        _, conflicts = classify(policy, names, np.array([bit[a] | bit[b]], np.int64))
        if not conflicts:
            failures.append(f"{a} with {b} is not a conflict")
    ordered = dict(policy, editPrecedence=["painted-biome", "terrain-patch"])
    _, conflicts = classify(ordered, names, np.array([bit["painted-biome"] | bit["terrain-patch"]], np.int64))
    if any(c["rules"] == ["painted-biome", "terrain-patch"] for c in conflicts):
        failures.append("an ordered pair of edits still conflicts")
    for f in failures:
        print("FAIL: " + f)
    print("self-test: " + ("failed" if failures else "the export refuses what it must"))
    return 1 if failures else 0


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--zone", default="greyhaven", help="the terrain zone, its directory under content/ (terrain_zone.py)")
    p.add_argument("--area", help="a named area of content/<zone>/areas.json (Greyhaven: Delving Heights)")
    p.add_argument("--margin", type=int, default=atlas.ZONE_MARGIN, help="metres of surroundings")
    p.add_argument("--out", type=Path, help="write the fixture, masks, report and preview here")
    p.add_argument("--check", type=Path, help="export again and compare with this folder's fixture")
    p.add_argument("--unrefined", action="store_true",
                   help="sample the ground before the adopted terrain refinements, as a candidate that "
                        "replaces one is baked from (terrain_candidate.py, #1394)")
    p.add_argument("--self-test", action="store_true")
    args = p.parse_args()
    if args.self_test:
        return self_test()
    if not args.out and not args.check:
        p.error("give --out or --check")
    try:
        zone = terrain_zone.zone(args.zone)
    except terrain_zone.UnknownZone as error:
        p.error(str(error))
    area = args.area or zone.default_area
    try:
        first = build(area, args.margin, args.unrefined, zone)
        second = build(area, args.margin, args.unrefined, zone)
    except Refused as refusal:
        print(f"refused: {refusal}", file=sys.stderr)
        return 1
    if first[0] != second[0] or first[1] != second[1]:
        print("refused: two exports of the same sources differ", file=sys.stderr)
        return 1
    text, mask_text, doc, height_class, _ = first
    if args.check:
        old = (args.check / "fixture.json").read_bytes()
        if old != text:
            print(f"{args.check / 'fixture.json'} differs from a fresh export (sources or exporter changed)")
            return 1
        print(f"{args.check / 'fixture.json'}: identical to a fresh export ({len(text)} bytes)")
        return 0
    out = args.out
    out.mkdir(parents=True, exist_ok=True)
    (out / "fixture.json").write_bytes(text)
    (out / "masks.json").write_bytes(mask_text)
    (out / "report.json").write_text(report(doc))
    preview(doc, height_class, out / "preview.png", zone)
    c = doc["checks"]
    print(f"{doc['subject']['name']}: {doc['window']['columns']} × {doc['window']['rows']} samples at "
          f"{doc['window']['step'] / 100:g} m, {c['subjectSamples']} in the area, {c['beyondWallsSamples']} beyond the walls; "
          f"height exact {c['protectedSamples']['height']['exact']}, blend {c['protectedSamples']['height']['blend']}; "
          f"exported twice, identical ({len(text)} bytes, sha256 {hashlib.sha256(text).hexdigest()[:16]}); wrote {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
