# /// script
# requires-python = ">=3.11"
# dependencies = ["pillow>=11", "numpy>=2"]
# ///
"""The spell particles' sprites, written to web/public/effects/spells.

Run it with `uv run kits/recipes/spell-sprites.py [--cache DIR]`. It downloads its two sources, both
CC0, and packs what the emitters of `mmorpg_presentation::spell_particles` draw:

- Unity Labs' VFX image sequences (unity.com/blog/engine-platform/free-vfx-image-sequences-flipbooks):
  the fire ball, the standing flames, the explosion and the wispy smoke;
- Kenney's Particle Pack (kenney.nl/assets/particle-pack): the lightning arcs and the star.

The ice shard and the bone splinter are drawn here. Each flipbook keeps a share of its source's
frames in a grid, read left to right and top to bottom.
"""

import argparse
import io
import urllib.request
import zipfile
from pathlib import Path

import numpy as np
from PIL import Image

UNITY = "https://unity3d.com/files/labs/downloads/vfx/assets01/{0}/{0}-flipbooks.zip"
KENNEY = "https://opengameart.org/sites/default/files/kenney_particlePack.zip"
OUT = Path(__file__).resolve().parents[2] / "web/public/effects/spells"


def archive(url: str, cache: Path) -> zipfile.ZipFile:
    path = cache / url.rsplit("/", 1)[1]
    if not path.exists():
        cache.mkdir(parents=True, exist_ok=True)
        request = urllib.request.Request(url, headers={"User-Agent": "sprite-recipe"})
        with urllib.request.urlopen(request) as response:
            path.write_bytes(response.read())
    return zipfile.ZipFile(path)


def picture(source: zipfile.ZipFile, name: str) -> np.ndarray:
    with source.open(name) as file:
        return np.asarray(Image.open(io.BytesIO(file.read())).convert("RGBA"), dtype=np.float32) / 255


def shrink(frame: np.ndarray, width: int, height: int) -> np.ndarray:
    """Averaged down with its colour weighted by its alpha, so no edge takes a hidden pixel's."""
    weighted = frame.copy()
    weighted[..., :3] *= weighted[..., 3:]
    channels = [
        np.asarray(Image.fromarray(weighted[..., c]).resize((width, height), Image.Resampling.BOX)) for c in range(4)
    ]
    out = np.stack(channels, axis=-1)
    out[..., :3] = np.where(out[..., 3:] > 1e-4, out[..., :3] / np.maximum(out[..., 3:], 1e-4), 1)
    return out


def flipbook(sheet: np.ndarray, grid: tuple[int, int], take: list[int], size: tuple[int, int], out: tuple[int, int]) -> np.ndarray:
    """`take`'s frames of a `grid` (columns, rows) sheet, each `size` pixels, in an `out` grid."""
    height, width = sheet.shape[0] // grid[1], sheet.shape[1] // grid[0]
    made = np.zeros((out[1] * size[1], out[0] * size[0], 4), dtype=np.float32)
    for at, index in enumerate(take):
        row, column = divmod(index, grid[0])
        frame = sheet[row * height : (row + 1) * height, column * width : (column + 1) * width]
        y, x = at // out[0] * size[1], at % out[0] * size[0]
        made[y : y + size[1], x : x + size[0]] = shrink(frame, *size)
        # A clear border, so linear filtering never reads the neighbouring frame.
        made[[y, y + size[1] - 1], x : x + size[0], 3] = 0
        made[y : y + size[1], [x, x + size[0] - 1], 3] = 0
    return made


def glowing(sheet: np.ndarray) -> np.ndarray:
    """A sheet on black as colour and alpha: the brightest channel says how much there is."""
    out = sheet.copy()
    out[..., 3] = sheet[..., :3].max(axis=-1)
    out[..., :3] = np.where(out[..., 3:] > 1e-3, sheet[..., :3] / np.maximum(out[..., 3:], 1e-3), 1)
    return out


def save(name: str, image: np.ndarray, grey: bool) -> None:
    pixels = (np.clip(image, 0, 1) * 255).round().astype(np.uint8)
    # What cannot be seen compresses best as one colour.
    pixels[pixels[..., 3] == 0] = (255, 255, 255, 0)
    if grey:
        luma = pixels[..., :3].mean(axis=-1).round().astype(np.uint8)
        made = Image.fromarray(np.stack([luma, pixels[..., 3]], axis=-1), "LA")
    else:
        made = Image.fromarray(pixels, "RGBA")
    OUT.mkdir(parents=True, exist_ok=True)
    made.save(OUT / f"{name}.png", optimize=True)
    print(name, made.size, (OUT / f"{name}.png").stat().st_size)


def lifted(sheet: np.ndarray, gain: float) -> np.ndarray:
    """Brighter smoke: the emitter's colour, not the source's dark grey, tints it."""
    out = sheet.copy()
    out[..., :3] = np.clip(out[..., :3] * gain, 0, 1)
    return out


def edge(distance: np.ndarray, size: int) -> np.ndarray:
    return np.clip(0.5 - distance * size / 2, 0, 1)


def shard(size: int) -> np.ndarray:
    """A splinter of ice, long along x (the way it flies): two lit facets and a bright ridge."""
    axis = (np.arange(size) + 0.5) / size * 2 - 1
    x, y = np.meshgrid(axis, axis)
    width = np.where(x > 0.1, 0.34 * (0.94 - x) / 0.84, 0.34 * (x + 0.94) / 1.04)
    alpha = edge(np.abs(y) - np.maximum(width, 0), size)
    ridge = 0.1 * np.sin(x * 3)
    light = np.where(y < ridge, 1.0, 0.62) + 0.4 * np.exp(-(((y - ridge) / 0.05) ** 2))
    light *= 0.88 + 0.12 * np.sin(x * 9 + y * 6)
    return np.dstack([light, light, light, alpha])


def bone(size: int) -> np.ndarray:
    """A splinter of bone, long along x: a shaft with two knuckles, shaded round."""
    axis = (np.arange(size) + 0.5) / size * 2 - 1
    x, y = np.meshgrid(axis, axis)
    shaft = np.maximum(np.abs(y) - (0.11 + 0.05 * x * x), np.abs(x) - 0.7)
    knuckles = np.minimum.reduce([np.hypot(x - cx, y - cy) - 0.17 for cx in (-0.7, 0.7) for cy in (-0.13, 0.13)])
    distance = np.minimum(shaft, knuckles)
    light = np.clip(0.95 - 1.5 * np.maximum(y, 0) - 0.25 * np.maximum(-y, 0), 0.4, 1)
    return np.dstack([light, light, light, edge(distance, size)])


def main() -> None:
    options = argparse.ArgumentParser()
    options.add_argument("--cache", type=Path, default=Path(__file__).resolve().parents[2] / "target/spell-sprites")
    cache = options.parse_args().cache

    def unity(name: str, file: str) -> np.ndarray:
        return picture(archive(UNITY.format(name), cache), file)

    every = lambda count, step: [index * step for index in range(count)]
    fire = glowing(unity("FireBall01", "FireBall01_8x8.tga"))
    save("fireball", flipbook(fire, (8, 8), every(16, 4), (128, 128), (4, 4)), grey=False)
    flames = unity("Flame02", "Flame02_16x4.tga")
    save("flames", flipbook(flames, (16, 4), every(32, 2), (64, 128), (8, 4)), grey=False)
    blast = unity("Explosion01-light", "Explosion01-light_5x5.tga")
    save("explosion", flipbook(blast, (5, 5), every(25, 1), (128, 128), (5, 5)), grey=False)
    wisp = lifted(unity("WispySmoke01", "WispySmoke01_8x8.tga"), 2.2)
    save("wisp", flipbook(wisp, (8, 8), every(16, 4), (128, 128), (4, 4)), grey=True)

    kenney = archive(KENNEY, cache)

    def single(name: str) -> np.ndarray:
        path = next(entry for entry in kenney.namelist() if entry.endswith(f"PNG/{name}.png"))
        return picture(kenney, path)

    arcs = np.hstack([glowing(single(f"spark_0{index}")) for index in (1, 2, 3, 4)])
    save("arcs", flipbook(arcs, (4, 1), [0, 1, 2, 3], (128, 128), (2, 2)), grey=True)
    save("star", flipbook(glowing(single("star_06")), (1, 1), [0], (128, 128), (1, 1)), grey=True)
    save("shard", shard(64), grey=True)
    save("bone", bone(64), grey=True)


if __name__ == "__main__":
    main()
