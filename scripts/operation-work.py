#!/usr/bin/env python3
"""Emits `coding-tooling/work-evidence/v1` for `.performance/contract.json` (#138, #645, #855, #1009, #1057, #1058, #1086, #1120, #1141, #1146, #1148, #1149, #1152, #1019, #1077, #949, #1139, #1358, #1421, #1449, #1496, #1548, #1526, #1584, #1583, #1625, #1605, #1904).

Runs the deterministic zone (`mmorpg-protocol`, `mmorpg-core`, `sim-foundation`) and client presentation
(`mmorpg-presentation`, `mmorpg-wasm`) work examples and the browser operations' Bun entry
point (`web/scripts/work-evidence.ts`), and wraps their samples with the contract's suite and
SHA-256. Counters only; nothing is timed.

CI measures the parts on parallel runners: `--part <name> <out.json>` builds and runs one of `PARTS`, and the
collector merges the files in the directory `OPERATION_WORK_PARTS` names instead of measuring. Without that
variable it builds and runs everything itself.
"""
import hashlib
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXAMPLES = [
    ("mmorpg-protocol", "operation_work"),
    ("mmorpg-core", "training_journal_work"),
    ("mmorpg-core", "claimed_encounter_work"),
    ("mmorpg-core", "creature_tick_work"),
    ("mmorpg-core", "escort_step_work"),
    ("mmorpg-core", "carry_step_work"),
    ("mmorpg-core", "smoke_step_work"),
    ("mmorpg-core", "defence_step_work"),
    ("mmorpg-core", "seal_step_work"),
    ("mmorpg-core", "flock_step_work"),
    ("mmorpg-core", "supply_step_work"),
    ("mmorpg-core", "crossing_step_work"),
    ("mmorpg-core", "hurt_step_work"),
    ("mmorpg-core", "fight_step_work"),
    ("mmorpg-core", "foe_step_work"),
    ("mmorpg-core", "sparring_release_work"),
    ("sim-foundation", "grounded_work"),
    ("mmorpg-game-server", "claim_expiry_work"),
    ("mmorpg-game-server", "departure_poll_work"),
    ("mmorpg-game-server", "arrival_expiry_work"),
    ("mmorpg-game-server", "zone_transit_work"),
    ("mmorpg-game-server", "durable_commit_work"),
    ("mmorpg-game-server", "wal_frame_work", "postgres"),
    ("mmorpg-game-server", "selective_frame_work", "postgres"),
    ("mmorpg-game-server", "zone_operations_work"),
    ("mmorpg-game-server", "zone_diagnostics_work"),
    ("mmorpg-game-server", "replay_recorder_work"),
    ("mmorpg-control-plane", "directory_poll_work"),
    ("sim-foundation", "mover_pairs_work"),
    ("sim-foundation", "fine_ground_work"),
    ("sim-foundation", "blocked_walk_work"),
    ("sim-movement", "cradle_work"),
    ("sim-movement", "posture_work"),
    ("mmorpg-presentation", "presentation_work"),
    ("mmorpg-client", "crowd_frame_work"),
    ("mmorpg-client-model", "prediction_work"),
    ("mmorpg-client-model", "nameplate_work"),
    ("mmorpg-wasm", "projection_ingest"),
    ("mmorpg-wasm", "unit_layout"),
    ("mmorpg-wasm", "seeded_content"),
    ("mmorpg-local-host", "zone_build_work"),
]
# The parts CI measures side by side, by the packages whose examples each runs, balanced by their build time (each
# package's features rebuild the crates below it). `browser` runs no example: it measures the browser operations.
# Every package of `EXAMPLES` belongs to exactly one part.
PARTS = {
    "zone": ["sim-foundation", "sim-movement", "mmorpg-core", "mmorpg-game-server", "mmorpg-control-plane"],
    "client": ["mmorpg-presentation", "mmorpg-client-model", "mmorpg-client"],
    "page": ["mmorpg-protocol", "mmorpg-wasm", "mmorpg-local-host"],
    "browser": [],
}


def feature_flags(features) -> list:
    """An example's `required-features` (`wal_frame_work` measures the postgres-gated storage worker)."""
    return ["--features", ",".join(features)] if features else []


def build_examples(examples: list) -> None:
    """One build per example, exactly as `cargo run` selects it, so the measuring runs reuse the same feature
    resolution instead of rebuilding."""
    for package, example, *features in examples:
        subprocess.run(["cargo", "build", "-q", "--locked", "--release", "-p", package, "--example", example, *feature_flags(features)],
                       cwd=ROOT, check=True)


def run_example(package: str, example: str, *features: str) -> list:
    """One work example's operations."""
    run = subprocess.run(
        ["cargo", "run", "-q", "--locked", "--release", "-p", package, "--example", example, *feature_flags(features)],
        cwd=ROOT, check=True, capture_output=True, text=True, timeout=1800,
    )
    return json.loads(run.stdout)["operations"]


def merge(operations: list, incoming: list) -> None:
    """Adds `incoming` operations; one already present (`unit-frame`, from `presentation_work` and
    `unit_layout`) gains their metrics in its sample of equal dimensions."""
    by_id = {operation["id"]: operation for operation in operations}
    for operation in incoming:
        known = by_id.get(operation["id"])
        if known is None:
            operations.append(operation)
            by_id[operation["id"]] = operation
            continue
        samples = {json.dumps(sample["dimensions"], sort_keys=True): sample for sample in known["samples"]}
        for sample in operation["samples"]:
            match = samples.get(json.dumps(sample["dimensions"], sort_keys=True))
            if match is None:
                known["samples"].append(sample)
            else:
                match["metrics"].update(sample["metrics"])


def browser_operations() -> list:
    """The browser operations' samples (#1120): `web/scripts/work-evidence.ts` measures them through the same helpers
    their bun tests assert through. It builds the release `mmorpg-wasm` module first and writes its JSON to a file, so
    build output on stdout cannot corrupt it. Needs `bun install` in web/ and the fetched asset bundles."""
    with tempfile.TemporaryDirectory() as directory:
        out = Path(directory) / "browser-work.json"
        subprocess.run(
            ["bun", "scripts/work-evidence.ts", str(out)],
            cwd=ROOT / "web", check=True, stdout=sys.stderr, timeout=1800,
        )
        return json.loads(out.read_text())["operations"]


def build_browser_module() -> None:
    """Both release WASM modules, as the page builds them: only this build covers `mmorpg-webgpu` for wasm32 on a
    change that skips the Pages validation."""
    subprocess.run(["bun", "scripts/build-wasm.ts"], cwd=ROOT / "web", check=True)


def prebuild() -> int:
    """Compiles what the collector runs (`--prebuild`): every release work example and the release WASM
    module. coding-tooling gives the collector ten minutes, which a cold CI runner spends compiling, so
    scripts/ci-work-contract.sh builds first and the collector only measures."""
    build_examples(EXAMPLES)
    build_browser_module()
    return 0


def contract_sha256() -> str:
    return hashlib.sha256((ROOT / ".performance" / "contract.json").read_bytes()).hexdigest()


def part_examples(part: str) -> list:
    return [entry for entry in EXAMPLES if entry[0] in PARTS[part]]


def measure_part(part: str, out: Path) -> int:
    """Builds and measures one part (`--part`), for the collector of another job to merge."""
    examples = part_examples(part)
    build_examples(examples)
    measured = {f"{package}/{example}": run_example(package, example, *features) for package, example, *features in examples}
    if part == "browser":
        build_browser_module()
        measured["browser"] = browser_operations()
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps({"contractSha256": contract_sha256(), "measured": measured}))
    return 0


def measured_parts(directory: Path) -> dict:
    """Every part's measurements. A part that is missing or measured another contract is an error."""
    measured = {}
    for part in PARTS:
        file = json.loads((directory / f"{part}.json").read_text())
        if file["contractSha256"] != contract_sha256():
            raise SystemExit(f"part {part} measured another revision of .performance/contract.json")
        measured.update(file["measured"])
    return measured


def main() -> int:
    if sorted(package for packages in PARTS.values() for package in packages) != sorted({entry[0] for entry in EXAMPLES}):
        raise SystemExit("scripts/operation-work.py: every package of EXAMPLES belongs to exactly one of PARTS")
    if sys.argv[1:] == ["--prebuild"]:
        return prebuild()
    if len(sys.argv) == 4 and sys.argv[1] == "--part" and sys.argv[2] in PARTS:
        return measure_part(sys.argv[2], Path(sys.argv[3]))
    if sys.argv[1:]:
        raise SystemExit(f"usage: operation-work.py [--prebuild | --part {'|'.join(PARTS)} <out.json>]")
    parts = os.environ.get("OPERATION_WORK_PARTS")
    measured = measured_parts(Path(parts)) if parts else None
    operations = []
    for package, example, *features in EXAMPLES:
        merge(operations, measured[f"{package}/{example}"] if measured else run_example(package, example, *features))
    merge(operations, measured["browser"] if measured else browser_operations())
    evidence = {
        "schemaVersion": "coding-tooling/work-evidence/v1",
        "suite": json.loads((ROOT / ".performance" / "contract.json").read_text())["suite"],
        "contractSha256": contract_sha256(),
        "operations": operations,
    }
    json.dump(evidence, sys.stdout)
    sys.stdout.write("\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
