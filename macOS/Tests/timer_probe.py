"""Isolate Compare=0 rollover on this worker and pinned ares. An inequality exits nonzero."""
from pathlib import Path
import struct
import tempfile

from native_player import (FIELDS, PIXELS, RUNS, build, capture, cartridge, mixed_test,
                           poll_script, reference, run)

OFFSET = 80
LABELS = ('boot_compare', 'initial_ip7', 'after_wrap', 'after_restore', 'after_ack',
          'nonzero_match', 'nonzero_restore', 'joint_ip7_ip0', 'clear_ip0',
          'second_ack', 'wrap_nonzero', 'final_ack')


def probe():
    # Keep VI disabled. t3 points at the alternate CPU surface. The normal
    # mixed program uses bytes 0..67 and 128 onward. It also restores the VI base register.
    code = [0x3c0ba014, 0x40095800, 0, 0xad690000 | OFFSET]

    def sample(i, mask=0x8000):
        code.extend([0x40096800, 0, 0x31290000 | mask, 0xad690000 | (OFFSET + 4*i)])

    sample(1)
    # Save the guest Count in t6. Explicitly write zero to Compare, then
    # count through zero. Sample before and after restoring Count.
    code += [0x400e4800, 0, 0x40805800, 0, 0, 0x240afffc, 0x408a4800, 0x340a0020, 0x254affff, 0x1540fffe, 0]
    sample(2)
    code += [0x408e4800, 0, 0, 0]
    sample(3)
    code += [0x40805800, 0, 0, 0]
    sample(4)
    # Positive control: a nonzero timer fires and can be acknowledged.
    code += [0x340a0040, 0x408a5800, 0x340a0030, 0x408a4800, 0x340a0040, 0x254affff, 0x1540fffe, 0]
    sample(5)
    # A real edge survives a Count write. With IE off, raise and lower
    # IP0 through Cause. Only a Compare write may clear the timer.
    code += [0x408e4800, 0, 0, 0]
    sample(6)
    code += [0x340a0100, 0x408a6800, 0, 0, 0]
    sample(7, 0x8100)
    code += [0x40806800, 0, 0, 0]
    sample(8, 0x8100)
    code += [0x40805800, 0, 0, 0]
    sample(9)
    # Cross zero en route to a positive Compare. Keep the target away
    # from the rollover itself and give both engines ample issue time.
    code += [0x340a0080, 0x408a5800, 0x240afffc, 0x408a4800,
             0x340a0080, 0x254affff, 0x1540fffe, 0]
    sample(10)
    code += [0x408e4800, 0, 0, 0, 0x40805800, 0, 0, 0]
    sample(11)
    return code


def read(data):
    if len(data) != FIELDS * PIXELS * 2:
        raise ValueError('Incomplete timer probe')
    values = struct.unpack_from(f'<{len(LABELS)}I', data, 24 * PIXELS * 2 + OFFSET)
    if (values[:2] != (0, 0) or values[2] not in (0, 0x8000) or values[2] != values[3]
            or values[4:] != (0, 0x8000, 0x8000, 0x8100, 0x8000, 0, 0x8000, 0)):
        raise ValueError(f'Invalid controls {values}')
    return values


def main():
    tools = reference()
    mismatch = False
    pad = poll_script(FIELDS)
    rom = cartridge(mixed_test(probe()))
    with tempfile.TemporaryDirectory() as folder:
        exe = build(Path(folder))
        for mb in (4, 8):
            pairs = set()
            for i in range(RUNS):
                _, data = capture(tools, rom, pad, mb, 2, 'mixed', i == 0)
                with tempfile.TemporaryDirectory() as tmp:
                    root = Path(tmp)
                    (root / 'test.z64').write_bytes(rom)
                    (root / 'pad.bin').write_bytes(pad)
                    run(exe, root, mb)
                    pairs.add((read(data), read((root / 'surface.bin').read_bytes())))
            if len(pairs) != 1:
                raise ValueError('Unstable timer observations')
            expected, actual = pairs.pop()
            print(mb, 'MiB', RUNS, 'boots each', flush=True)
            for name, a, b in zip(LABELS, expected, actual, strict=True):
                print(f'{name:14} ares={a:#010x} worker={b:#010x}', flush=True)
                mismatch |= a != b
    if reference() != tools:
        raise ValueError('Reference changed')
    if mismatch:
        raise SystemExit('Timer observations differ. Keep the console check open.')


if __name__ == '__main__':
    main()
