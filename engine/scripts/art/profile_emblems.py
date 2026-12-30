"""The four default profile emblems (`apps/leviak/src/profile_pick/defaults.jpg`), made from LeVIak's own logo.

    python profile_emblems.py <LOGO-LEVIAK-VI-MASTER-1254.png> <defaults.jpg>

One under the other, 512 x 512 each: red, silver, carbon and gold, numbered 1 to 4. The logo's red is told from its metal by
colour, so each variant is the master with other paint; the numbers are drawn here, with no typeface.
"""
import sys

import numpy as np
from PIL import Image, ImageDraw, ImageFilter

SIDE = 512
# The V and the I on the master, for the variant whose letters and neon differ.
LETTERS = [
    [(210, 328), (468, 328), (550, 492), (634, 328), (802, 328), (735, 520), (722, 690), (545, 1016)],
    [(806, 328), (990, 328), (990, 520), (922, 690), (922, 818), (832, 914), (750, 914), (750, 690), (806, 520)],
]
# Strokes of the numbers, on a field 0..1 wide and 0..1.5 high.
NUMBERS = {
    1: [[(0.22, 0.30), (0.56, 0.0), (0.56, 1.5)], [(0.18, 1.5), (0.94, 1.5)]],
    2: [[(0.0, 0.22), (0.22, 0.0), (0.78, 0.0), (1.0, 0.22), (1.0, 0.56), (0.0, 1.5), (1.0, 1.5)]],
    3: [[(0.0, 0.0), (1.0, 0.0), (0.5, 0.60), (0.78, 0.60), (1.0, 0.82), (1.0, 1.28), (0.78, 1.5), (0.22, 1.5), (0.0, 1.28)]],
    4: [[(0.74, 1.5), (0.74, 0.0), (0.0, 1.06), (1.04, 1.06)]],
}


def paint(master, letters, letter_ink, neon_ink, metal_ink):
    """The master with other paint: each ink is what a full red, or a full grey, becomes."""
    grey = np.minimum(master[..., 1], master[..., 2])[..., None]
    red = np.clip(master[..., 0:1] - grey, 0, 1)
    ink = letters * np.array(letter_ink) + (1 - letters) * np.array(neon_ink)
    return np.clip(grey * np.array(metal_ink) + red * ink, 0, 1)


def number(n, ink, size):
    """The number as light (RGB) and cover, inside the rhombus over the V."""
    big = 4
    cover = Image.new("L", (size * big, size * big))
    draw = ImageDraw.Draw(cover)
    left, top, unit, wide = 0.454, 0.153, 0.078, 0.022
    for line in NUMBERS[n]:
        points = [((left + x * unit + (0.75 - y) * 0.022) * size * big, (top + y * unit) * size * big) for x, y in line]
        draw.line(points, fill=255, width=int(wide * size * big), joint="curve")
        half = wide * size * big / 2
        for x, y in (points[0], points[-1]):
            draw.rectangle((x - half, y - half, x + half, y + half), fill=255)
    cover = cover.resize((size, size), Image.LANCZOS)
    glow = np.asarray(cover.filter(ImageFilter.GaussianBlur(size / 60)), float)[..., None] / 255
    solid = np.asarray(cover, float)[..., None] / 255
    shade = np.linspace(1.0, 0.72, size)[:, None, None]
    return np.array(ink) * shade, solid, glow * 0.55


def main(source, target):
    master = np.asarray(Image.open(source).convert("RGB"), float) / 255
    mask = Image.new("L", (master.shape[1], master.shape[0]))
    for shape in LETTERS:
        ImageDraw.Draw(mask).polygon(shape, fill=255)
    letters = np.asarray(mask.filter(ImageFilter.GaussianBlur(1.5)), float)[..., None] / 255
    red, silver, gold = (1.0, 0.0, 0.03), (0.86, 0.90, 0.97), (1.0, 0.70, 0.20)
    variants = [
        dict(inks=(red, red, (1, 1, 1)), number=(0.96, 0.95, 0.96), glow=red, ground=(0.055, 0.010, 0.016)),
        dict(inks=(silver, silver, (1, 1, 1)), number=(0.96, 0.95, 0.96), glow=silver, ground=(0.040, 0.044, 0.052)),
        dict(inks=((0.27, 0.28, 0.31), red, (0.46, 0.47, 0.50)), number=(1.0, 0.17, 0.24), glow=red, ground=(0.030, 0.026, 0.028)),
        dict(inks=(gold, gold, (1.0, 0.84, 0.52)), number=(1.0, 0.86, 0.52), glow=gold, ground=(0.055, 0.036, 0.008)),
    ]
    yy, xx = np.mgrid[0:SIDE, 0:SIDE] / (SIDE / 2) - 1
    halo = np.clip(1 - np.hypot(xx, yy), 0, 1)[..., None]
    sheet = Image.new("RGB", (SIDE, SIDE * len(variants)))
    for i, v in enumerate(variants):
        art = Image.fromarray((paint(master, letters, *v["inks"]) * 255).round().astype("uint8")).resize((SIDE, SIDE), Image.LANCZOS)
        art = np.asarray(art, float) / 255
        # (Light on the ground, not a flat black: the disc it is shown in stands out from a dark screen.)
        art = 1 - (1 - art) * (1 - np.array(v["ground"]) * (0.7 + 2.4 * halo))
        ink, solid, glow = number(i + 1, v["number"], SIDE)
        art = 1 - (1 - art) * (1 - np.array(v["glow"]) * glow)
        art = art * (1 - solid) + ink * solid
        sheet.paste(Image.fromarray((np.clip(art, 0, 1) * 255).round().astype("uint8")), (0, SIDE * i))
    sheet.save(target, quality=93, subsampling=0, optimize=True)


if __name__ == "__main__":
    main(*sys.argv[1:3])
