"""Render the r077 regional authoring overview from its sampled atlas layers."""

from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFont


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


def render_map(grid, land, out):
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
    scale = min((right - left) / (extent[1] - extent[0]),
                (bottom - top) / (extent[3] - extent[2]))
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
    # Fine elevation contours help read relief without obscuring cover.
    levels = np.floor(elevation / 20)
    contours = ((levels != np.roll(levels, 1, axis=0)) |
                (levels != np.roll(levels, 1, axis=1))) & mask
    colors[contours] *= 0.91
    raster = Image.fromarray(np.uint8(np.clip(colors[r0:r1, c0:c1], 0, 255)), 'RGB')
    raster = raster.resize((map_w, map_h), Image.Resampling.BILINEAR)
    canvas = Image.new('RGB', (width, height), PAPER)
    canvas.paste(raster, (left, top))
    draw = ImageDraw.Draw(canvas)

    # The atlas road raster is distinct from the locally authored lanes.
    road = Image.fromarray(np.uint8(np.asarray(grid['road'], dtype=bool)[r0:r1, c0:c1] & mask[r0:r1, c0:c1]) * 255)
    road = road.resize((map_w, map_h), Image.Resampling.NEAREST)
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
