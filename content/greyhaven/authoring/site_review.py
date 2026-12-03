# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2", "pillow>=10.1"]
# ///
"""World Studio's local, hash-bound site and layout review over adopted Delving Heights ground."""
from __future__ import annotations

import argparse
import fcntl
import json
import os
from pathlib import Path
import sys
import tempfile

import collision
import geography_fixture as geography
from site_plan import Ground, KIT, digest, layout, plan, previews

HERE = Path(__file__).resolve().parent
REPO = geography.REPO
ADOPTED = REPO / "content/greyhaven/terrain-refinements/delving-heights.json"
STAGES = ("site", "layout")


def accepted_ground():
    if os.environ.get("MMORPG_TERRAIN_CANDIDATE"):
        raise geography.Refused("Restart World Studio on the adopted ground without MMORPG_TERRAIN_CANDIDATE")
    adoption = json.loads(ADOPTED.read_bytes())
    binary_sha = geography.sha256(ADOPTED.with_suffix(".bin"))
    if binary_sha != adoption["sha256"]:
        raise geography.Refused("The Delving Heights terrain differs from its adoption record")
    _, _, fixture, _, _ = geography.build("Delving Heights", 200)
    inputs = fixture["provenance"]["inputs"]
    if inputs.get(ADOPTED.with_suffix(".bin").relative_to(REPO).as_posix()) != binary_sha:
        raise geography.Refused("The geography export does not include the adopted terrain")
    dependencies = {"terrain": binary_sha, "adoption": geography.sha256(ADOPTED),
                    "contentRevision": fixture["contentRevision"],
                    "fixture": fixture["fingerprint"], "masks": digest(fixture["protection"]),
                    "generator": geography.sha256(HERE / "site_plan.py")}
    return Ground(fixture), adoption, dependencies


def kit_inputs(site):
    bundle, name = collision.KITS["settlement.props."]
    _, descriptor = collision.descriptor(bundle, name)
    manifest = json.loads((bundle / "manifest.json").read_bytes())
    entries = {entry["key"]: entry for entry in manifest["assets"]}
    verified = {}
    second = "fingerpost" if site["profile"]["purpose"] == "trail rest" else "lantern-post"
    for name in ("bench", second):
        asset = entries["settlement.props." + name]
        for file in [asset, *asset["resources"]]:
            if geography.sha256(bundle / file["path"]) != file["sha256"]:
                raise geography.Refused(f"Fetched art differs from its manifest: {file['path']}")
            verified[file["path"]] = file["sha256"]
    return {"collisionParts": geography.sha256(KIT), "kitManifest": geography.sha256(bundle / "manifest.json"),
            "descriptor": descriptor, "art": digest(verified)}


def load_state(store):
    path = store / "review.json"
    if path.exists():
        return json.loads(path.read_bytes())
    return {"version": 0, "site": {"accepted": None, "draft": None},
            "layout": {"accepted": None, "draft": None}, "history": []}


def write_state(store, state):
    temp = store / "review.tmp"
    temp.write_text(json.dumps(state, indent=2) + "\n")
    temp.replace(store / "review.json")


def artifact(store, identity):
    revision = json.loads((store / "revisions" / identity / "candidate.json").read_bytes())
    folder = store / "revisions" / identity
    if digest(revision) != identity or any(geography.sha256(folder / name) != checksum
                                           for name, checksum in revision.get("previews", {}).items()):
        raise geography.Refused(f"Stored revision {identity} no longer matches its fingerprint")
    return revision


def expected(store, stage, state, terrain):
    if stage == "site":
        return terrain
    site = state["site"]["accepted"]
    return {**terrain, "site": site, **kit_inputs(artifact(store, site))}


def record(store, stage, deps, profile, diff, ground, site, adoption):
    revision = {"stage": stage, "id": f"greyhaven/delving-heights/trail-stop/{stage}",
                "dependencies": deps, "profile": profile, "diff": diff,
                "terrainProfile": adoption["settings"], "inheritedSeeds": adoption["seeds"],
                "atlasRegion": ground.fixture["subject"]["atlasRegion"],
                "masks": "Unclaimed cells only. Existing road and bank allowed on the approach."}
    root = store / "revisions"
    root.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=root) as temp:
        folder = Path(temp) / "revision"
        folder.mkdir()
        if stage == "site":
            previews(folder, ground, revision)
        else:
            previews(folder, ground, site, revision)
        revision["previews"] = {name: geography.sha256(folder / name) for name in ("before.png", "after.png")}
        identity = digest(revision)
        if (root / identity).exists():
            artifact(store, identity)
            return identity
        (folder / "candidate.json").write_text(json.dumps(revision, indent=2) + "\n")
        folder.rename(root / identity)
    return identity


def summary(store, state, terrain, problem=None):
    result = {**state, "problem": problem, "terrain": terrain}
    for stage in STAGES:
        refs = state[stage]
        expanded = {}
        for role, identity in refs.items():
            if not identity:
                expanded[role] = None
                continue
            rev = artifact(store, identity)
            reason = problem
            if not reason:
                try:
                    current = expected(store, stage, state, terrain)
                    changed = [key for key, value in rev["dependencies"].items() if current.get(key) != value]
                    if changed:
                        reason = "Changed dependencies: " + ", ".join(changed)
                except (OSError, SystemExit, geography.Refused, KeyError) as exc:
                    reason = f"Kit unavailable: {exc}"
            expanded[role] = {"hash": identity, "stale": reason, "profile": rev["profile"],
                              "diff": rev["diff"]}
        result[stage] = expanded
    return result


def review(store, command):
    state = load_state(store)
    action = command.get("action", "status")
    if action == "status" and not state["version"]:
        return summary(store, state, None)
    if action != "status" and command.get("version") != state["version"]:
        raise geography.Refused("Review changed in another session. Refresh before deciding.")
    stage = command.get("stage")
    if action != "status" and stage not in STAGES:
        raise geography.Refused("Choose site or layout")
    # Re-export from the live content owners at every decision. The reviewed fixture
    # fingerprint includes the game content revision, masks and hand placements.
    try:
        ground, adoption, terrain = accepted_ground()
    except (OSError, geography.Refused) as exc:
        if action == "status":
            return summary(store, state, None, str(exc))
        if action != "reject":
            raise
        terrain = None
    if action == "status":
        return summary(store, state, terrain)
    refs = state[stage]
    if action == "bake":
        options = command.get("profile", {})
        if not isinstance(options, dict):
            raise geography.Refused("Expected a candidate profile")
        if stage == "site":
            site = None
            profile, diff = plan(ground, options, adoption["seeds"]["erosionLayer"])
        else:
            site_id = state["site"]["accepted"]
            if not site_id:
                raise geography.Refused("Approve and lock a site plan before deriving a layout")
            site = artifact(store, site_id)
            if site["dependencies"] != terrain:
                raise geography.Refused("The accepted site is stale. Review the changed ground before construction.")
            profile, diff = layout(ground, site, options)
        identity = record(store, stage, expected(store, stage, state, terrain), profile, diff, ground, site, adoption)
        refs["draft"] = identity
    elif action in ("approve", "reject"):
        identity = command.get("hash")
        if not identity or identity != refs["draft"]:
            raise geography.Refused("Select the current pending revision before deciding")
        if action == "approve":
            deps = artifact(store, identity)["dependencies"]
            if deps != expected(store, stage, state, terrain):
                raise geography.Refused("Candidate inputs changed. Bake and review a new revision.")
            if stage == "layout" and artifact(store, deps["site"])["dependencies"] != terrain:
                raise geography.Refused("The locked site is stale. Review it first.")
            if refs["accepted"] and refs["accepted"] != identity and command.get("replace") != refs["accepted"]:
                raise geography.Refused("Explicitly confirm replacement of the currently locked revision")
            refs["accepted"] = identity
        refs["draft"] = None
    else:
        raise geography.Refused("Unknown site review action")
    state["version"] += 1
    state["history"].append({"version": state["version"], "stage": stage, "action": action, "hash": identity})
    write_state(store, state)
    return summary(store, state, terrain, None if terrain else "Adopted geography unavailable")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--store", type=Path, default=REPO / "artifacts/studio/sites")
    parser.add_argument("request", nargs="?", default='{"action":"status"}', help="World Studio JSON request")
    args = parser.parse_args()
    store = args.store.resolve()
    if store.is_relative_to(REPO) and not store.is_relative_to(REPO / "artifacts"):
        parser.error("Use an artifacts folder or an external disposable directory")
    try:
        command = json.loads(args.request)
        if not isinstance(command, dict):
            raise geography.Refused("Expected a review request")
        store.mkdir(parents=True, exist_ok=True)
        with (store / ".lock").open("a") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            print(json.dumps(review(store, command)))
    except BlockingIOError:
        sys.exit("Another World Studio site operation is running")
    except (ValueError, KeyError, OSError, geography.Refused) as exc:
        sys.exit(str(exc))


if __name__ == "__main__":
    main()

