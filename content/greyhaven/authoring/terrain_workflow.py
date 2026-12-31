"""Offline MMORPG host for the saved refinement workflow, called by terrain_candidate.py."""

from __future__ import annotations

import contextlib
import hashlib
import json
import os
from pathlib import Path
import resource
import shutil
import subprocess
import sys
import tempfile
import time

import terrain_candidate as candidate

HERE = candidate.HERE
KINDS = {"preview": ("amplified", "amplified"), "coarse": ("coarse", "amplified"), "eroded": ("eroded", "eroded")}


def digest(path: Path) -> str:
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def write(path: Path, value) -> None:
    path.write_text(json.dumps(value, indent=2, sort_keys=True) + "\n")


def dispatch(spec_path, worldgen, out, document, editor, runner, prior, cost) -> int:
    subprocess.run(["cargo", "build", "--release", "--locked", "-p", "worldgen-core", "--example", "terrain_stage"],
                   cwd=worldgen, check=True)
    target = Path(os.environ.get("CARGO_TARGET_DIR", worldgen / "target"))
    exe = (worldgen / target / "release" / "examples" / "terrain_stage").resolve()
    spec = json.loads(spec_path.read_text())
    fixture = out / "fixture" / "fixture.json"
    base = out / "base" / "fixture.json" if spec.get("replaces") else fixture
    inputs = {"fixtureSha256": digest(fixture), "baseSha256": digest(base), "specSha256": digest(spec_path),
              "stageExecutableSha256": digest(exe), "worldgen": candidate.git(worldgen, "rev-parse", "HEAD"),
              "mmorpg": candidate.git(candidate.REPO, "rev-parse", "HEAD"),
              "host": {p.name: digest(p) for p in [*sorted(HERE.glob("*.py")), HERE / "terrain_workflow.mjs"]},
              "workflowDist": {str(i) + "/" + p.name: digest(p) for i, root in enumerate([editor, runner])
                               for p in sorted((root / "dist").glob("*.js"))}}
    # Some specs read adopted blocks during packaging. Bind their content as well as the geography.
    if spec.get("replaces") or spec.get("keepAdopted"):
        refinements = candidate.zone_of(spec).refinements
        inputs["adopted"] = {str(p.relative_to(refinements)): digest(p)
                             for p in sorted(refinements.rglob("*")) if p.is_file()}
    evidence_dir = out / "workflow"
    evidence_dir.mkdir()
    write(evidence_dir / "inputs.json", inputs)
    shutil.copyfile(document, evidence_dir / "document.json")
    write(out / "erosion-settings.json", spec["erosion"])
    with tempfile.TemporaryDirectory(dir=out.parent) as temp:
        config = Path(temp) / "host.json"
        write(config, {"out": str(out), "repeat": str(Path(temp) / "repeat"), "spec": str(spec_path),
                       "worldgen": str(worldgen), "executable": str(exe), "fixture": str(fixture), "base": str(base),
                       "python": sys.executable, "prior": str(prior) if prior else None,
                       "cost": cost, "editor": str(editor), "runner": str(runner)})
        return subprocess.run(["bun", str(HERE / "terrain_workflow.mjs"), str(config)]).returncode


def artifact(root: Path, name: str) -> dict:
    folder, stem = KINDS[name]
    return {"artifact": name, "headerSha256": digest(root / folder / f"{stem}.json"),
            "bodySha256": digest(root / folder / f"{stem}.bin")}


def resolve(ref: dict, name: str, root: Path, previous: Path | None) -> Path:
    folder, stem = KINDS[name]
    present = (root / folder).exists()
    source = root if present else previous
    try:
        identity = artifact(source, name) if source else None
    except FileNotFoundError:
        identity = None
    if identity is None or any(ref.get(key) != value for key, value in identity.items()):
        raise candidate.Refused(f"missing or changed {name} artifact")
    if not present:
        (root / folder).mkdir()
        for suffix in ("json", "bin"):
            filename = f"{stem}.{suffix}"
            shutil.copyfile(source / folder / filename, root / folder / filename)
        if artifact(root, name) != identity:
            raise candidate.Refused(f"{name} changed during transfer")
    return root / folder


def execute(config: dict, call: dict) -> tuple[dict, dict]:
    root = Path(call["out"])
    previous = Path(call["prior"]) if call["prior"] else None
    kind, ports, request = call["kind"], call["inputs"], call["workflowInput"]
    spec_path, base, fixture = (Path(config[k]) for k in ("spec", "base", "fixture"))
    if digest(spec_path) != request["specSha256"]:
        raise candidate.Refused("candidate specification changed during execution")
    if digest(base) != request["baseSha256"] or digest(fixture) != request["fixtureSha256"]:
        raise candidate.Refused("protected geography changed during execution")
    geography = {"artifact": "geography", "baseSha256": request["baseSha256"], "fixtureSha256": request["fixtureSha256"]}
    if kind == "greyhaven.fixture":
        return {"geography": geography}, {"bodyBytes": fixture.stat().st_size}
    if ports.get("geography") != geography:
        raise candidate.Refused("stage references a different geography or protection mask")
    spec = json.loads(spec_path.read_text())
    executable = Path(config["executable"])
    if digest(executable) != request["stageExecutableSha256"]:
        raise candidate.Refused("worldgen executable changed during execution")
    if kind in ("worldgen.amplify.preview", "worldgen.amplify.coarse"):
        name = kind.rsplit(".", 1)[1]
        settings = call["data"]["settings"] | {"subdivision": spec["amplified"]["subdivision"] if name == "preview" else 1}
        settings_path = root / "workflow" / f"{name}-settings.json"
        write(settings_path, settings)
        output = root / KINDS[name][0]
        _, elapsed, rss = candidate.run_measured([str(executable), "amplify", str(base), str(settings_path), "-", str(output)], root)
        result = artifact(root, name) | {"settings": settings}
        metrics = {"producerSeconds": elapsed, "producerPeakResidentKb": rss, "bodyBytes": (output / "amplified.bin").stat().st_size}
    elif kind == "worldgen.erode":
        coarse = resolve(ports["coarse"], "coarse", root, previous)
        settings_path = root / "workflow" / "coarse-settings.json"
        write(settings_path, ports["coarse"]["settings"])
        # The producer independently reconstructs the header from the fixture, settings and grid bytes.
        erosion = root / "erosion-settings.json"
        write(erosion, spec["erosion"])
        output = root / "eroded"
        _, elapsed, rss = candidate.run_measured([str(executable), "erode", str(base), str(settings_path), "-",
                                                  str(coarse), str(erosion), str(output)], root)
        name = "eroded"
        result = artifact(root, name)
        metrics = {"producerSeconds": elapsed, "producerPeakResidentKb": rss, "bodyBytes": (output / "eroded.bin").stat().st_size}
    elif kind == "greyhaven.package":
        preview = resolve(ports["preview"], "preview", root, previous)
        eroded = resolve(ports["eroded"], "eroded", root, previous)
        write(root / "workflow" / "preview-settings.json", ports["preview"]["settings"])
        with contextlib.redirect_stdout(sys.stderr):
            candidate.package_candidate(spec_path, Path(config["worldgen"]), root, fixture.parent, base, preview, eroded,
                                        config["cost"] | {"workflow": "workflow/report.json"})
        name = "candidate"
        result = {"artifact": name, "bodySha256": digest(root / "candidate.bin")}
        metrics = {"bodyBytes": (root / "candidate.bin").stat().st_size}
    else:
        raise candidate.Refused(f"unsupported terrain node {kind}")
    return {name: result}, metrics


if __name__ == "__main__":
    start = time.monotonic()
    config = json.loads(Path(sys.argv[1]).read_text())
    call = json.load(sys.stdin)
    try:
        outputs, metrics = execute(config, call)
    except candidate.Refused as error:
        sys.exit(f"refused: {error}")
    print(json.dumps({"outputs": outputs, "metrics": metrics | {"seconds": time.monotonic() - start,
                      "peakResidentKb": resource.getrusage(resource.RUSAGE_SELF).ru_maxrss}}))
