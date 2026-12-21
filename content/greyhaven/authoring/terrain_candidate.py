# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2", "pillow>=10.1"]
# ///
"""An offline terrain candidate for one named area, for review (#1394).

    uv run content/greyhaven/authoring/terrain_candidate.py --worldgen ../worldgen --out DIR
    uv run content/greyhaven/authoring/terrain_candidate.py --verify DIR

The first command exports the area's geography fixture (geography_fixture.py), has the shared
`worldgen` generator amplify and erode it with the saved settings and seeds of
terrain-candidates/<name>.json, and writes into DIR:

    fixture/        the read-only geography fixture the candidate was made from
    amplified/      worldgen's noise-amplified surface at 1 m (comparison only)
    eroded/         worldgen's eroded surface on the zone's own 4 m lattice, with its maps
    candidate.bin   the eroded surface as height offsets over the zone grid (the game's input), and
                    the fine patches of the spec's `fine` blocks near water (fine_ground.py, #1625)
    candidate.json  identity, inputs, settings, cost, checks and conflicts
    maps/           matched maps of the unmodified, amplified and eroded surfaces

It bakes twice and refuses when the bytes differ, and refuses a candidate that moves an exactly
protected sample or the window's edge. Nothing in content/ changes: the candidate reaches the game
only in a candidate build, `MMORPG_TERRAIN_CANDIDATE=DIR/candidate.bin` (docs/TERRAIN_CANDIDATE.md).

`--verify` exports the fixture again from such a candidate build and checks that the zone's ground
is the fixture's plus the offsets, that no exactly protected sample moved and that areas and rules
are unchanged.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw

import channel
import fine_ground
import waterside

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[2]
SPECS = HERE / "terrain-candidates"
FORMAT = "mmorpg.greyhaven.terrain-candidate"
REFINEMENT_FORMAT = "mmorpg.greyhaven.terrain-refinement"
# Adopted refinements: content, read by crates/mmorpg-greyhaven/src/greyhaven_vale/refinement.rs.
REFINEMENTS = REPO / "content" / "greyhaven" / "terrain-refinements"
# crates/mmorpg-greyhaven/src/greyhaven_vale/candidate.rs reads this layout, and version 2
# with fine patches after it (fine_ground.py, #1625).
MAGIC = fine_ground.MAGIC_V1
VARIABLE = "MMORPG_TERRAIN_CANDIDATE"
# water-v2.bin: this, the block as candidate.bin's header, then (current, foam) bytes per sample.
WATER_MAGIC = b"MMWV\x01\0\0\0"
EXPORTER = ["cargo", "run", "-q", "--release", "--locked", "-p", "mmorpg-scenery",
            "--example", "export-geography-fixture", "--"]
# Slopes (rise over run) reported as steep: 30° and the 45° no unit walks up.
STEEP = {"over30deg": 0.577, "over45deg": 1.0}


class Refused(Exception):
    pass


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def git(repo: Path, *args: str) -> str:
    return subprocess.run(["git", "-C", str(repo), *args], capture_output=True, text=True, check=True).stdout.strip()


def run_measured(command: list[str], cwd: Path) -> tuple[bytes, float, int]:
    """Runs `command`, returning its stdout, wall seconds and peak resident kilobytes."""
    start = time.monotonic()
    with tempfile.TemporaryFile() as out, tempfile.TemporaryFile() as err:
        process = subprocess.Popen(command, cwd=cwd, stdout=out, stderr=err)
        # wait4 rather than Popen.wait: it reports the child's own resource use.
        _, status, usage = os.wait4(process.pid, 0)
        process.returncode = os.waitstatus_to_exitcode(status)
        seconds = time.monotonic() - start
        out.seek(0)
        err.seek(0)
        if process.returncode != 0:
            raise Refused(f"{command[0]} failed:\n{err.read().decode(errors='replace')}")
        return out.read(), seconds, usage.ru_maxrss


def grid(doc: dict, layer) -> np.ndarray:
    w = doc["window"]
    return np.asarray(layer).reshape(w["rows"], w["columns"])


def bilinear(heights: np.ndarray, w: dict, x: float, z: float) -> float:
    fx = min(max((x - w["origin"][0]) / w["step"], 0), w["columns"] - 1.001)
    fz = min(max((z - w["origin"][1]) / w["step"], 0), w["rows"] - 1.001)
    c, r = int(fx), int(fz)
    u, v = fx - c, fz - r
    top = heights[r, c] * (1 - u) + heights[r, c + 1] * u
    bottom = heights[r + 1, c] * (1 - u) + heights[r + 1, c + 1] * u
    return float(top * (1 - v) + bottom * v)


def between_samples(heights: np.ndarray, shape: tuple[int, int]) -> np.ndarray:
    """`heights` bilinear on a finer lattice of `shape` over the same extent."""
    rows = np.linspace(0, heights.shape[0] - 1, shape[0])
    columns = np.linspace(0, heights.shape[1] - 1, shape[1])
    r0 = np.minimum(rows.astype(int), heights.shape[0] - 2)
    c0 = np.minimum(columns.astype(int), heights.shape[1] - 2)
    v, u = (rows - r0)[:, None], (columns - c0)[None, :]
    top = heights[r0][:, c0] * (1 - u) + heights[r0][:, c0 + 1] * u
    bottom = heights[r0 + 1][:, c0] * (1 - u) + heights[r0 + 1][:, c0 + 1] * u
    return top * (1 - v) + bottom * v


def slope(heights_m: np.ndarray, step_m: float) -> np.ndarray:
    gz, gx = np.gradient(heights_m, step_m)
    return np.hypot(gx, gz)


# ---- baking ---------------------------------------------------------------------------------

def worldgen_examples(worldgen: Path) -> Path:
    subprocess.run(["cargo", "build", "-q", "--release", "--locked", "-p", "worldgen-core",
                    "--example", "amplify_fixture", "--example", "erode_fixture"], cwd=worldgen, check=True)
    target = Path(os.environ.get("CARGO_TARGET_DIR", worldgen / "target"))
    return (target if target.is_absolute() else worldgen / target) / "release" / "examples"


def read_body(folder: Path, name: str) -> tuple[dict, np.ndarray]:
    header = json.loads((folder / f"{name}.json").read_text())
    lattice = header["lattice"]
    count = lattice["columns"] * lattice["rows"]
    heights = np.fromfile(folder / f"{name}.bin", dtype="<i4", count=count)
    return header, heights.reshape(lattice["rows"], lattice["columns"])


# A candidate's world changes beside candidate.bin, which a candidate build embeds (#1598,
# crates/mmorpg-greyhaven/build.rs): the brook's level, moves and removals; added dressing; its
# collision from the one collision generator.
WORLD_FILES = ("world.json", "dressing.json", "collision.json")


def with_world(doc: dict, world: dict) -> dict:
    """The fixture as the candidate's world changes leave it for the stages that shape the
    ground: the brook at its new level and moved structures at their new places."""
    if not world:
        return doc
    surface = world.get("brook", {}).get("surface")
    course = world.get("brook", {}).get("course")
    waters = []
    for water in doc["hydrology"]["waters"]:
        if water["name"] == "Greyhaven Brook":
            if surface is not None:
                water = water | {"surface": surface}
            if course is not None:
                # A new course (candidate 4): its points and their bed, as the build reads them
                # (mmorpg_greyhaven::greyhaven_vale::candidate::brook_course).
                water = water | {"centre": course["points"][0],
                                 "channel": water["channel"] | {"points": course["points"], "bed": course["bed"]}}
                race = course.get("millRace")
                if race:
                    # The reach above the mill's wheel at its own level
                    # (mmorpg_greyhaven::greyhaven_vale::brook::mill_race).
                    waters.append({"name": "Greyhaven Mill Race", "centre": race["points"][0], "radii": [250, 250],
                                   "surface": race["surface"],
                                   "channel": {"current": water["channel"]["current"], "halfWidth": 250,
                                               "points": race["points"], "bed": race["bed"]}})
        waters.append(water)
    moves = {str(change["collider"]): change["by"] for change in world.get("moves", []) if "collider" in change}
    sites = []
    for site in doc["sites"]:
        by = moves.get(site["id"]) if site["kind"] in ("structure", "mesh") else None
        if by is not None:
            site = site | {"at": [site["at"][0] + by[0], site["at"][1] + by[2], site["at"][2] + by[1]]}
            if "footprint" in site:
                (x0, z0), (x1, z1) = site["footprint"]
                site["footprint"] = [[x0 + by[0], z0 + by[2]], [x1 + by[0], z1 + by[2]]]
            if "heights" in site:
                site["heights"] = [h + by[1] for h in site["heights"]]
        sites.append(site)
    return doc | {"hydrology": doc["hydrology"] | {"waters": waters}, "sites": sites}


def write_world(out: Path, spec: dict, masonry: dict) -> None:
    """The candidate's world.json and dressing.json, and the dressing's collision.json from the
    one collision generator (collision.py --candidate)."""
    world = {key: value for key, value in spec["world"].items() if key in ("note", "brook", "moves", "remove", "spawns", "evidence")}
    (out / "world.json").write_text(json.dumps(world, indent=2) + "\n")
    dressing = {"version": 1, "area": f"candidate-{spec['name']}", "placements": masonry["placements"]}
    lines = ["{", f'  "version": 1,', f'  "area": "{dressing["area"]}",', '  "placements": [']
    lines += ["    " + json.dumps(p, separators=(",", ":")) + ("," if i + 1 < len(masonry["placements"]) else "")
              for i, p in enumerate(masonry["placements"])]
    lines += ["  ]", "}"]
    (out / "dressing.json").write_text("\n".join(lines) + "\n")
    subprocess.run([sys.executable, str(HERE / "collision.py"), "--candidate", str(out)], cwd=REPO, check=True)


def read_captured_fixture(path: Path, area: str, margin_metres: int) -> bytes:
    """Bind the exact export to its declared geography before passing it to worldgen."""
    try:
        text = path.read_bytes()
        snapshot = json.loads(text)
        recorded = snapshot.pop("fingerprint")
        subject = snapshot["subject"]
        canonical = json.dumps(snapshot, sort_keys=True, separators=(",", ":")).encode()
        matches = (
            snapshot["format"] == "mmorpg.greyhaven.geography-fixture"
            and snapshot["version"] == 1
            and sha256(canonical) == recorded
            and subject["name"] == area
            and subject["margin"] == 100 * margin_metres
        )
    except (OSError, ValueError, AttributeError, KeyError, TypeError) as error:
        raise Refused(f"invalid captured fixture {path}: {error}") from error
    if not matches:
        raise Refused("captured fixture format, digest, area or margin differs from the requested geography")
    return text


def bake(spec_path: Path, worldgen: Path, out: Path, *, fixture: Path | None = None,
         workflow: Path | None = None, editor: Path | None = None,
         runner: Path | None = None, rerun_from: Path | None = None) -> int:
    spec_bytes = spec_path.read_bytes()
    spec = json.loads(spec_bytes)
    if spec.get("version") != 1:
        raise Refused(f"{spec_path.name}: unknown version {spec.get('version')}")
    out.mkdir(parents=True, exist_ok=True)
    cost: dict = {}
    # A candidate that replaces an adopted refinement (#1394, candidate 2 of Delving Heights) is
    # baked from the ground before it, so erosion does not run twice. Its file still holds offsets
    # over the accepted ground: a candidate build lays them on top as for any candidate, and an
    # adoption stacks them after the refinement they replace.
    replaces = spec.get("replaces")
    if replaces and (spec.get("keepAdopted") or "channel" in spec or "waterside" in spec):
        raise Refused("a candidate that replaces a refinement has no keepAdopted, channel or waterside stage")

    if fixture and replaces:
        raise Refused("a replacement needs both accepted and unrefined exports; omit --fixture")

    def export(folder: Path, unrefined: bool) -> None:
        if fixture:
            text = read_captured_fixture(fixture, spec["area"], spec["marginMetres"])
            folder.mkdir(parents=True, exist_ok=True)
            (folder / "fixture.json").write_bytes(text)
            return
        subprocess.run(["uv", "run", str(HERE / "geography_fixture.py"), "--area", spec["area"],
                        "--margin", str(spec["marginMetres"]), "--out", str(folder)]
                       + (["--unrefined"] if unrefined else []), cwd=REPO, check=True)

    fixture_dir = out / "fixture"
    start = time.monotonic()
    export(fixture_dir, False)
    cost["fixtureSeconds"] = round(time.monotonic() - start, 2)
    # The fixture worldgen generates from: the accepted ground's, or the ground before the
    # refinement a candidate replaces (base/).
    base_dir = fixture_dir
    if replaces:
        base_dir = out / "base"
        start = time.monotonic()
        export(base_dir, True)
        cost["baseFixtureSeconds"] = round(time.monotonic() - start, 2)
    fixture_path = base_dir / "fixture.json"

    if workflow:
        import terrain_workflow
        if terrain_workflow.dispatch(spec_path, worldgen, out, workflow, editor, runner, rerun_from, cost):
            raise Refused("the refinement workflow failed; see stage diagnostics above")
        return 0
    examples = worldgen_examples(worldgen)
    amplified_dir, eroded_dir = out / "amplified", out / "eroded"
    for folder in (amplified_dir, eroded_dir):
        shutil.rmtree(folder, ignore_errors=True)
    report, seconds, rss = run_measured(
        [str(examples / "amplify_fixture"), str(fixture_path), "--out", str(amplified_dir),
         "--subdivision", str(spec["amplified"]["subdivision"])], REPO)
    (amplified_dir / "report.json").write_bytes(report)
    cost["amplify"] = {"seconds": round(seconds, 2), "peakResidentKb": rss,
                       "bodyBytes": (amplified_dir / "amplified.bin").stat().st_size}

    settings_path = out / "erosion-settings.json"
    settings_path.write_text(json.dumps(spec["erosion"], indent=2, sort_keys=True) + "\n")
    erode = [str(examples / "erode_fixture"), str(fixture_path), "--subdivision", "1",
             "--settings", str(settings_path), "--no-sweep"]
    report, seconds, rss = run_measured(erode + ["--out", str(eroded_dir)], REPO)
    (eroded_dir / "report.json").write_bytes(report)
    cost["erode"] = {"seconds": round(seconds, 2), "peakResidentKb": rss,
                     "bodyBytes": (eroded_dir / "eroded.bin").stat().st_size}
    with tempfile.TemporaryDirectory() as again:
        run_measured(erode + ["--no-images", "--out", again], REPO)
        if (Path(again) / "eroded.bin").read_bytes() != (eroded_dir / "eroded.bin").read_bytes():
            raise Refused("two erosion bakes of the same inputs differ")

    return package_candidate(spec_path, worldgen, out, fixture_dir, fixture_path, amplified_dir, eroded_dir, cost)


def package_candidate(spec_path: Path, worldgen: Path, out: Path, fixture_dir: Path, fixture_path: Path,
                      amplified_dir: Path, eroded_dir: Path, cost: dict) -> int:
    """The common quantization, protection, diagnostic and candidate file boundary."""
    spec_bytes = spec_path.read_bytes()
    spec = json.loads(spec_bytes)
    replaces = spec.get("replaces")
    doc = json.loads((fixture_dir / "fixture.json").read_text())
    w = doc["window"]
    base_doc = json.loads(fixture_path.read_text()) if replaces else doc
    eroded_header, eroded_mm = read_body(eroded_dir, "eroded")
    lattice = eroded_header["lattice"]
    if [lattice["origin"], lattice["step"], lattice["columns"], lattice["rows"]] != \
            [w["origin"], w["step"], w["columns"], w["rows"]]:
        raise Refused("the eroded lattice is not the fixture's window")
    if eroded_header["source"]["fixtureFingerprint"] != base_doc["fingerprint"]:
        raise Refused("the eroded surface was not baked from this fixture")

    # `ground` is the base the stages shape (the accepted ground, or the ground before the
    # refinement a candidate replaces); `accepted` is what candidate.bin's offsets are over.
    ground = grid(base_doc, base_doc["layers"]["height"]).astype(np.int64)
    accepted = grid(doc, doc["layers"]["height"]).astype(np.int64)
    replaced, others = None, {}
    if replaces:
        replaced = replaced_refinement(replaces, w)
        # Other adopted refinements may reach into the window too (Greyhaven ground 4's banks in
        # Delving Heights, #1394). The file's offsets stay over the ground with the replaced one,
        # so an adoption stacks the candidate after all of them and keeps what they add.
        others = other_refinements(replaces, w)
        if not np.array_equal(accepted, ground + replaced["offsets"] + sum(others.values(), np.zeros_like(ground))):
            raise Refused(f"the accepted ground in the window is not the unrefined ground plus {replaces} "
                          "and the other adopted refinements: something else changes it")
    offsets = np.rint(eroded_mm / 10.0).astype(np.int64) - ground
    protection = grid(doc, doc["protection"]["height"])
    conflicts = []
    exact_moved = int(np.count_nonzero(offsets[protection == 2]))
    edge = np.ones_like(offsets, dtype=bool)
    edge[1:-1, 1:-1] = False
    edge_moved = int(np.count_nonzero(offsets[edge]))
    if exact_moved or edge_moved:
        raise Refused(f"the candidate moves {exact_moved} exactly protected samples and {edge_moved} on the window's edge")

    # A region-wide candidate keeps the refinements the owner already adopted (#1598): erosion
    # fades out towards their blocks. Their water was exact when they were baked, so the channel
    # stage may still carve it unless the spec keeps the blocks from it too.
    adopted = adopted_blocks(w) if spec.get("keepAdopted") else np.zeros(offsets.shape, dtype=bool)
    if adopted.any():
        ramp = int(spec["erosion"].get("protectionRamp", 10))
        fade = np.clip(channel.chebyshev_distance(adopted, ramp + 1) / (ramp + 1), 0, 1)
        offsets = np.rint(offsets * fade).astype(np.int64)
    erosion_offsets = offsets.copy()
    # The candidate's world changes (#1598, candidate 3): the brook's level and the moved
    # structures are what the later stages shape the ground for. The fixture itself, which
    # identifies the accepted content, stays as exported.
    doc = with_world(doc, spec.get("world", {}))
    channel_report, water_v2, channel_moved = None, None, np.zeros(offsets.shape, dtype=bool)
    if "channel" in spec:
        kept = adopted if spec["channel"].get("keepAdopted") else None
        carved, channel_report, water_v2, channel_moved = channel.carve(doc, ground + offsets, spec["channel"], kept)
        offsets = carved - ground
        channel_report["exactProtectedMoved"] = int(np.count_nonzero(channel_moved & (protection == 2)))
        channel_report["adoptedBlockMoved"] = int(np.count_nonzero(channel_moved & adopted))
        if np.count_nonzero(offsets[edge]):
            raise Refused("the channel stage moved a sample on the window's edge")
    amplified_header, amplified_mm = read_body(amplified_dir, "amplified")
    waterside_report = None
    if "waterside" in spec:
        # The brook's masonry and the fine ground near water (#1598, candidate 3): the walls,
        # steps and abutments are the candidate's dressing, which collides through the one
        # collision generator.
        # Where the candidate moves the brook (candidate 4), its old bed inside the palisade
        # becomes meadow before the new channel is shaped.
        dried, dry_report = waterside.dry_course(doc, spec["waterside"], ground + offsets)
        offsets = dried - ground
        masonry = waterside.layout(doc, ground + offsets, spec["waterside"])
        try:
            patches, carved, blocks = waterside.fine_patches(doc, spec, ground + offsets, masonry)
        except ValueError as error:
            raise Refused(str(error)) from error
        found = fine_ground.problems(patches, w["zoneCell"], w["columns"], w["rows"])
        if found:
            raise Refused("; ".join(found))
        moved_by_fine = (carved - ground - offsets) != 0
        offsets = carved - ground
        if np.count_nonzero(offsets[edge]):
            raise Refused("the waterside stage moved a sample on the window's edge")
        write_world(out, spec, masonry)
        waterside_report = {"blocks": blocks, "masonry": masonry["notes"], "reach": masonry["reach"],
                            "coarseSamplesSetToFine": int(np.count_nonzero(moved_by_fine)), "oldCourseDried": dry_report,
                            "placements": len(masonry["placements"])}
    else:
        patches = fine_patches(spec, doc, ground, offsets, amplified_mm) if "fine" in spec else []
    # What the file holds: the offsets over the accepted ground. The fine patches are over the
    # candidate's coarse ground, whichever ground the offsets are counted from.
    base_offsets = offsets
    if replaced is not None:
        offsets = base_offsets - replaced["offsets"]
        if np.count_nonzero(offsets[edge]):
            raise Refused(f"the candidate and {replaces} differ on the window's edge")
    if np.abs(offsets).max() > 32767:
        raise Refused("an offset does not fit the candidate file")
    body = fine_ground.encode(w["zoneCell"], w["columns"], w["rows"], offsets, patches)
    (out / "candidate.bin").write_bytes(body)
    water_body = b""
    if water_v2 is not None:
        # Water v2's per-vertex inputs on the same block (red: current, green: foam). The
        # candidate file carries heights only; this is the input a later water mesh reads.
        water_body = WATER_MAGIC + np.array([w["zoneCell"][0], w["zoneCell"][1], w["columns"], w["rows"]],
                                            dtype="<u2").tobytes() + water_v2.tobytes()
        (out / "water-v2.bin").write_bytes(water_body)

    subdivision = spec["amplified"]["subdivision"]
    checks, more = measure(doc, accepted, offsets, protection, amplified_mm, subdivision, detail_ground=ground)
    conflicts += more
    checks["exactProtectedMoved"] = int(np.count_nonzero(offsets[protection == 2]))
    if replaced is not None:
        # The review's other view: the candidate against the ground before the refinement it
        # replaces, as the refinement itself was reviewed.
        unrefined_checks, unrefined_conflicts = measure(base_doc, ground, base_offsets, protection,
                                                        amplified_mm, subdivision)
        unrefined_checks["exactProtectedMoved"] = int(np.count_nonzero(base_offsets[protection == 2]))
        checks["versusUnrefined"] = unrefined_checks | {"conflicts": unrefined_conflicts}
        checks["protectionSameOnBothGrounds"] = bool(np.array_equal(
            protection, grid(base_doc, base_doc["protection"]["height"])))
    checks["exactProtectedMovedByErosion"] = int(np.count_nonzero(erosion_offsets[protection == 2]))
    checks["exactProtectedMovedByChannel"] = channel_report["exactProtectedMoved"] if channel_report else 0
    checks["adoptedRefinementSamplesKept"] = int(adopted.sum())
    if channel_report:
        checks["channel"] = channel_report
        if channel_report["banksShortOfFreeboard"]:
            conflicts.append({"kind": "bankShortOfFreeboard", "count": channel_report["banksShortOfFreeboard"],
                              "note": "Samples beside a water whose bank would need more than the channel "
                                      "stage's largest raise to stand above the surface: the water's edge "
                                      "may still stand proud of the ground there."})
    if patches:
        checks["fine"] = fine_ground.summary(patches)
        checks["fine"]["blocks"] = [{"zoneCell": list(p.zone_cell), "cells": list(p.cells)} for p in patches]
    if waterside_report:
        checks["waterside"] = waterside_report
        if channel_report:
            # The waterside stage moves water samples too: count what both stages moved.
            checks["exactProtectedMovedByChannel"] = int(
                np.count_nonzero(((offsets - erosion_offsets) != 0)[protection == 2]))
    worldgen_checks = eroded_header["checks"]
    kept = worldgen_checks.pop("keptDepressions", [])
    identity = {
        "format": FORMAT,
        "version": 1,
        "name": spec["name"],
        "note": "A review candidate. Not adopted content: see docs/TERRAIN_CANDIDATE.md.",
        "input": {
            "mmorpgCommit": git(REPO, "rev-parse", "HEAD"),
            "mmorpgDirty": bool(git(REPO, "status", "--porcelain")),
            "contentRevision": doc["contentRevision"],
            "fixtureFingerprint": doc["fingerprint"],
            "fixtureSha256": sha256((fixture_dir / "fixture.json").read_bytes()),
            "worldgenCommit": git(worldgen, "rev-parse", "HEAD"),
            "worldgenDirty": bool(git(worldgen, "status", "--porcelain")),
            "spec": str(spec_path.relative_to(REPO)) if spec_path.is_relative_to(REPO) else spec_path.name,
            "specSha256": sha256(spec_bytes),
        },
        "area": doc["subject"],
        "block": {"zoneCell": w["zoneCell"], "columns": w["columns"], "rows": w["rows"],
                  "step": w["step"], "origin": w["origin"]},
        "seeds": {"spec": spec["seeds"], "fixture": doc["seeds"], "erosionLayer": eroded_header["erosionSeed"],
                  "amplifiedAreas": amplified_header.get("seeds")},
        "settings": {"erosion": eroded_header["settings"], "amplified": amplified_header["settings"]},
        "output": {
            "candidateSha256": sha256(body),
            "candidateBytes": len(body),
            "erodedFingerprint": eroded_header["fingerprint"],
            "erodedDigest": eroded_header.get("digest"),
            "amplifiedFingerprint": amplified_header["fingerprint"],
            "amplifiedDigest": amplified_header["digest"],
            "repeatBakeIdentical": True,
            "waterV2Sha256": sha256(water_body) if water_body else None,
            # A candidate's world changes (#1598): what a candidate build reads beside candidate.bin.
            "world": {name: sha256((out / name).read_bytes()) for name in WORLD_FILES if (out / name).exists()},
        },
        "cost": cost,
        "checks": checks,
        "worldgenChecks": worldgen_checks,
        "keptDepressions": kept,
        "sourceFindings": {"count": len(eroded_header.get("findings", [])),
                           "kinds": sorted({f["kind"] for f in eroded_header.get("findings", [])})},
        "conflicts": conflicts,
    }
    if replaced is not None:
        identity["replaces"] = {
            "name": replaces, "sha256": replaced["sha256"], "offsets": replaced["fingerprint"],
            "baseFixtureFingerprint": base_doc["fingerprint"], "baseFixtureSha256": sha256(fixture_path.read_bytes()),
            "note": "Eroded from the ground before this refinement (base/); candidate.bin holds the difference "
                    "over the accepted ground, which includes it, so an adoption stacks it after the refinement "
                    "and after any other adopted refinement that changes the window (otherRefinements).",
            # Samples another adopted refinement changes in the window, and how many of them the
            # candidate changes too (where the two would add up).
            "otherRefinements": {
                other: {"changedSamples": int(np.count_nonzero(delta)),
                        "alsoChangedByCandidate": int(np.count_nonzero((delta != 0) & (offsets != 0)))}
                for other, delta in others.items()
            },
        }
    (out / "candidate.json").write_text(json.dumps(identity, indent=2, sort_keys=True) + "\n")
    limit = max(6.0, spec["erosion"].get("maxIncision", 6.0))
    maps(doc, accepted, offsets, protection, amplified_mm, out / "maps", detail_ground=ground,
         delta_limit=limit, patches=patches)
    if replaced is not None:
        maps(base_doc, ground, base_offsets, protection, amplified_mm, out / "maps-unrefined",
             delta_limit=limit, patches=patches)
    if water_v2 is not None:
        channel_maps(doc, ground, erosion_offsets, offsets, water_v2, out / "maps")
    print(f"{spec['name']}: {w['columns']} × {w['rows']} samples at {w['step'] // 100} m; "
          f"{checks['changedSamples']} moved, {checks['offsetCm']['min']}..{checks['offsetCm']['max']} cm; "
          f"erosion moved 0 exactly protected samples, the channel stage {checks['exactProtectedMovedByChannel']}; "
          f"{len(conflicts)} conflicts to review; "
          f"candidate sha256 {identity['output']['candidateSha256'][:16]}; wrote {out}")
    return 0


def replaced_refinement(name: str, w: dict) -> dict:
    """The adopted refinement `name` a candidate replaces: its offsets over the window, which must
    be its block, and its identity."""
    record = json.loads((REFINEMENTS / f"{name}.json").read_text())
    body = (REFINEMENTS / f"{name}.bin").read_bytes()
    if sha256(body) != record["sha256"]:
        raise Refused(f"{name}.bin is not the file its record names")
    cell, columns, rows, offsets, patches = fine_ground.decode(body)
    if [list(cell), columns, rows] != [w["zoneCell"], w["columns"], w["rows"]]:
        raise Refused(f"{name}'s block is not the candidate's window")
    if patches:
        raise Refused(f"{name} has fine patches; a candidate replacing it would have to merge them")
    return {"offsets": offsets, "sha256": record["sha256"], "fingerprint": record["offsets"]}


def other_refinements(name: str, w: dict) -> dict:
    """The coarse offsets of every adopted refinement but `name` over the window `w`, by name,
    for those that change a sample in it."""
    found = {}
    for path in sorted(REFINEMENTS.glob("*.json")):
        if path.stem == name:
            continue
        cell, columns, rows, offsets, _ = fine_ground.decode((REFINEMENTS / f"{path.stem}.bin").read_bytes())
        window = np.zeros((w["rows"], w["columns"]), dtype=np.int64)
        c0, r0 = cell[0] - w["zoneCell"][0], cell[1] - w["zoneCell"][1]
        cs, rs = max(c0, 0), max(r0, 0)
        ce, re_ = min(c0 + columns, w["columns"]), min(r0 + rows, w["rows"])
        if ce > cs and re_ > rs:
            window[rs:re_, cs:ce] = offsets[rs - r0:re_ - r0, cs - c0:ce - c0]
        if window.any():
            found[path.stem] = window
    return found


def select_fine_blocks(select: dict, doc: dict, ground: np.ndarray, offsets: np.ndarray) -> list[dict]:
    """Fine blocks where the refined ground shows (#1394, Atlas 5.1.i1394-2): the subject area's
    valley floors, where erosion lowered the ground by `valleyIncisionM` or more, and its cliffs,
    steeper than `cliffSlope` (rise over run) on the candidate's ground.

    The window is cut into tiles of `tileCells` × `tileCells` cells, starting one cell in from its
    edge so every block stays inside it. A tile is refined when at least `minShare` of its samples
    are wanted; refined tiles merge into rectangles, along each tile row and then down identical
    runs. When that makes more than `maxPatches` blocks, `minShare` rises in steps of 0.05, since
    every ground read scans the patches (`fine-ground-reads`)."""
    w = doc["window"]
    candidate_m = (ground + offsets) / 100.0
    subject = grid(doc, doc["layers"]["area"]) == doc["subject"]["area"]
    valley = offsets <= -round(select["valleyIncisionM"] * 100)
    cliff = slope(candidate_m, w["step"] / 100) >= select["cliffSlope"]
    wanted = (valley | cliff) & subject
    tile = select["tileCells"]
    tile_rows, tile_columns = (w["rows"] - 2) // tile, (w["columns"] - 2) // tile
    share = np.array([[wanted[1 + i * tile:1 + (i + 1) * tile, 1 + j * tile:1 + (j + 1) * tile].mean()
                       for j in range(tile_columns)] for i in range(tile_rows)])
    threshold = select["minShare"]
    while True:
        chosen = share >= threshold - 1e-9
        rectangles: list[list[int]] = []  # [first tile row, first tile column, tile columns, tile rows]
        open_runs: dict[tuple[int, int], list[int]] = {}
        for i in range(tile_rows):
            runs, j = [], 0
            while j < tile_columns:
                if chosen[i, j]:
                    start = j
                    while j < tile_columns and chosen[i, j]:
                        j += 1
                    runs.append((start, j - start))
                else:
                    j += 1
            next_runs = {}
            for run in runs:
                rectangle = open_runs.get(run)
                if rectangle is None:
                    rectangle = [i, run[0], run[1], 0]
                    rectangles.append(rectangle)
                rectangle[3] += 1
                next_runs[run] = rectangle
            open_runs = next_runs
        if len(rectangles) <= select["maxPatches"]:
            break
        threshold += 0.05
    blocks = [{"zoneCell": [w["zoneCell"][0] + 1 + c * tile, w["zoneCell"][1] + 1 + r * tile],
               "cells": [n * tile, m * tile]} for r, c, n, m in rectangles]
    return sorted(blocks, key=lambda block: (block["zoneCell"][1], block["zoneCell"][0]))


def fine_patches(spec: dict, doc: dict, ground: np.ndarray, offsets: np.ndarray,
                 amplified_mm: np.ndarray) -> list[fine_ground.Patch]:
    """The spec's fine blocks near water (#1625) as fine patches over the candidate's ground.

    `source: "amplified"` (the default) keeps worldgen's amplified detail: the candidate's coarse
    surface plus the amplified surface's departure from the unmodified one. `source: "coarse"`
    starts flat on the candidate's coarse surface, for a later stage to shape. `gain` scales the
    amplified departure (1 keeps it as worldgen made it). `blocks` lists the blocks, or `select`
    picks them where the refined ground shows (select_fine_blocks). `surface: "cubic"` lays them
    on the coarse ground's Catmull-Rom surface rather than its bilinear one, away from exactly
    protected samples (fine_ground.cubic_surface), so the walls of a channel cut diagonally across
    the 4 m lattice curve instead of stepping; `smoothSamples` first smooths that ground with a
    Gaussian of so many samples, which also takes out the zigzag of such a channel's floor. Either
    way the border is held to the coarse ground and `taperSamples` fine samples blend into it."""
    fine, w = spec["fine"], doc["window"]
    subdivision, taper = fine["subdivision"], fine.get("taperSamples", 2)
    source = fine.get("source", "amplified")
    amplified_subdivision = spec["amplified"]["subdivision"]
    if source not in ("amplified", "coarse"):
        raise Refused(f"unknown fine source {source}")
    if source == "amplified" and amplified_subdivision % subdivision:
        raise Refused(f"the amplified surface at 1/{amplified_subdivision} cell has no samples every 1/{subdivision}")
    expected = ((w["rows"] - 1) * amplified_subdivision + 1, (w["columns"] - 1) * amplified_subdivision + 1)
    if source == "amplified" and amplified_mm.shape != expected:
        raise Refused(f"the amplified surface is {amplified_mm.shape}, not the window's {expected}")
    candidate = ground + offsets
    patches = []
    gain = fine.get("gain", 1.0)
    cubic = fine.get("surface", "bilinear")
    if cubic not in ("bilinear", "cubic"):
        raise Refused(f"unknown fine surface {cubic}")
    # Within a sample of an exactly protected one the bilinear surface stays, so roads, rivers and
    # structures keep the ground between their samples; the cubic one blends in over two more.
    exact = grid(doc, doc["protection"]["height"]) == 2
    cubic_weight = np.clip((channel.chebyshev_distance(exact, 4) - 1) / 2.0, 0, 1)
    smooth = fine_ground.smoothed(candidate, fine.get("smoothSamples", 0.0)) if cubic == "cubic" else None
    blocks = select_fine_blocks(fine["select"], doc, ground, offsets) if "select" in fine else fine["blocks"]
    for block in sorted(blocks, key=lambda block: (block["zoneCell"][1], block["zoneCell"][0])):
        cell, cells = tuple(block["zoneCell"]), tuple(block["cells"])
        try:
            surface = fine_ground.coarse_surface(candidate, w, cell, cells, subdivision)
            if cubic == "cubic":
                weight = fine_ground.coarse_surface(cubic_weight, w, cell, cells, subdivision)
                cubic_ground = fine_ground.cubic_surface(smooth, w, cell, cells, subdivision)
                surface = surface + weight * (cubic_ground - surface)
            if source == "amplified":
                ratio = amplified_subdivision // subdivision
                r0 = (cell[1] - w["zoneCell"][1]) * amplified_subdivision
                c0 = (cell[0] - w["zoneCell"][0]) * amplified_subdivision
                rows, columns = surface.shape
                amplified = amplified_mm[r0:r0 + (rows - 1) * ratio + 1:ratio,
                                         c0:c0 + (columns - 1) * ratio + 1:ratio] / 10.0
                surface = surface + gain * (amplified - fine_ground.coarse_surface(ground, w, cell, cells, subdivision))
            patches.append(fine_ground.patch_from_surface(candidate, w, cell, cells, subdivision, surface, taper))
        except ValueError as error:
            raise Refused(str(error)) from error
    found = fine_ground.problems(patches, w["zoneCell"], w["columns"], w["rows"])
    if found:
        raise Refused("; ".join(found))
    return patches


def measure(doc, ground, offsets, protection, amplified_mm, subdivision,
            detail_ground: np.ndarray | None = None) -> tuple[dict, list[dict]]:
    """The candidate's checks and conflicts against `ground`. worldgen's amplified surface departs
    from `detail_ground` (the ground it was made from; `ground` unless a candidate replaces a
    refinement)."""
    detail_ground = ground if detail_ground is None else detail_ground
    w = doc["window"]
    step_m = w["step"] / 100
    subject = grid(doc, doc["layers"]["area"]) == doc["subject"]["area"]
    candidate = ground + offsets
    conflicts: list[dict] = []

    def steep(heights_cm, mask):
        s = slope(heights_cm / 100.0, step_m)[mask]
        return {name: round(float((s > limit).mean()), 5) for name, limit in STEEP.items()} | {
            "max": round(float(s.max()), 3)}

    moved_sites = []
    for site in doc["sites"]:
        x, z = site["at"][0], site["at"][1]
        delta = bilinear(candidate, w, x, z) - bilinear(ground, w, x, z)
        if abs(delta) >= 10:
            moved_sites.append({"kind": site["kind"], "id": site.get("id", site.get("name")),
                                "at": [x, z], "groundChangeCm": round(delta)})
    if moved_sites:
        conflicts.append({
            "kind": "siteGroundMoved", "count": len(moved_sites),
            "worstCm": max((s["groundChangeCm"] for s in moved_sites), key=abs),
            "note": "Gameplay sites whose ground the candidate moves by 10 cm or more. Sites are "
                    "protected as blend, so they follow the ground; a spawn stands on the new ground.",
            "sites": moved_sites,
        })

    profiles = {}
    for kind, items in (("road", doc["roads"]), ("river", doc["hydrology"]["rivers"])):
        for item in items:
            inside = [p for p in item["profile"]
                      if w["origin"][0] <= p[1] <= w["origin"][0] + (w["columns"] - 1) * w["step"]
                      and w["origin"][1] <= p[2] <= w["origin"][1] + (w["rows"] - 1) * w["step"]]
            changed = sum(1 for p in inside
                          if round(bilinear(candidate, w, p[1], p[2])) != round(bilinear(ground, w, p[1], p[2])))
            profiles[f"{kind}:{item['name']}"] = {"points": len(inside), "changed": changed}
    changed_profiles = {name: v for name, v in profiles.items() if v["changed"]}
    if changed_profiles:
        conflicts.append({"kind": "profileMoved", "profiles": changed_profiles,
                          "note": "Road or river profile points whose ground changed."})

    # How far the ground beside a protected corridor now lies below it: an embankment.
    rules = grid(doc, doc["layers"]["rules"])
    bit = {rule["name"]: rule["bit"] for rule in doc["rules"]}
    height_class = {rule["name"]: rule["height"] for rule in doc["rules"]}
    for name, limit in (("road", 60), ("pad", 60), ("boundary", 150)):
        mask = (rules >> bit[name]) & 1 == 1
        # A rule the policy leaves free (the zone boundary since #1394's candidate 2) moves with
        # the ground around it, so it cannot stand proud of it.
        if not mask.any() or height_class[name] == "free":
            continue
        drop = np.zeros(ground.shape)
        for dr in range(-3, 4):
            for dc in range(-3, 4):
                shifted = np.roll(np.roll(offsets, dr, axis=0), dc, axis=1)
                drop = np.maximum(drop, offsets - shifted)
        worst = int(drop[mask].max())
        if worst > limit:
            conflicts.append({
                "kind": "embankment", "rule": name, "worstCm": worst,
                "note": f"Ground within 12 m of a {name} sample falls up to this much further than the "
                        "sample itself, so the feature stands prouder of its surroundings.",
            })

    amplified_cm = amplified_mm / 10.0
    detail = amplified_cm[::subdivision, ::subdivision] - detail_ground
    between = amplified_cm - between_samples(detail_ground, amplified_cm.shape)
    checks = {
        "samples": int(offsets.size),
        "changedSamples": int(np.count_nonzero(offsets)),
        "changedOver10cm": int(np.count_nonzero(np.abs(offsets) >= 10)),
        "subjectSamples": int(subject.sum()),
        "subjectChangedOver10cm": int(np.count_nonzero(np.abs(offsets[subject]) >= 10)),
        "offsetCm": {"min": int(offsets.min()), "max": int(offsets.max()),
                     "rms": round(float(np.sqrt((offsets.astype(float) ** 2).mean())), 1),
                     "meanInSubject": round(float(offsets[subject].mean()), 1)},
        "exactProtectedSamples": int((protection == 2).sum()),
        "exactProtectedMoved": 0,
        "blendProtectedSamples": int((protection == 1).sum()),
        "blendMeanAbsCm": round(float(np.abs(offsets[protection == 1]).mean()), 1),
        "freeMeanAbsCm": round(float(np.abs(offsets[protection == 0]).mean()), 1),
        "windowEdgeMoved": 0,
        "profiles": profiles,
        "steepInSubject": {"unmodified": steep(ground, subject), "eroded": steep(candidate, subject)},
        "amplifiedOnZoneLattice": {
            "note": "worldgen's amplification adds detail only between source samples, so on the "
                    "zone's 4 m lattice the amplified surface is the unmodified one.",
            "maxAbsCm": round(float(np.abs(detail).max()), 2),
            "betweenSamplesMaxCm": round(float(np.abs(between).max()), 1),
            "betweenSamplesRmsCm": round(float(np.sqrt((between ** 2).mean())), 1),
        },
        "sitesMoved": len(moved_sites),
    }
    return checks, conflicts


# ---- maps -----------------------------------------------------------------------------------

def hillshade(heights_m: np.ndarray, step_m: float) -> np.ndarray:
    gz, gx = np.gradient(heights_m, step_m)
    azimuth, altitude = np.radians(315.0), np.radians(40.0)
    steepness = np.arctan(np.hypot(gx, gz))
    aspect = np.arctan2(-gx, gz)
    shade = np.sin(altitude) * np.cos(steepness) + np.cos(altitude) * np.sin(steepness) * np.cos(azimuth - aspect)
    return np.clip(shade, 0, 1)


def relief(heights_m: np.ndarray, step_m: float, low: float, high: float) -> Image.Image:
    t = np.clip((heights_m - low) / (high - low), 0, 1)[..., None]
    lowland, upland, summit = np.array([78, 112, 66]), np.array([150, 146, 104]), np.array([232, 232, 230])
    tint = np.where(t < 0.55, lowland + (upland - lowland) * t / 0.55, upland + (summit - upland) * (t - 0.55) / 0.45)
    return Image.fromarray((tint * (0.35 + 0.8 * hillshade(heights_m, step_m)[..., None])).clip(0, 255).astype(np.uint8))


def diverging(values: np.ndarray, limit: float) -> Image.Image:
    t = np.clip(values / limit, -1, 1)
    rgb = np.empty(values.shape + (3,))
    rgb[..., 0] = 255 * (1 - np.clip(-t, 0, 1) * 0.85)
    rgb[..., 1] = 255 * (1 - np.abs(t) * 0.75)
    rgb[..., 2] = 255 * (1 - np.clip(t, 0, 1) * 0.85)
    return Image.fromarray(rgb.astype(np.uint8))


def slope_classes(heights_m: np.ndarray, step_m: float) -> Image.Image:
    s = slope(heights_m, step_m)
    rgb = np.full(s.shape + (3,), 236, dtype=np.uint8)
    for limit, colour in ((0.268, (198, 219, 190)), (0.577, (232, 198, 110)), (1.0, (176, 62, 52))):
        rgb[s > limit] = colour
    return Image.fromarray(rgb)


def drainage(heights_m: np.ndarray) -> np.ndarray:
    """Contributing area in samples by steepest descent (D8): each sample drains to the lowest
    of its eight neighbours below it; a sample with none below keeps its own water."""
    rows, columns = heights_m.shape
    padded = np.pad(heights_m, 1, constant_values=np.inf)
    best = np.zeros(heights_m.shape)
    receiver = np.arange(heights_m.size)
    index = np.arange(heights_m.size).reshape(rows, columns)
    for dr in (-1, 0, 1):
        for dc in (-1, 0, 1):
            if dr == dc == 0:
                continue
            drop = (heights_m - padded[1 + dr:1 + dr + rows, 1 + dc:1 + dc + columns]) / np.hypot(dr, dc)
            better = drop > best
            best = np.where(better, drop, best)
            neighbour = np.clip(index + dr * columns + dc, 0, heights_m.size - 1)
            receiver = np.where(better.ravel(), neighbour.ravel(), receiver)
    area = np.ones(heights_m.size)
    for i in np.argsort(-heights_m.ravel(), kind="stable"):
        if receiver[i] != i:
            area[receiver[i]] += area[i]
    return area.reshape(rows, columns)


def drainage_map(heights_m: np.ndarray, step_m: float, low: float, high: float) -> Image.Image:
    """Relief with the drainage network over it: blue by the log of the contributing area."""
    base = np.asarray(relief(heights_m, step_m, low, high).convert("L").convert("RGB"), dtype=np.float64)
    t = np.clip((np.log10(drainage(heights_m)) - 1.0) / 2.5, 0, 1)[..., None]
    water = np.array([30, 90, 220], dtype=np.float64)
    return Image.fromarray((base * (1 - t) + water * t).astype(np.uint8))


def maps(doc, ground, offsets, protection, amplified_mm, out: Path, detail_ground: np.ndarray | None = None,
         delta_limit: float = 6.0, patches: list | None = None) -> None:
    """Matched maps of the unmodified (`ground`), amplified and eroded surfaces. worldgen's
    amplified surface departs from `detail_ground` (`ground` unless the candidate replaces a
    refinement); `patches` are outlined on `fine-blocks.png`."""
    detail_ground = ground if detail_ground is None else detail_ground
    out.mkdir(parents=True, exist_ok=True)
    w = doc["window"]
    step_m = w["step"] / 100
    scale = map_scale(w)
    size = (w["columns"] * scale, w["rows"] * scale)
    surfaces = {
        "unmodified": (ground / 100.0, step_m),
        "amplified": (amplified_mm / 1000.0, step_m * (w["columns"] - 1) / (amplified_mm.shape[1] - 1)),
        "eroded": ((ground + offsets) / 100.0, step_m),
    }
    low, high = float(ground.min()) / 100, float(ground.max()) / 100

    def px(x, z):
        return ((x - w["origin"][0]) / w["step"] * scale, (z - w["origin"][1]) / w["step"] * scale)

    def overlay(image: Image.Image) -> Image.Image:
        image = image.convert("RGB")
        draw = ImageDraw.Draw(image, "RGBA")
        areas = grid(doc, doc["layers"]["area"])
        border = np.zeros(areas.shape, dtype=bool)
        border[:, 1:] |= areas[:, 1:] != areas[:, :-1]
        border[1:, :] |= areas[1:, :] != areas[:-1, :]
        for r, c in zip(*np.nonzero(border)):
            draw.rectangle([c * scale, r * scale, c * scale + 1, r * scale + 1], fill=(255, 255, 255, 150))
        for road in doc["roads"]:
            draw.line([px(*p) for p in road["points"]], fill=(120, 72, 30, 220), width=2)
        for river in doc["hydrology"]["rivers"]:
            draw.line([px(*p) for p in river["points"]], fill=(40, 110, 220, 230), width=3)
        for site in doc["sites"]:
            x, y = px(site["at"][0], site["at"][1])
            draw.ellipse([x - 3, y - 3, x + 3, y + 3], fill=(230, 60, 160, 255))
        return image

    for name, (heights_m, step) in surfaces.items():
        relief(heights_m, step, low, high).resize(size, Image.LANCZOS).save(out / f"relief-{name}.png")
        slope_classes(heights_m, step).resize(size, Image.NEAREST).save(out / f"slope-{name}.png")
    overlay(relief(*surfaces["eroded"], low, high).resize(size, Image.LANCZOS)).save(out / "overlay-eroded.png")
    overlay(relief(*surfaces["unmodified"], low, high).resize(size, Image.LANCZOS)).save(out / "overlay-unmodified.png")
    diverging(offsets / 100.0, delta_limit).resize(size, Image.NEAREST).save(out / "delta-eroded.png")
    for name in ("unmodified", "eroded"):
        overlay(drainage_map(*surfaces[name], low, high).resize(size, Image.LANCZOS)).save(out / f"drainage-{name}.png")
    if patches:
        image = overlay(relief(*surfaces["eroded"], low, high).resize(size, Image.LANCZOS))
        draw = ImageDraw.Draw(image, "RGBA")
        for patch in patches:
            c0, r0 = (patch.zone_cell[0] - w["zoneCell"][0]) * scale, (patch.zone_cell[1] - w["zoneCell"][1]) * scale
            draw.rectangle([c0, r0, c0 + patch.cells[0] * scale, r0 + patch.cells[1] * scale],
                           outline=(255, 214, 0, 255), fill=(255, 214, 0, 40), width=2)
        image.save(out / "fine-blocks.png")
    detail = amplified_mm / 1000.0 - between_samples(detail_ground / 100.0, amplified_mm.shape)
    diverging(detail, 1.0).resize(size, Image.LANCZOS).save(out / "delta-amplified.png")
    mask = np.full(protection.shape + (3,), 240, dtype=np.uint8)
    mask[protection == 1] = (240, 190, 90)
    mask[protection == 2] = (200, 50, 50)
    mask[(offsets != 0) & (protection == 0)] = (170, 200, 235)
    overlay(Image.fromarray(mask).resize(size, Image.NEAREST)).save(out / "masks.png")


def map_scale(w: dict) -> int:
    """Pixels per sample: a region-wide window's maps stay about 2 000 pixels across."""
    return 4 if w["columns"] <= 500 else 2


def adopted_blocks(w: dict) -> np.ndarray:
    """The window's samples under an adopted refinement's block."""
    mask = np.zeros((w["rows"], w["columns"]), dtype=bool)
    for path in sorted(REFINEMENTS.glob("*.json")):
        block = json.loads(path.read_text())["block"]
        c0 = block["zoneCell"][0] - w["zoneCell"][0]
        r0 = block["zoneCell"][1] - w["zoneCell"][1]
        c1, r1 = c0 + block["columns"], r0 + block["rows"]
        mask[max(r0, 0):max(min(r1, w["rows"]), 0), max(c0, 0):max(min(c1, w["columns"]), 0)] = True
    return mask


def channel_maps(doc, ground, erosion_offsets, offsets, water_v2, out: Path) -> None:
    """The channel stage's change and Water v2's inputs, on the other maps' frame."""
    w = doc["window"]
    scale = map_scale(w)
    size = (w["columns"] * scale, w["rows"] * scale)
    diverging((offsets - erosion_offsets) / 100.0, 3.0).resize(size, Image.NEAREST).save(out / "delta-channel.png")
    rgb = np.zeros(water_v2.shape[:2] + (3,), dtype=np.uint8)
    rgb[..., 0], rgb[..., 1] = water_v2[..., 0], water_v2[..., 1]
    Image.fromarray(rgb).resize(size, Image.NEAREST).save(out / "water-v2.png")


# ---- verifying a candidate build ------------------------------------------------------------

def verify(folder: Path) -> int:
    identity = json.loads((folder / "candidate.json").read_text())
    doc = json.loads((folder / "fixture" / "fixture.json").read_text())
    w = doc["window"]
    body = (folder / "candidate.bin").read_bytes()
    if sha256(body) != identity["output"]["candidateSha256"]:
        raise Refused("candidate.bin is not the one candidate.json describes")
    _, _, _, offsets, patches = fine_ground.decode(body)
    # A candidate build has its own target directory: the variable rebuilds mmorpg-core.
    target = Path(os.environ.get("CARGO_TARGET_DIR", REPO / "target")) / "terrain-candidate"
    env = os.environ | {VARIABLE: str((folder / "candidate.bin").resolve()), "CARGO_TARGET_DIR": str(target)}
    result = subprocess.run(EXPORTER + [identity["area"]["name"], str(identity["area"]["margin"] // 100)],
                            cwd=REPO, env=env, capture_output=True, timeout=3600)
    if result.returncode != 0:
        raise Refused("the candidate build's export failed:\n" + result.stderr.decode(errors="replace"))
    built = json.loads(result.stdout)
    ground = grid(doc, doc["layers"]["height"]).astype(np.int64)
    protection = grid(doc, doc["protection"]["height"])
    heights = grid(doc, built["layers"]["height"]).astype(np.int64)
    report = {
        "candidateSha256": identity["output"]["candidateSha256"],
        "acceptedContentRevision": doc["contentRevision"],
        "candidateContentRevision": built["contentRevision"],
        "samples": int(heights.size),
        "groundIsFixturePlusOffsets": bool(np.array_equal(heights, ground + offsets)),
        "mismatchedSamples": int(np.count_nonzero(heights != ground + offsets)),
        "exactProtectedMoved": int(np.count_nonzero((heights != ground)[protection == 2])),
        "areasUnchanged": built["layers"]["area"] == doc["layers"]["area"],
        "rulesChangedSamples": int(np.count_nonzero(
            np.asarray(built["layers"]["rules"]) != np.asarray(doc["layers"]["rules"]))),
        "sitesUnchangedInPlan": [s["at"][:2] for s in built["sites"]] == [s["at"][:2] for s in doc["sites"]],
        # The zone's terrain holds each of the candidate's fine patches as written (#1625).
        "finePatches": len(patches),
        "finePatchesInTheBuild": holds_patches(built, patches),
    }
    (folder / "verify.json").write_text(json.dumps(report, indent=2, sort_keys=True) + "\n")
    print(json.dumps(report, indent=2, sort_keys=True))
    # The channel stage is the one stage that moves water samples erosion keeps exact (#1598).
    report["exactProtectedMovedByChannel"] = identity["checks"].get("exactProtectedMovedByChannel", 0)
    ok = report["groundIsFixturePlusOffsets"] and report["areasUnchanged"] \
        and report["exactProtectedMoved"] == report["exactProtectedMovedByChannel"] \
        and report["candidateContentRevision"] != report["acceptedContentRevision"] \
        and report["finePatchesInTheBuild"]
    return 0 if ok else 1


def holds_patches(export: dict, patches: list[fine_ground.Patch]) -> bool:
    """Whether a fixture export's terrain holds every one of `patches` as it is."""
    exported = {
        (tuple(p["zoneCell"]), tuple(p["cells"]), p["subdivision"]): p["offsets"]
        for p in export["layers"].get("finePatches", [])
    }
    return all(exported.get((p.zone_cell, p.cells, p.subdivision)) == p.offsets.ravel().tolist()
               for p in patches)


def fnv1a(values: np.ndarray) -> str:
    """FNV-1a over little-endian i32, as greyhaven_vale/refinement.rs computes it."""
    state = 0xCBF29CE484222325
    for byte in values.astype("<i4").tobytes():
        state = ((state ^ byte) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return f"{state:016x}"


def adopt(folder: Path) -> int:
    """Imports a reviewed candidate folder as an adopted refinement (#1395)."""
    identity = json.loads((folder / "candidate.json").read_text())
    doc = json.loads((folder / "fixture" / "fixture.json").read_text())
    w = doc["window"]
    body = (folder / "candidate.bin").read_bytes()
    if sha256(body) != identity["output"]["candidateSha256"]:
        raise Refused("candidate.bin is not the one candidate.json describes")
    if identity["input"]["mmorpgDirty"] or identity["input"]["worldgenDirty"]:
        raise Refused("the candidate was baked from uncommitted inputs")
    _, _, _, offsets, patches = fine_ground.decode(body)
    checks = identity["checks"]
    record = {
        "format": REFINEMENT_FORMAT,
        "version": 1,
        "name": identity["name"],
        "note": "An adopted terrain refinement: content. See docs/TERRAIN_CANDIDATE.md, \"Adopted refinements\".",
        "baseGround": fnv1a(grid(doc, doc["layers"]["height"])),
        "offsets": fnv1a(fine_ground.fingerprint_words(offsets, patches)),
        "sha256": identity["output"]["candidateSha256"],
        "bytes": len(body),
        "area": {key: identity["area"][key] for key in ("area", "name", "margin")},
        "block": identity["block"],
        "input": identity["input"],
        "protection": "content/greyhaven/authoring/generation-protection.json",
        "seeds": identity["seeds"],
        "settings": identity["settings"],
        "generated": {key: identity["output"][key] for key in ("erodedFingerprint", "erodedDigest")},
        "checks": {key: checks[key] for key in ("samples", "changedSamples", "exactProtectedSamples",
                                                "exactProtectedMoved", "windowEdgeMoved", "offsetCm")}
        | {"exactProtectedMovedByChannel": checks.get("exactProtectedMovedByChannel", 0)},
    }
    # The world on the ground (#1598): the candidate's world, dressing and collision files are
    # adopted with it, byte for byte, into a folder of the refinement's name. greyhaven_vale's
    # refinement.rs embeds them and world_changes.rs applies them.
    world = {name: (folder / name).read_bytes() for name in WORLD_FILES if (folder / name).exists()}
    if world:
        record["world"] = {name: sha256(text) for name, text in world.items()}
        (REFINEMENTS / identity["name"]).mkdir(parents=True, exist_ok=True)
        for name, text in world.items():
            (REFINEMENTS / identity["name"] / name).write_bytes(text)
    REFINEMENTS.mkdir(exist_ok=True)
    (REFINEMENTS / f"{identity['name']}.bin").write_bytes(body)
    (REFINEMENTS / f"{identity['name']}.json").write_text(json.dumps(record, indent=2, sort_keys=True) + "\n")
    print(f"{identity['name']}: adopted {len(body)} bytes, sha256 {record['sha256'][:16]}, "
          f"over ground {record['baseGround']}; wrote {REFINEMENTS.relative_to(REPO)}")
    return 0


def check_adopted(name: str) -> int:
    """Checks an adopted refinement against the current content's ground and protection."""
    record = json.loads((REFINEMENTS / f"{name}.json").read_text())
    body = (REFINEMENTS / f"{name}.bin").read_bytes()
    block = record["block"]
    _, _, _, offsets, patches = fine_ground.decode(body)
    area, margin = record["area"]["name"], str(record["area"]["margin"] // 100)
    with tempfile.TemporaryDirectory() as scratch:
        subprocess.run(["uv", "run", str(HERE / "geography_fixture.py"), "--area", area, "--margin", margin,
                        "--out", scratch], cwd=REPO, check=True, stdout=subprocess.DEVNULL)
        doc = json.loads((Path(scratch) / "fixture.json").read_text())
    # The ground it was baked over: the authored ground with the refinements adopted before it.
    result = subprocess.run(EXPORTER + [area, margin, f"before={name}"], cwd=REPO, capture_output=True, timeout=3600)
    if result.returncode != 0:
        raise Refused("the base ground's export failed:\n" + result.stderr.decode(errors="replace"))
    base_doc = json.loads(result.stdout)
    # And with it: later refinements stacked on it are not its offsets.
    result = subprocess.run(EXPORTER + [area, margin, f"through={name}"], cwd=REPO, capture_output=True, timeout=3600)
    if result.returncode != 0:
        raise Refused("the refined ground's export failed:\n" + result.stderr.decode(errors="replace"))
    through_doc = json.loads(result.stdout)
    w = doc["window"]
    if [w["zoneCell"], w["columns"], w["rows"]] != [block["zoneCell"], block["columns"], block["rows"]]:
        raise Refused("the area's window is no longer the refinement's block")
    heights = grid(doc, through_doc["layers"]["height"]).astype(np.int64)
    base = grid(doc, base_doc["layers"]["height"]).astype(np.int64)
    protection = grid(doc, doc["protection"]["height"])
    edge = np.ones_like(offsets, dtype=bool)
    edge[1:-1, 1:-1] = False
    report = {
        "name": name,
        "contentRevision": doc["contentRevision"],
        "fileIsRecorded": sha256(body) == record["sha256"],
        # Its world files (#1598) are the adopted ones.
        "worldFilesAreRecorded": all(
            sha256((REFINEMENTS / name / file).read_bytes()) == digest
            for file, digest in record.get("world", {}).items()),
        "baseGroundIsRecorded": fnv1a(base) == record["baseGround"],
        "groundIsBasePlusOffsets": bool(np.array_equal(heights, base + offsets)),
        "exactProtectedSamples": int(np.count_nonzero(protection == 2)),
        "exactProtectedMoved": int(np.count_nonzero(offsets[protection == 2])),
        "windowEdgeMoved": int(np.count_nonzero(offsets[edge])),
        "finePatches": len(patches),
    }
    # Only a channel stage moves exactly protected (water) samples, as many as it did at the bake.
    report["exactProtectedMovedByChannel"] = record["checks"].get("exactProtectedMovedByChannel", 0)
    if patches:
        # The content's terrain holds the refinement's fine patches as recorded (#1625).
        result = subprocess.run(EXPORTER + [area, margin], cwd=REPO, capture_output=True, timeout=3600)
        if result.returncode != 0:
            raise Refused("the export failed:\n" + result.stderr.decode(errors="replace"))
        report["finePatchesInTheContent"] = holds_patches(json.loads(result.stdout), patches)
    print(json.dumps(report, indent=2, sort_keys=True))
    ok = report["fileIsRecorded"] and report["worldFilesAreRecorded"] \
        and report["baseGroundIsRecorded"] and report["groundIsBasePlusOffsets"] \
        and report["exactProtectedMoved"] == report["exactProtectedMovedByChannel"] \
        and report["windowEdgeMoved"] == 0 \
        and report.get("finePatchesInTheContent", True)
    return 0 if ok else 1


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--spec", type=Path, default=SPECS / "delving-heights.json", help="the candidate's saved settings")
    p.add_argument("--worldgen", type=Path, help="a checkout of the shared worldgen repository")
    p.add_argument("--out", type=Path, help="bake the candidate into this folder")
    p.add_argument("--verify", type=Path, help="check a candidate build of this folder's candidate")
    p.add_argument("--adopt", type=Path, help="import this folder's reviewed candidate as an adopted refinement")
    p.add_argument("--check-adopted", metavar="NAME", help="check an adopted refinement against the current content")
    p.add_argument("--fixture", type=Path, help="replay an exact captured geography fixture for this area and margin")
    p.add_argument("--workflow", type=Path, nargs="?", const=SPECS / "refinement.workflow.json",
                   help="bake through a saved workflow-editor document (default: Delving Heights refinement)")
    p.add_argument("--workflow-editor", type=Path, help="built workflow-editor checkout")
    p.add_argument("--workflow-runner", type=Path, help="built workflow-runner checkout")
    p.add_argument("--rerun-from", type=Path, help="same-input candidate supplying runner evidence for a new erosion bake")
    args = p.parse_args()
    try:
        if args.adopt:
            return adopt(args.adopt.resolve())
        if args.check_adopted:
            return check_adopted(args.check_adopted)
        if args.verify:
            return verify(args.verify)
        if not (args.out and args.worldgen):
            p.error("give --out DIR with --worldgen CHECKOUT, --verify DIR, --adopt DIR or --check-adopted NAME")
        if args.workflow and not (args.workflow_editor and args.workflow_runner):
            p.error("--workflow requires --workflow-editor and --workflow-runner")
        if args.rerun_from and not args.workflow:
            p.error("--rerun-from requires --workflow")
        if args.workflow and (args.out.exists() or args.out.is_symlink()):
            raise Refused("the workflow output must be a new candidate directory")
        if args.workflow:
            # Publish the candidate only after both bakes and the shared checks succeed.
            args.out.parent.mkdir(parents=True, exist_ok=True)
            with tempfile.TemporaryDirectory(dir=args.out.parent) as scratch:
                staging = Path(scratch) / "candidate"
                result = bake(args.spec.resolve(), args.worldgen.resolve(), staging.resolve(),
                              fixture=args.fixture, workflow=args.workflow.resolve(),
                              editor=args.workflow_editor.resolve(), runner=args.workflow_runner.resolve(),
                              rerun_from=args.rerun_from.resolve() if args.rerun_from else None)
                if result == 0:
                    if args.out.exists() or args.out.is_symlink():
                        raise Refused("the workflow output appeared during the bake")
                    try:
                        staging.rename(args.out)
                    except OSError as error:
                        raise Refused(f"could not publish workflow candidate: {error}") from error
                return result
        return bake(args.spec.resolve(), args.worldgen.resolve(), args.out.resolve(), fixture=args.fixture)
    except Refused as refusal:
        print(f"refused: {refusal}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
