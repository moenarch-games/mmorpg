#!/usr/bin/env python3
"""The shards CI runs the workspace tests in, each on its own runner.

`cargo nextest run --workspace` compiles every test binary, which each shard repeated when nextest alone split the
tests: 6-9 minutes before the first test ran. A shard here names the test targets it runs, so it compiles only those.
All of them keep `--workspace`, so features resolve, and the dependency cache applies, as in one full run.

Every test target of the workspace runs in exactly one shard: the unit tests of libraries and binaries in `units`, an
integration test in the shard that names it, and whatever no shard names in `rest`, so a new test needs no edit here.

    ci-test-shards.py matrix                       the job matrix, as JSON
    ci-test-shards.py args <shard> [--all-features]   the shard's `cargo nextest run` target arguments, one per line
"""
import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# Integration tests by target name. `client` compiles the native client and needs the browser's WASM module;
# `sight_parity` runs there because the browser's half of it (web/tests/sight-parity.test.ts) needs both.
NAMED = {
    "core": ["combat", "content", "world", "zone"],
    "client": ["client", "presentation", "sight_parity"],
}
# How many runners share a shard's tests, for the shards whose tests run longer than they compile.
PARTITIONS = {"units": 2, "core": 2, "client": 1, "rest": 1}


def matrix() -> list:
    return [{"shard": shard, "partition": f"{index}/{count}"}
            for shard, count in PARTITIONS.items() for index in range(1, count + 1)]


def workspace_targets() -> list:
    metadata = subprocess.run(["cargo", "metadata", "--no-deps", "--locked", "--format-version", "1"],
                              cwd=ROOT, check=True, capture_output=True, text=True).stdout
    return [target for package in json.loads(metadata)["packages"] for target in package["targets"]]


def arguments(shard: str, targets: list, all_features: bool) -> list:
    if shard == "units":
        return ["--lib", "--bins"]
    # Cargo skips a target whose `required-features` are off unless it is named, and refuses it when it is.
    tested = [target for target in targets if target["test"] and (all_features or not target.get("required-features"))]
    tests = {target["name"] for target in tested if "test" in target["kind"]}
    named = {name for names in NAMED.values() for name in names}
    if missing := named - tests:
        raise SystemExit(f"scripts/ci-test-shards.py names tests that do not exist: {', '.join(sorted(missing))}")
    if shard in NAMED:
        return [flag for name in NAMED[shard] for flag in ("--test", name)]
    examples = {target["name"] for target in tested if "example" in target["kind"]}
    return [*(flag for name in sorted(tests - named) for flag in ("--test", name)),
            *(flag for name in sorted(examples) for flag in ("--example", name))]


def main() -> int:
    if sys.argv[1:] == ["matrix"]:
        print(json.dumps(matrix()))
        return 0
    if len(sys.argv) in (3, 4) and sys.argv[1] == "args" and sys.argv[2] in PARTITIONS and sys.argv[3:] in ([], ["--all-features"]):
        print("\n".join(arguments(sys.argv[2], workspace_targets(), all_features=len(sys.argv) == 4)))
        return 0
    raise SystemExit(f"usage: ci-test-shards.py matrix | args <{'|'.join(PARTITIONS)}> [--all-features]")


if __name__ == "__main__":
    sys.exit(main())
