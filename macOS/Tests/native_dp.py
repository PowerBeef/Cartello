"""Generated rectangle timing guests. No game, installed save or trace is an input.

Optional --sample accepts only the published 320x240 measurements from
Thar0/RDP-Timing-Tests a81ced93b28d51b920b5f9470d0bcc5f03726ae4.
These guests independently reconstruct test conditions. One IRQ-polled
sample per configuration cannot reproduce a distribution of 1000 trials.
"""

import argparse
from dataclasses import dataclass
from hashlib import sha256
from pathlib import Path
import re
import struct
from tempfile import TemporaryDirectory

import native_player as player

DIGEST = "de90ae72d4412d7b59d6353aebfc75fcf4c01060a67646e5107a9d62c8631ee6"


@dataclass(frozen=True)
class Case:
    cycles: int
    image: bool
    read: bool = False
    update: bool = False
    fail: bool = False
    alpha: bool = False
    near_z: bool = True
    video: int = 0


def guest(spec):
    # Three FullSyncs. The ordinary test creates a red/green image, then
    # initialize independent color and Z images, then time only the draw.
    # The clear and the setup commands must never enter the measurement.
    fb = 0x240000
    zb = fb + 320 * 240 * 2 if spec.near_z else 0x400000
    mode = 0x204 | int(spec.image) << 6 | int(spec.read) << 4
    mode |= int(spec.update) << 5 | int(spec.alpha)
    high = 0xEF000CF0 | (spec.cycles - 1) << 20
    clear = [
        0xED000000,
        0x005003C0,
        0xEF300000,
        0,
        0xFF10013F,
        fb,
        0xF7000000,
        0x00010001,
        0xF64FC3BC,
        0,
        0xE7000000,
        0,
        0xFF10013F,
        zb,
        0xF7000000,
        0 if spec.fail else 0xFFFCFFFC,
        0xF64FC3BC,
        0,
        0xE7000000,
        0,
        0xFF10013F,
        fb,
        0xFE000000,
        zb,
        0xFCFFFFFF,
        0xFFFDF6FB,
        high,
        mode,
        0xF9000000,
        128,
        0xFA000000,
        0x00FF0060 if spec.alpha else 0x00FF00FF,
        0xEE000000,
        0x7FFF0000,
        0xE9000000,
        0,
    ]
    draw = [0xF65003C0, 0, 0xEE000000, 0x7FFE0000, 0xE9000000, 0]
    code = [0x3C0DA430]
    wait = [0x8DA90008, 0, 0x31290020, 0x1120FFFC, 0]
    code += wait
    for n, words in enumerate((clear, draw)):
        code += [0x34090800, 0xADA90000, 0x3C08A020]
        for i, w in enumerate(words):
            code += [0x3C090000 | w >> 16, 0x35290000 | (w & 65535), 0xAD090000 | 4 * i]
        if n == 1 and spec.video:
            # Start active scanout in the selected bank, wait through a
            # blank, and begin the next submission from a fresh field.
            code += [0x3C08A440]
            regs = (
                0x311E,
                spec.video,
                320,
                1023,
                0,
                0x03E52239,
                525,
                3093,
                0x0C150C15,
                0x006C02EC,
                0x002501FF,
                0x000E0204,
                512,
                1024,
            )
            for k in (*range(1, len(regs)), 0):
                w = regs[k]
                code += [
                    0x3C090000 | w >> 16,
                    0x35290000 | (w & 65535),
                    0xAD090000 | 4 * k,
                ]
            for branch in (0x1580FFFC, 0x1180FFFC):
                code += [0x8D0C0010, 0, 0x2D8C0100, branch, 0]
        code += [
            0x3C08A410,
            0x3C090020,
            0xAD090000,
            0x340A03C0,
            0xAD0A000C,
            0x35290000 | 4 * len(words),
            0xAD090004,
        ] + wait
    # Save the three counters twice, ignoring host queue delays. Read
    # color to ensure the intended primitive actually passed or failed.
    code += [0x3C0BA014]
    for i, reg in enumerate((20, 24, 28, 20, 24, 28)):
        code += [0x8D090000 | reg, 0, 0xAD690000 | (80 + 4 * i)]
    code += [0x3C08A024, 0x8D090000, 0, 0xAD690068, 0x3C08A410, 0x340A01C0, 0xAD0A000C]
    for i, reg in enumerate((20, 24, 28)):
        code += [0x8D090000 | reg, 0, 0xAD690000 | (108 + 4 * i)]
    code += [0x8DA90008, 0, 0x31290020, 0xAD690078, 0x34090800, 0xADA90000, 0x3C08A440]
    return player.cartridge(player.controller_test(after_blue=code))


def readback(data, spec):
    # The VI-on variants have two extra fields before the normal poll
    # sequence. The controller selects the report image for fields 24–47.
    if len(data) != player.FIELDS * player.PIXELS * 2:
        raise ValueError("Incomplete meter surfaces")
    offset = 32 * player.PIXELS * 2
    if struct.unpack_from("<I", data, offset + 120) != (32,):
        raise ValueError("Missing MI.DP interrupt marker")
    v = struct.unpack_from("<10I", data, offset + 80)
    if v[6] != (0x00010001 if (spec.alpha or spec.fail) else 0x07C107C1):
        raise ValueError(f"Incorrect color for {spec} ({v})")
    return v


def execute(exe, spec, memory, *, tools=None, delayed=False):
    rom, pad = guest(spec), player.poll_script(player.FIELDS)
    with TemporaryDirectory() as name:
        root = Path(name)
        (root / "test.z64").write_bytes(rom)
        (root / "pad.bin").write_bytes(pad)
        stats = player.run(
            exe, root, memory, expected_dp=3, raster_draws=4, delayed=delayed
        )
        # Three complete color clears (the harness image, FB and ZB),
        # one reserved write, and one plane per enabled read or Z update.
        # This checks requested directions, not conditional write rejection.
        planes = 4 + spec.image + spec.read + spec.update
        if stats["grants"]["served"]["raster"] != planes * 320 * 240 // 4:
            raise ValueError(f"Wrong raster traffic for {spec}")
        v = readback((root / "surface.bin").read_bytes(), spec)
        if (
            min(v[:2]) < 320 * 240 * spec.cycles
            or max(v[:2]) >= 1 << 24
            or v[0] > v[1]
            or v[2]
            or v[:3] != v[3:6]
            or any(v[7:])
        ):
            raise ValueError(f"Counter invariant violated for {spec} ({v})")
        if tools is not None:
            observed, data = player.capture(tools, rom, pad, memory, 2, "meters", False)
            if (root / "behavior.txt").read_text().splitlines() != observed:
                raise ValueError("Independent poll or DMA sequence changed")
            a = readback(data, spec)
            return v[:3], a[:3]
        return v[:3]


def verify(exe, tools, memory):
    for image in (False, True):
        for cycles in (1, 2):
            spec = Case(cycles, image)
            rows = {
                execute(exe, spec, memory, tools=tools, delayed=i == 2)
                for i in range(player.RUNS)
            }
            if len(rows) != 1:
                raise ValueError("Nonrepeatable DP observations")
            native, ares = rows.pop()
            print(
                memory,
                "MiB DP",
                cycles,
                int(image),
                "worker",
                native,
                "ares",
                ares,
                flush=True,
            )


def cases(path):
    data = path.read_bytes()
    if sha256(data).hexdigest() != DIGEST:
        raise ValueError("Expected the pinned sample_results.txt")
    rows = {}
    for line in data.decode("ascii").splitlines():
        s = line.strip()
        if s.startswith(("No ZB,", "ZB ", "Alpha Compare")):
            mode, bank = s, ""
        elif s.startswith("FB +"):
            bank = s
        elif s.startswith("image_read "):
            reads = s
        elif s in ("1-cycle", "2-cycle"):
            video = 0
            if ", VI" in mode:
                video = 0x28B000 if ("VI same" in bank) else 0x500000
            case = Case(
                int(s[0]),
                "image_read on" in reads,
                mode.startswith(("ZB Read-Only", "ZB Read/Write"))
                or "z_compare on" in reads,
                mode.startswith(("ZB Write-Only", "ZB Read/Write")),
                "Z Fail" in mode,
                mode.startswith("Alpha"),
                "ZB same" in bank or "ZB + VI same" in bank,
                video,
            )
            if case in rows:
                raise ValueError("Duplicate timing configuration")
            rows[case] = {}
        elif s.startswith(("Buf:", "Pipe:")):
            v = tuple(float(x) * 62500 for x in re.findall(r"(\d+\.\d+)ms", s))
            if len(v) != 3 or not 0 < v[0] <= v[1] <= v[2]:
                raise ValueError(f"Invalid samples {s}")
            rows[case][s.split(":")[0]] = v
    if len(rows) != 100 or any(set(v) != {"Buf", "Pipe"} for v in rows.values()):
        raise ValueError("Incomplete timing evidence")
    return rows


def study(exe, path):
    import json
    from dataclasses import asdict
    from statistics import median

    errors = []
    for case, measured in cases(path).items():
        counts = execute(exe, case, 8)
        errors.append(100 * (counts[1] / measured["Pipe"][1] - 1))
        print(
            json.dumps(dict(spec=asdict(case), observed=counts, measured=measured)),
            flush=True,
        )
    print(
        "DP diagnostic",
        len(errors),
        "pipe error percent",
        "median",
        round(median(errors), 3),
        "range",
        round(min(errors), 3),
        round(max(errors), 3),
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sample", type=Path, required=True)
    with TemporaryDirectory() as tmp:
        opt = parser.parse_args()
        study(player.build(Path(tmp)), opt.sample)
