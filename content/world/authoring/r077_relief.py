"""Refine the offline r077 terrain without moving agreed atlas or access surfaces."""

import numpy as np
import shapely

from atlas import blur, fbm, slope_degrees, smoothstep
from r077_parameters import DEFAULT_RELIEF_AMPLITUDE
from r077_surface import Surface
from r077_tracks import TRACK_HALF_WIDTH


def _landform_delta(height, flow, x, z, cell, seed):
    # Strengthen the existing convex shoulders and concave valleys at two terrain scales.
    # Diffusion over a 5 m lattice is the same filter the atlas uses for climate/topography.
    near = blur(height, round(2 * (24 / cell) ** 2))
    broad = blur(near, round(2 * (58 / cell) ** 2))
    shoulder = height - broad
    ribs = height - near
    drainage = blur(np.log10(np.maximum(flow, 0.00015)), round(2 * (14 / cell) ** 2))
    flanks = smoothstep(4, 17, slope_degrees(near, cell))
    ridge = 15.0 * np.tanh(np.maximum(shoulder, 0) / 5.2)
    valley = -10.0 * np.tanh(np.maximum(-shoulder, 0) / 4.8)
    valley -= 6.5 * smoothstep(-2.95, -1.65, drainage) * smoothstep(-0.2, 4.5, -shoulder)
    ribs = 4.0 * np.tanh(ribs / 1.65)

    # Horizontal bedding follows the existing rock shoulder. Noise perturbs seam
    # positions and weathering at local scales, rather than inventing detached hills.
    exposure = flanks * smoothstep(0.35, 3.2, shoulder)
    warp = 3.4 * fbm(x, z, 126, 2, seed)
    phase = (height + warp) * (2 * np.pi / 6.8)
    ledges = exposure * (0.9 * np.sin(phase) + 0.32 * np.sin(2 * phase))
    weathered = fbm(x, z, 59, 2, seed + 311) * (0.60 + 1.3 * flanks)
    return ridge + valley + ribs + ledges + weathered


def _samples(coarse, dimension):
    return coarse[dimension][0] - coarse["cell"] / 2 + np.arange(2 * len(coarse[dimension]) + 1) * coarse["cell"] / 2


def _buffers(paths, radius):
    return shapely.MultiLineString(paths).simplify(0.3).buffer(radius) if paths else shapely.Polygon()


def terrain_protection(coarse, land, *, protect_quarries=True):
    outer, *holes = coarse["rings"]
    region = shapely.Polygon(outer, holes)
    r, c = np.where(coarse["water"] | coarse["road"])
    x, z = coarse["x"][c], coarse["z"][r]
    halo = coarse["cell"] / 2
    water = shapely.coverage_union_all(shapely.box(x - halo, z - halo, x + halo, z + halo))
    work = [shapely.Point(site["x"], site["z"]).buffer(site["radius"] + 2.5)
            for site in land["sites"] if protect_quarries or site["kind"] != "quarry"]
    town, cave = land["district"]["town"], land["district"]["cave"]
    for house in town["buildings"]:
        w, d = house["width"] / 2 + 1.8, house["depth"] / 2 + 1.8
        heading = house["yaw"]
        corners = np.array([[-w, -d], [w, -d], [w, d], [-w, d]])
        cosine, sine = np.cos(heading), np.sin(heading)
        corners = corners @ [[cosine, -sine], [sine, cosine]] + [house["x"], house["z"]]
        work.append(shapely.Polygon(corners))
    square = town["square"]
    work.append(shapely.Point(square["x"], square["z"]).buffer(square["radius"] + 2))
    # The surface hill and kit surrounds use the original height even off the walk.
    from r077_cave import footprint
    if "direction" in cave:
        work.append(footprint(cave["mouth"][::2], np.asarray(cave["direction"])).buffer(3))
    cave_paths = [cave["path"], cave["summitPath"]]
    site_routes = [np.asarray(line)[:, [0, 2]] for line in [*town["streets"], *cave_paths] if len(line) > 1]
    contacts = shapely.union_all([*work, _buffers(land["lanes"], TRACK_HALF_WIDTH + 5.2),
                                   _buffers(site_routes, TRACK_HALF_WIDTH + 5.2)])
    return region, water, contacts


def refine_relief(coarse, land, seed, *, amplitude=DEFAULT_RELIEF_AMPLITUDE):
    """Return a nested 5 m review surface whose protected triangles match the site layout's base."""
    source = Surface(coarse, land["cover"])
    xc, zc = _samples(coarse, "x"), _samples(coarse, "z")
    # Half-step centres and exact lattice corners retain the original four-triangle cells
    # at protected contacts. Re-averaging the corners would smooth their haul grades.
    x = (xc[:-1] + xc[1:]) / 2
    z = (zc[:-1] + zc[1:]) / 2
    X, Z = np.meshgrid(x, z)
    # Interleave these arrays so one bedrock function feeds both meshes continuously.
    axes = [np.sort(np.r_[centre, corner]) for centre, corner in ((x, xc), (z, zc))]
    ax, az = np.meshgrid(*axes)
    source_height = source.height_at(ax, az)
    region, water, contacts = terrain_protection(coarse, land)
    shaped = source_height
    if amplitude != 0:
        r, c, u, v = source.cell_position(ax, az)
        drainage = coarse["flow"]
        # Bilinearly blend the original rainfall-weighted drainage at sample centres;
        # the categorical Atlas water and bank geometry are held separately.
        qx = np.clip(c + u - 0.5, 0, drainage.shape[1] - 1)
        qz = np.clip(r + v - 0.5, 0, drainage.shape[0] - 1)
        c0, r0 = qx.astype(int), qz.astype(int)
        c1, r1 = np.minimum(c0 + 1, drainage.shape[1] - 1), np.minimum(r0 + 1, drainage.shape[0] - 1)
        tx, tz = qx - c0, qz - r0
        flow = (drainage[r0, c0] * (1 - tx) + drainage[r0, c1] * tx) * (1 - tz)
        flow += (drainage[r1, c0] * (1 - tx) + drainage[r1, c1] * tx) * tz
        points = shapely.points(ax, az)
        inside = shapely.contains_xy(region, ax, az)
        border = smoothstep(10, 104, shapely.distance(region.boundary, points))
        # Empty masks are a valid case on synthetic dry grids.
        banks = 1 if water.is_empty else smoothstep(14, 63, shapely.distance(water, points))
        access = 1 if contacts.is_empty else smoothstep(0, 41, shapely.distance(contacts, points))
        fade = inside * border * banks * access
        delta = _landform_delta(source_height, flow, ax, az, coarse["cell"] / 4, seed)
        shaped = source_height + (fade * delta) * amplitude
    height, corners = shaped[1::2, 1::2], shaped[::2, ::2]
    fine = {**coarse, "x": x, "z": z, "cell": coarse["cell"] / 2, "height": height, "height_corners": corners,
            "slope": slope_degrees(height, coarse["cell"] / 2), "mask": shapely.contains_xy(region, X, Z)}
    for field in ("water", "road", "flow", "rain", "connection"):
        fine[field] = np.repeat(np.repeat(coarse[field], 2, axis=0), 2, axis=1)
    fine["gateways"] = {name: np.repeat(np.repeat(mask, 2, axis=0), 2, axis=1)
                        for name, mask in coarse["gateways"].items()}
    cover = np.repeat(np.repeat(land["cover"], 2, axis=0), 2, axis=1)
    cover[(cover == 0) & fine["mask"]] = 1
    cover[fine["mask"] & fine["water"]] = 5
    cover[~fine["mask"]] = 0
    return fine, cover


def verify_relief(coarse, fine, land):
    """Measure the actual mesh surfaces at independent off-lattice control and landform points."""
    old, new = Surface(coarse, None), Surface(fine, None)
    region, water, _ = terrain_protection(coarse, land)
    # Independently compare centres, shoulder offsets, and midpoint stations.
    tracks = []
    for line in [*land["lanes"], *[np.asarray(path)[:, [0, 2]] for path in
                                  [*land["district"]["town"]["streets"], land["district"]["cave"]["path"],
                                   land["district"]["cave"]["summitPath"]] if len(path) > 1]]:
        p = np.asarray(line)
        midpoint = (p[1:] + p[:-1]) / 2
        direction = np.diff(p, axis=0)
        normals = direction[:, [1, 0]] * [1, -1] / np.linalg.norm(direction, axis=1)[:, None]
        tracks.extend((p, midpoint + normals * TRACK_HALF_WIDTH, midpoint - normals * TRACK_HALF_WIDTH))
    x, z = np.concatenate(tracks).T
    access_error = float(np.max(np.abs(old.height_at(x, z) - new.height_at(x, z))))
    if access_error > 1e-7:
        raise ValueError(f"Relief changed the protected walking surface by {access_error:.3f} m")
    x, z = np.meshgrid(fine["x"], fine["z"])
    orig = old.height_at(x, z)
    delta = new.height - orig
    points = shapely.points(x, z)
    locked = ~fine["mask"] | (shapely.distance(region.boundary, points) <= 5)
    if not water.is_empty:
        locked |= shapely.distance(water, points) <= 10
    cx, cz = np.meshgrid(_samples(coarse, "x"), _samples(coarse, "z"))
    corner_points = shapely.points(cx, cz)
    corner_lock = (~shapely.contains_xy(region, cx, cz) | (shapely.distance(region.boundary, corner_points) <= 5))
    if not water.is_empty:
        corner_lock |= shapely.distance(water, corner_points) <= 10
    if (np.max(np.abs(delta[locked]), initial=0) > 1e-7 or
            np.max(np.abs((new.corners - old.height_at(cx, cz))[corner_lock]), initial=0) > 1e-7):
        raise ValueError("Relief changed an atlas water, border or halo sample")
    dry = fine["mask"] & ~fine["water"]
    old_slope = slope_degrees(orig, fine["cell"])
    new_slope = fine["slope"]
    def measures(area):
        if not area.any():
            return {}
        return {"changedDryAreaM2": int(np.count_nonzero(area & (abs(delta) > 1)) * fine["cell"]**2),
                "heightDeltaMetres": [round(float(bound(delta[area])), 2) for bound in (np.min, np.max)],
                "slopeP90Degrees": [round(float(np.percentile(slope[area], 90)), 2) for slope in (old_slope, new_slope)]}

    town = land["district"]["town"]["square"]
    town_range = np.hypot(x - town["x"], z - town["z"])
    roads = shapely.MultiLineString(land["lanes"]).simplify(0.25)
    haul_range = shapely.distance(roads, points)
    return {**measures(dry), "protectedWalkMaxDeltaMetres": round(access_error, 6),
            "steepAreaM2At25Degrees": [int(np.count_nonzero(dry & (slope >= 25)) * fine["cell"]**2)
                                       for slope in (old_slope, new_slope)],
            "townShoulders18To80Metres": measures(dry & (town_range > 18) & (town_range < 80)),
            "haulShoulders10To45Metres": measures(dry & (haul_range > 10) & (haul_range < 45))}
