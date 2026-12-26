"""Run generated Cartello scenes against fresh ares boots with Metal shader validation."""

import argparse
import re
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "Tests"))
import native_player as player

SCENES = ("texture", "depth", "coverage", *player.raster.CASES)


def phase_probe(image, shift):
    # Assemble variants of the synthetic VI_X_SCALE writer before packaging.
    # Change only the shift of the odd-field bit, keeping guest timing fixed.
    writes = struct.pack(">3I", 0x000C4C80, 0x35290200, 0xAD090030)
    if image.count(writes) != 1:
        raise ValueError("Expected a single VI phase writer")
    instruction = struct.pack(">I", 0x000C4800 | (shift << 6))
    return image.replace(writes, instruction + writes[4:])


def validate(
    exe, tools, pad, scene, memory, *, phase_shift=None, lines=False, preview=False, guest=None
):
    image = (
        guest
        if guest is not None
        else (
            player.raster.guest(scene)
            if scene in player.raster.CASES
            else player.triangle_test(mode=scene)
        )
    )
    if phase_shift is not None:
        image = phase_probe(image, phase_shift)
    cartridge = player.cartridge(image)
    bpp = 2 if scene in player.ext.HALF else 4
    display = bytearray()
    events, raw = player.capture(tools, cartridge, pad, memory, bpp, scene, False, display)
    if guest and scene == "feedback":
        red = sum(
            struct.unpack_from("<I", raw, 4 * (320 * y + x))[0] >> 8 == 0xFF0000
            for y in range(8, 16)
            for x in range(16, 24)
        )
        if red != 32:
            raise ValueError(f"Unexpected clipped source coverage {red}")
    # Leave the reference process untouched. Only the Metal worker gets validation.
    with tempfile.TemporaryDirectory() as home:
        root = Path(home)
        (root / ".cartello-test").touch()
        (root / "test.z64").write_bytes(cartridge)
        (root / "pad.bin").write_bytes(pad)
        env = {
            "HOME": home,
            "TMPDIR": tempfile.gettempdir(),
            "PATH": "/usr/bin:/bin",
            "CARTELLO_TEST_DATA": home,
            "CARTELLO_TEST_BEHAVIOR": str(player.FIELDS),
            "CARTELLO_TEST_METALLIB": str(exe.parent / "probe.metallib"),
            "MTL_DEBUG_LAYER": "1",
            "MTL_SHADER_VALIDATION": "1",
        }
        if lines:
            env["CARTELLO_TEST_LINES"] = "1"
        if preview:
            env["CARTELLO_TEST_PRESENT"] = "1"
        result = subprocess.run(
            [exe, str(memory)],
            env=env,
            cwd=root,
            timeout=90,
            check=False,
            capture_output=True,
            text=True,
        )
        if result.returncode or any(
            f"Metal {layer} Validation Enabled" not in result.stderr for layer in ("API", "GPU")
        ):
            raise RuntimeError(f"{scene} validation failed or unavailable\n{result.stderr[-2048:]}")
        if preview:
            shown = result.stdout.splitlines().count("METAL drawable presented")
            if not shown:
                raise ValueError("No presented drawable callback")
            print(f"Confirmed {shown} presented drawables")
        for line in result.stderr.splitlines():
            if line.strip() and not line.endswith(
                ("Metal API Validation Enabled", "Metal GPU Validation Enabled")
            ):
                raise RuntimeError(f"{scene} unexpected Metal diagnostic\n{result.stderr[-2048:]}")
        if "EXECUTION scalar fallback" in result.stdout or "NATIVE " not in result.stdout:
            raise ValueError(f"{scene} did not use translated execution")
        if events != (root / "behavior.txt").read_text().splitlines():
            raise ValueError(f"{scene} event mismatch")
        player.check_surfaces(root, raw, bpp)
        if scene in player.ext.DISPLAYS and (root / "filtered.bin").read_bytes() != display:
            raise ValueError(f"{scene} filtered output mismatch")

        if lines:
            # ares samples at the field boundary. Use the two fresh
            # parity images as source controls, without treating ares
            # as a measurement of the intra-field transition time.
            length = 640 * 4 * (288 if scene == "pal" else 240)
            previous = None
            with (root / "scanlines.bin").open("rb") as scanout:
                for index in range(player.FIELDS):
                    offset = index * (length + 12) + 12
                    current = display[offset : offset + length]
                    expected = current
                    if scene == "field-scale" and previous is not None:
                        cut = (111 + index % 2) * 640 * 4
                        if previous[:cut] == current[:cut] or previous[cut:] == current[cut:]:
                            raise ValueError("Indistinguishable scanline controls")
                        expected = previous[:cut] + current[cut:]
                    captured = scanout.read(length)
                    if captured != expected:
                        at = next(
                            (i for i, (a, b) in enumerate(zip(captured, expected)) if a != b),
                            len(captured),
                        )
                        raise ValueError(f"{scene} field {index}, row {at // 2560}, byte {at % 2560}")
                    previous = current
                if scanout.read(1):
                    raise ValueError("Extra scanlines")
    if phase_shift is not None:
        stride = 12 + 640 * 240 * 4
        fields = [
            player.sha(memoryview(display)[i + 12 : i + stride]) for i in range(0, len(display), stride)
        ]
        return player.sha(raw), fields


def phase_sweep(exe, tools, pad, memory):
    # Four offsets in 1/1024 pixel units, straddling the five-bit filter step.
    results = []
    for shift in (18, 20, 21, 24):
        results.append(validate(exe, tools, pad, "field-scale", memory, phase_shift=shift))
        print(f"Verified horizontal offset {1 << (shift - 16)}/1024", flush=True)
    if len({raw for raw, _ in results}) != 1:
        raise ValueError("A VI offset changed the packed framebuffer")
    for i, fields in enumerate(zip(*(f for _, f in results), strict=True)):
        expected = 3 if i % 2 else 1
        if fields[0] != fields[1] or len(set(fields)) != expected:
            raise ValueError(f"Unexpected response to phase at field {i}")
    print(f"Passed {player.FIELDS} alternating fields at four offsets, {memory} MiB")


def transfer_guests():
    """Render through large offscreen images and a halfword loader with a nonzero row step."""
    from raster_extensions import mux
    from raster_guests import CLEAR, EXTENT, PIPE, SYNC, TEXEL, planes, texture_data
    from smoke import video_test

    # Six independently shifted mip views over one linear halfword block.
    # The two smallest rows still have a whole physical word of pitch.
    init = [
        0x3C09A018,
        0x352A0AB8,
        0x3C0B07C1,
        0x356BF801,
        0xAD2B0000,
        0x256B0412,
        0x25290004,
        0x152AFFFC,
        0,
    ]
    words = CLEAR + [0xEF192C00, 0x200, 0xFA000A00, 0xFFFFFFFF]
    words += mux((2, 1, 13, 1, 7, 7, 7, 1), (15, 15, 31, 0, 7, 7, 7, 0))
    words += [0xFD100000, 0x180000, 0xF5100000, 0x07000000, 0xE6000000, 0, 0xF3000000, 0x0755B000] + PIPE
    base = 0
    for level in range(6):
        width = 32 >> level
        pitch = max(1, width // 4)
        origin = (2 + level % 2) * 4097
        control = ((5 - level) * 16 + level) * 1025
        words += [
            0xF5100000 | pitch << 9 | base,
            level << 24 | control,
            0xF2000000 | origin,
            level << 24 | (width - 1) * 0x4004 | origin,
        ]
        base += pitch * width
    words += [0xCAA80300, 0x01C00080, 192 << 16, 0xFFFE0000, 32 << 16, 0, 112 << 16, 1 << 16]
    words += planes([0, 0, 12960 << 16, 0], [75 << 16, 0, 71 << 16, 0], [0, 0, 0, 0])
    yield (
        "linear",
        "six fractional mip origins",
        video_test(clipped32=True, commands=words + PIPE + SYNC, before_dp=init, enable_last=True),
    )

    # A loader can share the eight-register file with live render tiles.
    # Keep tile 7 programmed for rendering while tile 5 loads a linear
    # 2 KiB span, then reuse that loader without repeating SetTile.
    init = [
        0x3C09A018,
        0x352A0800,
        0x3C0B07C1,
        0x356BF801,
        0xAD2B0000,
        0x256B0412,
        0x25290004,
        0x152AFFFC,
        0,
    ]
    words = CLEAR + [0xEF000C00, 0x200] + TEXEL
    words += [0xF5101000, 0x07080200, 0xF2000000, 0x07000000 | 31 << 14 | 31 << 2]
    for i in range(2):
        words += [0xFD100000, 0x180000]
        if i == 0:
            words += [0xE8000000, 0, 0xF5100000, 0x05000000]
        words += [0xE6000000, 0, 0xF3000000, 0x053FF000] + PIPE
        left = 16 + 40 * i
        words += [
            0xE4000000 | (left + 32) << 14 | 40 << 2,
            0x07000000 | left << 14 | 8 << 2,
            0,
            0x04000400,
        ]
    yield (
        "linear",
        "independent loader and retained render tile",
        video_test(clipped32=True, commands=words + PIPE + SYNC, before_dp=init, enable_last=True),
    )

    # Select eight bytes from the middle of each 16-byte source row.
    # The CI4 view selects palette four, installed after the image.
    init = texture_data() + texture_data(0xA019)
    for image_loader, palette_loader, name in (
        (7, 7, "indexed subregion with palette offset"),
        (2, 4, "indexed subregion and palette on separate loaders"),
    ):
        words = CLEAR + [0xEF008C00, 0x200] + TEXEL
        words += [
            0xFD48000F,
            0x180000,
            0xF5480200,
            image_loader << 24,
            0xE6000000,
            0,
            0xF4000000 | 3 << 14,
            image_loader << 24 | 10 << 14 | 7 << 2,
        ] + PIPE
        words += [
            0xFD100000,
            0x190000,
            0xE8000000,
            0,
            0xF5000140,
            palette_loader << 24,
            0xE6000000,
            0,
            0xF0000000,
            palette_loader << 24 | 0x3C000,
        ] + PIPE
        words += [
            0xF5400200,
            0x480200,
            0xF2000000,
            15 << 14 | 7 << 2,
            0xE4000000 | 32 << 14 | 16 << 2,
            16 << 14 | 8 << 2,
            0,
            0x04000400,
        ]
        yield (
            "linear",
            name,
            video_test(clipped32=True, commands=words + PIPE + SYNC, before_dp=init, enable_last=True),
        )

    # The first equation alternates alpha 0/255. The second writes
    # opaque color, so a late alpha comparison would paint every pixel.
    init = texture_data()
    words = CLEAR + [0xEF100C30, 0x201, 0xF9000000, 0x80, 0xFA000000, 0x7733CCFF]
    words += mux((15, 15, 31, 1, 7, 7, 7, 1), (15, 15, 31, 0, 7, 7, 7, 3))
    words += [0xFD100000, 0x180000, 0xF5100000, 0x07000000, 0xF3000000, 0x0703F000] + PIPE
    words += [
        0xF5100400,
        0x080200,
        0xF2000000,
        EXTENT,
        0xE4000000 | 24 << 14 | 16 << 2,
        16 << 14 | 8 << 2,
        0,
        0x04000400,
    ]
    init += [0x3C0BA018, 0x3C0AF801, 0x354A07C0, 0xAD6A0000]
    yield (
        "linear",
        "first-cycle alpha compare",
        video_test(clipped32=True, commands=words + PIPE + SYNC, before_dp=init, enable_last=True),
    )

    # Preserve the unfilled middle between two clears with one fill
    # color. A long row of primitives also crosses the host batch limit.
    words = CLEAR + [0xF7000000, 0x991166FF, 0xF64FC07C, 0, 0xF64FC3BC, 208 << 2] + PIPE
    words += [0xEF000000, 0x200, 0xFCFFFFFF, 0xFFFDF6FB, 0xFA000000, 0xF18435FF]
    for i in range(18):
        words += [0xF6000000 | (20 + i * 12) << 14 | 90 << 2, (12 + i * 12) << 14 | 60 << 2]
    yield (
        "linear",
        "consecutive clears and split batch",
        video_test(clipped32=True, commands=words + PIPE + SYNC, enable_last=True),
    )

    for width, height in ((512, 240), (640, 480)):
        # The first 64 halfwords of the offscreen row become an 8x8
        # texture. Only the middle 32 should be red after the clipped fill.
        words = (
            [
                0xFF100000 | width - 1,
                0x80280000,
                0xED000000,
                width << 14 | height << 2,
                0xEF300000,
                0,
                0xF7000000,
                0xF801F801,
                0xF6000000 | 47 << 14 | (height - 1) << 2,
                16 << 14,
            ]
            + PIPE
            + CLEAR
        )
        words += (
            [0xEF000C00, 0x200]
            + TEXEL
            + [
                0xFD100007,
                0x280000,
                0xF5100400,
                0x07000000,
                0xE6000000,
                0,
                0xF4000000,
                0x07000000 | EXTENT,
            ]
            + PIPE
        )
        words += [
            0xF5100400,
            0x080200,
            0xF2000000,
            EXTENT,
            0xE4000000 | 24 << 14 | 16 << 2,
            16 << 14 | 8 << 2,
            0,
            0x04000400,
        ]
        yield (
            "feedback",
            f"clipped {width}x{height}",
            video_test(clipped32=True, commands=words + PIPE + SYNC, enable_last=True),
        )
    # The source is transferred in 16-bit units with four 64-bit
    # words per line, then sampled as a 32x32 intensity texture.
    init = [
        0x3C09A018,
        0x3C0AA018,
        0x354A0400,
        0x3C0B070A,
        0x356B1224,
        0xAD2B0000,
        0x256B0713,
        0x25290004,
        0x152AFFFC,
        0,
    ]
    words = CLEAR + [0xEF000C00, 0x200] + TEXEL
    words += [0xFD900000, 0x180000, 0xF5900000, 0x07014452, 0xE6000000, 0, 0xF3000000, 0x071FF200] + PIPE
    words += [
        0xF5880800,
        0x080200,
        0xF2000000,
        31 << 14 | 31 << 2,
        0xE4000000 | 48 << 14 | 40 << 2,
        16 << 14 | 8 << 2,
        0,
        0x04000400,
    ]
    yield (
        "linear",
        "stepped halfword load",
        video_test(clipped32=True, commands=words + PIPE + SYNC, before_dp=init, enable_last=True),
    )

    # Rebind the main image in a register-only list. The next clear
    # deliberately omits SetColorImage. Each list has its own interrupt.
    from raster_pipeline import submit

    init = submit(CLEAR[:4] + PIPE + SYNC)
    words = CLEAR[4:10] + [0xFE000000, 0x280000] + PIPE
    words += [
        0xEF000000,
        0x200,
        0xFCFFFFFF,
        0xFFFDF6FB,
        0xFA000000,
        0xF18435FF,
        0xF6000000 | 80 << 14 | 40 << 2,
        8 << 14 | 2 << 2,
    ]
    yield (
        "linear",
        "register-only target",
        video_test(clipped32=True, commands=words + PIPE + SYNC, before_dp=init, enable_last=True),
    )
    # A fractional DXT changes the odd-word swizzle according to the
    # running T accumulator. The third case crosses a row early.
    for width, height, fmt, step in ((44, 44, 2, 187), (192, 2, 18, 86), (24, 64, 2, 347)):
        stride = width // (4 if fmt == 2 else 8)
        halfwords = 4 * stride * height
        init = [
            0x3C09A018,
            0x3C0AA018,
            0x354A0000 | 2 * halfwords,
            0x3C0B070A,
            0x356B1224,
            0xAD2B0000,
            0x256B0713,
            0x25290004,
            0x152AFFFC,
            0,
        ]
        words = CLEAR + [0xEF000C00, 0x200] + TEXEL
        words += [
            0xFD000000 | fmt << 19,
            0x180000,
            0xF5000000 | fmt << 19,
            0x07000000,
            0xE6000000,
            0,
            0xF3000000,
            0x07000000 | (halfwords - 1) << 12 | step,
        ] + PIPE
        render = 2 if fmt == 2 else 17
        words += [
            0xF5000000 | render << 19 | stride << 9,
            0x080200,
            0xF2000000,
            (width - 1) << 14 | (height - 1) << 2,
            0xE4000000 | (16 + width) << 14 | (8 + height) << 2,
            16 << 14 | 8 << 2,
            0,
            0x04000400,
        ]
        yield (
            "linear",
            f"fractional DXT {step}",
            video_test(clipped32=True, commands=words + PIPE + SYNC, before_dp=init, enable_last=True),
        )


def divider(tools):
    # Read the table from the exact git object used by the local ares
    # builder. Never bundle the table or consult a different renderer.
    source = tools[0].parents[2] / "source"
    path = "ares/n64/vulkan/parallel-rdp/parallel-rdp/luts.hpp"
    table = subprocess.check_output(
        ["git", "-C", source, "show", tools[2]["revision"] + ":" + path], timeout=15
    )
    entries = table.split(b"blender_lut[0x8000] = {", 1)[1].split(b"}", 1)[0]
    values = bytes(map(int, re.findall(rb"[0-9]+", entries)))
    if len(values) != 32768:
        raise ValueError("Invalid ares divider table")
    # The two factors contribute 0...7 each. The denominator adds one.
    subprocess.run(
        [
            "xcrun",
            "swift",
            Path(__file__).with_name("validate_blender.swift"),
            player.NATIVE / "RDP.metal",
        ],
        input=values[2048:],
        timeout=90,
        check=True,
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--memory", type=int, choices=(4, 8), default=8, help="RAM in MiB")
    selection = parser.add_mutually_exclusive_group()
    selection.add_argument(
        "--transfers", action="store_true", help="check clipped targets and texture reinterpretation"
    )
    selection.add_argument(
        "--divider", action="store_true", help="exercise all RGB divider inputs on Metal"
    )
    selection.add_argument("--phase-sweep", action="store_true", help="check four interlaced offsets")
    selection.add_argument(
        "--scene", action="append", choices=SCENES, help="repeat to select multiple cases"
    )
    parser.add_argument("--lines", action="store_true", help="check the scanline scheduler and output")
    parser.add_argument(
        "--preview", action="store_true", help="open a native Metal preview of a display case"
    )
    args = parser.parse_args()
    if args.divider:
        if args.lines or args.preview:
            parser.error("Divider has no window or VI")
        divider(player.reference())
        return
    if args.preview:
        args.lines = True
    if args.lines and (
        args.transfers or args.phase_sweep or not set(args.scene or ()) <= set(player.ext.DISPLAYS)
    ):
        parser.error("Scanline mode requires display scenes")
    if args.preview and not args.scene:
        parser.error("Select a scene to preview")
    tools = player.reference()
    pad = player.poll_script(player.FIELDS)
    with tempfile.TemporaryDirectory() as build:
        exe = player.build(Path(build))
        if args.transfers:
            for scene, label, image in transfer_guests():
                validate(exe, tools, pad, scene, args.memory, guest=image)
                print(f"Verified {label} {player.FIELDS}", flush=True)
        elif args.phase_sweep:
            phase_sweep(exe, tools, pad, args.memory)
        else:
            for scene in args.scene or (player.ext.DISPLAYS if args.lines else SCENES):
                print(f"Checking {scene}", flush=True)
                validate(exe, tools, pad, scene, args.memory, lines=args.lines, preview=args.preview)
                print(f"Verified {scene} {player.FIELDS}", flush=True)
        if player.reference() != tools:
            raise ValueError("Reference changed during validation")


if __name__ == "__main__":
    main()
