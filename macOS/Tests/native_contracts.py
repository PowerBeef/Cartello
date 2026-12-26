"""Small generated N64 programs with independent software and CPU expectations.

ares observations are reported separately from manual-derived assertions.
All inputs are generated. No cartridge selection or external traces.
"""

import struct
import sys
from pathlib import Path
from tempfile import TemporaryDirectory

import native_player as player
import native_dp

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "Tools"))
import trace_contracts
from qualify_native import boot

# Scratch bytes in the second guest framebuffer. Never overlap the
# standard controller, DMA, vector and floating-point reports.
OFFSET = 80
MAX = (player.EXTENSION - OFFSET) // 4
REPS = 1024


def warm(*, wide=False):
    """VR4300 sections 4.6.5 and 4.6.7, fixed issue count and warm data."""
    alu, use, load, other, store = (
        0x25890000,
        0x252A0000,
        0x8D890000,
        0x8D8A0004,
        0xAD800000,
    )
    # Count reads and the loop branch stay at the same line offsets in every case.
    matrix = [
        ("alu", alu, 0, 0, 0),
        ("load", load, 0, 0, 0),
        ("store", store, 0, 0, 0),
        ("load/use", load, use, 0, 1),
        ("load/gap/use", load, 0, use, 0),
        ("load/load", load, other, 0, 0),
        ("store/load", store, load, 0, 1),
        ("store/gap/load", store, 0, load, 0),
        ("store/store", store, store, 0, 1),
        ("store/gap/store", store, 0, store, 0),
        ("store/load/use", store, load, use, 2),
        ("load/use/store", load, use, store, 1),
    ]
    if wide:
        sd, ld, sb, sh = 0xFD800000, 0xDD890000, 0xA1800000, 0xA5800000
        matrix = [
            matrix[0],
            *matrix[9:],
            ("sd/lw", sd, load, 0, 1),
            ("sd/ld", sd, ld, 0, 1),
            ("load/sd", load, sd, 0, 0),
            ("sb/sh", sb, sh, 0, 1),
            ("sd/gap/ld", sd, 0, ld, 0),
            ("sb/gap/sh", sb, 0, sh, 0),
        ]
    else:
        matrix = matrix[:9]
    return loops(matrix)


def loops(matrix):
    load = 0x8D890000
    program = [0x3C0BA014, 0x3C0C8026]
    for index, (_, a, b, c, _) in enumerate(matrix):
        # One warmup read, a loop bound, and a fresh Count pair.
        # Both MFC0 values have an intervening independent instruction.
        program.extend(
            [
                load,
                0x340D0000 | REPS,
                0x400E4800,
                0,
                a,
                b,
                c,
                0x25ADFFFF,
                0x15A0FFFB,
                0,
                0x400F4800,
                0,
                0x01EE7823,
                0xAD6F0000 | (OFFSET + index * 4),
                0,
                0,
            ]
        )
    return player.cartridge(player.mixed_test(program)), matrix


def widths():
    return warm(wide=True)


def branches():
    # Same fixed loop as warm(). A false branch-likely nullifies its
    # delay slot. The poison would erase the starting Count if executed.
    matrix = [
        ("sequential", 0, 0, 0, 0),
        ("beq/taken", 0x10000001, 0, 0, 0),
        ("bne/fall", 0x14000001, 0, 0, 0),
        ("beql/taken", 0x50000001, 0, 0, 0),
        ("bnel/annul", 0x54000001, 0x340E0000, 0, 0),
    ]
    return loops(matrix)


def pi():
    """Cross a 2 KiB DRAM boundary, then read a page and a short tail."""
    code = [0x3C0BA014, 0x3C0DA460, 0x3C0C8024, 0x358C07F8, 0x3C0EA024, 0x35CE07F8]
    # Store to KSEG0 then explicitly write back. A PI transfer does not
    # invalidate that resident line. KSEG1 and KSEG0 can disagree.
    code.extend([0x3C09CAFE, 0x3529BEEF, 0xAD890000, 0xBD990000])
    labels = []

    def record(name, load):
        code.extend([load, 0, 0xAD690000 | (OFFSET + 4 * len(labels))])
        labels.append(name)

    def dma(addr, size):
        # Clear the old interrupt, start a ROM DMA, and poll PI_STATUS.
        code.extend(
            [
                0x34090002,
                0xADA90010,
                0x3C090024,
                0x35290000 | addr,
                0xADA90000,
                0x3C091000,
                0xADA90004,
                0x34090000 | (size - 1),
                0xADA9000C,
                0x8DA90010,
                0,
                0x31290003,
                0x1520FFFC,
                0,
            ]
        )

    dma(0x7F8, 24)
    record("cached", 0x8D890000)
    record("uncached", 0x8DC90000)
    record("last", 0x8DC90014)
    code.append(0xBD910000)  # Hit Invalidate D
    record("invalidated", 0x8D890000)
    record("interrupt", 0x8DA90010)
    dma(0x2000, 4104)
    record("page", 0x8DC91808)
    record("tail", 0x8DC9280C)
    # A programmed I/O write uses the busy latch, with no DMA interrupt.
    code.extend(
        [
            0x34090002,
            0xADA90010,
            0x3C09B000,
            0xAD200004,
            0x8DA90010,
            0,
            0x31290003,
            0x1520FFFC,
            0,
        ]
    )
    record("io_idle", 0x8DA90010)
    code.append(0x3C0EA430)
    record("mi", 0x8DC90008)
    rom = player.cartridge(player.mixed_test(code))

    def word(at):
        return struct.unpack_from(">I", rom, at)[0]

    expected = (0xCAFEBEEF, word(0), word(20), word(0), 8, word(0), word(4100), 0, 0)
    return rom, list(zip(labels, expected, strict=True))


def streaming():
    """Use PI_DRAM_ADDR as the producer cursor during a long cartridge read."""
    code = [
        0x3C0BA014,
        0x3C0DA460,
        0x3C0EA024,
        0x3C0F0024,
        0x34090002,
        0xADA90010,
        0x34090050,
        0xADA90018,
        0xADAF0000,
        0x3C091000,
        0xADA90004,
        0x3409017F,
        0xADA9000C,
    ]
    cases = []

    def record(label, op, expected):
        code.extend([op, 0, 0xAD690000 | (OFFSET + 4 * len(cases))])
        cases.append((label, expected))

    # Slow PI reads keep the first block in flight. No CPU-side delay
    # or timer fixes the number of halfwords already transferred.
    record("initial destination", 0x8DA90000, 0x240000)
    record("initial status", 0x8DA90010, 1)
    record("unpublished", 0x8DC90000, 0)
    # Wait for an intermediate cartridge fetch, then a 16-byte RDRAM
    # prefix. Both loops also terminate on an atomic model because
    # its final addresses are above both thresholds.
    code += [0x8DA90004, 0, 0x3129FFFF, 0x2D290010, 0x1520FFFB, 0]
    record("no early publish", 0x8DA90000, 0x240000)
    code += [0x8DA90000, 0, 0x012F4823, 0x2D290010, 0x1520FFFB, 0]
    record("available", 0x8DC90000, 0x80371240)
    record("later block", 0x8DC90080, 0)
    record("still busy", 0x8DA90010, 1)
    code += [0x8DA90010, 0, 0x31290003, 0x1520FFFC, 0]
    record("end destination", 0x8DA90000, 0x240180)
    record("end source", 0x8DA90004, 0x10000180)
    record("complete", 0x8DA90010, 8)
    code += [0x34090002, 0xADA90010]
    rom = player.cartridge(player.mixed_test(code))
    if not struct.unpack_from(">I", rom, 0x80)[0]:
        raise ValueError("Later DMA sentinel is empty")
    return rom, cases


def values(data, size):
    if size > MAX or len(data) != player.FIELDS * player.PIXELS * 2:
        raise ValueError("Invalid guest surface")
    return struct.unpack_from(f"<{size}I", data, 24 * player.PIXELS * 2 + OFFSET)


def probe(exe, tools, make, memory):
    rom, cases = make()
    pad = player.poll_script(player.FIELDS)
    repeats = set()
    for trial in range(player.RUNS):
        events, data = player.capture(tools, rom, pad, memory, 2, "mixed", trial == 0)
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "test.z64").write_bytes(rom)
            (root / "pad.bin").write_bytes(pad)
            player.run(exe, root, memory)
            if (root / "behavior.txt").read_text().splitlines() != events:
                raise ValueError("Unrelated behavioral divergence")
            a = values(data, len(cases))
            b = values((root / "surface.bin").read_bytes(), len(cases))
            repeats.add((a, b))
    if len(repeats) != 1:
        raise ValueError("Nonrepeatable component observations")
    a, b = repeats.pop()
    if make in (warm, widths, branches):
        # Normalize only a fixed loop overhead. One Count tick is two clocks.
        if not all(3 * REPS <= v[0] < 4 * REPS for v in (a, b)):
            raise ValueError("Missing or invalid guest clock")
        a, b = (tuple(v - trace[0] for v in trace) for trace in (a, b))
        expected = tuple(c[-1] * REPS // 2 for c in cases)
    else:
        expected = tuple(c[-1] for c in cases)
        if make is pi:
            a, b = (v[:-1] + (v[-1] & 16,) for v in (a, b))
    print(
        memory,
        "MiB",
        make.__name__,
        "pairs",
        player.RUNS,
        "ares",
        a,
        "worker",
        b,
        "expected",
        expected,
        flush=True,
    )
    for case, value, wanted in zip(cases, b, expected, strict=True):
        if value != wanted:
            raise ValueError(f"{case[0]} got {value} expected {wanted}")


def audio_scene(offset):
    """Two 128-word streams per field, with a rejected third submission.

    The first ends just below, on, or just past an 8 KiB boundary.
    The second has different words at the normal and displaced address.
    Use uncached writes to avoid depending on CPU cache policy.
    """
    if offset not in (-8, 0, 8):
        raise ValueError("Unexpected transfer variant")
    first = 0x1C1E00 + offset
    second = 0x1C4000
    setup = []

    def source(address, marker):
        # t4 points at a single 512-byte region. Each word holds its
        # address and the marker for its producer. Keep t0 for VI.
        setup.extend(
            [
                0x3C0CA01C,
                0x358C0000 | (address & 0xFFFF),
                0x258D0200,
                0x3C0E0000 | marker,
                0x018E5026,
                0xAD8A0000,
                0x258C0004,
                0x158DFFFC,
                0,
            ]
        )

    # Before VI, issue a generated task with a known 16-byte input
    # list. Copy a different pattern out of DMEM in two 64-bit beats.
    # Waiting for SP_DMA_BUSY isolates writes completed before BREAK.
    command = [0x1357A126, 0x04C6BA83, 0x102ABEAD, 0x98FEDCBA]
    payload = [0x81223491, 0x7541ABCD, 0x52314560, 0x10224431]
    rsp = [
        0x40800000,
        0x3C01001D,
        0x40810800,
        0x3401000F,
        0x40811800,
        0x40033000,
        0x1460FFFE,
        0,
        0x0000000D,
    ]

    def write(base, words):
        for i, word in enumerate(words):
            setup.extend(
                [
                    0x3C0A0000 | (word >> 16),
                    0x354A0000 | (word & 0xFFFF),
                    0xAD2A0000 | (base + 4 * i),
                ]
            )

    setup.append(0x3C09A01B)
    write(0, command)
    setup.append(0x3C09A400)
    write(0xFC0, [2, 0])
    write(0xFF0, [0x1B0000, 16])
    write(0, payload)
    write(0x1000, rsp)
    setup.extend(
        [
            0x3C0AA408,
            0xAD400000,
            0x3C0CA404,
            0x340A010D,
            0xAD8A0010,
            0x8D8A0010,
            0,
            0x314A0002,
            0x1140FFFC,
            0,
        ]
    )

    markers = ((first, 0x1122), (second, 0x3344), (second + 8192, 0x5566))
    for address, marker in markers:
        source(address, marker)

    # t7 is the AI base. The standard controller probe immediately
    # attempts one further enqueue while both FIFO entries are owned.
    poll = [0x340A03FF, 0xADEA0010]
    for address in (first, second):
        poll.extend(
            [
                0x3C0A001C,
                0x354A0000 | (address & 0xFFFF),
                0xADEA0000,
                0x340A0200,
                0xADEA0004,
            ]
        )
    image = player.controller_test(after_blue=setup, per_poll=poll)
    chosen = [markers[0], markers[2 if offset == 0 else 1]]
    expected = [
        (address + i, (0xA0000000 + address + i) ^ (marker << 16))
        for address, marker in chosen
        for i in range(0, 512, 4)
    ]

    def checksum(values):
        digest = 0
        for value in values:
            digest = ((digest * 1099511628211) ^ value) & ((1 << 64) - 1)
        return digest

    # Queue observations refer to programmed addresses, not to the
    # actual 8 KiB-displaced reads that feed the DAC.
    queued = [(0, 0)] + [
        (
            512,
            checksum(
                (0xA0000000 + addr + j) ^ (marker << 16) for j in range(0, 512, 4)
            ),
        )
        for _ in range(player.FIELDS - 1)
        for addr, marker in markers[:2]
    ]
    checks = dict(
        ACMD=[(16, checksum(command))],
        ASPW=[
            (
                16,
                checksum(
                    x
                    for j, word in enumerate(payload)
                    for x in (0x1D0000 + j * 4, word)
                ),
            )
        ],
        AQUEUE=queued,
    )
    return (
        player.cartridge(image),
        [checksum(part) for part in zip(*expected, strict=True)],
        checks,
    )


def audio(exe, tools, memory, runs=player.RUNS):
    pad = player.poll_script(player.FIELDS)
    for offset in (-8, 0, 8):
        image, (addresses, samples), markers = audio_scene(offset)
        if not samples or not addresses:
            raise ValueError("Missing nonzero audio controls")
        for source in ("ares", "candidate"):
            baseline = None
            for trial in range(runs):
                events = []
                info, rows, raw = boot(
                    source,
                    exe,
                    tools,
                    image,
                    pad,
                    memory,
                    "NTSC",
                    [],
                    edges=(trace_contracts.PROBE, events),
                )
                if not rows or rows[-1]["polls"] != player.FIELDS - 1:
                    raise ValueError(f"{source} incomplete audio scene {info}")
                expected = [(0, "0000000000000000")] + [(256, f"{samples:016x}")] * (
                    len(rows) - 1
                )
                for field, (row, want) in enumerate(zip(rows, expected, strict=True)):
                    if row["ai"] != want:
                        raise ValueError(
                            f"{source} offset {offset}, field {field}: {row['ai']} vs {want}"
                        )
                parts = [line.split() for line in events if line.startswith("E ")]
                # Boot firmware writes one empty descriptor before VI.
                fifo = [(int(e[2]), *map(int, e[10:13])) for e in parts if e[1] == "AI"]
                expected_fifo = [(0, 0, 0, 0)]
                for field in range(1, len(rows)):
                    expected_fifo.extend(
                        [(field, 0x1C1E00 + offset, 512, 0), (field, 0x1C4000, 512, 1)]
                    )
                if fifo != expected_fifo:
                    raise ValueError(
                        "FIFO did not retain exactly two descriptors per poll"
                    )
                for tag, wanted in markers.items():
                    observed = [
                        (int(e[10]), int(e[11]) << 32 | int(e[12]))
                        for e in parts
                        if e[1] == tag
                    ]
                    if observed != wanted:
                        raise ValueError(
                            f"{source} offset {offset} {tag} {observed[:4]} vs {wanted[:4]}"
                        )
                for tag, digest in (("PCM", samples), ("ADDR", addresses)):
                    found = [
                        (int(e[10]), int(e[11]) << 32 | int(e[12]))
                        for e in parts
                        if e[1] == tag
                    ]
                    if found != [
                        (index * 256, digest) for index in range(1, len(rows))
                    ]:
                        raise ValueError(
                            f"{source} offset {offset}, {tag} cursor {found[:2]} vs {digest}"
                        )
                report = trace_contracts.Trace(events, raw).summary
                audio_check = report["audio"]
                if (
                    not audio_check["bounded"]
                    or not audio_check["onset_address"]
                    or audio_check["address_failures"]
                    or audio_check["address_blocks"] != len(rows) - 1
                    or audio_check["displaced"] != (len(rows) - 1 if offset == 0 else 0)
                ):
                    raise ValueError(
                        f"{source} incorrect address prediction {audio_check}"
                    )
                if trial and baseline != (rows, report):
                    raise ValueError("Nonrepeatable audio observation")
                baseline = rows, report
            print(
                memory,
                "MiB",
                "audio",
                offset,
                source,
                runs,
                "x",
                (len(rows) - 1) * 256,
                "active words",
                flush=True,
            )


def controller_media(exe, tools, memory, runs=player.RUNS):
    """Read 32 bytes via Joybus, transform them in the guest and persist them.

    The label block at address 0 has a zero address CRC. Seed the remaining
    bank with nonzero sentinels to detect destructive reformatting.
    """

    code = [0x3C09A01D, 0x3C0BA480, 0x3C0D001D, 0x3C0E1FC0, 0x35CE07C0]

    def command(tx):
        # Exchange one 64-byte command block. Status has a shorter reply.
        code.extend(
            [
                0x3C0A0000 | tx >> 16,
                0x354A0000 | tx & 0xFFFF,
                0xAD2A0000,
                0xA1200004,
                0x340A00FE,
                0xA12A0000 | (6 if tx == 0x01030000 else 38),
                0x340A0001,
                0xAD2A003C,
            ]
        )
        for reg in (16, 4):
            code.extend(
                [
                    0xAD6D0000,
                    0xAD6E0000 | reg,
                    0x8D6C0018,
                    0,
                    0x318C0003,
                    0x1580FFFC,
                    0,
                    0xAD600018,
                ]
            )

    command(0x01030000)  # Acknowledge accessory insertion before data access.
    command(0x03210200)
    for i in range(5, 37):
        code.extend([0x912A0000 | i, 0, 0x394A005A, 0xA12A0000 | i])
    command(0x23010300)
    image = player.cartridge(player.controller_test(after_blue=code))
    pad = player.poll_script(player.FIELDS)
    seed = bytearray((i * 17 + 91) & 255 for i in range(32768))
    seed[0x3A] = 1
    seed = bytes(seed)
    for source in ("ares", "candidate"):
        baseline = None
        for trial in range(runs):
            before = seed
            for cycle in range(2):
                after = bytearray()
                info, rows, _ = boot(
                    source, exe, tools, image, pad, memory, "NTSC", pak=(before, after)
                )
                if not rows or rows[-1]["polls"] != player.FIELDS - 1:
                    raise ValueError(f"Missing Pak round trip {source} {info}")
                expected = bytes(x ^ 0x5A for x in before[:32]) + before[32:]
                if after != expected:
                    raise ValueError(f"{source} wrong Pak data at boot {cycle}")
                if baseline is not None and baseline != rows:
                    raise ValueError(f"{source} unstable Pak observations")
                before, baseline = bytes(after), rows
            if before != seed:
                raise ValueError("Pak did not return to its original contents")
        print(memory, "MiB Pak read/write/reopen", source, runs, "pairs", flush=True)


def target_guest():
    """Paint A, B, A. Bind B without drawing and alternate VI in blanking."""
    from smoke import video_test

    def paint(base, color):
        return [
            0xFF10013F,
            base,
            0xED000000,
            0x005003C0,
            0xEF300000,
            0,
            0xF7000000,
            color,
            0xF64FC3BC,
            0,
            0xE7000000,
            0,
        ]

    a, b = 0x100000, 0x140000
    cmd = (
        paint(a, 0xF801F801)
        + paint(b, 0x003F003F)
        + paint(a, 0x07C107C1)
        + [0xFF10013F, b, 0xE9000000, 0]
    )
    # After CURRENT crosses 256 and wraps, toggle bit 18 of the origin.
    program = [0x3C0A0010, 0x3C0B0004]
    for branch in (0x1580FFFC, 0x1180FFFC):
        program += [0x8D0C0010, 0, 0x2D8C0100, branch, 0]
    program += [0x014B5026, 0xAD0A0004, 0x1000FFF3, 0]
    return player.cartridge(
        video_test(fill=True, commands=cmd, after_vi=program, enable_last=True)
    )


def target_window(exe, tools, memory, runs=player.RUNS):
    """Follow each programmed origin to its draw run and test the actual output."""
    image = target_guest()
    pad = bytes(4 * 62)
    taps = [8, 9, 30, 31, 60, 61]
    a, b = (0x100000, 0x10013F, 1), (0x140000, 0x10013F, 1)
    fields = range(62)
    expected = {n: (0, 2 - (n & 1), 1) for n in fields}
    baseline = {}
    for trial in range(runs):
        pair = []
        for side in ("ares", "candidate"):
            clocks, events, pictures = [], [], {}
            info, rows, raw = boot(
                side,
                exe,
                tools,
                image,
                pad,
                memory,
                "NTSC",
                clocks,
                edges=(trace_contracts.PROBE, events),
                taps=(taps, pictures),
            )
            if not rows or info["fields"] != 62 or sorted(pictures) != taps:
                raise ValueError(f"Incomplete color image evidence {side} {info}")
            trace = trace_contracts.Trace(events, raw)
            if (
                trace.series["bindings"] != {0: (a, b, a)}
                or trace.series["origin_source"] != expected
            ):
                raise ValueError("Unresolved or misattributed swap")
            rgb = trace.series["IMAGE"]
            if (
                len(rgb) != 62
                or rgb[0] == rgb[1]
                or any(rgb[n] != rgb[n & 1] for n in fields)
            ):
                raise ValueError("Expected two distinct alternating images")
            for n, (w, h, pixels) in pictures.items():
                center = 4 * ((h // 2) * w + w // 2)
                color = b"\x00\x00\xf8" if n & 1 else b"\x00\xf8\x00"
                if (w, h) != (640, 240) or pixels[center : center + 3] != color:
                    raise ValueError("Wrong displayed color")
            if trial == 0:
                quiet = []
                _, plain, _ = boot(side, exe, tools, image, pad, memory, "NTSC", quiet)
                if not plain or plain != rows or quiet != clocks:
                    raise ValueError("Tracing affected a field or a clock")
                baseline[side] = (trace.summary, rows)
            elif baseline[side] != (trace.summary, rows):
                raise ValueError("Color image observations changed across boots")
            pair.append((trace, pictures))
        checks = trace_contracts.differences(pair[0][0], pair[1][0])
        if pair[0][1] != pair[1][1] or any(
            checks[k]["first"] is not None
            for k in ("SYNC", "bindings", "origin_source", "IMAGE", "scan")
        ):
            raise ValueError("Divergent swapped surfaces")
    print(
        memory,
        "MiB color swaps",
        runs,
        "pairs, 62 fields, 2 quiet controls",
        flush=True,
    )


def pitch_guest(pal, start, change=None, interlace=False):
    """Vary VI_WIDTH over a known alternating red/green memory pattern."""
    from smoke import video_test

    program = [0x34090000 | start, 0xAD090008]
    if change is not None:
        # CURRENT crosses 256 in the visible field, then wraps between fields.
        for pitch, branch in ((change, 0x1580FFFC), (start, 0x1180FFFC)):
            program += [
                0x8D0C0010,
                0,
                0x2D8C0100,
                branch,
                0,
                0x34090000 | pitch,
                0xAD090008,
            ]
        program += [0x10000000 | ((1 - len(program)) & 65535), 0]
    else:
        program += [0x1000FFFF, 0]
    return player.cartridge(
        video_test(
            fill=True, pal=pal, interlace=interlace, after_vi=program, enable_last=True
        )
    )


def pitch_window(exe, tools, memory, runs=player.RUNS):
    """Test display pitch without equating a complete-field reference to a beam."""
    # The source has exactly 320 * 240 initialized halfwords. At column 160,
    # x_scale=1/2 selects even pixel 80. A pitch change at CURRENT=256
    # follows sampling at half-line 36+2*110. Row 111 sees the new value.
    cases = (
        (False, 1024, None),
        (True, 1280, None),
        (False, 4092, None),
        (False, 384, 896),
        (False, 896, 352),
    )
    fields = [16, 17, 46, 47]
    first = {}
    identical = 0
    for pal, start, change in cases:
        image = pitch_guest(pal, start, change, interlace=pal)
        origin = 25 if pal else 1
        height = 288 if pal else 240
        for trial in range(runs):
            results = []
            for side in ("ares", "candidate"):
                frames, events = {}, []
                info, rows, _ = boot(
                    side,
                    exe,
                    tools,
                    image,
                    bytes(4 * 62),
                    memory,
                    "PAL" if pal else "NTSC",
                    [],
                    edges=("40,0,0", events),
                    taps=(fields, frames),
                )
                if not rows or info["fields"] != 62 or sorted(frames) != fields:
                    raise ValueError(
                        f"Incomplete VI pitch evidence {side} {info.get('reason')}"
                    )
                images = sorted(s for s in events if s.startswith("IMAGE "))
                if len(images) != 62 or any(
                    (w, h) != (640, height) for w, h, _ in frames.values()
                ):
                    raise ValueError("VI pitch output size")
                key = (side, start, change)
                if first.setdefault(key, images) != images:
                    raise ValueError("Nonrepeatable VI pitch data")
                writes = [s.split() for s in events if s.startswith("E VI ")]
                if change is not None:
                    for f in fields:
                        if [
                            int(r[11])
                            for r in writes
                            if int(r[2]) == f and r[10] == "2"
                        ] != [start, change]:
                            raise ValueError("VI width write sequence")
                # Per-line expectations belong to the sampled path. Keep
                # reference discrepancies visible without requiring them.
                if not change or side == "candidate":
                    for _, _, pixels in frames.values():
                        for y in range(height):
                            pitch = change if change and y >= 111 else start
                            active = origin <= y < origin + (240 if pal else 237)
                            lit = active and (y - origin) * pitch + 80 < 320 * 240
                            pos = (y * 640 + 160) * 4
                            rgb = pixels[pos : pos + 3]
                            if rgb != (b"\xf8\x00\x00" if lit else bytes(3)):
                                raise ValueError(f"VI pitch {start} row {y} at {side}")
                results.append((images, frames))
            if change is None and results[0] != results[1]:
                raise ValueError("Static pitch reference mismatch")
            if change is not None:
                identical += sum(
                    a == b for a, b in zip(results[0][0], results[1][0], strict=True)
                )
    print(
        memory,
        "MiB VI pitch",
        runs,
        "pairs, 3 fixed, 2 live, live matches",
        identical,
        flush=True,
    )


def origin_window(exe, tools, memory, runs=player.RUNS):
    """A control in vertical blank and a separate mid-field transition.

    In this progressive program a reply starts at CURRENT 256. A single
    controller packet takes 56,825 CPU clocks in the SI model, between
    nine and ten NTSC rows. The first sample is at row 18. The origin
    write occurs after sample 119, before 120. Check the write relative
    to VI independently of the captured pixels. No physical timing claim.
    """
    from qualify_native import run

    pad = player.poll_script(90)
    early = player.cartridge(player.mixed_test(poll_line=8))
    r = run(exe, tools, early, pad, memory, evidence=True)
    if r["status"] != "pass" or any(
        p["diagnostic_only"]["device_checks"]["IMAGE"]["equal"] != 90 for p in r["runs"]
    ):
        raise ValueError(
            f"Blanking interval control failed {r.get('reason')}, {r.get('checks')}"
        )
    image = player.cartridge(player.mixed_test())
    fields = (24, 25, 35, 47, 48, 49, 72, 73, 89)
    taps = sorted(set(fields) | {i - 1 for i in fields})
    baseline = {}
    for trial in range(runs):
        results = []
        for side in ("ares", "candidate"):
            frames, events = {}, []
            info, rows, raw = boot(
                side,
                exe,
                tools,
                image,
                pad,
                memory,
                "NTSC",
                [],
                edges=(trace_contracts.PROBE, events),
                taps=(taps, frames),
            )
            if (
                not rows
                or set(frames) != set(taps)
                or any((w, h) != (640, 240) for w, h, _ in frames.values())
            ):
                raise ValueError(f"Incomplete mid-field input control {info}")
            trace = trace_contracts.Trace(events, raw)
            if trial and baseline[side] != (trace.summary, rows):
                raise ValueError("Unstable line control")
            baseline[side] = trace.summary, rows
            results.append(frames)
        clocks = {}
        swaps = {}
        for line in events:
            a = line.split()
            if a[:2] == ["E", "FIELD"]:
                clocks[int(a[2])] = int(a[3])
            if a[:2] == ["E", "VI"] and a[10] == "1" and int(a[2]):
                field = int(a[2])
                if field in swaps:
                    raise ValueError("Duplicate origin")
                swaps[field] = (int(a[3]), int(a[11]))
        if sorted(swaps) != list(range(1, 90)):
            raise ValueError("Missing origin write")
        for f, (when, address) in swaps.items():
            # Row 137 has elapsed, with a single leap row one tick shorter.
            elapsed = when - clocks[f - 1]
            if (
                not (137 * 3094 - 1) * 93750000
                < elapsed * 48681818
                < (138 * 3094 - 1) * 93750000
            ):
                raise ValueError(f"Origin write at {elapsed} clocks, field {f}")
            if address != (0x140000 if pad[4 * f] & 128 else 0x100000):
                raise ValueError("Lost controller change")
        reference, actual = results
        cut = 120 * 640 * 4
        for f in fields:
            before = reference[f - 1][2]
            now = reference[f][2]
            if f in (24, 48, 72) and (
                before[:cut] == now[:cut] or before[cut:] == now[cut:]
            ):
                raise ValueError("Indistinguishable origin transition")
            if actual[f][2] != before[:cut] + now[cut:]:
                raise ValueError(f"Wrong beam-relative origin in field {f}")
    print(
        memory,
        "MiB VI origin",
        runs,
        "pairs, 90 blanking fields, 9 split checks",
        flush=True,
    )


def verify(exe, tools):
    for make in (warm, widths, branches, pi, streaming):
        for memory in (4, 8):
            probe(exe, tools, make, memory)
    for memory in (4, 8):
        native_dp.verify(exe, tools, memory)
        target_window(exe, tools, memory)
        pitch_window(exe, tools, memory)
        origin_window(exe, tools, memory)
        audio(exe, tools, memory)
        controller_media(exe, tools, memory)
    if tools != player.reference():
        raise ValueError("Reference changed during collection")


if __name__ == "__main__":
    with TemporaryDirectory() as folder:
        verify(player.build(Path(folder)), player.reference())
