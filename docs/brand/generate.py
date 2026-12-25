"""Build the GitHub README diagrams with Python 3, using only repository assets."""

from base64 import b64encode
from html import escape
from pathlib import Path
from xml.etree import ElementTree

OUT = Path(__file__).resolve().parent
ROOT = OUT.parents[1]
WHITE, SOFT = "#f4fcff", "#c1d5e4"
MINT, BLUE, GOLD = "#63efda", "#91c6ff", "#ffc36c"
FONT = "-apple-system, BlinkMacSystemFont, 'Segoe UI', Helvetica, Arial, sans-serif"
ROUND = "ui-rounded, 'SF Pro Rounded', " + FONT


def text(x, y, value, size=16, color=WHITE, weight=500, anchor="start"):
    font = ROUND if weight >= 650 else FONT
    return (f'<text x="{x}" y="{y}" font-family="{font}" font-size="{size}" '
            f'font-weight="{weight}" fill="{color}" text-anchor="{anchor}">{escape(value)}</text>')


def box(x, y, w, h, r, fill, attrs=""):
    return f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{r}" fill="{fill}" {attrs}/>'


def write(name, w, h, title, description, parts, radius=24):
    markup = "\n".join([
        f'<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" '
        f'width="{w}" height="{h}" viewBox="0 0 {w} {h}" role="img" aria-labelledby="title desc">',
        f'<title id="title">{escape(title)}</title><desc id="desc">{escape(description)}</desc>',
        '<defs><linearGradient id="navy" x2=".82" y2="1"><stop stop-color="#102e40"/>'
        '<stop offset="1" stop-color="#071422"/></linearGradient>',
        f'<clipPath id="edge">{box(0, 0, w, h, radius, "white")}</clipPath></defs>',
        '<g clip-path="url(#edge)">', box(0, 0, w, h, radius, "url(#navy)"), *parts,
        box(.5, .5, w-1, h-1, radius-.5, "none", 'stroke="#a2e4ee" stroke-opacity=".16"'),
        '</g></svg>', '',
    ])
    ElementTree.fromstring(markup)
    (OUT / f"{name}.svg").write_text(markup, encoding="utf-8")


def hero(narrow):
    w, h = (400, 514) if narrow else (880, 394)
    x, y = (200, 306) if narrow else (672, 193)
    # Keep the real artwork inline. An SVG loaded as an image cannot fetch sibling files.
    icon = b64encode((ROOT / "data/icon/cartello_256x256.png").read_bytes()).decode("ascii")
    pad = (ROOT / "macOS/App/Controller.svg").read_text().split(">", 1)[1].rsplit("</svg>", 1)[0]
    radius = 255 if narrow else 400
    art = [
        f'<defs><radialGradient id="light" gradientUnits="userSpaceOnUse" cx="{x}" cy="{y}" r="{radius}">'
        '<stop stop-color="#00bcb3"/><stop offset=".48" stop-color="#006271"/>'
        '<stop offset="1" stop-color="#061629" stop-opacity="0"/></radialGradient>'
        '<filter id="depth" x="-40%" y="-40%" width="180%" height="180%">'
        '<feDropShadow dx="0" dy="30" stdDeviation="30" flood-color="#020c18" flood-opacity=".6"/>'
        '</filter></defs>',
        box(0, 0, w, h, 0, "url(#light)"),
        f'<g transform="translate({x} {y}) rotate(45)">',
    ]
    for i in range(12):
        side = (70 if narrow else 108) + i * (16 if narrow else 20)
        art.append(box(-side, -side, side*2, side*2, round(side*.59), "none",
                       f'stroke="#5df7ed" stroke-opacity="{.26-i*.02:.2f}"'))
    art.append('</g>')
    for i, color in enumerate(["#109fa7", MINT, GOLD]):
        if narrow:
            art.append(box(370+i*12, -72, 8, 144, 0, color, 'transform="rotate(32 400 0)"'))
        else:
            art.append(box(w-80+i*19, h-100, 12, 240, 0, color,
                           f'transform="rotate(32 {w-55} {h})"'))
    scale = .247 if narrow else .345
    art.append(f'<g transform="translate({x} {y}) rotate(11) scale({scale}) translate(-480 -478)" '
               f'filter="url(#depth)">{pad}</g>')
    left, top, size = (86, 28, 52) if narrow else (48, 44, 72)
    art.extend([
        f'<image x="{left}" y="{top}" width="{size}" height="{size}" xlink:href="data:image/png;base64,{icon}"/>',
        text(left+size+14, top+size-10, "Cartello", 43 if narrow else 60, WHITE, 800),
    ])
    for i, line in enumerate(["Your Nintendo 64 games,", "right on your Mac."]):
        art.append(text(200 if narrow else 48, (122+i*33) if narrow else (185+i*43),
                        line, 26 if narrow else 35, WHITE if not i else MINT, 700,
                        "middle" if narrow else "start"))
    if not narrow:
        art.extend([text(48, 267, "Browse your collection, connect a controller and", 17, SOFT),
                    text(48, 291, "pick up exactly where you saved.", 17, SOFT)])
    start, top = (24, 448) if narrow else (48, 323)
    for label, width, color in [("Apple silicon", 128, MINT), ("macOS 27+", 116, BLUE), ("1–4 players", 117, GOLD)]:
        if narrow:
            width -= 10
        art.extend([
            box(start, top, width, 35, 17.5, color, f'fill-opacity=".10" stroke="{color}" stroke-opacity=".42"'),
            f'<circle cx="{start+15}" cy="{top+17.5}" r="4" fill="{color}"/>',
            text(start+width/2+9, top+22.5, label, 13 if narrow else 14, color, 600, "middle"),
        ])
        start += width+10
    write("hero-narrow" if narrow else "hero", w, h, "Cartello",
          "Play Nintendo 64 games on Apple silicon with macOS 27 or later. One to four players.", art)


def download():
    ink = "#062333"
    write("download-mac", 246, 58, "Download Cartello for Mac", "Apple silicon, macOS 27 or later", [
        box(.5, .5, 245, 57, 29, MINT, 'stroke="#147b7c"'),
        f'<path d="M35 17v17m-7-7 7 7 7-7M24 35v5h22v-5" stroke="{ink}" stroke-width="2.4" '
        'stroke-linejoin="round" stroke-linecap="round" fill="none"/>',
        text(62, 26, "Download for Mac", 17, ink, 700),
        text(62, 44, "Apple silicon · macOS 27+", 13, "#154b55", 600),
    ], radius=29)


# Paths share a 24 point coordinate system and a common stroke weight.
ICONS = {
    "save": "M4 3h12l5 5v12a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1ZM8 3v6h8V3M7 21v-7h10v7",
    "rewind": "M11 5 2 12l9 7ZM21 5l-9 7 9 7Z",
    "cheats": "M13.5 2 4 14h6.5L10 22l10-13h-7Z",
    "rdp": "M12 2 2.5 7.5v9L12 22l9.5-5.5v-9ZM2.5 7.5 12 13l9.5-5.5M12 13v9",
    "vulkan": "M3 7h17l-4-4M21 17H4l4 4M8 12h8",
    "driver": "M2 7l10-5 10 5-10 5ZM2 12l10 5 10-5M2 17l10 5 10-5",
    "gpu": "M5 5h14v14H5ZM9 9h6v6H9ZM9 2v3m6-3v3M9 19v3m6-3v3M2 9h3m-3 6h3M19 9h3m-3 6h3",
}


def symbol(x, y, key, color, size):
    return (box(x, y, size, size, size*.29, color,
                f'fill-opacity=".10" stroke="{color}" stroke-opacity=".4"') +
            f'<path transform="translate({x+size/5} {y+size/5}) scale({size/40})" '
            f'd="{ICONS[key]}" stroke="{color}" fill="none" stroke-width="1.8" '
            'stroke-linejoin="round" stroke-linecap="round"/>')


def features(narrow):
    items = [
        ("save", MINT, "Save states", "Keep a checkpoint before", "a tricky jump or a boss.", "10 slots per game"),
        ("rewind", BLUE, "Rewind", "Missed the turn? Go back", "and try it again.", "Enable before launch"),
        ("cheats", GOLD, "Offline cheats", "Search the built-in catalog", "or add GameShark codes.", "679 cartridge versions"),
    ]
    art = []
    for i, (key, color, title, line1, line2, note) in enumerate(items):
        x, y = (16, 16+i*148) if narrow else (24+i*282, 24)
        w, h = (368, 136) if narrow else (268, 220)
        left = x + (84 if narrow else 22)
        top = y + (34 if narrow else 102)
        art.extend([
            box(x, y, w, h, 18, "#102637", f'stroke="{color}" stroke-opacity=".36"'),
            box(x+24, y, w-48, 3, 1.5, color),
            symbol(x+20, y+21, key, color, 46),
            text(left, top, title, 22, WHITE, 700),
            text(left, top+29, line1, 16, SOFT),
            text(left, top+51, line2, 16, SOFT),
            text(left, y+h-20, note, 15, color, 600),
        ])
    write("play-narrow" if narrow else "play", 400 if narrow else 880, 464 if narrow else 268,
          "Playing in Cartello", " ".join(f"{v[2]}. {v[3]} {v[4]} {v[5]}." for v in items), art)


def pipeline(narrow):
    stages = [
        ("rdp", MINT, "ParaLLEl-RDP", "Emulates the N64", "rasterizer"),
        ("vulkan", BLUE, "Vulkan", "Carries graphics", "commands"),
        ("driver", GOLD, "KosmicKrisp", "Translates Vulkan", "to Metal 4"),
        ("gpu", MINT, "Metal 4", "Renders the frame", "on the Apple GPU"),
    ]
    art = []
    for i, (key, color, title, line1, line2) in enumerate(stages):
        x, y = (30, 24+i*98) if narrow else (94+i*214, 30)
        if i:
            path = "M29-35v26m-6-6 6 6 6-6" if narrow else "M-136 29h116l-7-7m7 7-7 7"
            art.append(f'<path transform="translate({x} {y})" d="{path}" stroke="#729aae" '
                       'stroke-width="2" stroke-linecap="round" stroke-linejoin="round" fill="none"/>')
        art.append(symbol(x, y, key, color, 58))
        if narrow:
            art.extend([text(111, y+16, title, 21, color, 700),
                        text(111, y+40, line1, 16, SOFT), text(111, y+60, line2, 16, SOFT)])
        else:
            art.extend([text(x+29, 125, title, 22, color, 700, "middle"),
                        text(x+29, 154, line1, 16, SOFT, 500, "middle"),
                        text(x+29, 176, line2, 16, SOFT, 500, "middle")])
    write("graphics-narrow" if narrow else "graphics", 400 if narrow else 880,
          406 if narrow else 206, "How Cartello renders a frame",
          "ParaLLEl-RDP sends Vulkan commands to Mesa’s KosmicKrisp driver, which uses Metal 4 on the Apple GPU.", art)


def replays():
    # Only plot the two KosmicKrisp runs from the published matched replay table.
    report = (ROOT / "macOS/KosmicKrisp-Retest.md").read_text()
    section = report.split("## Throughput and physical footprint", 1)[1]
    table = section[section.index("| Game |"):].split("\n\n", 1)[0]
    headers, _, *rows = table.splitlines()

    def cells(line):
        return [value.strip() for value in line.strip("|").split("|")]

    for row in rows:
        values = dict(zip(cells(headers), cells(row), strict=True))
        game = values["Game"].replace("Indiana Jones and the Infernal Machine", "Indiana Jones")
        yield game, float(values["Stock MiB"]), float(values["Integrated MiB"])


def memory(narrow):
    w, h = (400, 518) if narrow else (880, 406)
    x = 24 if narrow else 34
    art = [
        text(x, 44 if narrow else 49, "Player memory by game", 25 if narrow else 28, WHITE, 700),
        text(x, 71 if narrow else 78, "Median footprint in MiB · Lower is better", 15, SOFT),
    ]
    for i, (label, color) in enumerate([("Stock", BLUE), ("Optimized", MINT)]):
        lx = x+i*112 if narrow else 603+i*104
        ly = 100 if narrow else 49
        art.extend([box(lx, ly-11, 22, 10, 5, color), text(lx+31, ly, label, 15, color, 600)])
    data = list(replays())
    if len(data) != 4 or any(max(a, b) > 1000 for _, a, b in data):
        raise ValueError("Review chart layout for the changed replay table")
    left, scale = (24, .29) if narrow else (287, .40)
    for i, (name, stock, optimized) in enumerate(data):
        y = 150+i*96 if narrow else 137+i*72
        art.extend([
            text(x, y, name, 16 if narrow else 17, WHITE, 650),
            text(w-x, y, f"{optimized-stock:+.1f} MiB".replace("-", "−"), 15 if narrow else 17, GOLD, 650, "end"),
        ])
        for j, (value, color) in enumerate([(stock, BLUE), (optimized, MINT)]):
            top = y+(15 if narrow else -22)+j*22
            length = round(value*scale, 2)
            art.extend([box(left, top, length, 12, 5, color),
                        text(left+length+10, top+11, f"{value:.1f}", 15, color, 600)])
        if i+1 < len(data):
            art.append(box(x, y+(69 if narrow else 31), w-x*2, 1, 0, "#234354"))
    write("memory-narrow" if narrow else "memory", w, h, "KosmicKrisp memory comparison",
          "Median player memory in MiB, stock to optimized. " +
          " ".join(f"{g} {a} to {b}." for g, a, b in data), art)


if __name__ == "__main__":
    download()
    for mobile in (False, True):
        hero(mobile)
        features(mobile)
        pipeline(mobile)
        memory(mobile)
