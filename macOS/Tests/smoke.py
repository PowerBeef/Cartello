"""Boot an original MIPS video test in an isolated copy of the packaged player."""
from pathlib import Path
import argparse
import os
import shutil
import struct
import subprocess
import tempfile
import zipfile


def video_test(fill=False, clipped32=False, pal=False, interlace=False, *, before_dp=(), before_vi=(), after_vi=None, commands=None, enable_last=False, vi_control=None):
    rom = bytearray(1024 * 1024)
    rom[:4] = bytes.fromhex("80371240")
    rom[0x20:0x34] = b"CARTELLO VIDEO TEST".ljust(20)
    rom[0x3b:0x3f] = b"NTEP" if pal else b"NTEE"
    # Boot code runs in SP DMEM. Fill a 320 x 240 RGBA5551 framebuffer at
    # 0x100000 with a repeating colour ramp, then start NTSC scanout.
    code = [
        0x3c08a010, 0x3c09a012, 0x35295800, 0x340a0001,
        0xa50a0000, 0x25080002, 0x1509fffd, 0x254a0040,
        0x3c08a440,
    ]
    if fill or clipped32:
        # The CPU sends ColorImage, Scissor, OtherModes, FillColor, FillRect
        # and SyncFull. Only the GPU writes the alternating red/green pixels.
        words = [0xff10013f, 0x00100000, 0xed000000, 0x005003c0, 0xef300000, 0,
                 0xf7000000, 0xf80107c1, 0xf64fc3bc, 0, 0xe9000000, 0]
        if clipped32:
            # RGBA8888 with a scissor from (16, 8) up to (304, 232).
            words[0], words[2], words[3], words[7] = 0xff18013f, 0xed040020, 0x004c03a0, 0x3699cbff
        if commands is not None:
            if not commands or len(commands) % 2 or len(commands) > 240:
                raise ValueError("Expected a bounded list of complete command pairs")
            words = commands
        code = [*before_dp, 0x3c08a020]
        for i, word in enumerate(words):
            code += [0x3c090000 | word >> 16, 0x35290000 | (word & 65535), 0xad090000 | i*4]
        code += [0x3c08a410, 0x3c090020, 0xad090000, 0x35290000 | (len(words)*4), 0xad090004]
        if clipped32:
            # CPU reads the very first GPU-written word and copies it into
            # the unclipped border. A stale read leaves the first pixel black.
            code += [0x3c08a010, 0x8d092840, 0, 0xad090000]
        code += [0x3c08a440]
    vi = [0x3202, 0x100000, 320, 512, 0, 0x03e52239, 525, 0xc15, 0x0c150c15,
          0x006c02ec, 0x002501ff, 0x000e0204, 0x200, 0x400]
    if clipped32:
        vi[0] |= 1
    if vi_control is not None:
        vi[0] = vi_control
        if vi_control == 0x203:
            vi[12:14] = [0x01000200, 0x008003c0]
    if pal:
        vi[6:11] = [625, 0xc69, 0x0c6f0c6e, 0x00800300, 0x005f023f]
    if interlace:
        vi[0] |= 0x40
        vi[6] -= 1
    code.extend(before_vi)
    # A guest doing extra DMA may arrive at a VI boundary between
    # register writes. Program the complete timing and image before enabling.
    order = [*range(1, len(vi)), 0] if enable_last else range(len(vi))
    for index in order:
        value = vi[index]
        code += [0x3c090000 | (value >> 16), 0x35290000 | (value & 0xffff), 0xad090000 | (index * 4)]
    code += [0x1000ffff, 0] if after_vi is None else after_vi
    if 0x40 + 4 * len(code) > 0x1000:
        raise ValueError("Boot code exceeds SP DMEM")
    struct.pack_into('>' + 'I' * len(code), rom, 0x40, *code)
    return rom


def cached(code):
    """Boot code that uploads a program to uncached RAM and enters its cached alias at 0x80010000."""
    boot = [0x3c18a001]
    for i, word in enumerate(code):
        boot += [0x3c190000 | word >> 16, 0x37390000 | (word & 0xffff), 0xaf190000 | i * 4]
    return boot + [0x0000000f, 0x3c188001, 0x03000008, 0]  # sync, jr t8, nop


def cpu_video_test():
    """Run a cached VR4300 pixel loop in RDRAM and publish complete frames to VI."""
    # The ramp provides valid scanout during startup.
    code = [
        0x3c082400, 0x40886000, 0, 0, 0,  # Status.CU1, FR
        0x44c0f800,                       # clear FCSR
        0x3c083faa, 0x3508aaab, 0x44880000,  # f0 = nearest single to 4/3
        0x3c083e4c, 0x3508cccd, 0x44881000,  # f2 = nearest single to 1/5
        0x3c108020, 0x3c110004,           # alternate 0x80200000 and 0x80240000
        0x3c120002, 0x36525800,           # frame size, 320 x 240 x 2
        0x3c13a440,                       # VI registers
        0x3c140001, 0x36940001,           # both alpha bits
        0x3c1500ff, 0x36b5ffff,           # mask the physical origin
        0x24020001,                       # pixel phase
    ]
    frame = len(code)
    code += [0x02004025, 0x02124821]       # t0 = back buffer, t1 = end
    loop = len(code)
    for offset in range(0, 16, 4):
        code += [
            0x8d0b0000 | offset, 0x304cffff,  # load previous pixels, take low 16 phase bits
            0x448c2000, 0x468021a0,           # mtc1 t4,f4, cvt.s.w f6,f4
            0x46003202, 0x46024280,           # mul.s f8,f6,f0, add.s f10,f8,f2
            0x46065301, 0x4600638d,           # sub.s f12,f10,f6, trunc.w.s f14,f12
            0x440c7000, 0x24420031,           # mfc1 t4,f14, update phase
            0x000c6040, 0x000c6c00, 0x01ac6825,  # replicate the color delta
            0x016d5826, 0x01745825, 0xad0b0000 | offset,  # XOR, set alpha, store
        ]
    code += [0xbd190000, 0x25080010]       # hit writeback D, advance one line
    code += [0x15090000 | ((loop - len(code) - 1) & 0xffff), 0x02155024]  # bne, mask origin
    code += [0xae6a0004]                   # VI_ORIGIN
    code += [0x10000000 | ((frame - len(code) - 1) & 0xffff), 0x02118026]  # branch, swap buffers
    return video_test(after_vi=cached(code))


MAPPED = (0x43415254, 0x4d415050)  # marks the data page of mapped_test in a saved device


def mapped_test():
    """Run from a mapped page and copy a word between two mappings of one data page, forever.

    The data page holds the two MAPPED words, a source word, its copy and a round counter. Only working
    address translation can move the source to the copy.
    """
    def write(index, mask, high, low):
        return [mask, 0x408b2800, high, 0x5000 | 0x40800000 | (high >> 16 & 31) << 16, 0x3409c017, 0x40891000,
                low, 0x408a1800, 0x240b0000 | index, 0x408b0000, 0, 0, 0x42000002, 0, 0]

    code = [0x3c082400, 0x40886000, 0, 0]                    # leave the boot exception level
    code += write(3, 0x340b0000, 0x3c080040, 0x340a041f)     # 4 KiB, 0x400000 data, 0x401000 this code
    code += write(5, 0x340b6000, 0x3c0c0080, 0x340a0001)     # 16 KiB, 0x800000 data again
    code += [0x3c0da030]
    for offset, value in ((0, MAPPED[0]), (4, MAPPED[1]), (8, 0x11111111)):
        code += [0x3c0f0000 | value >> 16, 0x35ef0000 | (value & 0xffff), 0xadaf0000 | offset]
    code += [0xada0000c, 0xada00010]                         # clear the copy and counter
    code += [0x3c0e0040, 0x35ce1000 + 4 * (len(code) + 4), 0x01c00008, 0]  # continue at the mapped address
    code += [0x8d8f0008, 0x8d180010, 0x27180001, 0xad0f000c, 0xad180010, 0x1000fffa, 0]
    return video_test(fill=True, after_vi=cached(code))


def verify_framebuffer(root, fill=False):
    state = next((root / 'data/states').glob('*.state0'))
    with zipfile.ZipFile(state) as archive:
        device = archive.read('device')
    # Each pair of N64 pixels is a native-endian 32-bit RDRAM word.
    pattern = b''.join(struct.pack('<HH', i * 64 + 65, i * 64 + 1) for i in range(0, 1024, 2))
    expected = struct.pack('<I', 0xf80107c1) * 38400 if fill else pattern * 75
    if expected not in device:
        raise SystemExit('Missing or incomplete framebuffer in emulated memory')
    print('Verified all 76,800 pixels in saved RDRAM.', flush=True)
    state.replace(state.with_suffix('.checked'))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--app', type=Path, default=Path(__file__).resolve().parents[2] / "target/Cartello.app")
    parser.add_argument('--internal', action='store_true')
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        (root / '.cartello-test').touch()
        src = args.app.resolve()
        subprocess.run(['codesign', '--verify', '--deep', '--strict', src], check=True)
        copy = root / 'Probe é.app'
        shutil.copytree(src, copy, symlinks=True)
        harness = copy / 'Contents/MacOS/MacTests'
        shutil.copy2(src.parent / 'MacTests', harness)

        def exercise(driver, fill, bad_driver=False):
            test = root / ('Fill.z64' if fill else 'Ramp.z64')
            test.write_bytes(video_test(fill))
            print(f'Testing {driver}, fill={fill}, bad_driver={bad_driver}', flush=True)
            env = dict(os.environ, CARTELLO_TEST_DATA=str(root), CARTELLO_TEST_DRIVER=driver,
                       CARTELLO_TEST_BAD_DRIVER=str(int(bad_driver)), SDL_VULKAN_LIBRARY='/invalid',
                       VK_DRIVER_FILES='/invalid', MESA_KK_EXPERIMENTAL='all')
            subprocess.run([harness, test], check=True, timeout=55, env=env)
            if bad_driver:
                return
            verify_framebuffer(root, fill)
            cache = root / 'cache' / (driver + '-pipelines.bin')
            if not cache.is_file() or cache.stat().st_size <= 24:
                raise SystemExit('Missing pipeline cache')
            print(f'Cache: {cache.stat().st_size} bytes', flush=True)

        for fill in (False, True):
            exercise('kosmickrisp', fill)
        # Only mutate the disposable test bundle. Neither variant should retry.
        (copy / 'Contents/Resources/vulkan/icd.d/other.json').write_text('{}')
        exercise('kosmickrisp', True, bad_driver=True)
        subprocess.run(['codesign', '--verify', '--deep', '--strict', src], check=True)


if __name__ == '__main__':
    main()
