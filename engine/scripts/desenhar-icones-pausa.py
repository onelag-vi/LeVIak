# desenhar-icones-pausa.py [PREVIEW.png] : draws the pause menu's own pictures (64 x 64, white, by their alpha) into
# native/crates/leviak-pc/src/achievements/pause/icons.rs : LeVIak's VI and the door of "Sair do jogo", as an outline and filled for the chosen row.
import sys
from pathlib import Path
from PIL import Image, ImageDraw

S = 16  # drawn 16 times as large, then made smaller
W = 4.2  # the line, as the trophy's


def blank():
    im = Image.new("L", (64 * S, 64 * S))
    return im, ImageDraw.Draw(im)


def line(d, pts, w=W, closed=False, ink=255):
    pts = [(x * S, y * S) for x, y in pts]
    if closed:
        pts.append(pts[0])
    for a, b in zip(pts, pts[1:]):
        d.line([a, b], fill=ink, width=round(w * S))
    for x, y in pts:
        r = w * S / 2
        d.ellipse([x - r, y - r, x + r, y + r], fill=ink)


def solid(d, pts, round_=2.0, ink=255):
    d.polygon([(x * S, y * S) for x, y in pts], fill=ink)
    line(d, pts, round_, True, ink)


# The V and the I of the name, the I with its slanted top.
V = [(4, 9), (17, 9), (24, 36), (31, 9), (44, 9), (30.5, 55), (17.5, 55)]
I = [(50, 14), (60, 9), (60, 55), (50, 55)]


def vi(filled):
    im, d = blank()
    for shape in (V, I):
        if filled:
            solid(d, shape, 2)
            continue
        line(d, shape, 3.6, True)
    return im


def door(filled):
    im, d = blank()
    arrow = [[(27, 32), (58, 32)], [(47, 20.5), (58.5, 32), (47, 43.5)]]
    if filled:
        solid(d, [(9, 8), (36, 8), (36, 56), (9, 56)], 6)
        for part in arrow:
            line(d, part, 13, ink=0)
        for part in arrow:
            line(d, part, 5.4)
        return im
    line(d, [(36, 19), (36, 8), (8, 8), (8, 56), (36, 56), (36, 45)])
    for part in arrow:
        line(d, part)
    return im


def small(im):
    return im.resize((64, 64), Image.LANCZOS)


def runs(im):
    out, last, n = [], None, 0
    for a in im.tobytes():
        if a == last and n < 255:
            n += 1
        else:
            if last is not None:
                out += [n, last]
            last, n = a, 1
    return out + [n, last]


PICTURES = [("MENU_ALPHA", "LeVIak's VI.", vi, False), ("MENU_FOCUS_ALPHA", "The same, filled, for the chosen row.", vi, True), ("QUIT_ALPHA", "A door and the way out of it.", door, False), ("QUIT_FOCUS_ALPHA", "The same, filled, for the chosen row.", door, True)]

text = "//! The pause menu's own pictures, 64 x 64 white by their alpha, as run-length `(count, alpha)` pairs.\n//! Drawn by `scripts/desenhar-icones-pausa.py`: change them there.\n"
shown = []
for name, about, draw, filled in PICTURES:
    im = small(draw(filled))
    shown.append(im)
    text += f"\n/// {about}\npub(super) const {name}: &[u8] = &[\n"
    row = "   "
    for v in runs(im):
        if len(row) + len(str(v)) + 2 > 140:
            text += row + "\n"
            row = "   "
        row += f" {v},"
    text += row + "\n];\n"
root = Path(__file__).resolve().parent.parent
(root / "native/crates/leviak-pc/src/achievements/pause/icons.rs").write_text(text, encoding="utf-8", newline="\n")
if len(sys.argv) > 1:
    big = Image.new("L", (4 * 270 + 10, 340), 30)
    for i, im in enumerate(shown):
        big.paste(im.resize((256, 256), 0), (10 + 270 * i, 10))
        big.paste(im.resize((36, 36), Image.LANCZOS), (110 + 270 * i, 285))
    big.save(sys.argv[1])
