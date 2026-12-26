"""Original synthetic RDP formats, combiner mux and video register exercises."""

import struct
import raster_targets as targets

# RDP format and size, as one five-bit register field.
FORMATS = {
    "i4": 16,
    "i8": 17,
    "ia4": 12,
    "ia8": 13,
    "ia16": 14,
    "ci4": 8,
    "ci-ia": 9,
    "rgba32": 3,
    "yuv": 6,
    "block": 2,
    "mirror": 2,
}
CYCLES = ("cycle-tint", "cycle-alpha", "cycle-shade", "cycle-negative", "cycle-tiles")
VIDEO = {
    "divot": 0x12,
    "dedither": 0x10002,
    "vi-chain": 0x1001A,
    "noise": 0x207,
    "gamma-noise": 0x20F,
    "aa32": 0x13,
    "aa-mode1": 0x103,
    "gamma": 0x20B,
    "nearest": 0x303,
    "pal": 0x203,
    "interlace": 0x243,
}
CASES = (*FORMATS, *CYCLES, *VIDEO)
HALF = (*targets.PACKED, "hidden", "divot", "dedither", "vi-chain")
DISPLAYS = (*targets.PACKED, "resample", "hidden", "origin", "field-scale", *VIDEO)
FIELDS = range(90)


def store_bytes(page, data):
    program = [0x3C090000 | page]
    for i, (word,) in enumerate(struct.iter_unpack(">I", data)):
        program += [0x3C0A0000 | word >> 16, 0x354A0000 | (word & 65535), 0xAD2A0000 | i * 4]
    return program


def mux(first, second):
    """Pack independent A,B,C,D color and alpha selectors for both cycles."""
    a, b, c, d, e, f, g, h = first
    i, j, k, l, m, n, o, p = second
    return [
        0xFC000000 | a << 20 | c << 15 | e << 12 | g << 9 | i << 5 | k,
        b << 28 | j << 24 | m << 21 | o << 18 | d << 15 | f << 12 | h << 9 | l << 6 | n << 3 | p,
    ]


def scene(name, clear, edges, rgba, stw):
    from smoke import video_test
    from raster_guests import PIPE, SYNC, TEXEL, SHADE

    if name in VIDEO:
        edges[0] |= 4 << 24
        if name in HALF:
            clear = clear.copy()
            clear[0] = clear[-2] = 0xFF10013F
            clear[7] = 0x19371937
        low = 8 if name in HALF or name in ("aa32", "aa-mode1") else 0x200
        draw = [0xEF000000, low] + SHADE + edges + rgba
        return video_test(
            clipped32=True,
            commands=clear + draw + PIPE + SYNC,
            enable_last=True,
            vi_control=VIDEO[name],
            pal=name == "pal",
            interlace=name == "interlace",
        )
    fmt = FORMATS.get(name, 13 if name == "cycle-alpha" else 2)
    indexed = fmt in (8, 9)
    # The RDP loads packed nibbles through a byte-wide load descriptor.
    narrow = fmt & 3 == 0
    width = 16 if narrow else 8
    src = fmt + int(narrow)
    words = 32 if fmt == 2 else 64 if fmt == 3 else 32 if fmt in (6, 14) else 16
    line = 2 if fmt in (2, 3, 14) else 1
    data = bytes((17 + 37 * j + 19 * (j // 8)) & 255 for j in range(words * 4))
    if fmt == 9:
        data = bytes(b & 31 for b in data)
    if fmt == 6:
        data = bytes(96 + ((i * 7) % 65) if i % 2 == 0 else 72 + (i * 5) % 112 for i in range(128))
    setup = store_bytes(0xA018, data)
    load = []
    if indexed:
        setup += store_bytes(0xA019, bytes((j * 13 + 7) & 255 for j in range(64)))
        load += [
            0xFD100000,
            0x190000,
            0xF5000100,
            0x07000000,
            0xE6000000,
            0,
            0xF0000000,
            0x07000000 | 31 << 14,
        ] + PIPE
    block = name == "block"
    base = 0 if fmt in (3, 6) else 5
    load += [
        0xFD000000 | src << 19 | (0 if block else 7),
        0x180000,
        0xF5000000 | src << 19 | (0 if block else line << 9) | base,
        0x07000000,
        0xE6000000,
        0,
    ]
    load += (
        [0xF3000000, 0x07000000 | 63 << 12 | 1024]
        if block
        else [0xF4000000, 0x07000000 | 7 << 14 | 7 << 2]
    ) + PIPE
    mode = 0xEF000C00 | (0x8000 if indexed else 0) | (0x4000 if name == "ci-ia" else 0)
    address = 0x80200 | (0x100000 if fmt == 8 else 0)
    if name == "mirror":
        address = 0x4C130
    tile = [0xF5000000 | fmt << 19 | line << 9 | base, address, 0xF2000000, (width - 1) << 14 | 7 << 2]
    constants = []
    combine = TEXEL
    if fmt == 6:
        mode = 0xEF000000
        k = (175, -43, -89, 222, 114, 42)
        conversion = sum((v & 511) << (9 * (5 - i)) for i, v in enumerate(k))
        constants = [0xEC000000 | conversion >> 32, conversion & 0xFFFFFFFF]
    if name in CYCLES:
        mode |= 0x100000
        constants = [0xFA000073, 0xC37135BD, 0xFB000000, 0x2854BA35]
        # Color interpolation between an image and an environment color.
        first = (1, 15, 3, 7, 7, 7, 7, 1)
        second = (0, 5, 10, 5, 7, 7, 7, 0)
        if name == "cycle-negative":
            first = (5, 1, 3, 7, 7, 7, 7, 1)
            second = (3, 0, 12, 5, 7, 7, 7, 0)
        if name == "cycle-alpha":
            first = (15, 15, 31, 3, 1, 7, 3, 7)
            second = (0, 5, 7, 5, 7, 7, 7, 0)
        if name == "cycle-shade":
            mode |= 0x80000
            first = (1, 15, 4, 7, 7, 7, 7, 4)
            second = (0, 5, 11, 5, 7, 7, 7, 0)
        if name == "cycle-tiles":
            setup += store_bytes(0xA019, bytes((127 - j * 23) & 255 for j in range(128)))
            load += [
                0xFD100007,
                0x190000,
                0xF5100420,
                0x07000000,
                0xE6000000,
                0,
                0xF4000000,
                0x0701C01C,
            ] + PIPE
            tile += [0xF5100420, 0x01080200, 0xF2000000, 0x0101C01C]
            first = (1, 2, 10, 2, 7, 7, 7, 1)
            second = (0, 1, 12, 1, 7, 7, 7, 0)
        combine = mux(first, second)
    draw = [mode, 0x200] + constants + combine + load + tile
    if name == "cycle-shade":
        edges[0] |= 6 << 24
        draw += edges + rgba + stw
    else:
        w, h = (32, 24) if name == "mirror" else (width, 8)
        draw += [0xE4000000 | (16 + w) << 14 | (8 + h) << 2, 0x40020, 0, 0x04000400]
    return video_test(
        clipped32=True, commands=clear + draw + PIPE + SYNC, before_dp=setup, enable_last=True
    )


# Upload sizes in 64-bit transfers, including the palette source.
GRANTS = {
    "i4": 8,
    "i8": 8,
    "ia4": 8,
    "ia8": 8,
    "ia16": 16,
    "ci4": 16,
    "ci-ia": 16,
    "rgba32": 32,
    "yuv": 16,
    "block": 16,
    "mirror": 16,
    "cycle-tint": 16,
    "cycle-alpha": 8,
    "cycle-shade": 16,
    "cycle-negative": 16,
    "cycle-tiles": 32,
}


def check(name, data):
    """Ensure the reference reached the intended draw before comparing all pixels."""
    if name in HALF:
        if struct.unpack_from("<I", data, 2 * (320 * 32 + 112))[0] != 0x70EC1937:
            raise ValueError(f"Missing {name} halfword transition")
        return
    if name in VIDEO or name == "cycle-shade":
        points = ((63, 48), (128, 112), (112, 32))
        expect = (0x3F28C0E0, 0x806880E0, 0x7018B020 if name in ("aa32", "aa-mode1") else 0x193754FF)
        if name == "cycle-shade":
            expect = (0x1F335DE0, 0x283080E0, 0x193754FF)
    else:
        points = ((17, 8), (19, 9), (23, 15))
        expect = {
            "i4": (0x111111E0, 0x111111E0, 0xE0E0E0E0),
            "i8": (0x363636E0, 0xBBBBBBE0, 0xB8B8B8E0),
            "ia4": (0x000000E0, 0x000000E0, 0xE0E0E0E0),
            "ia8": (0x333333E0, 0xBBBBBBE0, 0xC0C0C0E0),
            "ia16": (0x5B5B5BE0, 0x686868E0, 0x686868E0),
            "ci4": (0xC63939E0, 0xC83939E0, 0xFF2818E0),
            "ci-ia": (0x434343E0, 0xC8C8C8E0, 0xC8C8C8E0),
            "rgba32": (0xA5CAF0E0, 0xD0F118E0, 0xD0F018E0),
            "yuv": (0x3E6E20E0, 0x405828E0, 0xA09888E0),
            "block": (0x5A7300E0, 0x63B829E0, 0x689828E0),
            "mirror": (0x5A7300E0, 0x63B829E0, 0x689828E0, 0xC6FFB5E0),
            "cycle-tint": (0x3D3C31E0, 0x425138E0, 0x484838E0),
            "cycle-alpha": (0x555C93E0, 0x806872E0, 0x3058B8E0),
            "cycle-negative": (0x586EBDE0, 0x5A78C0E0, 0x6078C0E0),
            "cycle-tiles": (0x532ECBE0, 0x80B0A8E0, 0x38A858E0),
        }[name]
        if name == "mirror":
            points += ((28, 19),)
    if tuple(struct.unpack_from("<I", data, 4 * (y * 320 + x))[0] for x, y in points) != expect:
        raise ValueError(f"Missing {name} draw markers")
