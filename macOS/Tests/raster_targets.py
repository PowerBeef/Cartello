"""Generated N64 display lists covering render-target and pixel pipeline hazards."""

import struct

PACKED = ("half-odd", "half-blend", "half-z", "half-texture", "half-rebind", "half-copy", "half-key")
SWITCH = ("switch", "feedback", "switch-depth", "resize")
DIVIDE = ("divide-memory", "divide-add", "divide-zero", "divide-fog")
PREFETCH = ("look-rect", "look-triangle", "look-w", "look-reverse", "look-cycle")
REINTERPRET = {"raw-ci4":8, "raw-ci8":9, "raw-ci16":10, "raw-ci32":11,
               "raw-ia32":15, "raw-i16":18, "raw-i32":19, "small-rgba4":0, "small-rgba8":1}
EDGES = (*REINTERPRET,"shade-rect","shade-flip","closed-lod","empty-scissor", "index-wide","index-half","flip","flip-negative","zero-line", "wide-line", "index-four", "index-eight", "palette-s", "palette-odd", "fractional", "fractional-aa", "shade-box", "shade-st", "wrap-window", "strided", "average", "single-lod", "rgba-block", "rgba-step", "tmem-pitch", "self-sample", "read-before-clear")
# Equivalent primitive-depth operands and the paths that require no texture reads.
BOUNDS = ("depth-low", "depth-high", "prim-rect", "prim-flip", "prim-st", "scissor-initial",
          "scissor-closed", "fill-outside", "fill-left")
# Register-only equations and strided uploads with shared destination words.
EQUATIONS = ("fill-zero", "fill-env", "fill-pair", "load-overlap", "load-repeat")
FIELDS = ("field-even", "field-odd", "field-both", "field-shade", "field-texrect",
          "fill-shade-mask", "fill-combined")
RECT_LOD = ("lod-box", "lod-box-flip", "lod-box-pair", "lod-base-shade")
SUBPIXEL = ("clip-shade", "clip-box", "clip-tex", "clip-flat", "clip-fill")
OVERWRITE = ("rows-wide", "rows-fixed", "rows-banks")
NO_ST = ("no-st", "no-st-divide", "no-st-previous")
OFFSET_BLOCK = ("block-y", "block-xy", "block-odd", "block-banks", "block-full")
CASES = OFFSET_BLOCK + NO_ST + OVERWRITE + SUBPIXEL + RECT_LOD + FIELDS + EQUATIONS + BOUNDS + EDGES + PACKED + SWITCH + DIVIDE + PREFETCH + ("retained", "linear")
PASSES = {"field-both": 2, "self-sample": 2, "switch": 3, "half-rebind": 3, "feedback": 2, "switch-depth": 2, "resize": 3}
GRANTS = {
    **dict.fromkeys(OFFSET_BLOCK, 16), "block-full": 512,
    **dict.fromkeys(NO_ST, 16),
    "rows-wide": 640, "rows-fixed": 640, "rows-banks": 640,
    "clip-tex": 16,
    "lod-box": 16, "lod-box-flip": 16, "lod-box-pair": 16,
    "field-odd": -19200, "field-even": -19200, "half-odd": -9600, "field-texrect": 16,
    "load-overlap": 16, "load-repeat": 16,
    "depth-low": 38400, "depth-high": 38400,
    **dict.fromkeys(("scissor-initial", "scissor-closed", "fill-outside", "fill-left"), 16),
    **dict.fromkeys((*REINTERPRET, "shade-rect", "shade-flip"),16),
    "closed-lod":16, "empty-scissor":16,
    # 36 texture beats and a 76 by 48 RGBA32 framebuffer read.
    **dict.fromkeys(("retained", "index-wide", "index-half", "index-four",
                     "index-eight", "palette-s", "palette-odd"), 36 + 76 * 48 // 2),
    "linear": 192,
    "half-z": 38400,
    "half-texture": 16,
    "half-rebind": 57600,
    "switch": 57600,
    "feedback": 32,
    "switch-depth": 115200,
    "resize": 38656,
    **dict.fromkeys(PREFETCH, 16),
    **dict.fromkeys(("flip","flip-negative","zero-line", "wide-line", "fractional", "fractional-aa", "average", "wrap-window", "single-lod", "half-copy", "half-key"), 16),
    "strided": 4,
    "read-before-clear":16,
    "rgba-block": 16, "rgba-step": 16, "tmem-pitch": 4, "self-sample": 32,
}


def scene(name, edges, rgba, stw, load, tile):
    from raster_extensions import mux
    from raster_guests import CLEAR, PIPE, SHADE, SYNC, TEXEL, planes, texture_data
    from raster_pipeline import clear_z
    from smoke import video_test

    packed = name in PACKED

    def clear(address, half):
        words = CLEAR.copy()
        words[0] = words[-2] = 0xFF10013F if half else 0xFF18013F
        words[1] = words[-1] = address
        if half:
            words[7] = 0x19371937
        return words

    target = clear(0x100000, packed)
    front = target[:2]
    shader = [0xEF000000, 8] + SHADE
    tri = [edges[0] | 4 << 24] + edges[1:] + rgba
    other = [0xCC000300, 0x01C00080, 80 << 16, 2 << 16, 240 << 16, 0, 160 << 16, 0xFFFF0000] + rgba
    mix = [0xEF000000, 0x00404048] + SHADE
    setup = []
    if name in ("clip-shade", "clip-flat"):
        words = target + [0xED0E3082, 0x0027D259] + [0xEF000000, 8 if name == "clip-shade" else 0] + SHADE + tri
    elif name in ("clip-box", "clip-tex"):
        words = target + [0xED045023, 0x0005F03D, 0xEF000CF0, 8]
        if name == "clip-box":
            words += mux(*[(15, 15, 31, 3, 7, 7, 7, 3)] * 2) + [0xFA000000, 0xFF131AFF, 0xF6060040, 0x00040020]
        else:
            setup = texture_data()
            words += TEXEL + load + tile + [0xE4060040, 0x00040020, 0, 0x04000400]
    elif name == "clip-fill":
        target[3] = 0x004FF3C0
        words = target + shader + tri
    elif name == "lod-base-shade":
        # No ST coefficients, tile assignment or LOD source is needed by
        # either active equation. Leave the LOD enable bit set throughout.
        first = (6, 3, 5, 3, 7, 7, 7, 4)
        second = (0, 15, 4, 7, 0, 7, 5, 7)
        words = target + [0xEF110CF0, 0x200, 0xFA000000, 0x772B96AE, 0xFB000000, 0x23B41EF2]
        words += mux(first, second) + tri
    elif name in RECT_LOD:
        setup = texture_data()
        first = (1, 15, 3, 7, 1, 7, 3, 7)
        second = (0, 15, 3, 7, 0, 7, 3, 7) if name == "lod-box-pair" else first
        words = target + [0xEF110CF0 if name == "lod-box-pair" else 0xEF010CF0,
                          0x200, 0xFA000000, 0xAB67328F] + mux(first, second) + load + tile
        op = 0xE5000000 if name == "lod-box-flip" else 0xE4000000
        words += [op | 0x60040, 0x00040020, 0, 0x08000200]
    elif name in ("field-even", "field-odd", "half-odd", "field-both"):
        # A fill skips whole rows outside the requested field, including
        # both packed lanes. Flip the scissor without changing images.
        target[3] |= 0x02000000 if name in ("field-even", "field-both") else 0x03000000
        words = target
        if name in ("half-odd", "field-odd"):
            # Vary the even rows and probe one before DP finishes. A
            # spurious hazard or clobbered packed neighbor is observable.
            setup = [0x3C09A010, 0x3C0AA012, 0x354A5800, 0x340B0001,
                     0xA52B0000, 0x25290002, 0x152AFFFD, 0x256B0040]
        if name == "field-both":
            words += [0xED000000, 0x035003C0, 0xF7000000, 0x93D842FF,
                      0xF64FC3BC, 0]
    elif name == "field-shade":
        words = target + [0xED000000, 0x035003C0] + shader + tri
        words += PIPE + [0xED000000, 0x025003C0] + other
    elif name == "field-texrect":
        setup = texture_data()
        words = target + [0xED000000, 0x025003C0, 0xEF000CF0, 0x200] + TEXEL + load + tile
        words += [0xE4060040, 0x00040020, 0, 0x04000400]
    elif name in ("fill-shade-mask", "fill-combined"):
        # The previous-stage register has no producer on the first
        # cycle. Separate the zero multiplier and raw feedback cases.
        one = (15, 15, 31, 3, 7, 7, 7, 3)
        last = (0, 15, 4, 7, 7, 7, 7, 0) if name == "fill-shade-mask" else (15, 15, 31, 0, 7, 7, 7, 0)
        words = target + [0xEF000CF0, 0x200] + mux(one, last)
        words += [0xFA000000, 0xEF832CFF, 0xF6060040, 0x00040020]
    elif name in ("fill-zero", "fill-env", "fill-pair"):
        constant = lambda c, a: (15, 15, 31, c, 7, 7, 7, a)
        first = constant(3, 3)
        second = {"fill-zero": constant(7, 7), "fill-env": constant(5, 3),
                  "fill-pair": (0, 5, 3, 5, 7, 7, 7, 0)}[name]
        words = target + [0xEF100CF0 if name == "fill-pair" else 0xEF000CF0, 0x200]
        if name != "fill-zero":
            words += [0xFA000000, 0xD820C69A, 0xFB000000, 0x4C95FA75]
        words += mux(first, second) + [0xF6060040, 0x00040020]
    elif name in OFFSET_BLOCK:
        # The encoded origin is in pixels rather than quarters of a
        # pixel. Walk past the next row and make DXT swap the lanes.
        setup = [0x3C09A018, 0x3C0A1357, 0x354A2469, 0x340B0A00,
                 0xAD2A0000, 0x25290004, 0x256BFFFF, 0x1560FFFC, 0x254A4813]
        split = name in ("block-banks", "block-full")
        left = {"block-xy": 4, "block-odd": 3, "block-banks": 2}.get(name, 0)
        top = 4 if name in ("block-y", "block-full") else 1
        count = 1024 if name == "block-full" else 32 if split else 64
        fmt = 0x180000 if split else 0x100000
        size = 256 if name == "block-full" else 16
        dxt = 16 if name == "block-full" else 512 if split else 1024
        words = target + [0xEF000CF0, 0x200] + TEXEL
        words += [0xFD000000 | fmt | (size-1), 0x180000, 0xF5000000 | fmt, 0x07000000,
                  0xF3000000 | (left << 12) | top, 0x07000000 | ((left+count-1) << 12) | dxt] + PIPE
        tile[0] = 0xF5000400 | fmt
        tile[3] = 0x1C00C if split else 0x1C01C
        words += tile + [0xE4060040, 0x00040020, 0, 0x04000400]
    elif name in NO_ST:
        setup = texture_data()
        # Draw with a live texture input but without an ST packet. The
        # corners differ. A previous rectangle has nonzero UV and slope.
        words = target + [0xEF080CF0 if name == "no-st-divide" else 0xEF000CF0, 0x200] + TEXEL + load + tile
        if name == "no-st-previous":
            words += [0xE4058030, 0x00040020, 0x00200060, 0x04000400] + PIPE
        words += [0xF60A0080, 0x00060040]
    elif name in OVERWRITE:
        # A 5 KiB transfer can fit in 4 KiB of TMEM when row stride is
        # smaller than width. The source image pitch is independent.
        setup = [0x3C09A018, 0x3C0A4211, 0x354A0001, 0x340B0480,
                 0xAD2A0000, 0x25290004, 0x256BFFFF, 0x1560FFFC, 0x254A1052]
        step = 0 if name == "rows-fixed" else 5
        split = name == "rows-banks"
        load[0] = 0xFD18003F if split else 0xFD10007F
        load[2] = (0xF5180000 if split else 0xF5100000) | (step << 9)
        load[7] = 0x07000000 | ((63 if split else 127) << 14) | (19 << 2)
        tile[0] = load[2] | (step * 12)
        words = target + [0xEF000CF0, 0x200] + TEXEL + load + tile
        words += [0xE4060040, 0x00040020, 0, 0x04000400]
    elif name in ("load-overlap", "load-repeat"):
        setup = texture_data()
        # Eight 64-bit pairs of words arrive in row order. Later rows
        # revisit one or both destination words, retaining lane exchange.
        load[2] = 0xF5100200 if name == "load-overlap" else 0xF5100000
        tile[0] = load[2]
        words = target + [0xEF000CF0, 0x200] + TEXEL + load + tile
        words += [0xE4060040, 0x00040020, 0, 0x04000400]
    elif name in ("prim-rect", "prim-flip", "prim-st"):
        # Coordinates and rectangle tile index are deliberately unusable.
        # Only primitive color and alpha participate in the mux.
        words = target + [0xEF000CF0, 0x200, 0xFCFFFFFF, 0xFFFDF6FB, 0xFA000000, 0xDB622EFF]
        if name == "prim-st":
            words += [edges[0] | 6 << 24] + edges[1:] + rgba + stw
        else:
            op = 0xE4000000 if name == "prim-rect" else 0xE5000000
            words += [op | 0x60040, 0x07040020, 0x7FFF7FFF, 0xFC000400]
    elif name in ("scissor-initial", "scissor-closed", "fill-outside", "fill-left"):
        # Start with CPU-written markers in a second image. A fill with
        # no common vertical or horizontal span cannot erase them.
        setup = texture_data()
        clip = {"scissor-initial": [], "scissor-closed": [0xED000000, 0],
                "fill-outside": [0xED000040, 0x20080], "fill-left": [0xED010000, 0x20020]}[name]
        words = [0xFF100007, 0x180000, *clip, 0xEF300000, 0, 0xF7000000, 0xF801F801,
                 0xF601C01C if name != "fill-left" else 0xF600C01C, 0]
        words += PIPE + target + [0xEF000CF0, 0x200] + TEXEL + load + tile
        words += [0xE4060040, 0x00040020, 0, 0x04000400]
    elif name in ("fractional", "fractional-aa"):
        setup = texture_data()
        words = target + [0xEF000CF0, 0x208 if name == "fractional-aa" else 0x200] + TEXEL + load + tile
        # Exercise all sixteen subpixel starts, with equal end fractions.
        for i in range(16):
            x = (16 + (i % 4) * 12) * 4 + i % 4
            y = (8 + (i // 4) * 12) * 4 + i // 4
            words += [0xE4000000 | (x + 32) << 12 | (y + 32), x << 12 | y, 0, 0x04000400]
    elif name == "shade-box":
        words = target + [0xEF0000F0, 0x200] + SHADE
        words += [0xFA000000, 0xCAFF39FF, 0xF6060040, 0x00040020]
    elif name == "shade-st":
        # Transmit a texture plane but select only SHADE, with no tile loaded.
        words = target + shader + [edges[0] | 6 << 24] + edges[1:] + rgba + stw
    elif name in ("half-copy", "half-key"):
        setup = texture_data()
        if name == "half-key":
            setup += [0x3C0BA018, 0x3C0AF801, 0x354A07C0, 0xAD6A0000]
        words = target + [0xEF200000, int(name == "half-key")] + load + tile
        words += [0xE4000000 | 23 << 14 | 15 << 2, 16 << 14 | 8 << 2, 0, 0x10000400]
    elif name == "wrap-window":
        # Split the rows across the end and start of TMEM with a single
        # texture image and two independent tile bases.
        setup = texture_data()
        words = target + [0xEF000CF0, 0x200] + TEXEL
        words += [0xFD100007, 0x180000, 0xF51005F8, 0x07000000, 0xF4000000, 0x0701C00C] + PIPE
        words += [0xF5100400, 0x07000000, 0xF4000010, 0x0701C01C] + PIPE
        words += [0xF51005F8, 0x0003C0F0, 0xF2000000, 0x1C01C]
        words += [0xE4060040, 0x00040020, 0, 0x04000400]
    elif name in ("flip", "flip-negative"):
        setup = texture_data()
        words = target + [0xEF000CF0, 0x200] + TEXEL + load + tile
        params = [0x00200040, 0x02000400] if name == "flip" else [0x00E000A0, 0xFC00FE00]
        words += [0xE5060040, 0x00040020] + params
    elif name in REINTERPRET:
        # One raw upload, different views on the same TMEM bytes. CI4
        # includes the high nibble selected by the tile palette field.
        setup = texture_data()
        words = target + [0xEF000CF0, 0x200] + TEXEL + load
        words += [0xF5000400 | REINTERPRET[name] << 19, tile[1] | 7 << 20, *tile[2:]]
        words += [0xE4060040, 0x00040020, 0, 0x04000400]
    elif name in ("shade-rect", "shade-flip"):
        setup = texture_data()
        words = target + [0xEF000CF0, 0x200] + SHADE + load + tile
        command = 0xE4000000 if name=="shade-rect" else 0xE5000000
        words += [command | 0x60040, 0x00040020, 0, 0x04000400]
    elif name == "closed-lod":
        # An inverted window cannot sample the unconfigured higher
        # levels. Reopen it and use the original texture without a reload.
        setup = texture_data()
        words = target + [0xEF010CF0, 0x200] + TEXEL + load + tile
        words += [0xED100000, 0x40040, edges[0] | 2 << 24 | 3 << 19] + edges[1:] + stw
        words += PIPE + [0xED000000, 0x5003C0, 0xEF000CF0, 0x200, 0xE40C0040, 0x000A0020, 0, 0x04000400]
    elif name == "empty-scissor":
        setup = texture_data()
        words = target + [0xEF000CF0, 0x200] + TEXEL + load + tile
        words += [0xED000030, 0x500030, 0xE4060040, 0x00040020, 0, 0x04000400]
        words += PIPE + [0xED000000, 0x5003C0, 0xE40C0040, 0x000A0020, 0, 0x04000400]
    elif name == "strided":
        setup = texture_data()
        words = target + [0xEF000CF0, 0x200] + TEXEL
        words += [0xFD100007, 0x180000, 0xF5100200, 0x06000000, 0xF4008004, 0x06014010] + PIPE
        words += [0xF5100200, 0x080200, 0xF2000000, 0xC00C, 0xE4050030, 0x00040020, 0, 0x04000400]
    elif name in ("zero-line", "wide-line"):
        setup = texture_data()
        pitch = 0 if name == "zero-line" else 511
        words = target + [0xEF000CF0, 0x200] + TEXEL + load
        words += [0xF5100000 | pitch << 9 | 8, *tile[1:]]
        words += [0xE4060040, 0x00040020, 0, 0x04000400]
    elif name == "average":
        setup = texture_data()
        words = target + [0xEF003CF0, 0x200] + TEXEL + load + tile
        words += [0xE4060040, 0x00040020, 0x00100010, 0x04000400]
    elif name == "single-lod":
        setup = texture_data()
        words = target + [0xEF010CF0, 0x200] + TEXEL + load + tile
        words += [0xF5100400, 0x01080200, 0xF2000000, 0x0101C01C]
        words += [edges[0] | 2 << 24 | 1 << 19] + edges[1:]
        words += planes([0, 0, 0, 0], [72 << 16, 0, 0, 0], [0, 36 << 16, 0, 0])
    elif name in ("rgba-block", "rgba-step"):
        setup = texture_data() + texture_data(0xA019)
        # 32 packed pixels. RG and BA live in separate TMEM banks.
        dxt = 0x200 if name == "rgba-step" else 0
        words = target + [0xEF000CF0, 0x200] + TEXEL
        words += [0xFD180000, 0x180000, 0xF5180000, 0x07000000, 0xF3000000, 0x0701F000 | dxt] + PIPE
        words += [0xF5180400, 0x080200, 0xF2000000, 0x1C00C, 0xE4060030, 0x00040020, 0, 0x04000400]
    elif name == "tmem-pitch":
        setup = texture_data()
        # Destination row pitch is three octbytes but only one is written.
        words = target + [0xEF000CF0, 0x200] + TEXEL
        words += [0xFD100007, 0x180000, 0xF5100600, 0x06000000, 0xF4008004, 0x06014010] + PIPE
        words += [0xF5100600, 0x080200, 0xF2000000, 0xC00C, 0xE4050030, 0x00040020, 0, 0x04000400]
    elif name == "read-before-clear":
        # Upload the old image before clearing that same address.
        setup=texture_data(0xA010)
        old=load.copy()
        old[1]=0x100000
        words=old+target+[0xEF000CF0,0x200]+TEXEL+tile
        words+=[0xE4060040,0x00040020,0,0x04000400]
    elif name == "self-sample":
        # Draw a 32-bit solid patch, take its right half into TMEM and
        # sample it on the same framebuffer before the only FullSync.
        words = target + [0xEF0000F0, 0x200, 0xFCFFFFFF, 0xFFFDF6FB, 0xFA000000, 0xD446A0FF]
        words += [0xF6000000 | 20 << 14 | 16 << 2, 12 << 14 | 8 << 2] + PIPE
        words += [0xEF000CF0, 0x200] + TEXEL
        words += [0xFD18013F, 0x100000, 0xF5180400, 0x07000000]
        words += [0xF4000000 | 16 << 14 | 8 << 2, 0x07000000 | 23 << 14 | 15 << 2] + PIPE
        words += [0xF5180400, 0x080200, 0xF2000000, 0x1C01C]
        words += [0xE4000000 | 48 << 14 | 16 << 2, 40 << 14 | 8 << 2, 0, 0x04000400]
    elif name == "linear":
        # Upload 768 halfwords with a fixed T accumulator, reinterpret the
        # same bytes as I8. A varying byte pattern exposes odd-line swaps.
        setup = [
            0x3C09A018,
            0x3C0AA018,
            0x354A0600,
            0x3C0B0713,
            0x356B4271,
            0xAD2B0000,
            0x256B0617,
            0x25290004,
            0x152AFFFC,
            0,
        ]
        target[1] |= 0x80000000
        target[-1] |= 0xA0000000
        target[9] |= 0x05000000
        words = [0xC0000000, 0, 0xF5100000, 0x07000000] + target + [0xEF000C00, 0x200] + TEXEL
        words += [0xFD900000, 0x80180000, 0xE6000000, 0x00302010, 0xF3000000, 0x072FF000] + PIPE
        words += [
            0xF5881000,
            0x00094260,
            0xF2002002,
            63 << 14 | 23 << 2,
            0xE4000000 | 80 << 14 | 32 << 2,
            16 << 14 | 8 << 2,
            0,
            0x04000400,
        ]
    elif name in ("retained","palette-s","palette-odd","index-four","index-eight","index-wide","index-half"):
        from raster_extensions import store_bytes

        # Bind both loader tiles once. The clamp window is wider than
        # the row pitch, and the second block replaces only sixteen rows.
        palette = b"".join(struct.pack(">H", ((v * 0x739) & 0xFFFE) | 1) for v in range(16))
        start = {"palette-s": 320, "palette-odd": 5}.get(name,0)
        offset = start * 2
        addr = 0x190000 + (-offset % 8)
        setup = store_bytes(0xA019, bytes(offset+addr-0x190000) + palette) + store_bytes(
            0xA018, bytes((i * 17) & (15 if name in ("index-eight", "index-half", "index-wide") else 255) for i in range(128))
        )
        words = [0xF5100000, 0x07000000, 0xF5000100, 0x06000000] + target
        words += (
            [0xEF00CC00, 0x200] + TEXEL + [0xFD100000 if not start else 0xFD500000, addr, 0xE6000000, 0, 0xF0000000 | start << 14, 0x06000000 | (start+15) << 14]
        )
        render = {"index-half": 0xF5100200, "index-wide": 0xF5180200, "index-four": 0xF5000200, "index-eight": 0xF5080200}.get(name,0xF5400200)
        words += [render, 0, 0xF2000000, 0x7C07C] + PIPE
        for x, offset in ((24, 0), (56, 0)):
            words += [0xFD500000, 0x180000 + offset, 0xE6000000, 0, 0xF3000000, 0x0703F800] + PIPE
            words += [0xE4000000 | (x + 15) << 14 | 32 << 2, x << 14 | 16 << 2, 0, 0x04000400] + PIPE
        words += [
            0xEF89EC4F,
            0x00504240,
            0xFCFFFFFF,
            0xFFFDF6FB,
            0xFA000000,
            0x2B82D48F,
            0xF6000000 | (100 << 14) | (66 << 2),
            (24 << 14) | (18 << 2),
        ]
    elif name == "half-blend":
        words = target + shader + tri + PIPE + mix + other
    elif name in ("half-z", "switch-depth", "depth-low", "depth-high"):
        setup = clear_z(0xA018)
        words = (
            target
            + [0xFE000000, 0x180000, 0xEE000000, 0x30000001, 0xEF000000, 0x3C]
            + SHADE
            + tri
            + PIPE
        )
        if name == "switch-depth":
            setup += clear_z(0xA01C)
            words += [0xFE000000, 0x1C0000]
        words += [0xEE000000, 0x48000001] + other
        if name == "depth-high":
            for i in range(len(words) - 1):
                if words[i] == 0xEE000000:
                    words[i + 1] |= 0x80000000
    elif name in ("half-rebind", "switch", "resize"):
        words = target + shader + tri + PIPE
        temp = clear(0x160000, not packed)
        if name == "resize":
            temp[0] = temp[-2] = 0xFF10003F
            temp[3] = (64 << 14) | (16 << 2)
            temp[8] = 0xF6000000 | (63 << 14) | (15 << 2)
        words += temp + shader + other + PIPE + front + target[2:4] + mix + other
    elif name == "feedback":
        # Write a small red RGBA16 target, then load it directly as a texture.
        temp = clear(0x180000, True)
        temp[0] = temp[-2] = 0xFF100007
        temp[3] = 8 << 14 | 8 << 2
        temp[7] = 0xF801F801
        temp[8] = 0xF6000000 | 7 << 14 | 7 << 2
        words = temp[:-2] + target + [0xEF000C00, 0x200] + TEXEL + load + tile
        words += [0xE4000000 | 48 << 14 | 40 << 2, 16 << 14 | 8 << 2, 0, 0x01000100]
    elif name in DIVIDE:
        # Incomplete destination coverage enables the hardware divider.
        target[7] = 0x19375420
        factors = {
            "divide-memory": 0x00440048,
            "divide-add": 0x00480048,
            "divide-zero": 0x004C0048,
            "divide-fog": 0x04440048,
        }
        words = target + [0xF8000000, 0x7D174B68, 0xEF000000, factors[name]] + SHADE + tri
    else:
        setup = texture_data()
        cc = mux((15, 15, 31, 1, 7, 7, 7, 1), (15, 15, 31, 2, 7, 7, 7, 2))
        if name == "half-texture":
            cc = TEXEL
        high = {"look-w": 0xEF082C00, "look-cycle": 0xEF100C00}.get(name, 0xEF000C00)
        words = target + [high, 0x200] + cc + load + tile
        if name in ("look-rect", "half-texture", "look-cycle"):
            words += [0xE4000000 | 48 << 14 | 40 << 2, 16 << 14 | 8 << 2, 0, 0x01000100]
        else:
            plane = (
                stw
                if name == "look-w"
                else planes([0, 0, 0x40000000, 0], [6 << 16, 0, 0, 0], [0, 7 << 16, 0, 0])
            )
            boundary = other[:8] if name == "look-reverse" else edges
            words += [(boundary[0] & 0xF8FFFFFF) | 2 << 24] + boundary[1:] + plane
    return video_test(
        clipped32=True,
        commands=words + PIPE + ([0xE9000ABC, 0x10100130] if name == "linear" else SYNC),
        before_dp=setup,
        enable_last=True,
        vi_control=2 if packed else None,
    )


def check(name, data):
    stride = 2 if name in PACKED else 4
    row = data[: 320 * 240 * stride]
    if len(set(struct.iter_unpack("<I", row))) < 2:
        raise ValueError(f"Missing {name} raster output")
