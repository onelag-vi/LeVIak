#!/usr/bin/env python3
"""Packs the places of the Map page out of GTA6Help's open data into apps/leviak/data/places.z.

    python -I scripts/preparar-locais.py PLACES.json CATEGORIES.json

Both files are https://gta6help.com/map/data/'s. Only facts are taken: what a place is, its name, where it is and a short note. The
pictures the data points to belong to the title's makers and are left out, and so are the real addresses that it gives for real-life places. Every source whose places are packed is named in the file,
and the page shows those names. The text's form is written down in apps/leviak/src/map/places.rs.
"""

import collections
import json
import math
import pathlib
import re
import sys
import zlib

OUT = pathlib.Path(__file__).resolve().parent.parent / "apps/leviak/data/places.z"
# What each source asks for, by its id in the data: the name to credit, the terms, the page.
SOURCES = {
    "gtavimap": ("GTAVIMap by jeanropke", "free to reuse, subject to the rights of the game's owners", "https://jeanropke.github.io/GTAVIMap/"),
    "gtadb": ("GTA VI Landmarks Data, map.gtadb.org", "CC BY 4.0", "https://map.gtadb.org"),
    "openmap": ("Open GTA 6 Map by fbritoferreira", "CC BY 4.0", "https://github.com/fbritoferreira/gta6"),
    "gta6help": ("GTA6Help", "CC BY 4.0", "https://gta6help.com/map/data/"),
}
# Placed by a screenshot or by words alone.
ROUGH = {"screenshot_derived", "description_derived"}
# Buildings nobody has a name for say nothing to a player.
LEFT_OUT = "Unnamed building"
# One of them, for what the data calls many.
ONE = {
    "Bus stops": "Bus stop", "ATMs": "ATM", "Electric chargers": "Electric charger", "Basketball hoops": "Basketball hoop",
    "Pool tables": "Pool table", "Arcade machines": "Arcade machine", "Doubloons": "Doubloon", "Book Swaps": "Book swap",
    "Unique Playlists": "Unique playlist", "1010 Murals": "1010 Mural", "Lock": "Canal lock",
}
# What the notes say of how the data was made, which the page's credits and its word on rough places say already.
ASIDE = ("Mapped by GTAVIMap, not checked by GTA6Help in the game", "Approximate position")
SAID = {
    "Our map lists two pins for Right Wing Red. Both refer to the same card in the 36-card set. We have not verified both locations in game":
        "The data has two places for this card; one of them may be wrong",
}
# The world's half side, in metres.
REACH = 16_384


def text(value, most):
    """One line without tabs, and no longer than `most`."""
    line = " ".join(str(value or "").split())
    return line if len(line) <= most else line[: most - 1].rstrip() + "…"


def named(place):
    """A place's name and its note, each by itself: some have the one in the other."""
    name, note = text(place.get("name"), 200), text(place.get("note"), 400)
    name = ONE.get(name, name)
    if re.fullmatch(r'"[^"]*"', name):
        name = name[1:-1]
    for aside in ASIDE:
        note = note.replace(aside, "").strip(" .")
    note = SAID.get(note, note)
    box = re.fullmatch(r"(Yellow box)\s*(?:-\s*)?(?:\((.*)\)|in .*)?\s*(?:#\d+)?", name)
    if box:
        name, hint = box[1], box[2] or ""
        note = ". ".join(part for part in (hint[:1].upper() + hint[1:], note) if part)
    return text(name, 90), note


def number(value):
    return f"{value:.1f}".rstrip("0").rstrip(".")


def pack(places, categories):
    places = places.get("items", places.get("places")) if isinstance(places, dict) else places
    categories = categories["items"] if isinstance(categories, dict) else categories
    mine = collections.defaultdict(list)
    sources = collections.Counter()
    for place in places:
        try:
            x, y = float(place["x"]), float(place["y"])
        except (KeyError, TypeError, ValueError):
            continue
        name, note = named(place)
        if name in ("", LEFT_OUT) or not all(math.isfinite(v) and abs(v) < REACH for v in (x, y)):
            continue
        source = place.get("source")
        if source not in SOURCES:
            raise SystemExit(f"a source without its terms here: {source!r}")
        sources[source] += 1
        district = text((place.get("near") or place.get("area") or "").split(",")[0], 40)
        rough = place.get("verification") in ROUGH or "approximate" in (place.get("note") or "").lower()
        mine[place["category"]].append(["P", number(x), number(y), name, district, note] + ["~"] * rough)
    lines = [["S", *SOURCES[source]] for source, _ in sources.most_common()]
    groups = collections.OrderedDict()
    for category in categories:
        if mine.get(category["slug"]):
            groups.setdefault(category["group"], []).append(category)
    for group, own in groups.items():
        lines.append(["G", group])
        for category in own:
            lines.append(["C", category["slug"], text(category["name"], 60)])
            lines += sorted(mine[category["slug"]], key=lambda line: (line[3], line[1], line[2]))
    left = sorted(set(mine) - {category["slug"] for category in categories})
    if left:
        raise SystemExit(f"categories without a name: {left}")
    return "\n".join("\t".join(line) for line in lines) + "\n", sources


def main():
    places, categories = (json.loads(pathlib.Path(path).read_text(encoding="utf-8")) for path in sys.argv[1:3])
    told, sources = pack(places, categories)
    packed = zlib.compress(told.encode("utf-8"), 9)
    OUT.write_bytes(packed)
    print(f"{sum(sources.values())} places, {dict(sources)}; {len(told)} bytes in {len(packed)}")


if __name__ == "__main__":
    main()
