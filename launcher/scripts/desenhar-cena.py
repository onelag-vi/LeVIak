"""Draws the opening scene of the themes from marca/leviata.json: python scripts/desenhar-cena.py

One folder a theme in crates/leviak-gui/assets/brand, one file a layer, back to front: halo, moon, shards, monster, lines and
eye (which the opening switches on) and front (the rocks and the water). All but the halo, which is larger, share one
viewBox, so they register exactly. The light each sheds is a small PNG under it (glow, lines-glow, eye-glow): blurring it
anew at every size of the window would hold the launcher up. With them the drawn name (wordmark) and its V and I alone (vi), each theme's icons in
marca/icones, and the whole scene lit as one picture, marca/abertura, which the game shows while it starts.
"""
import json
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ART = ROOT / "crates" / "leviak-gui" / "assets" / "brand"
DATA = json.loads((ROOT / "marca" / "leviata.json").read_text("utf-8"))
# The rings, crests, barbs and scales, over the plain drawing. The eye has none: the user wants it as in the pictures.
ADDITIONS = True
VIEW, HALO_VIEW, MOON = "569.5 287.5 1393 954", "571 68.5 1440 1173", (1291, 788.5)
SHAPES = {name: (layer, points) for layer, name, points in DATA["shapes"]}
LIT = {"belly": ["b1_edge", "b1", "b2_edge", "b2", "b3_edge", "b3", "b4_edge", "b4", "b5_edge", "b5"], "spines": ["sp1_edge", "sp2_edge", "sp3_edge", "sp4_edge"],
       "lines": ["flank", "flank_low", "c1", "c2", "c3", "fleck"], "eye": ["eye"]}
MONSTER = ["tail", "humps", "neck", "belly", "lines", "gills", "jaw", "skull", "eye"]

def rgb(text): return [int(text[i:i + 2], 16) for i in (1, 3, 5)]
def hexed(c): return "#" + "".join(f"{max(0, min(255, round(v))):02x}" for v in c)
def mix(a, b, t): return [x * (1 - t) + y * t for x, y in zip(a, b)]

class Theme:
    def __init__(self, name):
        self.name, self.data, self.defs = name, DATA["themes"][name], {}
        self.back = rgb(self.data["back"])
    def middle(self, shape):
        stops = [rgb(c) for _, c in self.data["fills"][shape]["stops"]]
        return [sum(c[k] for c in stops) / len(stops) for k in range(3)]
    def fill(self, shape, unlit=0.0):
        """The shape's paint; `unlit` takes it that far towards the dark body, as before the opening lights it."""
        paint, body = self.data["fills"][shape], self.middle("body")
        stops = [(at, hexed(mix(rgb(c), body, unlit))) for at, c in paint["stops"]]
        if paint["line"] is None or len(stops) == 1: return stops[0][1]
        key = shape + ("-off" if unlit else ""); x1, y1, x2, y2 = paint["line"]
        self.defs[key] = (f'<linearGradient id="{key}" gradientUnits="userSpaceOnUse" x1="{x1:g}" y1="{y1:g}" x2="{x2:g}" y2="{y2:g}">'
                          + "".join(f'<stop offset="{at:g}" stop-color="{c}"/>' for at, c in stops) + "</linearGradient>")
        return f"url(#{key})"
    def shape(self, name, unlit=0.0): return polygon(self.fill(name, unlit), SHAPES[name][1])
    def layer(self, layer, unlit=0.0):
        out = []
        for name, (own, _) in SHAPES.items():
            if own != layer: continue
            out.append(self.shape(name, unlit)); out += self.added(name)
        return out
    def added(self, after):
        return [polygon(hexed(mix(self.middle(a), self.middle(b), t)), p) for name, _, (a, b, t), p in DATA["additions"] if name == after] if ADDITIONS else []
    def glow(self, group):
        """The light the shapes shed: themselves, blurred. More than their full strength takes a second pass."""
        spread, strength = self.data["glow"][group]; key = f"blur-{spread}"
        self.defs[key] = f'<filter id="{key}" filterUnits="userSpaceOnUse" x="560" y="280" width="1410" height="970"><feGaussianBlur stdDeviation="{spread}"/></filter>'
        shapes = "".join(self.shape(name) for name in LIT[group])
        return [f'<g filter="url(#{key})" opacity="{part:g}">{shapes}</g>' for part in ([strength] if strength <= 1 else [1, round(strength - 1, 2)])]
    def page(self, body):
        text = "\n".join(body); used = "\n".join(text_ for key, text_ in self.defs.items() if f"url(#{key})" in text)
        return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{VIEW}">\n<defs>\n{used}\n</defs>\n{text}\n</svg>\n'
    def halo(self):
        ring = [(r, rgb(c)) for r, c in self.data["halo"]]; full = [a - b for a, b in zip(ring[0][1], self.back)]; size = sum(v * v for v in full)
        stops = [(r / 720, max(0, min(1, sum((c - b) * f for c, b, f in zip(colour, self.back, full)) / size))) for r, colour in ring]
        self.defs["halo"] = (f'<radialGradient id="halo" gradientUnits="userSpaceOnUse" cx="{MOON[0]}" cy="{MOON[1]}" r="720">'
                             + "".join(f'<stop offset="{at:.4f}" stop-color="{hexed(ring[0][1])}" stop-opacity="{a:.3f}"/>' for at, a in stops[:-1]) + f'<stop offset="1" stop-color="{hexed(ring[0][1])}" stop-opacity="0"/></radialGradient>')
        below = self.data["halo_below"]; strips = [1081] + [y for y, _ in below] + [1241.5]; ks = [below[0][1]] + [k for _, k in below] + [0]
        self.defs["fade"] = ('<linearGradient id="fade" gradientUnits="userSpaceOnUse" x1="0" y1="1081" x2="0" y2="1241.5">'
                             + "".join(f'<stop offset="{(y - 1081) / 160.5:.3f}" stop-color="#fff" stop-opacity="{k:g}"/>' for y, k in zip(strips, ks)) + "</linearGradient>")
        self.defs["below"] = '<mask id="below" maskUnits="userSpaceOnUse" x="571" y="1081" width="1440" height="160.5"><rect x="571" y="1081" width="1440" height="160.5" fill="url(#fade)"/></mask>'
        body = ['<rect x="571" y="68.5" width="1440" height="1012.5" fill="url(#halo)"/>', '<rect x="571" y="1081" width="1440" height="160.5" fill="url(#halo)" mask="url(#below)"/>']
        return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{HALO_VIEW}">\n<defs>\n' + "\n".join(self.defs[k] for k in ("halo", "fade", "below")) + "\n</defs>\n" + "\n".join(body) + "\n</svg>\n")
    def monster(self):
        out = []
        for layer in MONSTER:
            out += self.layer(layer, 0.72 if layer in ("lines", "eye") else 0.0)
        return out
    def icon(self):
        """The head, lit, over the moon, on a tile; for 24 pixels and less the same, closer and without what is too fine."""
        folder = ROOT / "marca" / "icones"; folder.mkdir(parents=True, exist_ok=True)
        tile = "M256 8H160C56 8 8 56 8 160V352C8 456 56 504 160 504H352C456 504 504 456 504 352V160C504 56 456 8 352 8Z"
        moon = self.data["fills"]["moon"]; colours = [c for _, c in moon["stops"]] if moon["line"] is None else [c for _, c in (moon["stops"] if moon["line"][1] < moon["line"][3] else moon["stops"][::-1])]
        for small, (scale, x, y, r, cx, cy) in ((False, (.615, 1238, 640, 214, 268, 262)), (True, (.72, 1190, 605, 236, 268, 262))):
            layers = ("neck", "gills", "jaw", "skull") if small else ("neck", "belly", "lines", "gills", "jaw", "skull")
            body = [] if small else self.glow("belly")
            for layer in layers: body += self.layer(layer)
            body += self.glow("eye") + self.layer("eye")
            text = "\n".join(body); used = "\n".join(t for key, t in self.defs.items() if f"url(#{key})" in text)
            sky = "".join(f'<stop offset="{n / max(1, len(colours) - 1):.3g}" stop-color="{c}"/>' for n, c in enumerate(colours))
            (folder / (self.name + ("-pequeno" if small else "") + ".svg")).write_text(f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512">
<defs>
<clipPath id="tile"><path d="{tile}"/></clipPath>
<linearGradient id="sky" x1="0" y1="0" x2="0" y2="1">{sky}</linearGradient>
{used}
</defs>
<g clip-path="url(#tile)">
<rect width="512" height="512" fill="{hexed(self.back)}"/>
<circle cx="{cx}" cy="{cy}" r="{r}" fill="url(#sky)"/>
<g transform="translate(256 262) scale({scale}) translate({-x} {-y})">
{text}
</g>
</g>
</svg>
""", "utf-8", newline="\n")
    def files(self):
        """What the launcher draws at the window's size, and what it takes as a picture."""
        pages = {"moon": self.layer("moon"), "shards": self.layer("shards"), "monster": self.monster(), "lines": self.layer("lines"), "eye": self.layer("eye"),
                 "front": self.layer("rocks") + [s for s in self.layer("water") if ' points="0 1' not in s]}
        lights = {"glow": self.glow("belly") + self.glow("spines"), "lines-glow": self.glow("lines"), "eye-glow": self.glow("eye")}
        return {k: self.page(v) for k, v in pages.items()} | {"wordmark": wordmark(self.name), "vi": wordmark(self.name, only_vi=True)}, {"halo": self.halo()} | {k: self.page(v) for k, v in lights.items()}

    def scene(self):
        """Every layer, lit, back to front, on nothing: the game's start picture."""
        halo = self.halo(); behind = halo[halo.index("</defs>") + 7:halo.rindex("</svg>")]
        body = self.layer("moon") + self.layer("shards") + self.glow("belly") + self.glow("spines")
        for layer in MONSTER: body += (self.glow(layer) if layer in ("lines", "eye") else []) + self.layer(layer)
        body += self.layer("rocks") + [s for s in self.layer("water") if ' points="0 1' not in s]
        text = behind + "\n".join(body); used = "\n".join(t for key, t in self.defs.items() if f"url(#{key})" in text)
        return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{HALO_VIEW}">\n<defs>\n{used}\n</defs>\n{text}\n</svg>\n'

# ---- the name: straight cuts, ascenders slanted like the spines, V and I in the theme's colour
def shift(path, dx):
    out, x_next, cmd = [], True, ""
    for t in path.split():
        if t.isalpha():
            cmd, x_next = t, True; out.append(t); continue
        v = float(t)
        if cmd == "V": out.append(f"{v:g}")
        elif cmd == "H": out.append(f"{v + dx:g}")
        else:
            out.append(f"{v + dx if x_next else v:g}"); x_next = not x_next
    return " ".join(out)
L = "M 0 0 L 94 46 V 346 H 262 L 232 440 H 0 Z"
E = "M 44 120 H 232 L 276 164 V 316 H 92 V 350 L 106 364 H 266 L 240 440 H 44 L 0 396 V 164 Z M 92 204 V 248 H 186 V 208 L 174 196 H 100 Z"
V1, V2 = "M 0 0 H 104 L 196 292 V 476 L 178 476 Z", "M 392 0 H 288 L 196 292 V 476 L 214 476 Z"
I1, I2 = "M 0 46 L 94 0 V 440 H 0 Z", "M 94 0 V 440 H 47 L 94 300 Z"
A = "M 34 120 H 232 L 276 164 V 440 H 44 L 0 396 V 292 L 44 248 H 184 V 208 L 172 196 H 8 Z M 92 332 V 366 H 184 V 320 H 104 Z"
K = "M 0 0 L 94 46 V 236 L 184 120 H 298 L 180 272 L 306 440 H 192 L 118 338 L 94 370 V 440 H 0 Z"
# The V and the I from top to bottom, each facet by its own two colours.
VI = {"red": (("#ec2247", "#ea254a"), ("#c31b37", "#b81c3a"), ("#ee2247", "#ee2247"), ("#b32440", "#ad2b45")),
      "neon": (("#ff2382", "#2ff0f6"), ("#fb2a86", "#2fdcf4"), ("#f92b87", "#16e6f0"), ("#7b93d1", "#16e0ee")),
      "cyan": (("#02eefc", "#06e6f8"), ("#07b1c1", "#0ba9b8"), ("#02ecfc", "#01ecfb"), ("#10b4c0", "#14b0bb")),
      "brazil": (("#ffe23a", "#ffd21a"), ("#d9a90c", "#c99a08"), ("#20d36a", "#16c25d"), ("#0f8f45", "#0d8440"))}
def name_shapes(theme):
    """The name's shapes in drawing order, each its colours from top to bottom and its path; and its width."""
    ink = ("#f4f7fb", "#eceff4"); v, v_dark, i, i_dark = VI[theme]; x, out = 0, []
    for parts, width, gap in (([(L, ink)], 262, 22), ([(E, ink)], 276, 14), ([(V1, v), (V2, v_dark)], 392, 26), ([(I1, i), (I2, i_dark)], 94, 38), ([(A, ink)], 276, 40), ([(K, ink)], 306, 0)):
        out += [(colours, shift(p, x)) for p, colours in parts]; x += width + gap
    return out, x
def wordmark(theme, only_vi=False):
    shapes, width = name_shapes(theme)
    if only_vi: shapes, width = [(c, shift(p, -596)) for c, p in shapes[2:6]], 512
    defs = "".join(f'<linearGradient id="g{n}" gradientUnits="userSpaceOnUse" x1="0" y1="0" x2="0" y2="476"><stop offset="0" stop-color="{a}"/><stop offset="1" stop-color="{b}"/></linearGradient>\n' for n, ((a, b), _) in enumerate(shapes))
    return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width:g} 476">\n<defs>\n{defs}</defs>\n' + "\n".join(f'<path fill="url(#g{n})" d="{path}"/>' for n, (_, path) in enumerate(shapes)) + "\n</svg>\n"

def polygon(fill, points): return f'<polygon fill="{fill}" points="{" ".join(f"{x:g} {y:g}" for x, y in points)}"/>'

def save(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, "utf-8", newline="\n")

def main():
    icons, small, scenes = ROOT / "marca" / "icones", {}, {}
    with tempfile.TemporaryDirectory() as folder:
        for name in DATA["themes"]:
            theme = Theme(name); vectors, lights = theme.files(); theme.icon()
            for file, text in vectors.items(): save(ART / name / f"{file}.svg", text)
            save(Path(folder) / f"{name}.svg", theme.scene()); scenes[Path(folder) / f"{name}.svg"] = ROOT / "marca" / "abertura" / f"{name}.png"
            for file, text in lights.items():
                save(Path(folder) / f"{name}-{file}.svg", text); small[Path(folder) / f"{name}-{file}.svg"] = ART / name / f"{file}.png"
        def draw(width, pairs): subprocess.run(["cargo", "run", "--quiet", "--profile", "quick", "-p", "svg-png", "--", str(width), *(str(p) for pair in pairs.items() for p in pair)], cwd=ROOT, check=True)
        (ROOT / "marca" / "abertura").mkdir(exist_ok=True)
        draw(640, small); draw(1440, scenes)
        draw(512, {icon: icon.with_suffix(".png") for icon in sorted(icons.glob("*.svg"))})

if __name__ == "__main__": main()
