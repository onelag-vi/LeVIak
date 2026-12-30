"""Writes the project's brand (marca/) into the launcher and the engine: aplicar-marca.py ENGINE_SOURCE

What the player sees of the project's name, icon and colours comes from marca/; everything this writes is generated,
and is the same when run twice.
"""
import json
import re
import struct
import sys
import zlib
from pathlib import Path
from runpy import run_path

ROOT = Path(__file__).resolve().parent.parent
name_shapes = run_path(str(ROOT / "scripts" / "desenhar-cena.py"))["name_shapes"]
SIZES = (16, 20, 24, 32, 48, 64, 128, 256)
# Up to this size the icon is the plainer drawing, <theme>-pequeno.png.
SMALL = 32


# The launcher's colours (InkColours, in palettes.slint) and the game menus' (Palette, in brand_values.rs), by their name
# in marca.json.
INK = {
    "page": "fundo", "raised": "cartao", "selected": "escolhido", "well": "poco", "control": "controle",
    "control-hover": "controle_em_uso", "text": "titulo", "muted": "texto_fraco", "disabled": "texto_apagado",
    "line": "linha", "line-soft": "linha_suave", "accent": "destaque", "accent-end": "destaque_fim",
    "accent-hover": "destaque_em_uso", "on-accent": "sobre_destaque", "second": "segunda", "tick": "visto",
    "link": "destaque_em_texto", "ok": "certo", "warn": "aviso", "warn-text": "aviso_em_texto", "focus": "foco",
    "sea": "mar", "sea-light": "luz_do_mar",
}
MENU = {
    "accent": "destaque", "accent_end": "destaque_fim", "accent_text": "destaque_em_texto", "title": "titulo",
    "ground": "fundo", "card": "cartao", "card_lift": "escolhido", "control": "controle", "control_lift": "controle_em_uso",
    "line": "linha", "line_soft": "linha_suave", "dim": "texto_fraco", "graph": "grafico",
}


def read_png(path):
    """The picture's side and its pixels as RGBA rows: 8 bits a channel, RGB or RGBA, not interlaced."""
    data = path.read_bytes()
    assert data[:8] == b"\x89PNG\r\n\x1a\n", f"{path} is not a PNG"
    at, packed, head = 8, b"", None
    while at < len(data):
        length, kind = struct.unpack(">I4s", data[at:at + 8])
        body = data[at + 8:at + 8 + length]
        if kind == b"IHDR":
            head = struct.unpack(">IIBBBBB", body)
        elif kind == b"IDAT":
            packed += body
        at += 12 + length
    width, height, bits, colour, _, _, interlaced = head
    assert width == height and bits == 8 and colour in (2, 6) and not interlaced, f"{path}: a square 8-bit RGB or RGBA PNG"
    step = 4 if colour == 6 else 3
    raw, stride, last, rows, at = zlib.decompress(packed), width * step, bytearray(width * step), [], 0
    for _ in range(height):
        kind, line = raw[at], bytearray(raw[at + 1:at + 1 + stride])
        at += 1 + stride
        for i in range(stride):
            left = line[i - step] if i >= step else 0
            up = last[i]
            corner = last[i - step] if i >= step else 0
            if kind == 1:
                line[i] = (line[i] + left) & 255
            elif kind == 2:
                line[i] = (line[i] + up) & 255
            elif kind == 3:
                line[i] = (line[i] + (left + up) // 2) & 255
            elif kind == 4:
                guess = left + up - corner
                away = (abs(guess - left), abs(guess - up), abs(guess - corner))
                near = left if away[0] <= away[1] and away[0] <= away[2] else up if away[1] <= away[2] else corner
                line[i] = (line[i] + near) & 255
        last = line
        rows.append(bytes(line) if step == 4 else b"".join(line[i:i + 3] + b"\xff" for i in range(0, stride, 3)))
    return width, rows


def scaled(side, rows, wanted):
    """The picture at `wanted` a side: each pixel the mean of those it covers, colour weighed by opacity."""
    out = bytearray()
    for y in range(wanted):
        top, bottom = y * side / wanted, (y + 1) * side / wanted
        for x in range(wanted):
            left, right = x * side / wanted, (x + 1) * side / wanted
            total, sums = 0.0, [0.0] * 4
            for sy in range(int(top), min(side, -int(-bottom // 1))):
                high = min(bottom, sy + 1) - max(top, sy)
                row = rows[sy]
                for sx in range(int(left), min(side, -int(-right // 1))):
                    area = high * (min(right, sx + 1) - max(left, sx))
                    red, green, blue, alpha = row[sx * 4:sx * 4 + 4]
                    total += area
                    sums[0] += red * alpha * area
                    sums[1] += green * alpha * area
                    sums[2] += blue * alpha * area
                    sums[3] += alpha * area
            alpha = sums[3]
            out += bytes(round(channel / alpha) if alpha else 0 for channel in sums[:3]) + bytes([round(alpha / total)])
    return bytes(out)


def png(side, pixels):
    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

    lines = b"".join(b"\0" + pixels[y * side * 4:(y + 1) * side * 4] for y in range(side))
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", side, side, 8, 6, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(lines, 9)) + chunk(b"IEND", b"")


def ico(pictures):
    head, bodies = struct.pack("<HHH", 0, 1, len(pictures)), b""
    at = 6 + 16 * len(pictures)
    for side, body in pictures:
        head += struct.pack("<BBBBHHII", side % 256, side % 256, 0, 0, 1, 32, len(body), at + len(bodies))
        bodies += body
    return head + bodies


def write(path, data):
    """Only what changed is written, so nothing is built again for the same brand."""
    if isinstance(data, str):
        data = data.encode()
    if not path.exists() or path.read_bytes() != data:
        path.write_bytes(data)
        print("wrote", path)


def rust(text):
    return json.dumps(text, ensure_ascii=False)


def colour(text):
    assert re.fullmatch(r"#[0-9a-fA-F]{6}", text), text
    return ", ".join(str(int(text[at:at + 2], 16)) for at in (1, 3, 5))


def palettes(themes):
    """The launcher's palettes, one a theme."""
    fields = "".join(f"    {name}: color,\n" for name in INK)
    values = "".join(f"    out property <InkColours> {theme}: {{ " + ", ".join(f"{name}: {colours[key]}" for name, key in INK.items()) + " };\n" for theme, colours in themes.items() if all(colour(colours[key]) for key in INK.values()))
    return f"""// The colours of the themes, from marca/marca.json: written by scripts/aplicar-marca.py.
// `accent-end` ends the main button's gradient and `second` the chosen tab's line; `tick` is the mark of what is met;
// `sea` and `sea-light` are the water beside the scene, and the moon's light on it.
export struct InkColours {{
{fields}}}

export global Palettes {{
{values}}}
"""


def main():
    engine = Path(sys.argv[1]).resolve()
    brand = json.loads((ROOT / "marca" / "marca.json").read_text(encoding="utf-8"))
    themes, first = brand["temas"], brand["tema_padrao"]
    ui = ROOT / "crates" / "leviak-gui"
    drawn = {}
    for theme in themes:
        large, small = (read_png(ROOT / "marca" / "icones" / f"{theme}{end}.png") for end in ("", "-pequeno"))
        pixels = {wanted: scaled(*(small if wanted <= SMALL else large), wanted) for wanted in (SIZES if theme == first else (128, 256))}
        drawn[theme] = pixels
        write(ui / "assets" / "brand" / theme / "icon-256.png", png(256, pixels[256]))
    pixels = drawn[first]
    pictures = {wanted: png(wanted, pixels[wanted]) for wanted in SIZES}
    write(ui / "assets" / "icon-256.png", pictures[256])
    write(ui / "assets" / "icon-512.png", (ROOT / "marca" / "icones" / f"{first}.png").read_bytes())
    write(ui / "assets" / "icon.ico", ico(list(pictures.items())))
    write(ui / "assets" / "title-256.png", pictures[256])
    write(ui / "assets" / "title-512.png", (ROOT / "marca" / "icones" / f"{first}.png").read_bytes())
    write(ui / "ui" / "palettes.slint", palettes(themes))
    write(ui / "src" / "brand.rs", f"""//! The project's name, from marca/marca.json: written by scripts/aplicar-marca.py.

/// The name the player sees. The texts are written with [`WRITTEN`], which this takes the place of.
pub const NAME: &str = {rust(brand["nome"])};
/// The name the source's own texts use.
pub const WRITTEN: &str = "LeVIak";
/// The engine this project's is made from.
pub const ENGINE: &str = {rust(brand["motor_base"])};
/// This project's own version, of the launcher and its engine together.
pub const VERSION: &str = {rust(brand["versao"])};
/// The page its releases come from; empty where there is none, and then nothing is asked.
pub const HOME: &str = {rust(brand["repositorio"])};
/// The page that stands in for it, with the same releases; empty where there is none.
pub const BACKUP: &str = {rust(brand["reserva"])};
/// Where the players meet; empty where there is no such place.
pub const COMMUNITY: &str = {rust(brand["comunidade"])};
/// The Ed25519 key each release is signed with (base64): one without that signature is not installed.
pub const RELEASE_KEY: &str = {rust(brand["chave_das_versoes"])};
""")

    game = engine / "native" / "crates" / "leviak-pc"
    fields = "".join(f"    pub {name}: [u8; 3],\n" for name in MENU)
    menus = ""
    for theme, colours in themes.items():
        shapes, width = name_shapes(theme)
        write(game / "assets" / f"brand-128-{theme}.rgba", drawn[theme][128])
        write(game / "assets" / f"start-{theme}.png", (ROOT / "marca" / "abertura" / f"{theme}.png").read_bytes())
        menus += (f"    Palette {{\n        name: {rust(theme)},\n" + "".join(f"        {name}: [{colour(colours[key])}],\n" for name, key in MENU.items())
                  + f"        logo: include_bytes!(\"../assets/brand-128-{theme}.rgba\"),\n        start: include_bytes!(\"../assets/start-{theme}.png\"),\n        wordmark: &[\n"
                  + "".join(f"            ([{colour(top)}], [{colour(bottom)}], {rust(path)}),\n" for (top, bottom), path in shapes) + "        ],\n    },\n")
    order = list(themes)
    write(game / "assets" / "brand.ico", ico(list(pictures.items())))
    write(engine / "apps" / "leviak" / "leviak.ico", ico(list(pictures.items())))
    write(game / "src" / "brand_values.rs", f"""// The project's name and colours: written by the launcher's scripts/aplicar-marca.py from its marca/marca.json.

/// The title of the game's window.
pub const WINDOW_TITLE: &str = {rust(brand["janela_do_jogo"])};
/// The product name shown to the player (overlay headers, message boxes).
pub const PRODUCT_NAME: &str = {rust(brand["nome"])};
/// One theme of the menus, the launcher's own: what each colour is for is said in `panels/leviak/theme.rs`.
pub struct Palette {{
    pub name: &'static str,
{fields}    /// The icon, 128 x 128 RGBA.
    pub logo: &'static [u8],
    /// The scene the game shows while it starts, a PNG on nothing.
    pub start: &'static [u8],
    /// The drawn name's shapes in drawing order: the colours at its top and bottom, and SVG path data.
    pub wordmark: &'static [([u8; 3], [u8; 3], &'static str)],
}}
/// The drawn name's corner and size.
pub const WORDMARK_VIEW: [f32; 4] = [0.0, 0.0, {width:.1f}, 476.0];
/// The theme used when none is asked for.
pub const FIRST_THEME: usize = {order.index(first)};
pub const PALETTES: &[Palette] = &[
{menus}];
""")
    presence = game / "src" / "system" / "discord_presence.ps1"
    text = presence.read_bytes().decode("utf-8")
    text = re.sub(r"(\[string\]\$ApplicationId = ')\d+(')", rf"\g<1>{int(brand['discord_id'])}\g<2>", text)
    for name, value in (("ProductName", brand["nome"]), ("ImageKey", brand["discord_imagem"])):
        quoted = value.replace("'", "''")
        text, found = re.subn(rf"(\[string\]\${name} = ').*(',?\r?\n)", lambda at: at[1] + quoted + at[2], text)
        assert found == 1, name
    write(presence, text)


main()
