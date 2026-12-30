"""Makes the files of a release: the package with the launcher and the engine, and its signed sheet.

    python launcher/scripts/empacotar.py FOLDER KEY [DESTINATION]

It runs in the published tree (scripts/preparar-publicacao.py writes it), whose texts and credits go in the package. FOLDER is one scripts/montar-windows.ps1 put together, KEY the private key of marca.json's `chave_das_versoes` (made with
`openssl genpkey -algorithm ed25519`; it stays out of every repository). DESTINATION, `LeVIak-versoes` beside the project if not
named, gets `LeVIak-v0.1-windows.zip` and `LeVIak-v0.1.txt`: both go, as they are, to the release `v0.1` of the project's page. The
launcher installs a release only with that sheet (apps/leviak/src/engine/updates.rs).
"""
import argparse
import base64
import hashlib
import json
import os
import re
import subprocess
import tempfile
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent.parent
TOP = HERE.parent
TEXTS = ("LICENSE", "NOTICE.md", "NOVIDADES.md", "LEIA-ME.md")
# The credits a package has no other place for: what they are called there, and where the tree has them.
CREDITS = {
    "licenses/launcher-NOTICE.md": "launcher/NOTICE.md",
    "licenses/launcher-THIRD-PARTY.md": "launcher/THIRD-PARTY.md",
    "licenses/engine-NOTICE.md": "engine/NOTICE.md",
    "licenses/engine-CREDITS.md": "engine/CREDITS.md",
}
# What a package may hold: nothing of the player's, nothing of the game's, nothing made on this PC.
MAY = re.compile(
    r"^(LeVIak\.exe|LICENSE|NOTICE\.md|NOVIDADES\.md|LEIA-ME\.md|licenses/[\w-]+\.md|engine/(LICENSE|NOTICE\.md|THIRD_PARTY_NOTICES\.txt|build-info\.json|SDL3\.dll"
    r"|[\w-]+\.exe|D3D12/D3D12Core\.dll|fsr/amd_fidelityfx_\w+\.dll|scripts/[\w.-]+\.(ps1|ini|json)|licenses/[\w.-]+))$"
)


def main():
    args = argparse.ArgumentParser()
    args.add_argument("folder", type=Path)
    args.add_argument("key", type=Path)
    args.add_argument("destination", type=Path, nargs="?", default=HERE.parent / "LeVIak-versoes")
    args = args.parse_args()
    brand = json.loads((HERE / "marca" / "marca.json").read_text("utf-8"))
    name, version = brand["nome"], re.sub(r"^(\d+\.\d+)\.0$", r"\1", brand["versao"])
    public = subprocess.run(["openssl", "pkey", "-in", args.key, "-pubout", "-outform", "DER"], capture_output=True, check=True).stdout[-32:]
    if base64.b64encode(public).decode() != brand["chave_das_versoes"]:
        raise SystemExit("this is not the key the launchers know (marca.json, chave_das_versoes)")

    files = {text: TOP / text for text in TEXTS} | {inside: TOP / file for inside, file in CREDITS.items()}
    files[f"{name}.exe"] = args.folder / f"{name}.exe"
    for file in sorted((args.folder / "engine").rglob("*")):
        inside = file.relative_to(args.folder).as_posix()
        if file.is_file() and not inside.startswith("engine/native/"):
            files[inside] = file
    # The notice points to where the package has each text, and to the source this package was made from.
    notice = files["NOTICE.md"].read_text("utf-8").replace("engine/deluxe/NOTICE.md", "engine-own-notice")
    for inside, file in CREDITS.items():
        notice = notice.replace(file, inside)
    notice = notice.replace("engine-own-notice", "engine/NOTICE.md").rstrip("\n")
    tree = "tree" if brand["repositorio"].startswith("https://github.com/") else "src/tag"
    notice += f"\n\nThe source of this package: <{brand['repositorio']}/{tree}/v{version}>, and the same at <{brand['reserva']}/src/tag/v{version}>.\n"
    refused = [inside for inside in files if not MAY.match(inside)]
    if refused:
        raise SystemExit(f"not for a package: {', '.join(refused)}")
    me = os.environ.get("USERNAME", "").encode().lower()
    named = [inside for inside, file in files.items() if me and me in file.read_bytes().lower()]
    if named:
        raise SystemExit(f"names the Windows user: {', '.join(named)}")

    args.destination.mkdir(parents=True, exist_ok=True)
    package = args.destination / f"{name}-v{version}-windows.zip"
    with zipfile.ZipFile(package, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as out:
        for inside in sorted(files):
            entry = zipfile.ZipInfo(inside, (2026, 1, 1, 0, 0, 0))  # the same files make the same package
            entry.compress_type, entry.external_attr = zipfile.ZIP_DEFLATED, 0o644 << 16
            out.writestr(entry, notice.encode() if inside == "NOTICE.md" else files[inside].read_bytes(), compresslevel=9)
    digest = hashlib.sha256(package.read_bytes()).hexdigest()
    signed = f"{name}\nversion {version}\nfile {package.name}\nsize {package.stat().st_size}\nsha256 {digest}\n"
    with tempfile.TemporaryDirectory() as folder:
        text = Path(folder) / "text"
        text.write_bytes(signed.encode())
        signature = subprocess.run(["openssl", "pkeyutl", "-sign", "-rawin", "-inkey", args.key, "-in", text], capture_output=True, check=True).stdout
    sheet = args.destination / f"{name}-v{version}.txt"
    sheet.write_bytes(f"{signed}signature {base64.b64encode(signature).decode()}\n".encode())
    print(f"{package}  {package.stat().st_size / 1e6:.0f} MB, {len(files)} files\n{sheet}")


main()
