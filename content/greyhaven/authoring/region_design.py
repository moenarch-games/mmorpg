# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2", "pillow>=10.1"]
# ///
"""A terrain zone's macro terrain from its design (#816, #2082).

    uv run content/greyhaven/authoring/region_design.py                  # Greyhaven: terrain.json and previews
    uv run content/greyhaven/authoring/region_design.py --zone isendale  # any zone under content/<zone>/
    uv run content/greyhaven/authoring/region_design.py --check          # fail when terrain.json is stale

Reads the atlas base terrain and outline from content/<zone>/region.json and the hand-authored
design from content/<zone>/design.json (height controls, roughness, lakes and rivers), and writes
the macro terrain the zone samples beyond any hand-authored core to content/<zone>/terrain.json:
heights in units (cm) on a 16 m grid. A design river or road with `atlas` instead of `points`
takes its line from the region's atlas lines (`atlas.py zone-export` with `exportLines`,
`resolve_lines`). The zone carves the river channels, grades the roads and levels the pads under
structures itself, at its own 4 m grid. Previews go to artifacts/<zone>-region/.
"""

from __future__ import annotations

import argparse
import json
import math
import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw

REPO = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(REPO / "content" / "world" / "authoring"))
# These shape terrain.json: after a change to them run this script's --check.
from atlas import blur, polyline_projection as polyline_distance, smoothstep  # noqa: E402
from channel import lake_norm  # noqa: E402

# Greyhaven's noise seed; another zone names its own as design.json's `seed`.
SEED = 0x4752_4559


def zone_dir(zone: str) -> Path:
    return REPO / "content" / zone


def load(name: str, zone: str = "greyhaven"):
    return json.loads((zone_dir(zone) / name).read_text())


def resolve_lines(design, region):
    """`design` with each river and road that names an `atlas` line given that line's points
    (metres) from the region's exported atlas lines; the shaping values stay the design's."""
    lines = {line["id"]: line for kind in ("rivers", "roads") for line in region.get(kind, [])}
    out = dict(design)
    for kind in ("rivers", "roads"):
        resolved = []
        for entry in design.get(kind, []):
            if "atlas" in entry:
                if entry["atlas"] not in lines:
                    sys.exit(f"design {kind[:-1]} {entry['name']!r}: region.json has no atlas line {entry['atlas']!r}")
                entry = dict(entry, points=[[x / 100, z / 100] for x, z in lines[entry["atlas"]]["points"]])
            resolved.append(entry)
        out[kind] = resolved
    return out


def grid(design):
    g = design["grid"]
    xs = g["origin"][0] + np.arange(g["columns"]) * g["step"]
    zs = g["origin"][1] + np.arange(g["rows"]) * g["step"]
    return np.meshgrid(xs.astype(float), zs.astype(float))


def atlas_base(region, X, Z):
    """The atlas elevation (metres), bilinear between its samples and clamped at its edge."""
    t = region["terrain"]
    H = np.array(t["heights"], float) / 100.0
    c = np.clip((X * 100 - t["origin"][0]) / t["step"], 0, t["columns"] - 1.001)
    r = np.clip((Z * 100 - t["origin"][1]) / t["step"], 0, t["rows"] - 1.001)
    c0, r0 = c.astype(int), r.astype(int)
    fc, fr = c - c0, r - r0
    top = H[r0, c0] * (1 - fc) + H[r0, c0 + 1] * fc
    bottom = H[r0 + 1, c0] * (1 - fc) + H[r0 + 1, c0 + 1] * fc
    return top * (1 - fr) + bottom * fr


def blend(points, X, Z, key):
    """Normalised Gaussian blend of point values, and how much the points cover (0..1)."""
    num = np.zeros_like(X)
    den = np.zeros_like(X)
    miss = np.ones_like(X)
    for p in points:
        d2 = (X - p["at"][0]) ** 2 + (Z - p["at"][1]) ** 2
        w = np.exp(-d2 / p["radius"] ** 2)
        num += w * p[key]
        den += w
        miss *= 1 - w
    return num / np.maximum(den, 1e-9), 1 - miss


def lattice(ix, iz, seed):
    h = (ix.astype(np.int64) * 374_761_393 + iz.astype(np.int64) * 668_265_263 + seed) & 0xFFFFFFFF
    h = ((h ^ (h >> 13)) * 1_274_126_177) & 0xFFFFFFFF
    return ((h ^ (h >> 16)) & 0xFFFF) / 65535.0 * 2 - 1


def value_noise(X, Z, wavelength, seed):
    x, z = X / wavelength, Z / wavelength
    ix, iz = np.floor(x), np.floor(z)
    fx, fz = x - ix, z - iz
    sx, sz = fx * fx * (3 - 2 * fx), fz * fz * (3 - 2 * fz)
    a, b = lattice(ix, iz, seed), lattice(ix + 1, iz, seed)
    c, d = lattice(ix, iz + 1, seed), lattice(ix + 1, iz + 1, seed)
    return (a * (1 - sx) + b * sx) * (1 - sz) + (c * (1 - sx) + d * sx) * sz


def fbm(X, Z, wavelength, octaves, seed):
    total, amp, norm = np.zeros_like(X), 1.0, 0.0
    for o in range(octaves):
        total += amp * value_noise(X, Z, wavelength / 2**o, seed + o * 7919)
        norm += amp
        amp *= 0.5
    return total / norm


def carve_rivers(H, X, Z, design, step):
    """Each river runs downhill: its bed follows the ground along it, never rising, `depth`
    below it, and the ground within its valley falls towards it."""
    for river in design["rivers"]:
        pts = river["points"]
        d, along = polyline_distance(X, Z, pts)
        # the bed profile: ground sampled along the line, its running minimum, less the depth
        samples = []
        run = 0.0
        for (ax, az), (bx, bz) in zip(pts, pts[1:]):
            n = max(2, int(math.hypot(bx - ax, bz - az) / step))
            for k in range(n):
                t = k / n
                samples.append((run + t * math.hypot(bx - ax, bz - az), ax + t * (bx - ax), az + t * (bz - az)))
            run += math.hypot(bx - ax, bz - az)
        samples.append((run, *pts[-1]))
        s_along = np.array([s[0] for s in samples])
        cols = np.clip(((np.array([s[1] for s in samples]) - X[0, 0]) / step).round().astype(int), 0, X.shape[1] - 1)
        rows = np.clip(((np.array([s[2] for s in samples]) - Z[0, 0]) / step).round().astype(int), 0, X.shape[0] - 1)
        ground = H[rows, cols]
        bed = np.minimum.accumulate(ground) - river["depth"]
        bed_at = np.interp(along, s_along, bed)
        half, valley = river["width"] / 2, river["valley"]
        bank = bed_at + 0.8 + (d - half) * 0.08
        shaped = np.where(d <= half, bed_at, np.minimum(H, bank))
        weight = 1 - smoothstep(half, valley, d)
        H = H * (1 - weight) + shaped * weight
    return H


def basin_lakes(H, X, Z, design):
    """Each lake's bowl below its surface inside its shore (the ellipse, or its irregular `shore`
    inside it, #2102), the ground just above the surface at the shore and rising beyond it."""
    for lake in design["lakes"]:
        e, _, _ = lake_norm(lake["centre"], lake["radii"], lake.get("shore"), X, Z)
        bowl = lake["surface"] - lake["depth"] * np.clip(1 - e, 0, 1) ** 0.7
        shore = lake["surface"] + 0.4 + np.maximum(e - 1, 0) * 25
        shaped = np.where(e <= 1, bowl, np.minimum(H, shore))
        weight = 1 - smoothstep(1.0, 1.8, e)
        H = H * (1 - weight) + shaped * weight
    return H


def shape_landforms(H, X, Z, design, step):
    """Lay authored hills around the existing routes, water and occupied clearings."""
    shape = design["landforms"]
    rise = np.zeros_like(H)
    for hill in shape["hills"]:
        cx, cz = hill["at"]
        rx, rz = hill["radii"]
        angle = math.radians(hill["rotation"])
        dx, dz = X - cx, Z - cz
        u = (dx * math.cos(angle) + dz * math.sin(angle)) / rx
        v = (dz * math.cos(angle) - dx * math.sin(angle)) / rz
        shoulder = np.maximum(1 - u**2 - v**2, 0)
        rise += hill["rise"] * shoulder**2

    # Leave two macro cells on each side so the interpolated ground under a runtime
    # road or water profile sees its original samples. Let the slopes rise beyond that.
    weight = np.ones_like(H)
    for route in design["roads"] + design["rivers"]:
        distance, _ = polyline_distance(X, Z, route["points"])
        protected = 2 * step + route.get("width", 0) / 2
        weight = np.minimum(weight, smoothstep(protected, protected + 48, distance))
    for clearing in shape["clearings"]:
        (west, north), (east, south) = clearing["bounds"]
        dx = np.maximum(np.maximum(west - X, X - east), 0)
        dz = np.maximum(np.maximum(north - Z, Z - south), 0)
        weight = np.minimum(weight, smoothstep(0, clearing.get("fade", 48), np.hypot(dx, dz)))
    return H + rise * weight


def build(zone: str = "greyhaven"):
    region = load("region.json", zone)
    design = resolve_lines(load("design.json", zone), region)
    seed = design.get("seed", SEED)
    X, Z = grid(design)
    step = design["grid"]["step"]
    base = atlas_base(region, X, Z)
    target, cover = blend(design["controls"], X, Z, "height")
    H = base * (1 - cover) + target * cover
    amplitude, _ = blend(design["roughness"], X, Z, "amplitude")
    hills = fbm(X, Z, 420, 4, seed)
    ridges = 1 - np.abs(fbm(X, Z, 260, 3, seed + 101))
    # Rolling ground at walking scale: knolls and dips over about 110 m.
    knolls = fbm(X, Z, 110, 3, seed + 211)
    H = H + amplitude * (0.75 * hills + 0.5 * (ridges - 0.5) + 0.6 * knolls)
    # The mountains grow craggier with height: ridged spurs and gullies above 80 m.
    crags = 1 - np.abs(fbm(X, Z, 150, 4, seed + 307))
    H = H + np.clip((H - 80) / 220, 0, 1) * 34 * (crags - 0.45)
    H = blur(H, 2)
    H = carve_rivers(H, X, Z, design, step)
    H = basin_lakes(H, X, Z, design)
    H = shape_landforms(H, X, Z, design, step)
    return design, region, X, Z, H


def terrain_doc(design, H):
    g = design["grid"]
    reference = design.get("heightReference", "the Vale's floor")
    # sim-foundation's terrain range (MAX_TERRAIN_HEIGHT_UNITS): ±1 km of the reference
    heights = np.clip(np.rint(H * 100), -100_000, 100_000).astype(int)
    return {"version": 1,
            "note": "Generated by content/greyhaven/authoring/region_design.py from design.json and region.json; do not edit. "
                    f"Heights in units (cm) relative to {reference} on the grid below (units).",
            "origin": [g["origin"][0] * 100, g["origin"][1] * 100], "step": g["step"] * 100,
            "columns": g["columns"], "rows": g["rows"],
            "heights": heights.tolist()}


def text(doc) -> str:
    rows = ",\n    ".join(json.dumps(row, separators=(",", ":")) for row in doc["heights"])
    head = {k: v for k, v in doc.items() if k != "heights"}
    body = json.dumps(head, indent=2)[:-2]
    return body + ',\n  "heights": [\n    ' + rows + "\n  ]\n}\n"


def preview(design, region, X, Z, H, path):
    step = design["grid"]["step"]
    gz, gx = np.gradient(H * 2.0, step)
    shade = np.clip(0.62 + (-gx - gz) * 0.45, 0.15, 1.25)
    t = np.clip((H + 60) / 260, 0, 1)
    low, mid, high = np.array([0.36, 0.52, 0.30]), np.array([0.55, 0.58, 0.38]), np.array([0.62, 0.6, 0.58])
    rgb = np.where(t[..., None] < 0.5, low + (mid - low) * (t[..., None] * 2), mid + (high - mid) * (t[..., None] * 2 - 1))
    rgb = np.clip(rgb * shade[..., None], 0, 1)
    S = 4
    img = Image.fromarray((rgb * 255).astype(np.uint8)).resize((X.shape[1] * S, X.shape[0] * S), Image.BICUBIC)
    dr = ImageDraw.Draw(img)
    ox, oz = X[0, 0], Z[0, 0]

    def px(x, z):
        return ((x - ox) / step * S, (z - oz) / step * S)

    for lake in design["lakes"]:
        (cx, cz), (rx, rz) = lake["centre"], lake["radii"]
        # Its shore: the ellipse, or the irregular shore inside it (#2102).
        a = np.linspace(0, math.tau, 360, endpoint=False)
        e, ray, _ = lake_norm((cx, cz), (rx, rz), lake.get("shore"), cx + np.cos(a) * rx, cz + np.sin(a) * rz)
        r = np.hypot(np.cos(a) * rx, np.sin(a) * rz) / e
        dr.polygon([px(cx + np.cos(t) * k, cz + np.sin(t) * k) for t, k in zip(a, r)], fill=(70, 120, 170))
    for river in design["rivers"]:
        dr.line([px(*p) for p in river["points"]], fill=(70, 120, 190), width=max(2, int(river["width"] / step * S)))
    for road in design.get("roads", []):
        dr.line([px(*p) for p in road["points"]], fill=(160, 120, 80), width=3)
    for forest in design.get("forests", []):
        ring = [px(*p) for p in forest["polygon"]]
        dr.line(ring + ring[:1], fill=(30, 80, 40), width=2)
    outline = [(x / 100, z / 100) for x, z in region["outline"]]
    dr.line([px(*p) for p in outline + outline[:1]], fill=(220, 60, 50), width=3)
    # Greyhaven's hand-authored Vale; a zone without a core has no `heart`.
    if design.get("heart"):
        dr.rectangle([px(-208, -208), px(208, 208)], outline=(255, 230, 120), width=2)
    for c in design["controls"]:
        cx, cy = px(*c["at"])
        dr.text((cx + 3, cy - 6), f"{c['height']}", fill=(255, 255, 255))
    img.save(path)


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--zone", default="greyhaven", help="the zone's directory under content/ (default greyhaven)")
    p.add_argument("--check", action="store_true", help="fail when terrain.json is out of date")
    args = p.parse_args()
    design, region, X, Z, H = build(args.zone)
    out = text(terrain_doc(design, H))
    path = zone_dir(args.zone) / "terrain.json"
    command = "content/greyhaven/authoring/region_design.py" + ("" if args.zone == "greyhaven" else f" --zone {args.zone}")
    if args.check:
        if not path.exists() or path.read_text() != out:
            print(f"{path.relative_to(REPO)} is out of date: run {command}")
            return 1
        print(f"{path.relative_to(REPO)} is up to date")
        return 0
    path.write_text(out)
    previews = REPO / "artifacts" / f"{args.zone}-region"
    previews.mkdir(parents=True, exist_ok=True)
    preview(design, region, X, Z, H, previews / "design.png")
    print(f"wrote {path} ({H.shape[1]} × {H.shape[0]}, {H.min():.0f}..{H.max():.0f} m) and {previews / 'design.png'}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
