"""Original command streams for the native raster and VI comparisons."""
from smoke import video_test
import raster_extensions as ext
import raster_pipeline as pipeline

PIPE = [0xe7000000, 0]
SYNC = [0xe9000000, 0]
IMAGE = [0xff18013f, 0x00100000]
CLEAR = IMAGE + [0xed000000, 0x005003c0, 0xef300000, 0,
                 0xf7000000, 0x193754ff, 0xf64fc3bc, 0] + PIPE + IMAGE
EXTENT = (7 << 14) | (7 << 2)
TEXEL = [0xfcffffff, 0xfffcf279]
SHADE = [0xfcffffff, 0xfffe793c]
MODULATE = [0xfc121824, 0xff33ffff]
CASES = ('shade', 'perspective', 'modulate', 'layered', 'filter', 'palette', 'sparse', 'reuse', 'blend', 'opacity', 'gradient', 'hidden', 'resample', *ext.CASES, *pipeline.CASES, *ext.targets.CASES)


def planes(base, dx, dy):
    # Set d/de equal to d/dy for a vertical major edge. Each group
    # interleaves the high and low halves of two vectors of coefficients.
    out = []
    for pair in (base + dx, dy + dy):
        for shift in (16, 0):
            parts = [(v >> shift) & 65535 for v in pair]
            out += [(a << 16) | b for a, b in zip(parts[::2], parts[1::2])]
    return out


def texture_data(page=0xa018):
    setup = [0x3c090000 | page]
    for i in range(32):
        hi = ((i*2 * 0x863) & 0xfffe) | 1
        lo = (((i*2+1) * 0x863) & 0xfffe) | 1
        setup += [0x3c0a0000 | hi, 0x354a0000 | lo, 0xad2a0000 | i*4]
    return setup


def guest(case):
    if case not in CASES:
        raise ValueError(case)
    setup, markers = [], []
    edges = [0xc8800300, 0x01c00080, 192 << 16, 0xfffe0000, 32 << 16, 0, 112 << 16, 1 << 16]
    rgba = planes([32 << 16, 24 << 16, 216 << 16, 128 << 16],
                  [1 << 16, 0, -32768, 0], [0, 1 << 16, -32768, 0])
    # W varies by column. The horizontal and vertical gradients both
    # shrink toward the right. A missing perspective divide is visible.
    stw = planes([0, 0, 0x40000000, 0], [65536, 0, 64 << 16, 0], [0, 49152, 0, 0])
    load = [0xfd100007, 0x180000, 0xf5100400, 0x07000000,
            0xe6000000, 0, 0xf4000000, 0x07000000 | EXTENT] + PIPE
    tile = [0xf5100400, 0x080200, 0xf2000000, EXTENT]
    clear, control = CLEAR, 0x203 if case == 'resample' else None
    if case in ext.targets.CASES:
        return ext.targets.scene(case, edges, rgba, stw, load, tile)
    if case in pipeline.CASES:
        return pipeline.guest(case,edges,rgba)
    if case in ext.CASES:
        return ext.scene(case, clear, edges, rgba, stw)
    if case == 'hidden':
        edges[0] |= 4 << 24
        clear = CLEAR.copy()
        clear[0] = clear[-2] = 0xff10013f
        clear[7] = 0x19371937
        control = 2
        draw = [0xef000000, 8] + SHADE + edges + rgba
    elif case in ('shade', 'blend', 'opacity', 'resample'):
        edges[0] |= 4 << 24
        if case == 'opacity':
            rgba = planes([32 << 16, 24 << 16, 216 << 16, 255 << 16],
                          [65536, 0, -32768, -98304], [0, 65536, -32768, 0])
        low = 0x00404240 if case in ('blend','opacity') else 0x200
        draw = [0xef000000, low] + SHADE + edges + rgba
    elif case in ('gradient','layered'):
        setup = [0x3c09a018, 0x3c0aa01a, 0x354a5800, 0x3c0bfffc, 0x356bfffc,
                 0xad2b0000, 0x25290004, 0x152afffd, 0]
        edges[0] |= 5 << 24
        draw = [0xef000000, 0x230, 0xfe000000, 0x180000] + SHADE + edges + rgba
        if case == 'layered':
            # Keep initialized Z separate from the tile. Blend vertex
            # colors with a perspective-filtered texel before depth testing.
            setup += texture_data(0xa01c)
            load[1] = 0x1c0000
            edges[0] |= 2 << 24
            draw = [0xef082c00, 0x230, 0xfe000000, 0x180000] + MODULATE + load + tile
            draw += edges + rgba + stw
        draw += [0x10000000, 0x100000, 0x40000, 0x40000]
        markers = [0x3c09a019, 0x3c0aa010]
        for i, x in enumerate((8, 48, 128, 224)):
            markers += [0x8d2b1800 + x*2, 0, 0xad4b0004 + 4*i]
    elif case in ('perspective', 'modulate'):
        setup = texture_data()
        shade = case == 'modulate'
        edges[0] |= (6 if shade else 2) << 24
        draw = [0xef080c00, 0x200] + (MODULATE if shade else TEXEL) + load + tile
        draw += edges + (rgba if shade else []) + stw
    elif case in ('palette', 'sparse'):
        setup = texture_data()
        for i in range(16):
            a = [((i*4+j) % 16) for j in range(4)]
            setup += [0x3c0a0000 | a[0]<<8 | a[1], 0x354a0000 | a[2]<<8 | a[3],
                      0xad2a0100 | i*4]
        draw = [0xef008c00, 0x200] + TEXEL
        draw += [0xfd100000, 0x180000, 0xf5000100 if case == 'palette' else 0xf5100100, 0x07000000, 0xe6000000, 0,
                 0xf0000000, 0x0703c000] + PIPE
        draw += [0xfd480007, 0x180100, 0xf5480200, 0x07000000, 0xe6000000, 0,
                 0xf4000000, 0x07000000 | EXTENT] + PIPE
        draw += [0xf5480200, 0x080200, 0xf2000000, EXTENT, 0xe4060040, 0x40020, 0, 0x04000400]
    elif case == 'reuse':
        # Submit a stand-alone upload. Wait for DP interrupt, acknowledge
        # it, and destroy the original texels before submitting the draw.
        setup = texture_data() + [0x3c08a020]
        for i, word in enumerate(load + SYNC):
            setup += [0x3c090000 | word>>16, 0x35290000 | (word&65535), 0xad090000 | i*4]
        setup += [0x3c08a410, 0x3c090020, 0xad090000, 0x35290000 | len(load+SYNC)*4, 0xad090004,
                  0x3c0ca430, 0x8d8d0008, 0, 0x31ad0020, 0x11a0fffc, 0, 0x340d0800, 0xad8d0000,
                  0x3c09a018, 0xad200000, 0xad200004]
        draw = [0xef000c00, 0x200] + TEXEL + tile + [0xe4060040, 0x40020, 0, 0x04000400]
    else:
        setup = texture_data()
        draw = [0xef002c00, 0x200] + TEXEL + load + tile
        draw += [0xe4000000 | (48 << 14) | (40 << 2), (16 << 14) | (8 << 2), 0, 0x01000100]
    return video_test(clipped32=True, commands=clear + draw + PIPE + SYNC, before_dp=setup,
                      before_vi=markers, enable_last=True, vi_control=control)


def check(case, data):
    if case in ext.targets.CASES:
        return ext.targets.check(case, data)
    if case in pipeline.CASES:
        return pipeline.check(case,data)
    if case in ext.CASES:
        return ext.check(case, data)
    import struct
    if case == 'hidden':
        pair = struct.unpack_from('<I', data, 2*(320*32+112))[0]
        if pair != 0x70ec1937:
            raise ValueError('Missing halfword coverage transition')
        return
    if case in ('gradient','layered') and struct.unpack_from('<4I', data, 4) != (
            0xfffcfffc, 0x09210929, 0x0ba10ba9, 0xfffcfffc):
        raise ValueError('Missing gradient Z readback')
    # Diagnostic points certify that ares exercised each scene. The full
    # comparison always uses all source pixels from the current boot.
    points = ((63,48), (128,112))
    if case in ('filter', 'palette', 'sparse', 'reuse'):
        points = ((17,8), (16,9), (23,15))
    if case == 'opacity':
        points += ((35,32),)
    expected = {
        'opacity': (0x372aabe0, 0x485068e0, 0x2318d6e0),
        'layered': (0x0e0d5ce0, 0x702038e0),
        'perspective': (0x08088ce0, 0xa8f8f8e0),
        'modulate': (0x020169e0, 0x586880e0),
        'filter': (0x020223e0, 0x111919e0),
        'blend': (0x2c2f8ae0, 0x505070e0),
        'palette': (0x08088ce0, 0x426363e0, 0x80c038e0),
        'sparse': (0x000000e0, 0x101818e0, 0x000000e0),
        'reuse': (0x08088ce0, 0x426363e0, 0x100878e0),
    }.get(case, (0x3f28c0e0, 0x806880e0))
    actual = tuple(struct.unpack_from('<I', data, 4*(y*320+x))[0] for x,y in points[:len(expected)])
    if actual != expected:
        raise ValueError(f'Unexpected ares {case} witnesses {actual}')
