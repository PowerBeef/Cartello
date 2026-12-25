"""Boot an original MIPS video test in an isolated copy of the packaged player."""
from pathlib import Path
import argparse
import os
import shutil
import struct
import subprocess
import tempfile
import zipfile


def video_test(fill=False, clipped32=False, pal=False, interlace=False):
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
        code = [0x3c08a020]
        for i, word in enumerate(words):
            code += [0x3c090000 | word >> 16, 0x35290000 | (word & 65535), 0xad090000 | i*4]
        code += [0x3c08a410, 0x3c090020, 0xad090000, 0x35290030, 0xad090004]
        if clipped32:
            # CPU reads the very first GPU-written word and copies it into
            # the unclipped border. A stale read leaves the first pixel black.
            code += [0x3c08a010, 0x8d092840, 0, 0xad090000]
        code += [0x3c08a440]
    vi = [0x3202, 0x100000, 320, 512, 0, 0x03e52239, 525, 0xc15, 0x0c150c15,
          0x006c02ec, 0x002501ff, 0x000e0204, 0x200, 0x400]
    if clipped32:
        vi[0] |= 1
    if pal:
        vi[6:11] = [625, 0xc69, 0x0c6f0c6e, 0x00800300, 0x005f023f]
    if interlace:
        vi[0] |= 0x40
        vi[6] -= 1
    for index, value in enumerate(vi):
        code += [0x3c090000 | (value >> 16), 0x35290000 | (value & 0xffff), 0xad090000 | (index * 4)]
    code += [0x1000ffff, 0]
    struct.pack_into('>' + 'I' * len(code), rom, 0x40, *code)
    return rom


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
            if args.internal:
                cache = root / 'cache/kosmickrisp-pipelines.bin'
                baseline = cache.read_bytes()
                exercise('moltenvk', fill)
                assert cache.read_bytes() == baseline, 'KosmicKrisp cache was overwritten'
        # Only mutate the disposable test bundle. Neither variant should retry.
        (copy / 'Contents/Resources/vulkan/icd.d/other.json').write_text('{}')
        exercise('kosmickrisp', True, bad_driver=True)
        subprocess.run(['codesign', '--verify', '--deep', '--strict', src], check=True)


if __name__ == '__main__':
    main()
