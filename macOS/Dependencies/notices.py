"""Bundle upstream license texts from the exact locked public dependencies."""
import json
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[2]


def cargo(*args):
    return subprocess.check_output(["cargo", *args], cwd=ROOT, text=True)


def inventory():
    tree = cargo("tree", "--locked", "--no-default-features", "--edges", "normal",
                 "--prefix", "none", "--format", "{p}", "--target", "aarch64-apple-darwin")
    used = {tuple(line.split()[:2]) for line in tree.splitlines() if line.strip()}
    packages = json.loads(cargo("metadata", "--locked", "--no-default-features", "--format-version",
                                "1", "--filter-platform", "aarch64-apple-darwin"))["packages"]
    entries = {}
    texts = {}
    for package in packages:
        name, version = package["name"], package["version"]
        key = name, "v" + version
        folder = Path(package["manifest_path"]).parent
        if key in used:
            used.remove(key)
            if folder == ROOT:
                continue
            title = f"{name} {version}"
            entries[title] = package["license"] or package["license_file"]
            licenses = sorted(p for p in folder.iterdir() if p.is_file() and
                              p.name.lower().startswith(("license", "licence", "copying", "unlicense", "notice")))
            if not licenses:
                raise SystemExit(f"Review missing license for {title}")
            for path in licenses:
                text = path.read_text(encoding="utf-8-sig").strip()
                if text:
                    texts.setdefault(text, []).append(title + " / " + path.name)
        if name in ("sdl3-src", "sdl3-ttf-src", "zstd-sys"):
            yield name, folder
    if used or not entries:
        raise SystemExit("Public dependency inventory differs from Cargo metadata")
    lines = ["Rust dependencies of the public Apple silicon build", ""]
    lines += [f"{title}    {license}" for title, license in sorted(entries.items())]
    for text, packages in sorted(texts.items(), key=lambda row: row[1]):
        lines.extend(["", "-" * 72, *packages, "", text])
    yield "Rust", ("\n".join(lines) + "\n").encode()


def files():
    sources = dict(inventory())
    ttf = sources["sdl3-ttf-src"] / "SDL_ttf"
    licenses = {
        "RobotoMono-OFL.txt": ROOT / "data/ui/RobotoMono-OFL.txt",
        "ParaLLEl-RDP.txt": ROOT / "parallel-rdp/parallel-rdp-standalone/LICENSE",
        "sse2neon.txt": ROOT / "src/compat/sse2neon/LICENSE",
        "SDL.txt": sources["sdl3-src"] / "SDL/LICENSE.txt",
        "SDL_ttf.txt": ttf / "LICENSE.txt",
        "FreeType.txt": ttf / "external/freetype/docs/FTL.TXT",
        "zstd.txt": sources["zstd-sys"] / "zstd/LICENSE",
    }
    result = {name: path.read_bytes() for name, path in licenses.items()}
    result["Rust.txt"] = sources["Rust"]
    return result


def apply(folder, *, check):
    for name, data in files().items():
        path = folder / name
        if check:
            if not data or not path.is_file() or path.read_bytes() != data:
                raise SystemExit(f"Missing or stale third-party notice {name}")
        else:
            path.write_bytes(data)
