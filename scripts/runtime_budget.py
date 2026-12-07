#!/usr/bin/env python3
"""Runtime budgets of named scenarios (#1256, Atlas 7.1.i1256 and 7.1.i1686), from `.performance/runtime.json`.

Each budgeted metric has an absolute ceiling (`max`) or floor (`min`). Against a baseline (main's latest
values) a metric worse than the section's `warnRatio` only warns: a GitHub `::warning::` annotation under
Actions, a printed warning otherwise. A crossed ceiling or floor is an error, unless main measured on the
same runner in the same job shares it (#1686): when main was measured here too, the breach fails only if
the change is worse than main by more than `warnRatio`; otherwise it warns that the runner is slower.
Timings decide these budgets only; correctness never depends on them.

    python3 scripts/runtime_budget.py native [--baseline FILE] [--out FILE] [--same-runner-base REV]

runs the native zone scenarios (`mmorpg-protocol`'s `runtime_scenarios` example, release) and checks
them; `--out` writes the measured values, the baseline format. With `--same-runner-base`, a crossed
ceiling builds that revision's example in a git worktree and measures it and the change interleaved
(`--rounds` pairs), then judges the medians. `scripts/profile-browser.py --budgets` checks the `browser`
section against a GPU profile through `check` below, without a same-runner measurement.
"""
from __future__ import annotations

import argparse
import json
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BUDGETS = ROOT / ".performance" / "runtime.json"
VALUES_SCHEMA = "mmorpg.runtime-values/v1"


def metric_value(scenario: dict, path: str):
    """The number at the dotted `path` in a scenario's measurements, or None."""
    value = scenario
    for key in path.split("."):
        if not isinstance(value, dict) or key not in value:
            return None
        value = value[key]
    return value if isinstance(value, (int, float)) and not isinstance(value, bool) else None


def values(section: dict, scenarios: dict) -> dict:
    """The budgeted metrics' measured values, `{scenario: {metric: value}}` (the baseline format's `values`)."""
    return {
        name: {budget["metric"]: metric_value(scenarios.get(name, {}), budget["metric"]) for budget in budgets}
        for name, budgets in section["scenarios"].items()
    }


def is_number(value) -> bool:
    return isinstance(value, (int, float)) and not isinstance(value, bool)


def crossed(budget: dict, value) -> bool:
    """Whether `value` is past the budget's ceiling or floor."""
    return ("max" in budget and value > budget["max"]) or ("min" in budget and value < budget["min"])


def worse(budget: dict, value, before, ratio: float) -> bool:
    """Whether `value` is worse than `before` by more than `ratio` in the budget's direction."""
    return value > before * ratio if "max" in budget else value < before / ratio


def breach_level(budget: dict, value, main_here, ratio: float) -> str:
    """How a crossed ceiling or floor counts (#1686): an `error` when the change is responsible, a `warning`
    when main measured on the same runner shares it. Without a same-runner value for main every breach is
    an error. A change worse than main by more than `ratio` is responsible; a main comfortably inside the
    budget (by more than `ratio`) always makes a breach the change's, since the change is then that much
    worse."""
    if not is_number(main_here) or main_here <= 0:
        return "error"
    return "error" if worse(budget, value, main_here, ratio) else "warning"


def annotate(level: str, message: str) -> None:
    if os.environ.get("GITHUB_ACTIONS") == "true":
        print(f"::{level}::{message}")
    else:
        print(f"{level}: {message}", file=sys.stderr)


def check(budgets: dict, section_name: str, scenarios: dict | None, baseline: dict | None,
          same_runner: dict | None = None, measured: dict | None = None) -> dict:
    """Checks `scenarios` (or already extracted `measured` values) against the `section_name` budgets and,
    when given, a baseline's values; prints an annotation per finding. `same_runner` holds main's values
    measured on this runner in this job: a breach it shares only warns (`breach_level`). Returns
    `{"values", "errors", "warnings"}`."""
    section = budgets["sections"][section_name]
    ratio = section.get("warnRatio", budgets["warnRatio"])
    measured = measured if measured is not None else values(section, scenarios)
    previous = (baseline or {}).get("values", {})
    errors, shared, warnings = [], [], []
    for name, budgets_of in section["scenarios"].items():
        for budget in budgets_of:
            metric = budget["metric"]
            value = measured[name][metric]
            label = f"{section_name} {name} {metric}"
            if value is None:
                errors.append(f"{label}: not measured")
                continue
            if crossed(budget, value):
                bound = f"above its ceiling {budget['max']:g}" if "max" in budget and value > budget["max"] \
                    else f"below its floor {budget['min']:g}"
                if same_runner is None:
                    errors.append(f"{label} = {value:g}, {bound}")
                else:
                    main_here = same_runner.get(name, {}).get(metric)
                    if breach_level(budget, value, main_here, ratio) == "warning":
                        shared.append(f"{label} = {value:g}, {bound}, but main measured {main_here:g} on this runner "
                                      f"({value / main_here:.2f}x, within {ratio:g}x): a slower runner, not this change")
                    elif not is_number(main_here) or main_here <= 0:
                        errors.append(f"{label} = {value:g}, {bound}; main not measured on this runner")
                    else:
                        errors.append(f"{label} = {value:g}, {bound}, and {value / main_here:.2f}x main's {main_here:g} "
                                      f"on this runner (beyond {ratio:g}x): this change is slower")
            before = previous.get(name, {}).get(metric)
            if not is_number(before) or before <= 0:
                continue
            if worse(budget, value, before, ratio):
                warnings.append(f"{label} = {value:g}, {value / before:.2f}x main's {before:g} (warns beyond {ratio:g}x)")
    for message in shared:
        annotate("warning", f"Runtime budget: {message}")
    for message in warnings:
        annotate("warning", f"Runtime regression: {message}")
    for message in errors:
        annotate("error", f"Runtime budget: {message}")
    if baseline is None:
        print(f"No {section_name} baseline: ceilings checked, no regression comparison.", file=sys.stderr)
    return {"values": measured, "errors": errors, "warnings": shared + warnings}


def median_values(samples: list[dict]) -> dict:
    """Each metric's median over several `values` samples (a missing one ignored, None when all are)."""
    merged = {}
    for name, metrics in samples[0].items():
        merged[name] = {}
        for metric in metrics:
            numbers = [sample.get(name, {}).get(metric) for sample in samples]
            numbers = [number for number in numbers if is_number(number)]
            merged[name][metric] = round(statistics.median(numbers), 4) if numbers else None
    return merged


def load_baseline(path: Path | None) -> dict | None:
    if path is None or not path.is_file():
        return None
    baseline = json.loads(path.read_text())
    return baseline if baseline.get("schema") == VALUES_SCHEMA else None


def values_document(section_name: str, result: dict, **extra) -> dict:
    return {"schema": VALUES_SCHEMA, "section": section_name, **extra, "values": result["values"]}


def measure(section: dict, command: list[str], cwd: Path) -> dict:
    run = subprocess.run(command, cwd=cwd, check=True, capture_output=True, text=True, timeout=3600)
    return values(section, json.loads(run.stdout)["scenarios"])


def build(command: list[str], cwd: Path, dest: Path) -> Path:
    """Builds the section's `cargo run` command in `cwd` and copies the executable to `dest`, so the change's
    and main's builds can share one target directory (their workspace crates overwrite each other there)."""
    if command[:2] != ["cargo", "run"]:
        raise SystemExit(f"a same-runner measurement needs a `cargo run` command, not {command}")
    target = Path(os.environ.get("CARGO_TARGET_DIR") or ROOT / "target")
    env = {**os.environ, "CARGO_TARGET_DIR": str(target if target.is_absolute() else ROOT / target)}
    run = subprocess.run(["cargo", "build", *command[2:], "--message-format=json-render-diagnostics"], cwd=cwd, env=env,
                         check=True, stdout=subprocess.PIPE, text=True, timeout=3600)
    executables = [message["executable"] for message in map(json.loads, run.stdout.splitlines())
                   if message.get("reason") == "compiler-artifact" and message.get("executable")]
    if not executables:
        raise SystemExit(f"`{' '.join(command)}` built no executable in {cwd}")
    dest.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(executables[-1], dest)
    return dest


def git(*args: str, check: bool = True) -> subprocess.CompletedProcess:
    return subprocess.run(["git", *args], cwd=ROOT, check=check, capture_output=True, text=True)


def same_runner(section: dict, base: str, first: dict, rounds: int) -> tuple[dict, dict]:
    """Measures `base` (main, or the merge queue's base commit) beside the change on this runner: builds both,
    then runs `rounds` pairs, main first. Returns the medians of the change (its first run included) and of
    main."""
    if git("cat-file", "-e", f"{base}^{{commit}}", check=False).returncode != 0:
        git("fetch", "--quiet", "--no-tags", "--depth=1", "origin", base)
    with tempfile.TemporaryDirectory(prefix="runtime-same-runner-") as scratch:
        scratch = Path(scratch)
        change = build(section["command"], ROOT, scratch / "bin" / "change")
        tree = scratch / "main"
        git("worktree", "add", "--quiet", "--detach", str(tree), base)
        try:
            main = build(section["command"], tree, scratch / "bin" / "main")
            change_samples, main_samples = [first], []
            for _ in range(rounds):
                main_samples.append(measure(section, [str(main)], tree))
                change_samples.append(measure(section, [str(change)], ROOT))
        finally:
            git("worktree", "remove", "--force", str(tree), check=False)
    return median_values(change_samples), median_values(main_samples)


def print_comparison(section: dict, base: str, change: dict, main: dict, rounds: int) -> None:
    print(f"Same-runner comparison against {base} ({rounds + 1} runs of the change, {rounds} of main, medians):",
          file=sys.stderr)
    for name, budgets in section["scenarios"].items():
        for budget in budgets:
            metric = budget["metric"]
            ours, theirs = change[name][metric], main[name][metric]
            factor = f"{ours / theirs:.2f}x" if is_number(ours) and is_number(theirs) and theirs > 0 else "-"
            bound = f"max {budget['max']:g}" if "max" in budget else f"min {budget['min']:g}"
            print(f"  {name} {metric}: change {ours}, main {theirs}, {factor} ({bound})", file=sys.stderr)


def native(args) -> int:
    budgets = json.loads(args.budgets.read_text())
    section = budgets["sections"]["native"]
    measured = measure(section, section["command"], ROOT)
    main_here = None
    breached = any(is_number(measured[name][budget["metric"]]) and crossed(budget, measured[name][budget["metric"]])
                   for name, budgets_of in section["scenarios"].items() for budget in budgets_of)
    if breached and args.same_runner_base:
        print(f"A budget is crossed: measuring {args.same_runner_base} on this runner too (#1686).", file=sys.stderr)
        measured, main_here = same_runner(section, args.same_runner_base, measured, args.rounds)
        print_comparison(section, args.same_runner_base, measured, main_here, args.rounds)
    result = check(budgets, "native", None, load_baseline(args.baseline), same_runner=main_here, measured=measured)
    if main_here is not None:
        result["sameRunner"] = {"base": args.same_runner_base, "rounds": args.rounds, "values": main_here}
    print(json.dumps(result, indent=2))
    if args.out:
        args.out.parent.mkdir(parents=True, exist_ok=True)
        args.out.write_text(json.dumps(values_document("native", result, commit=os.environ.get("GITHUB_SHA")), indent=2) + "\n")
    return 1 if result["errors"] else 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("section", choices=["native"], help="the budget section to measure and check")
    parser.add_argument("--budgets", type=Path, default=BUDGETS)
    parser.add_argument("--baseline", type=Path, help="main's values to warn against; a missing file only skips the comparison")
    parser.add_argument("--out", type=Path, help="write the measured values here (the baseline format)")
    parser.add_argument("--same-runner-base", metavar="REV",
                        help="when a budget is crossed, also measure this revision (main, or the merge queue's base) "
                             "here; the breach then fails only if the change is worse than it by more than warnRatio")
    parser.add_argument("--rounds", type=int, default=2, help="interleaved main/change run pairs of a same-runner measurement")
    return native(parser.parse_args())


if __name__ == "__main__":
    sys.exit(main())
