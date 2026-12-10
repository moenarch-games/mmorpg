"""Measure the optional woodland shrubs from the composed GLB."""

from collections import Counter

from check_r077_foliage import groundcover_instances


def check_shrubs(scene, report, region, obstacles):
    summary = report["scene"]
    names = [name for name in scene.nodes if name.startswith("Shrub margin ")]
    if not names and not summary.get("shrubInstances"):
        return
    counts = Counter()
    for name in names:
        key = name.split(" / ")[0].removeprefix("Shrub margin ")
        source = scene.doc["nodes"][scene.nodes[name]].get("extras", {}).get("publishedScene", "")
        if source.split("/")[-2:] != [key, "lod1.gltf"]:
            raise ValueError(f"{name} has a different published asset")
        for _, bounds in groundcover_instances(scene, name):
            if not region.covers(bounds) or len(obstacles.query(bounds, predicate="intersects")):
                raise ValueError(f"{name} intersects a protected surface")
            counts[key] += 1
    if (dict(counts) != summary.get("shrubsByType", {}) or counts.total() != summary.get("shrubInstances", 0)
            or counts.total() > report.get("parameters", {}).get("shrubBudget", 0)):
        raise ValueError("Rendered woodland shrubs disagree with the budget or placement counts")
    return f"Checked the actual model footprints of {counts.total()} woodland shrubs."
