"""Synthetic ordering, blender, depth and mip selection tests."""

import struct

from raster_extensions import mux
from smoke import video_test

ORDER = ("sequence", "scissor", "reload", "resume")
BLEND = ("fog", "constant", "add", "cutout", "coverage-alpha", "wrap", "keep", "two-blend")
DEPTH = ("z-decal", "z-overlap", "z-transparent", "z-compare", "z-write", "z-slope")
LOD = (
    "mip",
    "mip-y",
    "mip-sign",
    "mip-perspective",
    "mip-sharp",
    "mip-detail",
    "mip-alpha",
    "mip-pattern",
    "mip-offset",
    "mip-fixed",
    "mip-fixed-max",
)
COMPOSITE = ("mixed-front", "mixed-behind")
FIELD = ("origin", "field-scale")
CASES = ORDER + BLEND + DEPTH + LOD + COMPOSITE + FIELD
GRANTS = {
    **dict.fromkeys(DEPTH, 38400),
    **dict.fromkeys(LOD, 24),
    **dict.fromkeys(COMPOSITE, 38400 + 84 + 16),
    "reload": 32,
    "sequence": 16,
    "resume": 38400,
    "two-blend": 16 + 88 * 84 // 2,  # RGBA32 IM_RD, plus texture
    "mip-pattern": 84,
}


def texture(level, width, base, hue, page, tile):
    # Distinct constant mip colors, independent row pitches, independent shifts.
    extent = ((width - 1) << 14) | ((width - 1) << 2)
    word = (hue << 16) | hue
    code = [
        0x3C090000 | page,
        0x352A0000 | (width * width * 2),
        0x3C0B0000 | word >> 16,
        0x356B0000 | hue,
        0xAD2B0000,
        0x25290004,
        0x152AFFFD,
        0,
    ]
    descriptor = 0xF5100000 | (width // 4 << 9) | base
    load = [
        0xFD100000 | (width - 1),
        (page & 255) << 16,
        descriptor,
        0x07000000,
        0xE6000000,
        0,
        0xF4000000,
        0x07000000 | extent,
        0xE7000000,
        0,
    ]
    render = [
        descriptor,
        (tile << 24) | 0x80200 | level | (level << 10),
        0xF2000000,
        (tile << 24) | extent,
    ]
    return code, load, render


def submit(words):
    # Acknowledge the first interrupt before touching the target and resubmitting.
    out = [0x3C08A020]
    for i, v in enumerate(words):
        out += [0x3C090000 | v >> 16, 0x35290000 | (v & 65535), 0xAD090000 | i * 4]
    return out + [
        0x3C08A410,
        0x3C090020,
        0xAD090000,
        0x35290000 | len(words) * 4,
        0xAD090004,
        0x3C0CA430,
        0x8D8D0008,
        0,
        0x31AD0020,
        0x11A0FFFC,
        0,
        0x340D0800,
        0xAD8D0000,
    ]


def clear_z(page):
    # Fill one 320 x 240 packed depth image with the maximum Z.
    return [
        0x3C090000 | page,
        0x3C0A0000 | (page + 2),
        0x354A5800,
        0x3C0BFFFC,
        0x356BFFFC,
        0xAD2B0000,
        0x25290004,
        0x152AFFFD,
        0,
    ]


def guest(case, edges, rgba):
    from raster_guests import CLEAR, PIPE, SHADE, SYNC, TEXEL, planes

    clear = CLEAR
    setup = []
    readback = []
    other = [0xC8000300, 0x01C00080, 80 << 16, 2 << 16, 240 << 16, 0, 160 << 16, 0xFFFF0000]
    flat = [0xEF000000, 0x804C0200, 0xF9000000, 0xC02861FF]
    shade = [0xEF000000, 0x200] + SHADE
    alpha = [0xEF000000, 0x404240] + SHADE
    tri = [edges[0] | 4 << 24] + edges[1:] + rgba
    back = [other[0] | 4 << 24] + other[1:] + rgba
    rect = [0xE4000000 | 104 << 14 | 92 << 2, 16 << 14 | 8 << 2, 0, 0x00400040]
    first, load, tile = texture(0, 8, 0, 0x1F83, 0xA018, 0)

    def fade(mode):
        grad = planes(
            [32 << 16, 24 << 16, 216 << 16, 248 << 16], [65536, 0, -32768, -98304], [0, 65536, -32768, 0]
        )
        return (
            [0xEF000000, mode, 0xF8000000, 0x18B76D59, 0xF9000000, 0xC2468E9F] + SHADE + tri[:8] + grad
        )

    if case in FIELD:
        # Read VI_CURRENT throughout the field. Switch the origin by one row
        # for odd fields. The second scene also changes X phase in mid-field.
        loop = [0x3C0B0010, 0x240AFFFF, 0x8D090010, 0, 0x312C0001]
        if case == "field-scale":
            loop += [0x2D2D0100, 0x15A0FFFB, 0]
        loop += [
            0x118A0000 | ((1 - len(loop)) & 65535),
            0,
            0x01805025,
            0x000C4823,
            0x31290500,
            0x012B4825,
            0xAD090004,
        ]
        if case == "field-scale":
            loop += [0x000C4C80, 0x35290200, 0xAD090030]
        loop += [0x10000000 | ((1 - len(loop)) & 65535), 0]
        return video_test(
            clipped32=True,
            commands=clear + shade + tri + PIPE + SYNC,
            enable_last=True,
            interlace=True,
            vi_control=0x243,
            after_vi=loop,
        )
    if case == "sequence":
        setup = first
        draw = (
            flat + edges + PIPE + [0xEF000C00, 0x200] + TEXEL + load + tile + rect + PIPE + alpha + back
        )
    elif case == "scissor":
        draw = (
            shade + tri + PIPE + [0xED000000 | 96 << 14 | 64 << 2, 176 << 14 | 144 << 2] + flat + other
        )
    elif case == "reload":
        second, reload, td = texture(0, 8, 0, 0xF81F, 0xA019, 0)
        setup = first + second
        draw = [0xEF000C00, 0x200] + TEXEL + load + tile + rect + PIPE + [0xE8000000, 0] + reload + td
        draw += [0xE4000000 | 144 << 14 | 128 << 2, 64 << 14 | 64 << 2, 0, 0x400040]
    elif case == "resume":
        setup = submit(CLEAR + alpha + tri + PIPE + SYNC)
        # A CPU patch is visible to the next destination read and outside its coverage.
        setup += [0x3C09A012, 0x3C0A983C, 0x354A70E0, 0xAD2A3000 + 145 * 4, 0xAD2A3000 + 73 * 4]
        clear = []
        draw = back
    elif case in BLEND:
        mode = {
            "fog": 0x04C04240,
            "constant": 0x00804240,
            "add": 0x00484240,
            "cutout": 0x201,
            "coverage-alpha": 0x00407048,
            "wrap": 0x0148,
            "keep": 0x0348,
        }.get(case, 0)
        draw = fade(mode)
        if case in ("wrap", "keep"):
            draw = [0xEF000000, 8] + SHADE + back + PIPE + draw
        if case == "two-blend":
            setup = first
            draw = [0xEF100C00, 0x0C104240, 0xFA000000, 0xB85C4967]
            draw += mux((1, 15, 3, 7, 7, 7, 7, 3), (15, 15, 31, 0, 7, 7, 7, 0)) + load + tile + rect
    elif case in DEPTH:
        setup = clear_z(0xA018)
        draw = (
            [0xEF000000, 0x804C0234, 0xFE000000, 0x180000, 0xEE000000, 0x30000001]
            + flat[2:]
            + edges
            + PIPE
        )
        if case == "z-slope":
            draw += (
                [0xEF000000, 0x230]
                + SHADE
                + [other[0] | 5 << 24]
                + other[1:]
                + rgba
                + [0x35000000, 0x100000, 0x40000, 0x40000]
            )
        else:
            test, v = {
                "z-decal": (0xC14, 0x3001),
                "z-overlap": (0x434, 0x2FFE),
                "z-transparent": (0x814, 0x2800),
                "z-compare": (0x14, 0x3800),
                "z-write": (0x24, 0x4800),
            }[case]
            mode = 0x00404854 if case == "z-transparent" else 0x804C0004 | test
            draw += [0xEF000000, mode, 0xEE000000, (v << 16) | 8, 0xF9000000, 0x3EC588FF]
            draw += SHADE + back if case == "z-transparent" else other
        readback = [0x3C09A019, 0x3C0AA010]
        for i, x in enumerate((8, 48, 128, 224)):
            readback += [0x8D2B1800 + x * 2, 0, 0xAD4B0004 + 4 * i]
    else:
        setup = []
        loads = []
        tiles = []
        # Three real levels, plus the extra detail descriptor when enabled.
        detail = case == "mip-detail"
        patterned = case == "mip-pattern" or case in COMPOSITE
        chain = [(8, 0, 0xF801), (4, 16, 0x07C1), (4, 20, 0x003F)]
        start = 6 if case == "mip-offset" else 0
        if patterned:
            chain = [(16, 0, 0xF801), (8, 64, 0x07C1), (4, 80, 0x003F)]
        for level, (w, base, color) in enumerate(chain):
            code, upload, r = texture(level, w, base, color, 0xA018 + level, (start + level) & 7)
            if patterned:
                # Increment both packed texels to expose filtering and shift errors.
                code[6:] = [0x256B0120, 0x152AFFFC, 0]
                r[1] = (((start + level) & 7) << 24) | ((w.bit_length() - 1) * 16 + level) * 1025
            setup += code
            loads += upload
            tiles += r
        if detail:
            tiles += texture(3, 4, 20, 0, 0xA01A, 3)[2]
        flags = 0xEF100C00 if case.startswith("mip-fixed") else 0xEF110C00
        if case == "mip-sharp":
            flags |= 0x20000
        if detail:
            flags |= 0x40000
        if patterned or case == "mip-perspective":
            flags |= 0x80000
        if patterned:
            flags |= 0x2000
        first = (2, 1, 13, 1, 7, 7, 7, 1)
        second = (15, 15, 31, 0, 7, 7, 7, 0)
        if case == "mip-alpha":
            first = (15, 15, 31, 1, 1, 7, 0, 7)
            second = (0, 5, 7, 5, 7, 7, 7, 0)
        draw = (
            [flags, 0x200, 0xFA000A00, 0xFFFFFFFF, 0xFB000000, 0x2950A0FF]
            + mux(first, second)
            + loads
            + tiles
        )
        step = {
            "mip-y": 0,
            "mip-fixed": 104,
            "mip-sign": -96,
            "mip-sharp": 14,
            "mip-detail": 48,
            "mip-perspective": 88,
        }.get(case, 48)
        dy = 104 if case == "mip-y" else 0
        # Increasing W crosses mip boundaries within one triangle.
        w, dw = (10240, 120) if case == "mip-perspective" else (16384, 0)
        if patterned:
            step, w, dw = 75, 12960, 71
        if case == "mip-offset":
            step = 84
        stw = planes([0, 0, w << 16, 0], [step << 16, 0, dw << 16, 0], [0, dy << 16, 0, 0])
        max_level = 0 if case == "mip-fixed-max" else 2
        draw += [edges[0] | 2 << 24 | max_level << 19 | start << 16] + edges[1:] + stw
        if case in COMPOSITE:
            # Overwrite the first mip in TMEM and submit the same rectangle
            # and fog at two depths. Leave a visible strip of the first draw.
            patch, upload, tile = texture(0, 8, 0, 0xF801, 0xA01B, 0)
            setup = clear_z(0xA01C) + setup + patch
            draw[1] |= 0x34
            draw = [0xFE000000, 0x1C0000, 0xEE000000, 0x30000008] + draw + PIPE
            draw += [0xED000000 | 32 << 14 | 32 << 2, 124 << 14 | 160 << 2]
            z = 0x2600 if case == "mixed-front" else 0x4800
            draw += [0xEE000000, z << 16 | 8, 0xEF000C00, 0xA14] + TEXEL + upload + tile
            draw += [0xE4000000 | 118 << 14 | 142 << 2, 40 << 14 | 60 << 2, 0, 0x00400040] + PIPE
            draw += fade(0x04C04A74)
    return video_test(
        clipped32=True,
        commands=clear + draw + PIPE + SYNC,
        before_dp=setup,
        before_vi=readback,
        enable_last=True,
    )


# A few probes confirm that ares actually ran the intended operations.
# The comparator reads the full expected image from each new ares boot.
def check(case, data):
    def pixel(x, y):
        return struct.unpack_from("<I", data, 4 * (y * 320 + x))[0]

    at = {
        "sequence": (32, 32, 0x18F808E0),
        "scissor": (180, 112, 0xB86868E0),
        "reload": (112, 112, 0xFF0080E0),
        "resume": (145, 112, 0x4C52A8E0),
        "fog": (145, 112, 0x419B70E0),
        "constant": (145, 112, 0xB25086E0),
        "add": (32, 32, 0x385028E0),
        "cutout": (62, 48, 0x4028C1E0),
        "coverage-alpha": (145, 112, 0x3A445DE0),
        "wrap": (112, 112, 0x706888E0),
        "keep": (112, 112, 0x706888E0),
        "two-blend": (32, 32, 0x184838E0),
        "z-decal": (112, 112, 0x40C888E0),
        "z-overlap": (112, 112, 0x40C88800),
        "z-transparent": (145, 112, 0x6048A0E0),
        "z-compare": (145, 112, 0xC02861E0),
        "z-write": (145, 112, 0x3EC588E0),
        "z-slope": (112, 112, 0x0068F0E0),
        "mip": (32, 32, 0x808000E0),
        "mip-fixed": (32, 32, 0x60A000E0),
        "mip-fixed-max": (145, 112, 0x01FE00E0),
        "mip-y": (32, 32, 0x0060A0E0),
        "mip-sign": (145, 112, 0x00837CE0),
        "mip-perspective": (145, 112, 0x58A800E0),
        "mip-sharp": (32, 32, 0x00FF00E0),
        "mip-detail": (32, 32, 0x008080E0),
        "mip-alpha": (145, 112, 0x942850E0),
        "mip-offset": (32, 32, 0x00B050E0),
        "mixed-front": (40, 60, 0x209090E0),
        "mixed-behind": (40, 60, 0x0020A8E0),
        "mip-pattern": (145, 112, 0x057671E0),
        "origin": (32, 32, 0x2018D8E0),
        "field-scale": (32, 32, 0x2018D8E0),
    }
    x, y, want = at[case]
    if pixel(x, y) != want:
        raise ValueError(f"Missing {case} marker at {(x, y)}")
    if case in COMPOSITE and pixel(145, 112) != 0x057671E0:
        raise ValueError("Texture reload changed the earlier mip draw")
    if case == "resume" and pixel(73, 112) != 0x983C70E0:
        raise ValueError("CPU write outside the second primitive was lost")
    if case in DEPTH:
        pair = {
            "z-write": (0x28002800, 0x28002800),
            "z-slope": (0x17A117A9, 0x1AA11AA9),
            "z-overlap": (0x17FC17FC, 0x17FC17FC),
        }.get(case, (0x18001800, 0xFFFCFFFC))
        if struct.unpack_from("<4I", data, 4) != (0xFFFCFFFC, 0x18001800, *pair):
            raise ValueError("Invalid depth readback")
    if case in ("mip-perspective", "mip-pattern") and len({pixel(x, 112) for x in range(32, 192)}) < 32:
        raise ValueError("Missing transition between mip levels")
