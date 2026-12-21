# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2", "shapely>=2.1,<3"]
# ///
"""Replay a downloaded r077 house recipe with its published and rebuilt modules."""

import argparse
import json
from math import isfinite
from pathlib import Path
import re
from subprocess import CalledProcessError
from tempfile import TemporaryDirectory

from r077_house import FLOOR_TILE, HOUSE_FRAME, HOUSE_RECIPE_SCHEMA, KIT, compose_house
from r077_settlement_props import COTTAGE_FURNITURE, WORKROOM_FURNITURE, settlement_prop_model

_NAME = re.compile(r"[A-Za-z0-9][A-Za-z0-9 ._-]*")
_ASSET_PATH = re.compile(rf"{re.escape(KIT)}/scenes/outpost\.kit\.[a-z0-9-]+/[a-z0-9-]+\.gltf")
_DIGEST = re.compile(r"[a-f0-9]{64}")
_FURNITURE = tuple(settlement_prop_model(kind, "rebuilt") for kind in (*COTTAGE_FURNITURE, *WORKROOM_FURNITURE))


def _matches(pattern, text):
    return isinstance(text, str) and pattern.fullmatch(text) is not None


def _bundled_scene(path):
    return path == FLOOR_TILE or path in _FURNITURE or _matches(_ASSET_PATH, path)


def _number(value):
    # JSON booleans are distinct from numeric transforms. glTF uses finite floats.
    return type(value) in (float, int) and abs(value) <= 3.4028234e38 and isfinite(value)


def _vector(value):
    return isinstance(value, list) and len(value) == 3 and all(_number(field) for field in value)


def _read_recipe(path):
    recipe = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(recipe, dict) or recipe.get("schema") != HOUSE_RECIPE_SCHEMA:
        raise ValueError(f"Expected schema {HOUSE_RECIPE_SCHEMA}")
    frame = recipe.get("frame")
    if not isinstance(frame, dict) or {"yawUnits": "radians", **frame} != HOUSE_FRAME:
        raise ValueError("Expected the r077 house frame in metres with +Y up, +Z entrance and radian yaw")
    root, house_id = recipe.get("root"), recipe.get("id")
    if not isinstance(root, dict) or not _matches(_NAME, root.get("name")) or not _matches(_NAME, house_id):
        raise ValueError("Expected valid house and root names")
    if not _vector(root.get("scale")) or any(value <= 0 for value in root["scale"]):
        raise ValueError("Expected three finite positive root scales")
    parts, sources = recipe.get("parts"), recipe.get("sources")
    if not isinstance(parts, list) or not parts or not isinstance(sources, list) or not sources:
        raise ValueError("Expected nonempty parts and sources")
    known_sources = {}
    for entry in sources:
        if not isinstance(entry, dict) or not _bundled_scene(entry.get("path")):
            raise ValueError("Source must name an Outpost module or a rebuilt house furnishing")
        source = entry["path"]
        if source in known_sources or not all(_matches(_DIGEST, entry.get(key)) for key in ("sha256", "sceneSha256")):
            raise ValueError(f"Invalid or duplicate source digest for {source}")
        known_sources[source] = (entry["sha256"], entry["sceneSha256"])
    names, used_sources = set(), set()
    for part in parts:
        if not isinstance(part, dict) or not _matches(_NAME, part.get("name")) or part["name"] in names:
            raise ValueError("Expected a unique valid name for each house part")
        if not _bundled_scene(part.get("path")) or part["path"] not in known_sources:
            raise ValueError(f"Part {part['name']} must reference a pinned Outpost kit scene or house furnishing")
        if not _vector(part.get("position")) or not _number(part.get("yaw")):
            raise ValueError(f"Part {part['name']} needs a finite XYZ position and yaw")
        if "scale" in part and (not _vector(part["scale"]) or any(value <= 0 for value in part["scale"])):
            raise ValueError(f"Part {part['name']} needs three finite positive scales")
        names.add(part["name"])
        used_sources.add(part["path"])
    item = {"id": house_id, "node": root["name"], "scale": root["scale"], "parts": parts}
    return item, {name: known_sources[name] for name in used_sources}


def replay_house(recipe, output, public, asset_tooling):
    """Compose the selected modules and publish a new GLB only after source verification."""
    item, expected = _read_recipe(recipe)
    if output.suffix != ".glb":
        raise ValueError("Choose a .glb output path")
    if output.exists() or output.is_symlink():
        raise FileExistsError(f"Output already exists: {output}")
    output.parent.mkdir(exist_ok=True, parents=True)
    with TemporaryDirectory(dir=output.parent) as temp:
        staged = Path(temp) / "house.glb"
        receipt = compose_house(staged, item, public, asset_tooling)
        actual = {asset["path"]: (asset["sha256"], asset["sceneSha256"]) for asset in receipt["assets"]}
        if actual != expected:
            changed = sorted(name for name in expected.keys() | actual.keys() if expected.get(name) != actual.get(name))
            raise ValueError(f"Published sources differ from the saved recipe: {', '.join(changed)}")
        # Link the complete file without replacing a destination created during the bake.
        output.hardlink_to(staged)
    return receipt["sha256"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("recipe", type=Path)
    parser.add_argument("--public", type=Path, required=True, help="directory with the fitted house's Outpost bundle")
    parser.add_argument("--asset-tooling", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True, help="destination .glb file, which must be new")
    args = parser.parse_args()
    try:
        digest = replay_house(args.recipe, args.out, args.public, args.asset_tooling)
    except (ValueError, OSError, CalledProcessError) as error:
        parser.exit(1, f"{error}\n")
    print(f"{digest}  {args.out}")


if __name__ == "__main__":
    main()
