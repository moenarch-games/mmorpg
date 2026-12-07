# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2"]
# ///
"""Finer ground near water in terrain candidate files (#1625).

    uv run content/greyhaven/authoring/fine_ground.py --self-test

A fine patch refines a block of the zone's 4 m cells 2× or 4× (2 m or 1 m). Each fine sample
holds a height offset in centimetres over the coarse ground's bilinear surface. The offsets are
zero on the patch's border, so the fine ground meets the cells beside it without a seam. This
mirrors sim-foundation's `TerrainPatch`, which the physics, the hosts and both clients share.

A candidate file with patches is MMTC version 2: version 1's block and offsets, then the patches
(crates/mmorpg-core/src/content/greyhaven_vale/candidate.rs reads it). terrain_candidate.py writes
the patches a spec's `fine` section names. A stage that shapes the ground at fine resolution, such
as #1598's channel stage, works on a patch's fine surface in centimetres:

    surface = fine_ground.coarse_surface(ground, window, cell, cells, subdivision)  # the 4 m ground
    surface[...] -= bed                                                              # carve
    patch = fine_ground.patch_from_surface(ground, window, cell, cells, subdivision, surface)

`ground` is the window's coarse heights (rows × columns, cm) after the coarse stages, and `window`
is the fixture's window (`zoneCell`, `columns`, `rows`).
"""

from __future__ import annotations

import argparse
import sys
from dataclasses import dataclass

import numpy as np

MAGIC_V1 = b"MMTC\x01\0\0\0"
MAGIC_V2 = b"MMTC\x02\0\0\0"
SUBDIVISIONS = (2, 4)
I16 = (-32768, 32767)


@dataclass
class Patch:
    """A fine patch: its first zone cell `(column, row)`, its size in cells, its subdivision and
    its offsets (cm, rows × columns of fine samples)."""

    zone_cell: tuple[int, int]
    cells: tuple[int, int]
    subdivision: int
    offsets: np.ndarray

    @property
    def shape(self) -> tuple[int, int]:
        return self.cells[1] * self.subdivision + 1, self.cells[0] * self.subdivision + 1


def _between(heights: np.ndarray, subdivision: int) -> np.ndarray:
    """`heights` (samples) bilinear at every `1 / subdivision` of a cell, exactly."""
    rows, columns = heights.shape
    fine_rows = (rows - 1) * subdivision + 1
    fine_columns = (columns - 1) * subdivision + 1
    j, i = np.arange(fine_rows), np.arange(fine_columns)
    r0 = np.minimum(j // subdivision, rows - 2)
    c0 = np.minimum(i // subdivision, columns - 2)
    v = ((j - r0 * subdivision) / subdivision)[:, None]
    u = ((i - c0 * subdivision) / subdivision)[None, :]
    h = heights.astype(np.float64)
    top = h[r0][:, c0] * (1 - u) + h[r0][:, c0 + 1] * u
    bottom = h[r0 + 1][:, c0] * (1 - u) + h[r0 + 1][:, c0 + 1] * u
    return top * (1 - v) + bottom * v


def _block(ground: np.ndarray, window: dict, cell, cells) -> np.ndarray:
    c0 = cell[0] - window["zoneCell"][0]
    r0 = cell[1] - window["zoneCell"][1]
    if c0 < 0 or r0 < 0 or c0 + cells[0] >= window["columns"] or r0 + cells[1] >= window["rows"]:
        raise ValueError(f"fine block {cell} + {cells} is not inside the window")
    return ground[r0:r0 + cells[1] + 1, c0:c0 + cells[0] + 1]


def coarse_surface(ground: np.ndarray, window: dict, cell, cells, subdivision: int) -> np.ndarray:
    """The coarse ground's bilinear surface (cm) at the fine samples of cells `cell` + `cells`."""
    return _between(_block(ground, window, cell, cells), subdivision)


def _catmull_rom(t: np.ndarray) -> list[np.ndarray]:
    """Catmull-Rom weights of the four samples around a point `t` (0–1) past the second."""
    t2, t3 = t * t, t * t * t
    return [(-t3 + 2 * t2 - t) / 2, (3 * t3 - 5 * t2 + 2) / 2, (-3 * t3 + 4 * t2 + t) / 2, (t3 - t2) / 2]


def smoothed(ground: np.ndarray, sigma: float) -> np.ndarray:
    """`ground` (samples) under a Gaussian of `sigma` samples, its edge repeated (#1394): what
    takes the 4 m lattice's zigzag out of a channel cut diagonally across it."""
    if sigma <= 0:
        return ground.astype(np.float64)
    radius = int(np.ceil(3 * sigma))
    x = np.arange(-radius, radius + 1)
    kernel = np.exp(-x * x / (2 * sigma * sigma))
    kernel /= kernel.sum()
    padded = np.pad(ground.astype(np.float64), radius, mode="edge")
    rows, columns = ground.shape
    across = sum(k * padded[:, i:i + columns] for i, k in enumerate(kernel))
    return sum(k * across[i:i + rows, :] for i, k in enumerate(kernel))


def cubic_surface(ground: np.ndarray, window: dict, cell, cells, subdivision: int) -> np.ndarray:
    """The coarse ground's Catmull-Rom surface (cm) at the fine samples of cells `cell` + `cells`
    (#1394): it passes through every coarse sample like the bilinear surface, but curves between
    them instead of folding along the cells' edges, so a channel cut diagonally across the 4 m
    lattice has smooth walls rather than steps. Samples past the window's edge repeat it."""
    _block(ground, window, cell, cells)
    rows, columns = ground.shape
    c0 = cell[0] - window["zoneCell"][0]
    r0 = cell[1] - window["zoneCell"][1]

    def along(first: int, count: int, size: int) -> tuple[np.ndarray, list[np.ndarray]]:
        fine = np.arange(count * subdivision + 1)
        base = np.minimum(fine // subdivision, count - 1)
        t = (fine - base * subdivision) / subdivision
        index = np.stack([np.clip(first + base + k, 0, size - 1) for k in (-1, 0, 1, 2)])
        return index, _catmull_rom(t)

    row_index, row_weight = along(r0, cells[1], rows)
    column_index, column_weight = along(c0, cells[0], columns)
    h = ground.astype(np.float64)
    across = sum(weight[None, :] * h[:, index] for index, weight in zip(column_index, column_weight))
    return sum(weight[:, None] * across[index, :] for index, weight in zip(row_index, row_weight))


def patch_from_surface(ground: np.ndarray, window: dict, cell, cells, subdivision: int,
                       surface: np.ndarray, taper: int = 0) -> Patch:
    """A patch whose fine ground is `surface` (cm), rounded to whole centimetres. Its border is
    held to the coarse ground, and the `taper` fine samples inside the border blend towards it."""
    if subdivision not in SUBDIVISIONS:
        raise ValueError(f"subdivision {subdivision} is not one of {SUBDIVISIONS}")
    base = coarse_surface(ground, window, cell, cells, subdivision)
    if surface.shape != base.shape:
        raise ValueError(f"fine surface {surface.shape} is not the patch's {base.shape}")
    offsets = np.rint(surface - base)
    rows, columns = base.shape
    j, i = np.arange(rows)[:, None], np.arange(columns)[None, :]
    inside = np.minimum(np.minimum(i, columns - 1 - i), np.minimum(j, rows - 1 - j))
    weight = np.clip(inside / (taper + 1), 0, 1) if taper > 0 else (inside > 0).astype(np.float64)
    offsets = np.rint(offsets * weight).astype(np.int64)
    if offsets.min(initial=0) < I16[0] or offsets.max(initial=0) > I16[1]:
        raise ValueError("a fine offset does not fit the candidate file")
    return Patch(tuple(cell), tuple(cells), subdivision, offsets)


def problems(patches: list[Patch], block_cell, block_columns: int, block_rows: int) -> list[str]:
    """What candidate.rs or the terrain would refuse about `patches` in this block."""
    found = []
    for index, patch in enumerate(patches):
        name = f"fine patch {index} at {patch.zone_cell}"
        if patch.subdivision not in SUBDIVISIONS or 400 % patch.subdivision:
            found.append(f"{name}: subdivision {patch.subdivision}")
        inside = all(block_cell[a] <= patch.zone_cell[a]
                     and patch.zone_cell[a] + patch.cells[a] < block_cell[a] + (block_columns, block_rows)[a]
                     and patch.cells[a] > 0 for a in (0, 1))
        if not inside:
            found.append(f"{name}: not inside the block")
        if patch.offsets.shape != patch.shape:
            found.append(f"{name}: {patch.offsets.shape} offsets for {patch.shape} samples")
            continue
        o = patch.offsets
        if np.any(o[0]) or np.any(o[-1]) or np.any(o[:, 0]) or np.any(o[:, -1]):
            found.append(f"{name}: moves a sample on its border")
        if o.min(initial=0) < I16[0] or o.max(initial=0) > I16[1]:
            found.append(f"{name}: offsets out of range")
        for other in patches[:index]:
            if all(patch.zone_cell[a] < other.zone_cell[a] + other.cells[a]
                   and other.zone_cell[a] < patch.zone_cell[a] + patch.cells[a] for a in (0, 1)):
                found.append(f"{name}: overlaps the patch at {other.zone_cell}")
    order = [(p.zone_cell[1], p.zone_cell[0]) for p in patches]
    if order != sorted(order):
        found.append("fine patches are not ordered by first cell (row, then column)")
    return found


def encode(block_cell, columns: int, rows: int, offsets: np.ndarray, patches: list[Patch]) -> bytes:
    """A candidate file: version 1 without patches, version 2 with them."""
    header = np.array([block_cell[0], block_cell[1], columns, rows], dtype="<u2").tobytes()
    body = (MAGIC_V2 if patches else MAGIC_V1) + header + np.asarray(offsets).astype("<i2").tobytes()
    if patches:
        body += np.array([len(patches)], dtype="<u2").tobytes()
        for patch in patches:
            body += np.array([*patch.zone_cell, *patch.cells], dtype="<u2").tobytes()
            body += bytes([patch.subdivision]) + patch.offsets.astype("<i2").tobytes()
    return body


def decode(body: bytes) -> tuple[tuple[int, int], int, int, np.ndarray, list[Patch]]:
    """A candidate file's block cell, columns, rows, offsets (rows × columns) and patches."""
    magic = body[:8]
    if magic not in (MAGIC_V1, MAGIC_V2):
        raise ValueError("not a terrain candidate (MMTC version 1 or 2)")
    c, r, columns, rows = np.frombuffer(body[8:16], dtype="<u2").tolist()
    at = 16 + 2 * columns * rows
    offsets = np.frombuffer(body[16:at], dtype="<i2").reshape(rows, columns).astype(np.int64)
    patches = []
    if magic == MAGIC_V2:
        (count,) = np.frombuffer(body[at:at + 2], dtype="<u2").tolist()
        at += 2
        for _ in range(count):
            pc, pr, pw, ph = np.frombuffer(body[at:at + 8], dtype="<u2").tolist()
            subdivision = body[at + 8]
            at += 9
            shape = (ph * subdivision + 1, pw * subdivision + 1)
            size = 2 * shape[0] * shape[1]
            fine = np.frombuffer(body[at:at + size], dtype="<i2").reshape(shape).astype(np.int64)
            at += size
            patches.append(Patch((pc, pr), (pw, ph), subdivision, fine))
    if at != len(body):
        raise ValueError(f"{len(body) - at} bytes after the candidate's content")
    return (c, r), columns, rows, offsets, patches


def fingerprint_words(offsets: np.ndarray, patches: list[Patch]) -> np.ndarray:
    """The values an adopted refinement's `offsets` fingerprint covers, as refinement.rs reads
    them: the offsets, then per patch its cell, size, subdivision and fine offsets."""
    words = [np.asarray(offsets, dtype=np.int64).ravel()]
    for patch in patches:
        words.append(np.array([*patch.zone_cell, *patch.cells, patch.subdivision], dtype=np.int64))
        words.append(patch.offsets.astype(np.int64).ravel())
    return np.concatenate(words)


def summary(patches: list[Patch]) -> dict:
    """The patches' size and reach, for candidate.json."""
    samples = sum(p.offsets.size for p in patches)
    moved = [p.offsets[p.offsets != 0] for p in patches]
    moved = np.concatenate(moved) if moved else np.zeros(0, dtype=np.int64)
    return {
        "patches": len(patches),
        "cells": sum(p.cells[0] * p.cells[1] for p in patches),
        "fineSamples": int(samples),
        "fileBytes": sum(9 + 2 * p.offsets.size for p in patches) + (2 if patches else 0),
        "movedSamples": int(moved.size),
        "offsetCm": {"min": int(moved.min(initial=0)), "max": int(moved.max(initial=0))},
    }


def self_test() -> int:
    failures = []
    window = {"zoneCell": [10, 20], "columns": 6, "rows": 5}
    ground = (np.arange(30).reshape(5, 6) * 7 % 23 * 10).astype(np.int64)
    base = coarse_surface(ground, window, (11, 21), (3, 2), 4)
    if base.shape != (9, 13) or base[0, 0] != ground[1, 1] or base[-1, -1] != ground[3, 4] \
            or base[4, 4] != ground[2, 2] or abs(base[2, 2] - ground[1:3, 1:3].mean()) > 1e-9:
        failures.append("the coarse surface is not the cells' bilinear surface")
    surface = base.copy()
    surface[2:7, 5:8] -= 60
    patch = patch_from_surface(ground, window, (11, 21), (3, 2), 4, surface)
    if np.any(patch.offsets[0]) or patch.offsets[4, 6] != -60:
        failures.append("the border is not held or the cut is lost")
    if problems([patch], (10, 20), 6, 5):
        failures.append(f"a good patch has problems: {problems([patch], (10, 20), 6, 5)}")
    tapered = patch_from_surface(ground, window, (11, 21), (3, 2), 4, base - 40, taper=2)
    if tapered.offsets[1, 6] != -13 or tapered.offsets[4, 6] != -40:
        failures.append(f"the taper does not blend: {tapered.offsets[:, 6].tolist()}")
    offsets = np.zeros((5, 6), dtype=np.int64)
    offsets[2, 3] = -12
    for patches in ([], [patch]):
        body = encode((10, 20), 6, 5, offsets, patches)
        cell, columns, rows, back, back_patches = decode(body)
        if cell != (10, 20) or (columns, rows) != (6, 5) or not np.array_equal(back, offsets) \
                or len(back_patches) != len(patches) \
                or any(not np.array_equal(a.offsets, b.offsets) for a, b in zip(back_patches, patches)):
            failures.append(f"version {body[4]} does not round-trip")
    if decode(encode((10, 20), 6, 5, offsets, []))[0] != (10, 20) or encode((10, 20), 6, 5, offsets, [])[:8] != MAGIC_V1:
        failures.append("a candidate without patches is not version 1")
    cubic = cubic_surface(ground, window, (11, 21), (3, 2), 4)
    if cubic.shape != base.shape or not np.allclose(cubic[::4, ::4], ground[1:4, 1:5]):
        failures.append("the cubic surface does not pass through the coarse samples")
    plane = (np.arange(30).reshape(5, 6) * 10).astype(np.int64)
    if not np.allclose(cubic_surface(plane, window, (11, 21), (3, 2), 4),
                       coarse_surface(plane, window, (11, 21), (3, 2), 4)):
        failures.append("the cubic surface bends a plane")
    moved = Patch(patch.zone_cell, patch.cells, 4, patch.offsets.copy())
    moved.offsets[0, 3] = 5
    outside = Patch((14, 21), (2, 2), 4, np.zeros((9, 9), dtype=np.int64))
    for bad, why in (([moved], "border"), ([outside], "inside"), ([patch, patch], "overlaps")):
        if not any(why in p for p in problems(bad, (10, 20), 6, 5)):
            failures.append(f"a patch that breaks '{why}' passes")
    for failure in failures:
        print(f"self-test: {failure}", file=sys.stderr)
    print("self-test: " + ("failed" if failures else "fine patches encode, hold their border and round-trip"))
    return 1 if failures else 0


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--self-test", action="store_true", help="check the encoding and the border rule")
    args = p.parse_args()
    if args.self_test:
        return self_test()
    p.print_help()
    return 0


if __name__ == "__main__":
    sys.exit(main())
