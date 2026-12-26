"""Generated guest Count probes for isolating cold-boot timing differences with pinned ares."""

import struct
import sys
from pathlib import Path
from tempfile import TemporaryDirectory

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "Tests"))
import native_player as player

OFFSET = 80
LENGTHS = (128, 1000, 2608, 32768)
LOOPS = {
    # First two instructions use the same issue slots. Only the dependency changes.
    # t4 is a cached pointer. t1 and t2 receive the results.
    "integer": (0x25890000, 0x258A0000, 0),
    "load": (0x8D890000, 0x258A0000, 0),
    "load_use": (0x8D890000, 0x252A0000, 0),
    "store": (0xAD800000, 0x258A0000, 0),
    "read_lines": (0x8D890000, 0x258A0000, 16),
    "write_lines": (0xAD800000, 0x258A0000, 16),
}
LABELS = (*LOOPS, *(f"pi_{length}" for length in LENGTHS))
MARKER = OFFSET + 4 * len(LABELS)


def guest():
    # A small table in the unused bytes of the alternate CPU surface, before VI enable.
    # Count deltas include the loop or register setup and the final status read.
    code = [0x3C0BA014]

    def measure(index, body):
        # MFC0 Count into t6 and t7 with an independent instruction after each read.
        # Unsigned word subtraction also works across rollover.
        code.extend([0x400E4800, 0, *body, 0x400F4800, 0, 0x01EE7823, 0xAD6F0000 | (OFFSET + index * 4)])

    for i, (a, b, stride) in enumerate(LOOPS.values()):
        # Warm the initial data line. Increment the pointer in the branch delay slot.
        code.extend([0x3C0C8026, 0x8D890000, 0x340D0400])
        measure(i, [a, b, 0x25ADFFFF, 0x15A0FFFC, 0x258C0000 | stride])
    code.extend([0x3C0DA460, 0x3C0C0024])
    for i, length in enumerate(LENGTHS, len(LOOPS)):
        # Read our generated cartridge at offset zero. Wait for PI idle, then acknowledge.
        code.extend([0x3C091000, 0x340A0000 | (length - 1)])
        measure(i, [0xADAC0000, 0xADA90004, 0xADAA000C, 0x8DA90010, 0, 0x31290003, 0x1520FFFC, 0])
        code.extend([0x34090002, 0xADA90010])
    code.extend([0x3C09A024, 0x8D2A0000, 0, 0xAD6A0000 | MARKER])
    if MARKER >= player.EXTENSION:
        raise ValueError("Probe collides with mixed guest results")
    return player.cartridge(player.mixed_test(code))


def read(data, rom):
    if len(data) != player.FIELDS * player.PIXELS * 2:
        raise ValueError("Missing fields")
    base = 24 * player.PIXELS * 2
    values = struct.unpack_from(f"<{len(LABELS)}I", data, base + OFFSET)
    (marker,) = struct.unpack_from("<I", data, base + MARKER)
    if marker != int.from_bytes(rom[:4], "big") or not all(0 < v < 1 << 24 for v in values):
        raise ValueError("Invalid Count samples or incomplete cartridge DMA")
    return values


def main():
    tools = player.reference()
    rom = guest()
    pad = player.poll_script(player.FIELDS)
    mismatch = False
    with TemporaryDirectory() as folder:
        exe = player.build(Path(folder))
        for mb in (4, 8):
            pairs = set()
            for trial in range(player.RUNS):
                events, data = player.capture(tools, rom, pad, mb, 2, "mixed", trial == 0)
                with TemporaryDirectory() as home:
                    root = Path(home)
                    (root / "test.z64").write_bytes(rom)
                    (root / "pad.bin").write_bytes(pad)
                    player.run(exe, root, mb)
                    if (root / "behavior.txt").read_text().splitlines() != events:
                        raise ValueError("Unrelated VI, input or audio divergence")
                    pairs.add((read(data, rom), read((root / "surface.bin").read_bytes(), rom)))
            if len(pairs) != 1:
                raise ValueError("Unstable Count deltas")
            expected, actual = pairs.pop()
            print(f"{mb} MiB, {player.RUNS} fresh pairs, guest Count ticks")
            for name, a, b in zip(LABELS, expected, actual, strict=True):
                print(f"{name:14} ares={a:8} native={b:8} delta={b - a:+8}")
                mismatch |= a != b
    if tools != player.reference():
        raise ValueError("Reference changed during probe")
    return int(mismatch)


if __name__ == "__main__":
    raise SystemExit(main())
