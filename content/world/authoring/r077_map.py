"""Render the r077 regional authoring overview from its sampled atlas layers."""

from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont


PAPER = (242, 235, 214)
INK = (48, 57, 48)
COVER = np.array([
    PAPER, (78, 111, 73), (177, 166, 139), (120, 146, 91),
    (126, 158, 135), (106, 157, 164),
], dtype=float)


def _font(size, bold=False):
    family = 'DejaVuSans-Bold.ttf' if bold else 'DejaVuSans.ttf'
    try:
        return ImageFont.truetype(family, size)
    except OSError:
        return ImageFont.load_default()


def render_map(grid, land, out, *, hamlet=None):
    """Write a north-up cartographic overview to ``out/region.png``."""
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    mask = np.asarray(grid['mask'], dtype=bool)
    cell = float(grid['cell'])
    x, z = np.asarray(grid['x']), np.asarray(grid['z'])
    rows, cols = np.where(mask)
    r0, r1 = max(0, rows.min() - 3), min(len(z), rows.max() + 4)
    c0, c1 = max(0, cols.min() - 3), min(len(x), cols.max() + 4)
    extent = (x[c0] - cell / 2, x[c1 - 1] + cell / 2,
              z[r0] - cell / 2, z[r1 - 1] + cell / 2)
    width, height = 2200, 2200
    left, top, right, bottom = 105, 235, 2095, 1940
    scale = float(min((right - left) / (extent[1] - extent[0]),
                (bottom - top) / (extent[3] - extent[2])))
    map_w = round((extent[1] - extent[0]) * scale)
    map_h = round((extent[3] - extent[2]) * scale)
    left += (right - left - map_w) // 2
    top += (bottom - top - map_h) // 2

    def point(p):
        return (round(left + (p[0] - extent[0]) * scale),
                round(top + (p[1] - extent[2]) * scale))

    elevation = np.asarray(grid['height'], dtype=float)
    dz, dx = np.gradient(elevation, cell)
    # Illumination from the northwest; Z increases southward.
    shade = np.clip(0.94 + (-dx - dz) * 0.38, 0.68, 1.16)
    shade *= np.clip(1 - np.asarray(grid['slope']) / 300, 0.85, 1)
    colors = COVER[np.clip(np.asarray(land['cover'], dtype=int), 0, 5)] * shade[..., None]
    colors[~mask] = PAPER
    colors[np.asarray(grid['water'], dtype=bool) & mask] = (106, 157, 164)
    # Interpolate cover and relief before drawing contours: quantising the source
    # cells first makes the contour lines follow the raster grid instead of terrain.
    raster = Image.fromarray(np.uint8(np.clip(colors[r0:r1, c0:c1], 0, 255)), 'RGB')
    raster = raster.resize((map_w, map_h), Image.Resampling.BICUBIC)
    raster = raster.filter(ImageFilter.GaussianBlur(radius=max(0.7, cell * scale * 0.18)))
    relief = Image.fromarray(elevation[r0:r1, c0:c1].astype(np.float32), 'F')
    relief = np.asarray(relief.resize((map_w, map_h), Image.Resampling.BICUBIC))
    # Distance to a 20 m contour in screen pixels, with an antialiased edge.
    gy, gx = np.gradient(relief)
    gradient = np.maximum(np.hypot(gx, gy), 1e-5)
    distance = np.abs((relief + 10) % 20 - 10) / gradient
    contour_alpha = np.clip(1.2 - distance, 0, 1) * 0.12
    region = Image.fromarray(np.uint8(mask[r0:r1, c0:c1]) * 255)
    region = np.asarray(region.resize((map_w, map_h), Image.Resampling.BILINEAR)) / 255
    contour_alpha *= region
    pixels = np.asarray(raster, dtype=float)
    raster = Image.fromarray(np.uint8(pixels * (1 - contour_alpha[..., None])), 'RGB')
    canvas = Image.new('RGB', (width, height), PAPER)
    canvas.paste(raster, (left, top))
    draw = ImageDraw.Draw(canvas)

    # The atlas road raster is distinct from the locally authored lanes.
    road = Image.fromarray(np.uint8(np.asarray(grid['road'], dtype=bool)[r0:r1, c0:c1] & mask[r0:r1, c0:c1]) * 255)
    road = road.resize((map_w, map_h), Image.Resampling.BICUBIC)
    road = road.filter(ImageFilter.GaussianBlur(radius=max(0.7, cell * scale * 0.15)))
    canvas.paste((158, 111, 74), (left, top), road)
    draw = ImageDraw.Draw(canvas)
    for lane in land['lanes']:
        if len(lane) > 1:
            pts = [point(p) for p in lane]
            draw.line(pts, fill=(126, 91, 64), width=9, joint='curve')
            draw.line(pts, fill=(229, 210, 166), width=5, joint='curve')
    for site in land['sites']:
        px, py = point((site['x'], site['z']))
        if site['kind'] == 'quarry':
            draw.polygon([(px, py - 12), (px - 12, py + 9), (px + 12, py + 9)],
                         fill=(247, 234, 205), outline=(79, 63, 51), width=3)
        elif site['kind'] == 'charcoal':
            draw.ellipse((px - 10, py - 10, px + 10, py + 10),
                         fill=(61, 58, 52), outline=(247, 234, 205), width=3)

    # Town and cave are sampled in the same world frame as the map and terrain.
    district = land.get('district')
    if district:
        town, cave = district['town'], district['cave']
        for street in town['streets']:
            if len(street) > 1:
                pts = [point((p[0], p[2])) for p in street]
                draw.line(pts, fill=(91, 77, 60), width=7, joint='curve')
                draw.line(pts, fill=(230, 215, 181), width=4, joint='curve')
        square = town['square']
        sq = point((square['x'], square['z']))
        radius = max(3, round(square['radius'] * scale))
        draw.ellipse((sq[0]-radius, sq[1]-radius, sq[0]+radius, sq[1]+radius),
                     fill=(225, 209, 175), outline=(91, 77, 60), width=2)
        for building in town['buildings']:
            angle = building['yaw']
            cs, sn = np.cos(angle), np.sin(angle)
            corners = []
            for u, v in ((-1,-1), (1,-1), (1,1), (-1,1)):
                u *= building['width'] / 2
                v *= building['depth'] / 2
                corners.append(point((building['x'] + cs*u + sn*v,
                                      building['z'] - sn*u + cs*v)))
            draw.polygon(corners, fill=(128, 91, 70), outline=(60, 53, 47), width=2)
        for key in ('path', 'summitPath'):
            path = cave.get(key, [])
            if len(path) > 1:
                pts = [point((p[0], p[2])) for p in path]
                draw.line(pts, fill=(72, 64, 51), width=7, joint='curve')
                draw.line(pts, fill=(238, 216, 167), width=4, joint='curve')

        # Place compact callouts on distinct sides of their actual feature anchors.
        occupied = []
        callouts = [
            ('Town', sq, ((50,-85), (-170,-85), (50,35), (-170,35))),
            ('Cave', point((cave['mouth'][0], cave['mouth'][2])),
             ((65,30), (-180,30), (65,-85), (-180,-85))),
            ('Summit', point((cave['summit'][0], cave['summit'][2])),
             ((65,-85), (-180,-85), (65,35), (-180,35))),
        ]
        if hamlet:
            for path in hamlet["paths"]:
                draw.line([point((x, z)) for x, _, z in path], fill=(230, 215, 181), width=4, joint="curve")
            for structure in hamlet["structures"]:
                draw.polygon([point(p) for p in structure["footprint"]], fill=(128, 91, 70), outline=INK, width=2)
            x, _, z = hamlet["connection"]
            callouts.append(("Quarry hamlet", point((x, z)), ((45, -85), (-220, -85), (45, 50), (-220, 50))))
        for label, anchor, offsets in callouts:
            font = _font(23, True)
            bounds = draw.textbbox((0, 0), label, font=font)
            w, h = bounds[2] + 20, bounds[3] - bounds[1] + 16
            for ox, oy in offsets:
                bx = min(max(left + 5, anchor[0] + ox), left + map_w - w - 5)
                by = min(max(top + 5, anchor[1] + oy), top + map_h - h - 5)
                box = (bx, by, bx + w, by + h)
                if all(box[2] + 8 < other[0] or box[0] > other[2] + 8 or
                       box[3] + 8 < other[1] or box[1] > other[3] + 8 for other in occupied):
                    break
            occupied.append(box)
            end = (min(max(anchor[0], box[0]), box[2]), min(max(anchor[1], box[1]), box[3]))
            draw.line((anchor, end), fill=(66, 65, 53), width=2)
            draw.ellipse((anchor[0]-4, anchor[1]-4, anchor[0]+4, anchor[1]+4), fill=(66, 65, 53))
            draw.rounded_rectangle(box, radius=5, fill=PAPER, outline=(91, 94, 76), width=2)
            draw.text((bx + 10, by + 5 - bounds[1]), label, font=font, fill=INK)

    names = {'Westmere Woods', 'Southwood'}
    for border in grid['borders']:
        pts = [point(p) for p in border['points']]
        if len(pts) < 2:
            continue
        draw.line(pts, fill=(78, 73, 62), width=4, joint='curve')
        neighbour = border['neighbour']
        if neighbour in names:
            mid = pts[len(pts) // 2]
            draw.text((mid[0] + 8, mid[1] - 14), neighbour, font=_font(24, True),
                      fill=INK, stroke_width=4, stroke_fill=PAPER)

    draw.text((105, 56), 'R077', font=_font(65, True), fill=INK)
    draw.text((107, 140), 'RUGGED WOODED HILLS', font=_font(25), fill=(95, 102, 82))
    draw.line((105, 200, 2095, 200), fill=(130, 136, 110), width=2)
    draw.text((2020, 245), 'N', font=_font(31, True), fill=INK, anchor='mm')
    draw.polygon([(2020, 275), (2009, 310), (2020, 302), (2031, 310)], fill=INK)
    # A rounded scale length selected from the actual displayed world extent.
    target = (extent[1] - extent[0]) / 4
    magnitude = 10 ** np.floor(np.log10(target))
    length = max(v * magnitude for v in (1, 2, 5, 10) if v * magnitude <= target)
    sx, sy = 140, 1990
    draw.line((sx, sy, sx + length * scale, sy), fill=INK, width=5)
    for xx in (sx, sx + length * scale):
        draw.line((xx, sy - 9, xx, sy + 9), fill=INK, width=3)
    label = f'{length / 1000:g} km' if length >= 1000 else f'{length:g} m'
    draw.text((sx, sy + 16), label, font=_font(23), fill=INK)
    legend = [('Woodland', COVER[1]), ('Quarry / rock', COVER[2]), ('Coppice', COVER[3]),
              ('Wet woodland', COVER[4]), ('Water', COVER[5])]
    for i, (name, color) in enumerate(legend):
        xx = 530 + i * 295
        draw.rectangle((xx, 1980, xx + 25, 2005), fill=tuple(color.astype(int)), outline=INK)
        draw.text((xx + 35, 1979), name, font=_font(20), fill=INK)
    draw.line((530, 2050, 590, 2050), fill=(126, 91, 64), width=9)
    draw.line((530, 2050, 590, 2050), fill=(229, 210, 166), width=5)
    draw.text((604, 2035), 'Haul track     ▲ Quarry     ● Charcoal working     ◇ Border approach', font=_font(20), fill=INK)
    for connection in land['connections']:
        px, py = point((connection['x'], connection['z']))
        draw.polygon([(px, py-9), (px+9, py), (px, py+9), (px-9, py)], fill=PAPER, outline=INK, width=3)
    canvas.save(out / 'region.png')


def render_track_detail(raw, fitted, out):
    """Show the largest measured departure from the grid routing, with both paths in metres."""
    from shapely import LineString, distance, points

    best = -1
    for branch, (cells, curve) in enumerate(zip(raw, fitted)):
        offsets = distance(points(curve), LineString(cells))
        index = int(np.argmax(offsets))
        if offsets[index] > best:
            best = float(offsets[index])
            cx, cz = curve[index]
            selected = branch
    # Draw once at 2x scale then downsample to antialias both sets of measured lines.
    width, height = 1400, 780
    img = Image.new("RGB", (width, height), PAPER)
    draw = ImageDraw.Draw(img)
    scale = 5
    def pixel(p):
        return (round(width / 2 + (p[0] - cx) * scale), round(height / 2 + (p[1] - cz) * scale))
    for curves, colour, weight in [(raw, (167, 107, 71), 4), (fitted, (26, 93, 79), 7)]:
        for line in curves:
            draw.line([pixel(p) for p in line], fill=colour, width=weight, joint="curve")
    for line in raw:
        for p in line:
            x, y = pixel(p)
            draw.ellipse((x - 3, y - 3, x + 3, y + 3), fill=(167, 107, 71))
    draw.rectangle((0, 0, width, 87), fill=PAPER)
    draw.text((34, 20), f"Haul track {selected + 1}", font=_font(42, True), fill=INK)
    for x, label, colour in [(646, "10 m search grid", (167, 107, 71)), (1038, "Fitted spline", (26, 93, 79))]:
        draw.line((x, 47, x + 45, 47), fill=colour, width=6)
        draw.text((x + 59, 30), label, font=_font(26), fill=INK)
    draw.rectangle((24, height-74, 175, height-12), fill=PAPER)
    draw.line((37, height-57, 137, height-57), fill=INK, width=4)
    draw.text((37, height-51), "20 m", font=_font(22), fill=INK)
    img.resize((1050, 585), Image.Resampling.LANCZOS).save(out / "track-fit.png")
    return {"branch": selected, "x": cx, "z": cz, "lateralOffsetMetres": round(best, 2)}
