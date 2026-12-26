"""Cold-boot a synthetic cartridge with Cartello's isolated Metal worker and pinned ares."""
from concurrent.futures import ThreadPoolExecutor
from functools import lru_cache
import argparse
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile
import json
import os
import plistlib
import shutil
import struct
import subprocess
import tempfile
import time

from ares_reference import ROOT, reference, sha
from compare import RUNS, cartridge, controller_test, parse, poll_script
from save_compatibility import fixture, read_state
from smoke import video_test
import raster_guests as raster
import raster_extensions as ext

FIELDS = 90
PIXELS = 320 * 240
NATIVE = ROOT / 'macOS/Native'


def build(root):
    def output(*args, **kwargs):
        return subprocess.check_output(args, text=True, cwd=ROOT, **kwargs).strip()

    target = Path(tempfile.gettempdir()) / ('cartello-' + output('cksum', input=str(ROOT) + '\n').split()[0] + '-xcode')
    env = {k: v for k, v in os.environ.items()
           if not k.startswith(('CARTELLO_', 'RUSTFLAGS', 'CARGO_ENCODED_RUSTFLAGS'))}
    env.update(MACOSX_DEPLOYMENT_TARGET='27.0', SDKROOT=output('xcrun', '--sdk', 'macosx', '--show-sdk-path'),
               LIBCLANG_PATH=output('xcode-select', '-p') + '/Toolchains/XcodeDefault.xctoolchain/usr/lib',
               CARGO_TARGET_DIR=str(target), CARTELLO_NATIVE_BUILD='1')
    subprocess.run(['cargo', 'rustc', '--locked', '--release', '--bin', 'cartello-native-lab',
                    '--no-default-features', '--features', 'native-lab', '--', '--cfg', 'cartello_native',
                    '--cfg', 'cartello_profile', '-C', 'target-cpu=native',
                    '-lstatic=simd', '-lstatic=cartello_machine', '-lstatic=cartello_metal',
                    '-lframework=Foundation', '-lframework=Metal', '-lframework=AppKit', '-lframework=QuartzCore', '-lc++'],
                   cwd=ROOT, env=env, check=True, timeout=300)
    exe = root / 'native-player'
    shutil.copy2(target / 'release/cartello-native-lab', exe)
    entitlements = root / 'lab.plist'
    entitlements.write_bytes(plistlib.dumps({'com.apple.security.cs.allow-jit': True,
                                             'com.apple.security.cs.jit-write-allowlist': True}))
    output('codesign', '--force', '--options', 'runtime', '--timestamp=none', '--sign', '-',
           '--entitlements', entitlements, exe)
    output('codesign', '--verify', '--strict', exe)
    linked = output('otool', '-L', exe)
    if 'Metal.framework/' not in linked or any(lib in linked.lower() for lib in ('vulkan', 'moltenvk', 'kosmickrisp')):
        raise ValueError('Unexpected graphics linkage')
    component = output('xcodebuild', '-showComponent', 'MetalToolchain')
    identifier = next(line.partition(':')[2].strip() for line in component.splitlines()
                      if line.startswith('Toolchain Identifier:'))
    tools = ['xcrun', '--toolchain', identifier, '--sdk', 'macosx']
    output(*tools, 'metal', '-std=metal4.1', '-mmacosx-version-min=27.0', '-c',
           NATIVE / 'RDP.metal', '-o', root / 'probe.air')
    output(*tools, 'metallib', root / 'probe.air', '-o', root / 'probe.metallib')
    return exe


def denied_copy(exe):
    """Identical lab code, hardened runtime and no executable-memory rights."""
    copy = exe.with_name('denied-player')
    shutil.copy2(exe, copy)
    subprocess.run(['codesign', '--force', '--options', 'runtime', '--timestamp=none',
                    '--sign', '-', copy], check=True)
    subprocess.run(['codesign', '--verify', '--strict', copy], check=True)
    rights = subprocess.check_output(['codesign', '-d', '--entitlements', '-', copy])
    if rights and plistlib.loads(rights):
        raise ValueError('Denial worker has unexpected entitlements')
    return copy


def check_boundaries(exe, rom, mb):
    with TemporaryDirectory() as name:
        root = Path(name)
        (root / '.cartello-test').touch()
        (root / 'test.z64').write_bytes(rom)
        env = dict(HOME=name, PATH='/usr/bin:/bin', TMPDIR=tempfile.gettempdir(),
                   CARTELLO_TEST_DATA=name, CARTELLO_TEST_BOUNDARIES='1', CARTELLO_TEST_GPU_DELAY='1',
                   CARTELLO_TEST_METALLIB=str(exe.parent / 'probe.metallib'))
        output = subprocess.check_output([exe, str(mb)], cwd=root, env=env, timeout=30, text=True)
        if 'PASS chain deadlines 20, restart, arbitration, posted writes, SP issue, halt, Count rebase, deferred checkpoint, refill order, bank timing, PI and SI visibility, AI and DP completion' not in output.splitlines():
            raise ValueError('Missing integrated CPU and bus checks')
        if (output.splitlines().count('PASS SP yield 50 windows, 4 resumes, 46 normal finishes, independent DP') != 1
                or output.splitlines().count('PASS native data port, store allocation and dirty eviction') != 1
                or output.splitlines().count('PASS live VI retime, AI pause, FIFO and SI sampling') != 1
                or output.splitlines().count('PASS DP counters, split DMA, grants, clear, wrap and restore') != 1
                or output.splitlines().count('PASS canceled pending Metal and raster on v1 restore') != 1
                or output.splitlines().count('METAL delayed submission') != 1):
            raise ValueError('Missing in-flight restore')
        print('CPU and bus boundaries passed', mb, 'MiB', flush=True)


def schedule_stats(output, rsp):
    record, = [s for s in output.splitlines() if s.startswith('SCHEDULE ')]
    fields = ('restarts', 'line_stalls', 'contended', 'posted', 'slots', 'idle', 'dual', 'overlap')
    counts = dict(zip(fields, map(int, record.split()[1:]), strict=True))
    active = counts['slots'] - counts['idle']
    if (min(counts.values()) < 0 or counts['line_stalls'] > counts['restarts']
            or active + counts['dual'] != rsp or max(counts['dual'], counts['overlap']) > active):
        raise ValueError('Inconsistent memory or RSP execution counts')
    return counts


CLIENTS = ('video', 'audio', 'serial', 'cartridge', 'raster')


def grant_stats(output, schedule):
    record, = [s for s in output.splitlines() if s.startswith('GRANTS ')]
    local, *values = map(int, record.split()[1:])
    served = dict(zip(CLIENTS, values[:5], strict=True))
    waits = dict(zip(CLIENTS, values[5:], strict=True))
    if (min(local, *values) < 0 or local > schedule['overlap']
            or sum(waits.values()) > schedule['contended']
            or any(waits[k] > served[k] for k in CLIENTS)):
        raise ValueError('Inconsistent RI grants or local memory counts')
    row, = [line for line in output.splitlines() if line.startswith('BANKS ')]
    banks = dict(zip(('refreshes', 'dirty_replacements', 'stalls'), map(int,row.split()[1:]), strict=True))
    if min(banks.values()) < 0:
        raise ValueError('Invalid bank counters')
    return dict(local=local, served=served, waits=waits, banks=banks)


def scheduler_program():
    """RSP-initiated transfer with an independent pair, polling loop, dependency and BREAK."""
    # Read 256 bytes from 0x180000 to DMEM. ORI pairs with VXOR.
    # Wait via MFC0, load the first transferred word, add 0x55 and
    # store beyond the transfer. Only compare the final result and IRQ.
    ucode = [0x40800000, 0x3c010018, 0x40810800, 0x340100ff, 0x40811000,
             0x34020055, 0x4a00002c, 0xac020108, 0x40033000, 0x1460fffe, 0,
             0x8c040000, 0x00822021, 0xac040104, 0x0000000d]
    code = [0x3c09a018, 0x340a1234, 0xad2a0000, 0x3c09a400]
    for i, word in enumerate(ucode):
        code += [0x3c0a0000 | (word >> 16), 0x354a0000 | (word & 65535), 0xad2a1000 | (4*i)]
    code += [0x3c0aa408, 0xad400000, 0x3c0ca404, 0x340a010d, 0xad8a0010,
             # Ask PI for the first 128 cartridge bytes while SP runs.
             0x3c0da460, 0x3c0a001c, 0xadaa0000, 0x3c0a1000, 0xadaa0004,
             0x340a007f, 0xadaa000c, 0x8daa0010, 0, 0x314a0001, 0x1540fffc,
             0, 0x340a0002, 0xadaa0010,
             0x8d8a0010, 0, 0x314a0002, 0x1140fffc, 0,
             0x3c0ba014, 0x8d2a0104, 0, 0xad6a0220,
             0x8d2a0108, 0, 0xad6a0228, 0x3c09a01c, 0x8d2a0020, 0, 0xad6a022c,
             0x3c09a430, 0x8d2a0008, 0, 0x314a0001, 0xad6a0224,
             0x340a0088, 0xad8a0010]
    return code


def bus_stats(output):
    line, = [s for s in output.splitlines() if s.startswith('BUS ')]
    beats, partial, queued, fills, writebacks = map(int, line.split()[1:])
    if min(beats, partial, queued, fills, writebacks) < 0 or partial > beats:
        raise ValueError('Invalid bus counts')
    return dict(sp_beats=beats, before_completion=partial, queued=queued, fills=fills, writebacks=writebacks)


def chain_stats(output):
    line, = [s for s in output.splitlines() if s.startswith('CHAIN ')]
    steps, depth, hits = map(int, line.split()[1:])
    if not (0 <= hits <= steps and 0 <= depth <= 32
            and (depth == 0 if not steps else 2 <= depth <= steps + 1)):
        raise ValueError('Invalid instruction chain counts')
    return dict(steps=steps, depth=depth, hits=hits)


def lowered(output):
    record, = [line for line in output.splitlines() if line.startswith('LOWERED ')]
    fields = ('loads', 'stores', 'mapped_data', 'mapped_blocks', 'fp')
    counts = dict(zip(fields, map(int, record.split()[1:]), strict=True))
    if min(counts.values()) < 0 or counts['mapped_data'] > counts['loads'] + counts['stores']:
        raise ValueError('Invalid translated operation counts')
    return counts


def run(exe, root, mb, restore=False, delayed=False, *, expect_refusal=False, denial=False, expected_dp=1, raster_draws=1):
    (root / '.cartello-test').touch()
    env = dict(HOME=str(root), PATH='/usr/bin:/bin', CARTELLO_TEST_DATA=str(root),
               TMPDIR=tempfile.gettempdir(), CARTELLO_TEST_BEHAVIOR=str(FIELDS),
               CARTELLO_TEST_METALLIB=str(exe.parent / 'probe.metallib'))
    if os.getenv('MTL_DEBUG_LAYER') == '1':
        env.update(MTL_DEBUG_LAYER='1', MTL_SHADER_VALIDATION='0')
    if delayed:
        env['CARTELLO_TEST_GPU_DELAY'] = '1'
    if restore or expect_refusal:
        env['CARTELLO_TEST_RESTORE'] = '1'
    started = time.monotonic()
    result = subprocess.run([exe, str(mb)], env=env, cwd=root, check=True,
                            stdout=subprocess.PIPE, text=True, timeout=45)
    elapsed = time.monotonic() - started
    if (root / 'fixture.zip').exists():
        return
    refusals = result.stdout.splitlines().count('CHECKPOINT unavailable renderer state')
    if refusals != int(expect_refusal) or (expect_refusal and (root / 'checkpoint.zip').exists()):
        raise ValueError('Unexpected checkpoint result or unsupported slot written')
    if result.stdout.splitlines().count('METAL delayed submission') != int(delayed)*raster_draws:
        raise ValueError('Unexpected Metal queue delay count')
    record, = [line for line in result.stdout.splitlines() if line.startswith('NATIVE ')]
    builds, hits, scalar, dp, loads, dma, rsp, translated, longest, hazards = map(int, record.split()[1:])
    counts = lowered(result.stdout)
    chains = chain_stats(result.stdout)
    bus = bus_stats(result.stdout)
    if (scalar < 1 or dp != expected_dp or loads != int(restore)
            or result.stdout.splitlines().count('EXECUTION scalar fallback') != int(denial)):
        raise ValueError(f'Incomplete guest execution: {record}')
    if denial:
        if any((builds, hits, translated, longest, *counts.values(), *chains.values())):
            raise ValueError('JIT-denied worker used native code')
    elif min(builds, hits, translated) < 1 or not 2 <= longest <= 8:
        raise ValueError(f'Missing translated execution: {record}')
    schedule = schedule_stats(result.stdout, rsp)
    return dict(compiled=builds, delayed=delayed, refused=refusals, reused=hits, interpreted=scalar, dp=dp, restored=loads,
                dma=dma, rsp=rsp, translated=translated, longest=longest, hazards=hazards, lowered=counts, chains=chains, bus=bus, schedule=schedule, grants=grant_stats(result.stdout, schedule), worker_seconds=round(elapsed, 3))


def check_fixture(exe, mb):
    with TemporaryDirectory() as name:
        root = Path(name)
        original, members = fixture(mb)
        (root / 'test.z64').write_bytes(video_test(fill=True))
        (root / 'fixture.zip').write_bytes(original.read_bytes())
        run(exe, root, mb)
        saved = read_state(root / 'roundtrip.zip', mb)
        for member in ('saves', 'rdp_state', 'ra_state'):
            if saved[member] != members[member]:
                raise ValueError('v1 roundtrip changed ' + member)
        print(f'Native v1 {mb} MiB read, rewrite and reload passed', flush=True)


def triangle_test(overlap=False, mode=None):
    """Exercise an isolated one-cycle raster mode after a full RGBA32 clear."""
    # Major edge x=32. The other edge changes slope at y=112.
    # Signed 16.16 edge coordinates and gradients, signed 12.2 scanlines.
    words = [0xff18013f, 0x00100000, 0xed000000, 0x005003c0, 0xef300000, 0,
             0xf7000000, 0x193754ff, 0xf64fc3bc, 0, 0xe7000000, 0,
             0xff18013f, 0x00100000, 0xef000000, 0x804c0200, 0xf9000000, 0xe83628ff,
             0xc8800300, 0x01c00080, 192 << 16, (-2 << 16) & 0xffffffff,
             32 << 16, 0, 112 << 16, 1 << 16, 0xe7000000, 0, 0xe9000000, 0]
    if overlap or mode == 'depth':
        # The second primitive has its major edge on the right. The green
        # face must replace only its own samples, including the overlap.
        words[-2:-2] = [0xf9000000, 0x38d8b8ff, 0xc8000300, 0x01c00080,
                        80 << 16, 2 << 16, 240 << 16, 0, 160 << 16, 0xffff0000,
                        0xe7000000, 0]
    setup, markers = [], []
    if mode == 'coverage':
        # Antialiasing enabled with clamped coverage and no image read.
        words[15] = 0x804c0008
    elif mode == 'depth':
        # Initialize the Z image to the maximum compressed value. Seed a
        # near primitive, then a farther one that fails only in the overlap.
        setup = [0x3c09a018, 0x3c0aa01a, 0x354a5800, 0x3c0bfffc, 0x356bfffc,
                 0xad2b0000, 0x25290004, 0x152afffd, 0]
        words[15] |= 0x34
        words[28:28] = [0xee000000, 0x68000001]
        words[16:16] = [0xfe000000, 0x00180000, 0xee000000, 0x10000001]
        # Read two adjacent depth values per LW at y=112. Write into
        # the color image, so a comparison includes the guest-visible Zs.
        markers = [0x3c09a019, 0x3c0aa010]
        for i, x in enumerate((8, 48, 128, 224)):
            markers += [0x8d2b1800 + x*2, 0, 0xad4b0004 + 4*i]
    elif mode == 'texture':
        # RGBA5551, line stride two 64-bit words. Distinct even and odd
        # rows expose halfword order, line swaps and addressing errors.
        setup = [0x3c09a018]
        for i in range(32):
            hi = (((i*2) * 0x863) & 0xfffe) | 1
            lo = (((i*2+1) * 0x863) & 0xfffe) | 1
            setup += [0x3c0a0000 | hi, 0x354a0000 | lo, 0xad2a0000 | i*4]
        end = (7 << 14) | (7 << 2)
        words[14:-2] = [
            0xef000c00, 0x200, 0xfcffffff, 0xfffcf279,
            0xfd100007, 0x00180000, 0xf5100400, 0x07000000,
            0xe6000000, 0, 0xf4000000, 0x07000000 | end,
            0xe7000000, 0, 0xf5100400, 0, 0xf2000000, end,
            0xe4000000 | (24 << 14) | (16 << 2), (16 << 14) | (8 << 2),
            0, 0x04000400, 0xe7000000, 0]
    return video_test(clipped32=True, commands=words, before_dp=setup, before_vi=markers, enable_last=mode == 'texture')


# Leave 80..107 for timer_probe. These words must occur in ares before
# comparing the entire raw and expanded surfaces with the candidate.
EXTENSION = 128
EXPECTED = (
    0xffffff89, 0xcdef, 0x8900cdef, 0x89abcdef, 0x8900cdef, 0x89abcdef,
    1, 0x89abcdf0, 0x89abcdf0, 0x1357, 9, 0x2468, 15,
    0x3f800000, 0x1004, 0x3f800000, 0x1005, 0x3f800001, 0x1006, 0x3f800000, 0x1007,
    2, 0x00800000,
    3, 5, 0x80000014, 0x801b0100, 0x3c, 0x801b010c, 5, 0x40400000, 0x8400,
    0x23456789, 0xfe234567, 0x89000000, 0x89234567, 0x89abcdef, 0xfe000000,
    0xfffffffd, 0xfffffffe, 0xffffffab, 0xffffffff,
)


def translation_program():
    # t3 is the alternate surface. Store results through its uncached alias.
    code = []
    count = 0

    def record(reg):
        nonlocal count
        code.extend([0, 0xad600000 | reg << 16 | (EXTENSION + 4*count)])
        count += 1

    # One cached line. Check byte order, sign, untouched neighbors, 64-bit
    # halves and a round trip through both FPR transfer widths.
    code += [0x3c09801e, 0x3c0a89ab, 0x354acdef, 0xad2a0000, 0x812c0000]
    record(12)
    code += [0x952c0002]
    record(12)
    code += [0xa1200001, 0x8d2c0000]
    record(12)
    code += [0xad2a0004, 0xdd2c0000, 0, 0xfd2c0008, 0x8d2c000c]
    record(12)
    code += [0xd52a0008, 0, 0xf52a0000, 0x8d2c0000]
    record(12)
    code += [0xc52c0004, 0, 0xe52c0008, 0x8d2c0008]
    record(12)
    # LL/SC, then access the same physical line through a TLB mapping.
    code += [0xc12c0004, 0, 0x258c0001, 0xe12c0004]
    record(12)
    code += [0x8d2c0004]
    record(12)

    for index, (segment, lo, data) in enumerate(((0xa01e, 0x781f, 0x1357), (0xa01f, 0x7c1f, 0x2468))):
        # Two physical pages, same virtual data and function. Change only
        # the mapping between calls. Both caches must check physical tags.
        code += [0x3c090000 | segment]
        body = [0x24020001, 0x24420005, 0x24420003 + index*6, 0x03e00008, 0]
        for i, word in enumerate(body):
            code += [0x3c0a0000 | word >> 16, 0x354a0000 | (word & 65535), 0xad2a0040 | i*4]
        code += [0x3c0a0040, 0x408a5000, 0x340a0000 | lo, 0x408a1000, 0x40801800,
                 0x40800000, 0x40802800, 0, 0, 0, 0x42000002, 0, 0, 0, 0x3c090040]
        if not index:
            code += [0x8d2c0004, 0, 0x8d2c0004]
            record(12)
        code += [0x340a0000 | data, 0xad2a0000, 0xad2a0000, 0x8d2c0000, 0, 0x8d2c0000]
        record(12)
        code += [0x352a0040, 0x0140f809, 0]
        record(2)

    # Halfway addition under each rounding mode. Observe the raw result,
    # Inexact cause and sticky flag. Then widen, add, convert and compare.
    code += [0x3c093f80, 0x44890000, 0x3c093380, 0x44891000]
    for mode in range(4):
        code += [0x34090000 | mode, 0x44c9f800, 0, 0, 0x46020100, 0x44092000]
        record(9)
        code += [0x444af800]
        record(10)
    code += [0x44c0f800, 0, 0, 0x46000121, 0x46242180, 0x46203224, 0x44094000]
    record(9)
    code += [0x4626203c, 0, 0x444af800]
    record(10)
    # Cached load/use/back edge with a store in the slot. Three ordinary
    # iterations write 3. Three likely iterations finish at 5, not 6.
    code += [0x3c0e801e, 0x25ce0020, 0xadc00000]
    for branch in (0x1de0fffc, 0x5de0fffc):
        code += [0x240f0003, 0x8dcc0000, 0x258c0001, 0x25efffff, branch,
                 0xadcc0000, 0x8dcc0000]
        record(12)

    # Reuse the installed exception handler. An unaligned store in a delay
    # slot must not dirty any bytes. An enabled divide by zero must not
    # replace the sentinel in f4. Capture BD/ExcCode and EPC for both.
    code += [0x25700000 | (EXTENSION + count*4), 0x24120008,
             0x3c0a4040, 0x448a2000, 0x44801000, 0x340a0400, 0x44caf800, 0, 0]
    faults = [0x10000001, 0xadc00001, 0x24120004, 0x46020103, 0, 0x03e00008, 0]
    code += [0x3c09a01b, 0x3c0a801b]
    for i, word in enumerate(faults):
        code += [0x3c0c0000 | word >> 16, 0x358c0000 | (word & 65535), 0xad2c0100 | i*4]
    code += [0xbd500100, 0x354a0100, 0x0140f809, 0]
    count += 4
    code += [0x8dcc0000]
    record(12)
    code += [0x44092000]
    record(9)
    code += [0x444af800]
    record(10)
    code += [0x44c0f800, 0, 0]
    # Across word and doubleword boundaries. Merging the second pair
    # uses the bytes written by the first pair. Observe both neighbors.
    code += [0x3c090123, 0x35294567, 0xadc90000,
             0x3c0989ab, 0x3529cdef, 0xadc90004,
             0x3c09fedc, 0x3529ba98, 0xadc90008, 0xadc0000c,
             0x89cc0001, 0x99cc0004, 0, 0xa9cc0009, 0xb9cc000c]
    record(12)
    for offset in (8, 12):
        code += [0x8dcc0000 | offset]
        record(12)
    code += [0x69cc0001, 0x6dcc0008, 0, 0xb1cc0005, 0xb5cc000c]
    for offset in (4, 8, 12):
        code += [0x8dcc0000 | offset]
        record(12)

    # Signed quotient/remainder followed by a full 128-bit product.
    code += [0x2409ffef, 0x240a0005]
    for function in (26, 28):
        code += [0x012a0000 | function, 0x00006012, 0x00006810]
        record(12)
        record(13)
    if count != len(EXPECTED):
        raise ValueError('Incomplete memory/COP1 program')
    return code


def mixed_test(prefix=(), *, poll_line=256):
    # Continue accessing the remapped page and evolving an FPR on every
    # controller poll. The alternate surface exposes their combination
    # both before and after the disk restore at field 45.
    per_poll = [0x3c130040, 0x8e740000, 0x46002100, 0x44152000, 0,
                0x0295a026, 0x3c13a014, 0xae740140]
    return controller_test(after_blue=[*prefix, *exercise()], per_poll=per_poll, poll_line=poll_line)


def exercise():
    """Write observable CPU, SP and COP1 results into the second surface before VI."""
    # A cached function returns a value. Patch via the uncached alias, hit
    # invalidate, then call again. The three words occupy one I-cache line.
    code = [0x3c09a01b, 0x3c0a801b, 0x3c0ba014, 0x3c0c03e0, 0x358c0008,
            0xad2c0004, 0xad200008]
    for index, value in enumerate((0x1234, 0x4567)):
        code += [0x3c0c3402, 0x358c0000 | value, 0xad2c0000, 0xbd500000,
                 0x0140f809, 0, 0xad620000 | (4*index)]

    # COP1 single precision 1.5 * 2.0, store raw bits at blue + 8.
    code += [0x3c092400, 0x40896000, 0, 0, 0, 0x44c0f800,
             0x3c093fc0, 0x44890000, 0x3c094000, 0x44891000,
             0x46020102, 0x44092000, 0, 0xad690008]

    # Upload a real RSP program via DMA. Double 0x1234 in vector lane zero,
    # read the lane back and store to DMEM, then break with MI.SP enabled.
    ucode = [0x34011234, 0x48810800, 0, 0x4a010890, 0, 0, 0, 0x48021000,
             0, 0xac020000, 0xac000004,
             0x3c013402, 0x3421789a, 0xac010008, 0x3c0103e0, 0x34210008,
             0xac01000c, 0x0000000d, 0]
    code += [0x3c09a01c]
    for i, word in enumerate(ucode):
        code += [0x3c0a0000 | word >> 16, 0x354a0000 | (word & 65535), 0xad2a0000 | i*4]
    wait_dma = [0x8d2a0018, 0, 0x1540fffd, 0]
    code += [0x3c09a404, 0x340a1000, 0xad2a0000, 0x3c0a001c, 0xad2a0004,
             0x340a0000 | (len(ucode)*4-1), 0xad2a0008, *wait_dma,
             0x3c0aa408, 0xad400000, 0x340a010d, 0xad2a0010,
             0x8d2a0010, 0, 0x314a0002, 0x1140fffc, 0,
             0x3c0aa430, 0x8d4c0008, 0, 0x318c0001, 0xad6c000c,
             0x340a0088, 0xad2a0010,
             0xad200000, 0x3c0a001d, 0xad2a0004, 0x340a0007, 0xad2a000c,
             *wait_dma, 0x3c09a01d, 0x8d2a0000, 0, 0xad6a0010]
    # The RSP also produced a replacement return instruction pair. DMA
    # directly over the cached function, invalidate and execute a third time.
    code += [0x3c09a404, 0x340a0008, 0xad2a0000, 0x3c0a001b, 0xad2a0004,
             0x340a0007, 0xad2a000c, *wait_dma, 0x3c0a801b, 0xbd500000,
             0x0140f809, 0, 0xad620018]
    # FullSync must have raised MI.DP by the time the guest finishes the
    # blue surface. Record it before clearing the interrupt.
    code += [0x3c09a430, 0x8d2a0008, 0, 0x314a0020, 0xad6a0014,
             0x340a0800, 0xad2a0000, 0x3c08a440]
    # Shift by 35 mod 32, then ADD/ADDI/DADDI/DSUB/DADD/SUB. TEQ and
    # TNEI must not fire. BLTZL annuls the add, BGEZ executes its delay slot.
    code += [0x2409ff80, 0x340a0023, 0x01496007, 0xad6c001c, 0x000968c3,
             0x018d6020, 0x218c002a, 0x658c0002, 0x018d602e, 0x018d602c,
             0x018d6022, 0x018d0034, 0x058e001c, 0x05820001, 0x258c0001,
             0x05810002, 0x258c0005, 0x258c0001, 0xad6c0020]
    # Interrupts remain masked. Match a nonzero Compare, rewrite Count
    # while IP7 is pending, acknowledge with Compare, then sample again.
    code += [0x340a0040, 0x408a5800, 0x340a0030, 0x408a4800, *([0]*64),
             0x40096800, 0, 0x31298000, 0xad690024,
             0x408a4800, 0, 0, 0x40096800, 0, 0x31298000, 0xad690028,
             0x3c0a4000, 0x408a5800, 0, 0, 0x40096800, 0, 0x31298000, 0xad69002c]
    # Install a small exception handler at the general vector. Sample BD,
    # exception code and full EPC, then return past the faulting instruction
    # (or the branch and its delay slot). s0 advances to the next marker.
    handler = [0x401a6800, 0x401b7000, 0x0351d024, 0xae1a0000, 0xae1b0004,
               0x26100008, 0x0372d821, 0x409b7000, 0, 0, 0, 0x42000018, 0]
    # A cached ADDI after two ALU ops overflows in place. A taken BEQ
    # then raises a TEQ in the delay slot. Neither fault can be replayed.
    faults = [0x3c0c7fff, 0x358cffff, 0x218c0001, 0xad6c0040,
              0x24120008, 0x10000001, 0x018c0034, 0, 0x03e00008, 0]
    for segment, offset, block in [(0xa000, 0x180, handler), (0xa01b, 0x40, faults)]:
        code += [0x3c090000 | segment, 0x3c0a0000 | (segment & 0xdfff)]
        for i, word in enumerate(block):
            code += [0x3c0c0000 | word >> 16, 0x358c0000 | (word & 65535),
                     0xad2c0000 | (offset + i*4)]
        for line in range(offset, offset + len(block)*4, 32):
            code += [0xbd500000 | line]
    code += [0x25700030, 0x3c118000, 0x3631007c, 0x24120004,
             0x354a0040, 0x0140f809, 0, 0x3c08a440]
    return code + translation_program()


DMA_MARKERS = (0x101, 0x202, 0x303, 0x404, 0x505, 0x606, 0x707, 0x7777)


def dma_program():
    """Copy two 128-byte rows through DMEM and sample the returned data."""
    code = [0x3c09a018, 0x3c0ba014, 0x3c0ca404]
    # The first beat wraps from 0xff8 to zero. The 16-byte gap contains
    # poison. Preserve a guard just beyond the contiguous output.
    for offset, value in [(0, 0x101), (4, 0x202), (8, 0x303), (124, 0x404),
                          (128, 0xbad), (144, 0x505), (148, 0x606), (268, 0x707),
                          (0x1100, 0x7777)]:
        code += [0x340a0000 | value, 0xad2a0000 | offset]
    # Stage the second transfer without waiting between length writes.
    code += [0x340a0ff8, 0xad8a0000, 0x3c0a0018, 0xad8a0004,
             0x3c0a0100, 0x354a107f, 0xad8a0008,
             0x340a0ff8, 0xad8a0000, 0x3c0a0018, 0x354a1000, 0xad8a0004,
             0x340a00ff, 0xad8a000c, 0x8d8a0018, 0, 0x1540fffd, 0]
    for i, offset in enumerate((0, 4, 8, 124, 128, 132, 252, 256)):
        code += [0x8d2a1000 | offset, 0, 0xad6a0200 | (4*i)]
    return code


MARKERS = struct.pack('<17I', 0x1234, 0x4567, 0x40400000, 1, 0x2468, 32, 0x789a,
                      0xfffffff0, 33, 0x8000, 0x8000, 0,
                      0x30, 0x801b0048, 0x80000034, 0x801b0054, 0x7fffffff)


def capture(tools, rom, pad, mb, bpp, case, verify_tap, filtered=None):
    exe, driver, _ = tools
    with TemporaryDirectory() as name:
        root = Path(name)
        (root / 'test.z64').write_bytes(rom)
        (root / 'pad.bin').write_bytes(pad)
        result = subprocess.run([exe, root / 'test.z64', root / 'pad.bin', str(mb), '--display' if case in ext.DISPLAYS else '--surface'],
                                cwd=root, env=dict(HOME=name, TMPDIR=name, PATH='/usr/bin:/bin',
                                                   GRANITE_VULKAN_LIBRARY=str(driver)),
                                capture_output=True, timeout=90)
        if (result.returncode or b'invalid IPL2 checksum' in result.stdout + result.stderr or
                b'Vulkan Enabled: using paraLLEl-RDP' not in result.stderr or b'No RDP rendering' in result.stderr):
            raise ValueError(f'Invalid ares run {result.returncode}: {result.stderr[-400:]}')
        lines = [s for s in result.stdout.decode(errors='replace').splitlines()
                 if s.startswith(('V ', 'P ', 'R ', 'OK '))]
        region = 'PAL' if case == 'pal' else 'NTSC'
        rows = parse(lines, pad, region, mb, source='ares')
        if verify_tap:
            from compare import capture as normal_capture
            if normal_capture('ares', rom, pad, region, mb, tools) != rows:
                raise ValueError('Source tap changed visible ares behavior')
        events = [s for s in lines if s.startswith(('V ', 'P '))]
        data = (root / 'surface.bin').read_bytes()
        if len(data) != FIELDS * PIXELS * bpp:
            raise ValueError('Truncated ares source')
        if case in raster.CASES:
            raster.check(case, data)
            if case in ext.DISPLAYS:
                if any(row['vi'][3] != int(case == 'interlace' or case in raster.pipeline.FIELD) for row in rows):
                    raise ValueError('Unexpected VI serrate setting')
                vi = (root/'filtered.bin').read_bytes()
                height = 288 if case == "pal" else 240
                stride = 12 + 640*height*4
                if len(vi) != len(ext.FIELDS)*stride or any(
                        struct.unpack_from('<3I', vi, i*stride) != (field,640,height)
                        or len(set(struct.iter_unpack('<I', vi[i*stride+12:(i+1)*stride]))) < 32
                        for i, field in enumerate(ext.FIELDS)):
                    raise ValueError('Missing or empty ares VI samples')
                if case in raster.pipeline.FIELD:
                    if any(row['vi'][0] != 0x100000+(i&1)*1280 for i,row in enumerate(rows)):
                        raise ValueError('Unexpected VI origin or parity')
                    if vi[12:stride] == vi[stride+12:2*stride]:
                        raise ValueError('Identical fields after VI origin change')
                if case == 'hidden':
                    at = 12 + 4*(640*33+224)
                    if vi[at:at+4] != bytes.fromhex('2e1eceff'):
                        raise ValueError('Missing coverage reconstruction at the partial edge')
                if filtered is not None:
                    filtered.extend(vi)
        elif case == 'meters':
            if rows[-1]['polls'] != FIELDS - 1 or sum(r['ai'][0] for r in rows) != 2 * (FIELDS - 1):
                raise ValueError('Missing SI or AI activity in DP probe')
        elif bpp == 2:
            if rows[-1]['polls'] != FIELDS-1 or sum(r['ai'][0] for r in rows) != 2*(FIELDS-1):
                raise ValueError('Missing SI or AI activity')
            markers = data[24*PIXELS*2:24*PIXELS*2 + len(MARKERS)]
            if markers != MARKERS:
                raise ValueError(f'Guest markers missing in ares: {markers.hex()}')
            if case == 'scheduler':
                markers = struct.unpack_from('<4I', data, 24*PIXELS*2+0x220)
                if markers != (0x1289, 1, 0x55, int.from_bytes(rom[32:36], 'big')):
                    raise ValueError(f'Unexpected ares RSP scheduling markers {markers}')
            if case == 'dma':
                copied = struct.unpack_from('<8I', data, 24*PIXELS*2+0x200)
                if copied != DMA_MARKERS:
                    raise ValueError(f'Unexpected ares SP copy {copied}')
            for field in (24, 80):
                value, = struct.unpack_from('<I', data, field*PIXELS*2+0x140)
                bits, = struct.unpack('<I', struct.pack('<f', 3 + field))
                if value != bits ^ 0x2468:
                    raise ValueError(f'Unexpected mapped COP1 result at field {field}: {value:#x}')
            values = struct.unpack_from(f'<{len(EXPECTED)}I', data, 24*PIXELS*2+EXTENSION)
            if values != EXPECTED:
                mismatch = [(i, hex(a), hex(b)) for i, (a,b) in enumerate(zip(values, EXPECTED)) if a != b]
                raise ValueError(f'Memory/COP1 markers in ares (index, observed, expected): {mismatch}')
        elif case in ('coverage','texture','depth'):
            def sample(x, y):
                return struct.unpack_from('<I', data, 4*(y*320+x))[0]
            if case == 'coverage':
                values = tuple(sample(x, y) & 255 for x, y in ((112,32), (190,112), (191,112), (48,112)))
                if values != (0x20, 0xc0, 0x40, 0xe0):
                    raise ValueError(f'Missing partial coverage in ares {values}')
            if case == 'depth':
                markers = struct.unpack_from('<4I', data, 4)
                if markers != (0xfffcfffc, 0x08000800, 0x08000800, 0x50005000) or (
                        sample(128,112), sample(224,112)) != (0xe83828e0,0x38d8b8e0):
                    raise ValueError(f'Unexpected Z readback or depth ordering in ares {markers}')
            if case == 'texture':
                values = tuple(sample(x, y) for x, y in ((17,8), (16,9), (23,15), (24,15)))
                if values != (0x08088ce0, 0x426363e0, 0x100878e0, 0x193754ff):
                    raise ValueError(f'Missing even or odd TMEM rows in ares {values}')
        elif case == 'overlap':
            def color(x, y):
                return struct.unpack_from('<I', data, 4*(y*320+x))[0]
            if (color(8, 112), color(48, 112), color(128, 112), color(224, 112)) != (
                    0x193754ff, 0xe83828e0, 0x38d8b8e0, 0x38d8b8e0):
                raise ValueError('Missing or misordered ares primitives')
        elif case == 'triangle':
            if len(set(struct.iter_unpack('<I', data[:PIXELS*4]))) < 2:
                raise ValueError('Missing primitive in ares')
        elif data[:4] != struct.pack('<I', 0x3699cbff) or data[4:8] != bytes(4):
            raise ValueError('Clipped readback marker missing')
        return events, data


def pixel(v):
    return bytes(((c << 3) | (c >> 2)) for c in ((v >> 11) & 31, (v >> 6) & 31, (v >> 1) & 31)) + b'\xff'


@lru_cache(maxsize=4)
def expand(data, bpp):
    if bpp == 4:
        output = bytearray(len(data))
        output[::4], output[1::4], output[2::4] = data[3::4], data[2::4], data[1::4]
        output[3::4] = bytes([255]) * (len(data)//4)
        return bytes(output)
    return b''.join(pixel(pair >> 16) + pixel(pair & 65535) for pair, in struct.iter_unpack('<I', data))


def check_surfaces(root, expected, bpp):
    with (root / 'surface.bin').open('rb') as raw, (root / 'rgba.bin').open('rb') as rgba:
        for field in range(FIELDS):
            data = expected[bpp*PIXELS*field:bpp*PIXELS*(field+1)]
            for label, actual, want in [('guest', raw.read(PIXELS*bpp), data),
                                        ('Metal', rgba.read(PIXELS*4), expand(data, bpp))]:
                if len(actual) != len(want):
                    raise ValueError(f'Truncated {label} surface')
                if actual != want:
                    at = next(i for i, value in enumerate(actual) if value != want[i])
                    raise ValueError(f'{label} VI {field} byte {at}: {actual[at:at+8].hex()} != {want[at:at+8].hex()}')
        if raw.read(1) or rgba.read(1):
            raise ValueError('Extra data after last field')


def public_reader(rom, mb, checkpoint):
    """Check only the public slot codec. No images, timings or behavior baselines."""
    from graphics import run as read_and_save
    from qualification import FILL, MUTATION
    from save_compatibility import PUBLIC

    with TemporaryDirectory() as name:
        root = Path(name)
        (root / '.cartello-test').touch()
        game = root / 'test.z64'
        game.write_bytes(rom)
        title = rom[32:52].decode('ascii').strip(' \0')
        if title != 'CARTELLO VIDEO TEST':
            raise ValueError('Unexpected generated test title')
        slot = root / 'data/states' / f'{title}-{sha(rom).upper()}.state0'
        slot.parent.mkdir(parents=True)
        with ZipFile(checkpoint) as archive:
            entries = {key: archive.read(key) for key in archive.namelist()}
        if entries['device'].count(FILL) != 1:
            raise ValueError('Unexpected native slot RAM')
        entries['device'] = entries['device'].replace(FILL, MUTATION)
        entries['ra_state'] = b'opaque progress\x00\xff'
        with ZipFile(slot, 'x') as archive:
            for key, data in entries.items():
                archive.writestr(key, data)
        original = sha(slot.read_bytes())
        result = read_and_save(PUBLIC, game, 'kosmickrisp', root, fields=95, readback=False, save=True,
                               load=True, extra={'CARTELLO_TEST_4MB': '1'} if mb == 4 else {})
        if result['load_count'] != 1 or result['failed_loads'] or sha(slot.read_bytes()) == original:
            raise ValueError('Public player did not read and rewrite the native slot')
        rewritten = read_state(slot, mb)
        for key in ('rdp_state', 'ra_state', 'saves'):
            if entries[key] != rewritten[key]:
                raise ValueError('Public codec changed ' + key)
        print(f'Public reader accepted native v1 {mb} MiB slot', flush=True)


def check_full_fill_v1(saved, device, mb):
    """Predict the entire v1 envelope for the three mixed-test guests."""
    from qualification import FILL
    _, members = fixture(mb)
    expected = bytearray(members['rdp_state'])
    busy = 0x40000 + 48
    hidden = 0x40000 + 80 + 4096
    size = mb << 20
    end = hidden + size // 2
    if len(saved) != len(expected) or not any(saved[busy:busy+8]):
        raise ValueError('Wrong v1 length or busy time')
    expected[busy:busy+8] = saved[busy:busy+8]

    # The unique 320x240 fill in this generated program is at 0x100000.
    # The Postcard length prefix is a varint. CPU state before it varies.
    start = device.find(FILL) - 0x100000
    if (start < 4 or device.count(FILL) != 1
            or device[start-4:start] != bytes((0x80, 0x80, 0x80, mb >> 1))):
        raise ValueError('Missing v1 generated RAM')
    ram = device[start:start+size]
    if (len(ram) != size or ram[:4] != struct.pack('<I', 0x12345678)
            or ram[0x180:0x188] != struct.pack('<II', 0x401a6800, 0x401b7000)
            or any(ram[p:p+4] != struct.pack('<I', size) for p in (0x318, 0x3f0))):
        raise ValueError('Unexpected boot or exception-vector memory')

    # The pinned IPL3 probes word zero and clears from 0x400. exercise()
    # writes the 13-word exception handler. Untouched boot lanes retain
    # the fixture's initial value, including the two handoff locations.
    # Both fill colors have bit 0 set. All other writers are CPU or DMA.
    # In v1 each little-endian halfword has one corresponding hidden byte.
    mirror = bytes(3 * (b & 1) for b in range(256))
    for lo, hi in ((0, 4), (0x180, 0x180 + 13*4), (0x400, size)):
        expected[hidden+lo//2:hidden+hi//2] = ram[lo:hi:2].translate(mirror)
    if saved != expected:
        at = next(i for i, (a,b) in enumerate(zip(saved, expected, strict=True)) if a != b)
        part = 'hidden coverage' if hidden <= at < end else 'renderer layout'
        raise ValueError(f'Generated full-fill v1 {part} mismatch at {at:#x}')


def compare_pair(exe, tools, rom, pad, mb, restore, bpp, case, verify_tap=False, delayed=False):
    display = bytearray()
    events, source = capture(tools, rom, pad, mb, bpp, case, verify_tap, display)
    with TemporaryDirectory() as name:
        root = Path(name)
        (root / 'test.z64').write_bytes(rom)
        (root / 'pad.bin').write_bytes(pad)
        stats = run(exe, root, mb, restore, delayed,
                    expected_dp=2 if case in ('reuse','resume') else 1, raster_draws=ext.targets.PASSES.get(case, 2 if case == 'resume' else 1),
                    expect_refusal=delayed and case in ('triangle','overlap','texture','coverage','depth',*raster.CASES))
        if bpp == 4 or case in ext.HALF:
            # The early load at byte 0x2840 reads an even row in either
            # packing mode. Only a writer covering that row may stall it.
            expected_hazards = 0 if case in ('field-odd', 'half-odd') else 1
            if stats['hazards'] != expected_hazards:
                raise ValueError(f"Wrong early CPU joins {stats['hazards']} != {expected_hazards}")
        if bpp == 2 and case not in ext.HALF and (stats['rsp'] < 18 or stats['dma'] < 3):
            raise ValueError('Incomplete SP execution')
        if case == 'dma':
            bus = stats['bus']
            if not (bus['queued'] and bus['before_completion'] and stats['chains']['hits']):
                raise ValueError('SP queue, incremental transfer or instruction links inactive')
        if case == 'scheduler':
            schedule = stats['schedule']
            if not stats['grants']['local'] or not all(stats['grants']['served'].values()):
                raise ValueError(f"Missing DMA or local overlap {stats['grants']}")
            if not all(schedule[name] for name in ('restarts', 'posted', 'dual', 'idle', 'overlap')):
                raise ValueError(f'RSP and DMA overlap was not exercised {schedule}')
        if case in ('mixed', 'dma', 'scheduler'):
            # Every poll must execute native COP1. One load can miss in
            # the host translation table on first use and again on restore.
            counts = stats['lowered']
            if (min(counts.values()) == 0 or counts['mapped_blocks'] < 2
                    or counts['fp'] < FIELDS - 1 or counts['mapped_data'] < FIELDS - 3):
                raise ValueError(f"Missing translated guest paths {counts}")
        actual = (root / 'behavior.txt').read_text().splitlines()
        if events != actual:
            at = next((i for i, pair in enumerate(zip(events, actual)) if pair[0] != pair[1]),
                      min(len(events), len(actual)))
            raise ValueError(f'VI/SI/AI event {at}: native {actual[at:at+2]}, ares {events[at:at+2]}')
        check_surfaces(root, source, bpp)
        if display:
            rendered = (root/'filtered.bin').read_bytes()
            if rendered != display:
                at = next((i for i, (a,b) in enumerate(zip(rendered, display)) if a != b),
                          min(len(rendered), len(display)))
                raise ValueError(f'Filtered VI byte {at} differs from ares')
            stats['filtered'] = sha(rendered)
        if restore:
            with ZipFile(root / 'checkpoint.zip') as state:
                if sorted(state.namelist()) != ['device', 'ra_state', 'rdp_state', 'saves']:
                    raise ValueError('Unexpected save layout')
                if bpp == 2:
                    check_full_fill_v1(state.read('rdp_state'), state.read('device'), mb)
            if case == 'mixed' and os.getenv('CARTELLO_TEST_PUBLIC_CODEC') == '1':
                public_reader(rom, mb, root / 'checkpoint.zip')
        stats.update(case=case, memory=mb, bpp=bpp, fields=FIELDS, source=sha(source), events=sha('\n'.join(events).encode()))
        return stats


def check_denial(exe, tools, rom, pad, mb):
    # A fresh ares boot is the only comparison, even in the denial test.
    events, source = capture(tools, rom, pad, mb, 2, 'mixed', False)
    with TemporaryDirectory() as name:
        root = Path(name)
        (root / 'test.z64').write_bytes(rom)
        (root / 'pad.bin').write_bytes(pad)
        stats = run(exe, root, mb, restore=True, denial=True)
        if events != (root / 'behavior.txt').read_text().splitlines():
            raise ValueError('JIT denial changed VI, SI or AI behavior')
        check_surfaces(root, source, 2)
        print(json.dumps(dict(denied=mb, fields=FIELDS, source=sha(source), **stats)), flush=True)


def main():
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument('--jobs', type=int, default=1, choices=(1, 2, 3, 6),
                      help='Concurrent cold boots across up to two scenes. Use only for correctness checks.')
    jobs = args.parse_args().jobs
    tools = reference()
    rom = cartridge(mixed_test())
    dma = cartridge(mixed_test(dma_program()))
    scheduler = cartridge(mixed_test(scheduler_program()))
    clipped = cartridge(video_test(clipped32=True))
    triangle = cartridge(triangle_test())
    overlap = cartridge(triangle_test(overlap=True))
    draws = [(name, cartridge(triangle_test(mode=name)), 4)
             for name in ('coverage', 'depth', 'texture')]
    draws.extend((name, cartridge(raster.guest(name)), 2 if name in ext.HALF else 4)
                 for name in raster.CASES)
    pad = poll_script(FIELDS)
    with TemporaryDirectory() as name, ThreadPoolExecutor(max_workers=jobs) as pool:
        exe = build(Path(name))
        print('Worker', sha(exe.read_bytes()), 'Metal', sha((exe.parent / 'probe.metallib').read_bytes()),
              'ares', tools[2]['binary'], flush=True)
        denied = denied_copy(exe)
        for mb in (4, 8):
            check_boundaries(exe, rom, mb)
            check_fixture(exe, mb)
            check_denial(denied, tools, rom, pad, mb)
            mixed = None
            scenes = [('triangle', triangle, 4), ('overlap', overlap, 4), *draws,
                      ('mixed', rom, 2), ('dma', dma, 2), ('scheduler', scheduler, 2), ('clip', clipped, 4)]
            # Keep at most two scenes in flight. Each boot uses private processes
            # and data. Consume in scene order for the DMA and scheduler checks.
            width = 2 if jobs > RUNS else 1
            for offset in range(0, len(scenes), width):
                pending = []
                for case, image, bpp in scenes[offset:offset + width]:
                    trials = [pool.submit(compare_pair, exe, tools, image, pad, mb,
                                          i == 1 and case in ('mixed','dma','scheduler','clip'),
                                          bpp, case, verify_tap=i == 0, delayed=i == 2)
                              for i in range(RUNS)]
                    pending.append((case, trials))
                for case, trials in pending:
                    records = [trial.result() for trial in trials]
                    for row in records:
                        print(json.dumps(row), flush=True)
                    if case == 'mixed':
                        mixed = records
                    if case == 'scheduler':
                        for a, b in zip(mixed, records, strict=True):
                            if (b['dma'] != a['dma'] + 1 or b['bus']['sp_beats'] != a['bus']['sp_beats'] + 32
                                    or b['schedule']['overlap'] <= a['schedule']['overlap']):
                                raise ValueError('Missing concurrent SP task')
                    if case == 'dma':
                        # Startup runs its own DMA. Only the two extra 256-byte
                        # transfers in the prefix should add work to each boot.
                        for a, b in zip(mixed, records, strict=True):
                            if (b['dma'] != a['dma'] + 2
                                    or b['bus']['sp_beats'] != a['bus']['sp_beats'] + 64
                                    or b['bus']['queued'] != a['bus']['queued'] + 1):
                                raise ValueError('Missing queued pair in DMA prefix')
                    if len({(row['events'], row['source'], row.get('filtered')) for row in records}) != 1:
                        raise ValueError('Nondeterministic ares or native boot')
        if reference() != tools:
            raise ValueError('Reference changed')
        print('Native source pixels, unfiltered expansion, complete VI display fields, SI, AI and VI registers passed')


if __name__ == '__main__':
    main()
