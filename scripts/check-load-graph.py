#!/usr/bin/env python3
"""Checks a browser load graph export (`loadingReport().loadGraph`, #1810) for programs compiled late (#1812).

A WebGL 2 entry should compile no programs between Enter World and the world's first frame: the picker warms the
world's and the expected entry's units' programs beforehand. Programs a frame creates are seen at the next frame, so
a program counts as late when it was created after Enter World and before the first frame plus `--grace-ms`. Later
ones (kits streaming in, units arriving) are reported, not counted.

    python3 scripts/check-load-graph.py EXPORT.json [--max-late 0] [--grace-ms 100]
"""
import argparse
import collections
import json
import sys
from pathlib import Path


def late_programs(export, grace_ms):
    """The programs created between Enter World and the first world frame (plus `grace_ms`), and those after."""
    first = export["summary"].get("firstFrame")
    if not first or first.get("enterMs") is None:
        raise SystemExit("the export has no Enter World and first world frame")
    enter, at = first["enterMs"], first["atMs"]
    log = export.get("programLog") or []
    late = [p for p in log if enter <= p["at"] <= at + grace_ms]
    later = [p for p in log if p["at"] > at + grace_ms]
    return late, later


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("export", type=Path)
    parser.add_argument("--max-late", type=int, default=0, help="programs allowed between Enter World and the first frame")
    parser.add_argument("--grace-ms", type=float, default=100.0)
    args = parser.parse_args()
    late, later = late_programs(json.loads(args.export.read_text()), args.grace_ms)
    count = lambda programs: dict(collections.Counter(p["family"] for p in programs))
    print(json.dumps({"late": len(late), "lateByFamily": count(late), "afterFirstFrame": len(later),
                      "afterFirstFrameByFamily": count(later)}))
    if len(late) > args.max_late:
        print(f"{len(late)} programs compiled between Enter World and the first frame (at most {args.max_late}):", file=sys.stderr)
        for name, n in collections.Counter((p["family"], p["name"]) for p in late).most_common(20):
            print(f"  {n} × {name}", file=sys.stderr)
        sys.exit(1)


if __name__ == "__main__":
    main()
