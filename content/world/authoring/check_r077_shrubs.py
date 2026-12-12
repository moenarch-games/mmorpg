"""Measure the optional woodland shrubs from the composed GLB."""

from collections import Counter

import numpy as np
import shapely

from check_r077_foliage import groundcover_geometry
from r077_shrubs import KIT, SPECIES, woodland_bush_radii


def check_streamside_patches(patches, placements, alders, water):
    """Derive bank coverage from the rendered stems and union of water triangles."""
    if not patches:
        return 0
    if not placements or not alders or water is None or water.is_empty:
        raise ValueError("Streamside shrub patches require exported shrubs, alders and water")
    positions = np.asarray([position for position, _ in placements])
    alder_xz = np.asarray([item["position"] for item in alders])[:, [0, 2]]
    used = set()
    for patch in patches:
        if not isinstance(patch, dict):
            raise ValueError("Invalid streamside shrub patch")
        alder = np.asarray(patch.get("alder"), dtype=float)
        members = np.asarray(patch.get("positions"), dtype=float)
        if (alder.shape != (2,) or not np.isfinite(alder).all()
                or not np.isclose(alder, alder_xz, rtol=0, atol=1e-4).all(axis=1).any()):
            raise ValueError("A streamside shrub patch lacks its fitted alder")
        if (members.ndim != 2 or members.shape[1] != 3 or not 1 <= len(members) <= 6
                or not np.isfinite(members).all()):
            raise ValueError("Invalid streamside shrub patch positions")
        xz = members[:, [0, 2]]
        if np.linalg.norm(xz - alder, axis=1).max() > 12.0 + 1e-4:
            raise ValueError("A streamside shrub reaches beyond its fitted alder")
        if np.linalg.norm(xz[:, None] - xz[None, :], axis=2).max() > 10.4 + 1e-4:
            raise ValueError("Streamside shrub patch members are too far apart")
        for member in members:
            matches = np.flatnonzero(np.isclose(positions, member, rtol=0, atol=1e-4).all(axis=1))
            if len(matches) != 1 or matches[0] in used:
                raise ValueError("Streamside shrub patch differs from its exported placements")
            index = matches[0]
            position, radius = placements[index]
            shore_distance = water.distance(shapely.Point(position[[0, 2]]))
            if not radius - 1e-4 <= shore_distance <= 16.0 + 1e-4:
                raise ValueError("A streamside shrub leaves the dry bank")
            used.add(index)
    return len(used)


def check_shrubs(scene, report, region, obstacles, public=None, *, clearings=(), water=None):
    summary = report["scene"]
    parameters = report.get("parameters", {})
    published = parameters.get("grownShrubs", False)
    names = sorted(name for name in scene.nodes if name.startswith("Shrub margin "))
    specimens = summary.get("woodlandShrubs", [])
    radii = summary.get("woodlandShrubRadii", {})
    bank_share = parameters.get("streamsideShrubShare", 0)
    bank_patches = summary.get("streamsideShrubPatches", [])
    if (type(bank_share) is not int or not 0 <= bank_share <= 100
            or not isinstance(bank_patches, list) or (bank_patches and (not bank_share or not published))
            or (bank_share and "streamsideShrubPatches" not in summary)):
        raise ValueError("Invalid streamside shrub receipt")
    if not published and (specimens or radii):
        raise ValueError("Unexpected published woodland bush receipt")
    if published:
        keys = {f"{KIT}.{species}-{shape}" for species in SPECIES for shape in (1, 2)}
        if radii.keys() != keys or any(not np.isfinite(radius) or radius <= 0 for radius in radii.values()):
            raise ValueError("Invalid woodland bush radii")
        if public is not None and radii != woodland_bush_radii(public):
            raise ValueError("Woodland bush radii differ from the published kit")
    if not names and not summary.get("shrubInstances") and not specimens and not bank_patches:
        return None

    inspections = {item["node"]: item for item in specimens}
    if (len(inspections) != len(specimens) or len({item["species"] for item in specimens}) != len(specimens)
            or set(inspections) != {name for name in names if name.endswith(" / default")}):
        raise ValueError("Woodland bush specimen receipt disagrees with rendered specimens")

    protected = np.asarray([*((site["x"], site["z"], site["radius"]) for site in report.get("sites", [])),
                            *clearings]).reshape(-1, 3)
    counts = Counter()
    placements = []
    for name in names:
        key, lod, *tile = name.removeprefix("Shrub margin ").split(" / ")
        source = scene.doc["nodes"][scene.nodes[name]].get("extras", {}).get("publishedScene", "")
        if published:
            if key not in radii or lod not in ("default", "lod1") or source != f"scenery/{KIT}/scenes/{key}/{lod}.gltf":
                raise ValueError(f"{name} has a different published asset")
            if len(tile) != int(lod == "lod1"):
                raise ValueError(f"{name} has an unexpected model wrapper")
        elif source.split("/")[-2:] != [key, "lod1.gltf"] or lod != "lod1":
            raise ValueError(f"{name} has a different legacy asset")

        item = inspections.get(name)
        if item is not None:
            if (item["model"] != key or item["path"] != source
                    or item["species"] != key.removeprefix(KIT + ".").rsplit("-", 1)[0]):
                raise ValueError(f"{name} specimen identifies a different published asset")
            yaw = item["yaw"]
            expected = scene._transform({"translation": item["position"], "scale": item["scale"],
                                         "rotation": [0, np.sin(yaw / 2), 0, np.cos(yaw / 2)]})

        count = 0
        for matrix, vertices in groundcover_geometry(scene, name):
            points = vertices[:, [0, 2]]
            hull = shapely.MultiPoint(points).convex_hull
            if not region.covers(hull) or len(obstacles.query(hull, predicate="intersects")):
                raise ValueError(f"{name} intersects a protected surface")
            if published:
                center = matrix[[0, 2], 3]
                size = np.linalg.norm(matrix[:3, :3], axis=0)
                radius = float(radii[key] * size[0])
                if (size[0] <= 0 or not np.allclose(size, size[0], rtol=0, atol=1e-5)
                        or np.linalg.norm(points - center, axis=1).max() > radius + 1e-4):
                    raise ValueError(f"{name} exceeds its reserved crown radius")
                if np.any(np.linalg.norm(protected[:, :2] - center, axis=1) < protected[:, 2] + radius - 1e-4):
                    raise ValueError(f"{name} crown clearance intersects a protected site")
                if item is not None and (not np.allclose(matrix, expected, rtol=0, atol=1e-4)
                                         or not np.isclose(radius, item["crownRadius"], rtol=0, atol=1e-5)):
                    raise ValueError(f"{name} specimen transform or crown radius differs")
                # Reservations must include an empty margin even where leaf cards
                # leave their own gaps. Use circles rather than intersecting hulls.
                for other, other_radius in placements:
                    if np.linalg.norm(center - other[[0, 2]]) < radius + other_radius + 0.8 - 1e-4:
                        raise ValueError(f"{name} overlaps another shrub clearance")
                placements.append((matrix[:3, 3], radius))
            count += 1
        if not count or (item is not None and count != 1):
            raise ValueError(f"{name} has an unexpected instance count")
        counts[key] += count
    actual_positions = [position for position, _ in placements]
    for item in specimens:
        if "patchPositions" not in item:
            continue
        members = np.asarray(item["patchPositions"])
        if (members.ndim != 2 or members.shape[1] != 3 or not 1 <= len(members) <= 6
                or len(np.unique(members, axis=0)) != len(members)
                or not np.isclose(members, item["position"], rtol=0, atol=1e-4).all(axis=1).any()):
            raise ValueError(f"{item['node']} has an invalid woodland patch receipt")
        distances = np.linalg.norm(members[:, None, [0, 2]] - members[None, :, [0, 2]], axis=2)
        if (distances.max() > 10.4 + 1e-4 or
                not np.isclose(members[:, None], actual_positions, rtol=0, atol=1e-4).all(axis=2).any(axis=1).all()):
            raise ValueError(f"{item['node']} patch positions differ from the GLB")
    if (dict(counts) != summary.get("shrubsByType", {}) or counts.total() != summary.get("shrubInstances", 0)
            or counts.total() > parameters.get("shrubBudget", 0)):
        raise ValueError("Rendered woodland shrubs disagree with the budget or placement counts")
    streamside = check_streamside_patches(bank_patches, placements, summary.get("riparianAlders", []), water)
    banks = f" Verified {streamside} streamside shrubs in {len(bank_patches)} alder patches." if streamside else ""
    return f"Checked the actual model footprints of {counts.total()} woodland shrubs.{banks}"
