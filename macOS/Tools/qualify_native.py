"""Local-only, explicit cartridge replays with fresh pinned ares and the native Metal worker."""

import argparse
import json
import re
import subprocess
import sys
import tempfile
from itertools import accumulate, zip_longest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "Tests"))
import compare
import native_player as player
import trace_contracts


def summarize(lines):
    vi, buttons, images, blank = [], [], {}, []
    for line in lines:
        parts = line.split()
        if not parts:
            continue
        if parts[0] == "V":
            vi.append(parts[2:])
        elif parts[0] == "P":
            buttons.append(parts[1:])
        elif parts[0] == "B" and len(parts) == 2 and parts[1].isdecimal():
            blank.append(int(parts[1]))
        elif parts[0] == "R" and len(parts) == 3 and parts[1].isdecimal():
            images[int(parts[1])] = parts[2]
    info = {
        "fields": len(vi),
        "polls": len(buttons),
        "ai_words": sum(
            int(row[4]) for row in vi if len(row) > 4 and row[4].isdecimal()
        ),
        "images": len(images),
        "blank_windows": blank,
        "first_image": min(images, default=None),
        "first_visible": min(
            (i for i, s in images.items() if s.strip("0")), default=None
        ),
    }
    return info, (vi, buttons, images)


def first_difference(a, b):
    """Diagnostics for incomplete runs. Never synthesize records or score a partial run."""
    (v1, p1, i1), (v2, p2, i2) = a, b

    def mismatch(part):
        return next(
            (i for i, (x, y) in enumerate(zip(v1, v2)) if x[part] != y[part]), None
        )

    polls = [(i, x, y) for i, (x, y) in enumerate(zip_longest(p1, p2)) if x != y]
    poll = polls[0] if polls else None
    counts = [
        int(y[4]) - int(x[4])
        for x, y in zip(v1, v2)
        if len(x) > 4 and len(y) > 4 and x[4].isdecimal() and y[4].isdecimal()
    ]
    shared = sorted(i1.keys() & i2.keys())
    different = [i for i in shared if i1[i] != i2[i]]
    return {
        "shared_fields": min(len(v1), len(v2)),
        "vi": mismatch(slice(0, 4)),
        "ai": mismatch(slice(4, None)),
        "ai_count_mismatches": sum(n != 0 for n in counts),
        "ai_peak_drift_words": max(map(abs, accumulate(counts)), default=0),
        "poll_ordinal": None if poll is None else poll[0] + 1,
        "poll_fields": None
        if poll is None
        else [int(row[0]) if row else None for row in poll[1:]],
        "poll_mismatches": len(polls),
        "shared_images": len(shared),
        "unpaired_image": min(i1.keys() ^ i2.keys(), default=None),
        "different_images": len(different),
        "rgb": min(different, default=None),
    }


def timing_summary(output, transfers):
    """Only field-relative clocks and counts. No guest data or replay trace in the report."""
    clocks = {}
    result = {}
    for line in output:
        parts = line.split()
        if not parts:
            continue
        tag = parts[0]
        if tag == "T":
            field, count, requests, size = map(int, parts[1:5])
            clocks[field] = count
            transfers.append((requests, size))
        elif tag in ("S", "J") and parts[2] == "1":
            field = int(parts[1])
            previous = clocks.get(field - 1)
            # CPU Count here is expressed in CPU clocks on both sides.
            # A game can rewrite Count, so never infer a negative duration.
            delta = None if previous is None else int(parts[3]) - previous
            result["request" if tag == "S" else "controller"] = {
                "field": field,
                "clocks_since_vi": delta
                if delta is not None and 0 <= delta < 1 << 24
                else None,
            }
        elif tag == "I" and parts[2] == "16":
            result.setdefault("startup_vi_irqs", []).append(int(parts[1]))
    result["timed_fields"] = len(clocks)
    return result


def worker_cutoff(output):
    markers = [line.split()[1:] for line in output if line.startswith("CUTOFF")]
    if not markers:
        return {}, None
    if len(markers) != 1 or markers[0] not in (["1", "0"], ["0", "1"], ["1", "1"]):
        return {}, "Invalid DP cutoff"
    irq, partial = markers[0]
    return {"pending_irq": irq == "1", "partial_list": partial == "1"}, (
        "Unfinished RDP command list at cutoff" if partial == "1" else None
    )


def boot(
    source,
    exe,
    tools,
    rom,
    pad,
    memory,
    region,
    transfers=None,
    *,
    edges=None,
    taps=None,
    pak=None,
):
    fields = len(pad) // 4
    with tempfile.TemporaryDirectory(prefix="cartello-private-") as home:
        root = Path(home)
        (root / "test.z64").write_bytes(rom)
        (root / "pad.bin").write_bytes(pad)
        env = {"PATH": "/usr/bin:/bin", "HOME": home, "TMPDIR": tempfile.gettempdir()}
        if pak is not None:
            seed, returned = pak
            if (
                type(seed) is not bytes
                or len(seed) != 32768
                or seed[0x3A] != 1
                or returned
            ):
                raise ValueError("Expected one raw 32 KiB port-one Controller Pak")
            (root / "port1.mpk").write_bytes(seed)
            env["CARTELLO_TEST_PAK"] = "1"
        if transfers is not None:
            env["CARTELLO_TEST_TIMING"] = "1"
        if edges is not None:
            spec, sink = edges
            if transfers is None or not re.fullmatch(
                r"\d+,\d+,\d+(?:,[0-9a-fA-F]{1,8}){0,32}", spec
            ):
                raise ValueError("Invalid event probe")
            env["CARTELLO_TEST_EDGES"] = spec
        if taps is not None:
            # Explicit, bounded observation of raw fields in this disposable
            # directory only. Never include them in a qualification report.
            indexes, pixels = taps
            if (
                edges is None
                or not int(spec.split(",")[0]) & 32
                or not 1 <= len(indexes) <= 32
                or len(set(indexes)) != len(indexes)
                or any(type(f) is not int or not 0 <= f < fields for f in indexes)
                or pixels
            ):
                raise ValueError("Invalid display taps")
            env["CARTELLO_TEST_TAPS"] = ",".join(map(str, indexes))
        if source == "ares":
            env.update(
                CARTELLO_TEST_GAME_PROBE="1",
                GRANITE_VULKAN_LIBRARY=str(tools[1]),
                TMPDIR=home,
            )
            command = [tools[0], root / "test.z64", root / "pad.bin", str(memory)]
        else:
            (root / ".cartello-test").touch()
            env.update(
                CARTELLO_TEST_DATA=home,
                CARTELLO_TEST_GAME_PROBE="1",
                CARTELLO_TEST_BEHAVIOR=str(fields),
                CARTELLO_TEST_METALLIB=str(exe.parent / "probe.metallib"),
            )
            command = [exe, str(memory)]
        try:
            result = subprocess.run(
                check=False,
                args=command,
                cwd=root,
                env=env,
                capture_output=True,
                timeout=90 + fields / 2,
            )
        except subprocess.TimeoutExpired:
            return {"reason": "Timed out"}, None, None
        if pak is not None and result.returncode == 0:
            after = root / "port1-after.mpk"
            if (
                (root / "port1.mpk").read_bytes() != seed
                or not after.is_file()
                or after.stat().st_size != len(seed)
            ):
                raise ValueError("Invalid disposable Pak round trip")
            returned.extend(after.read_bytes())
        output = result.stdout.decode(errors="replace").splitlines()
        if edges is not None:
            sink.extend(
                line
                for line in output
                if line.startswith(("E ", "IMAGE ", "T ", "DP "))
            )
        if taps is not None:
            for f in indexes:
                file = root / f"field-{f}.rgba"
                if file.is_file():
                    head = [
                        line.split()
                        for line in output
                        if line.startswith(f"IMAGE {f} ")
                    ]
                    if len(head) != 1 or len(head[0]) != 5:
                        raise ValueError("Missing or duplicate image header")
                    width, height = map(int, head[0][2:4])
                    if (
                        not 8 <= width <= 640
                        or not 6 <= height <= 576
                        or file.stat().st_size != 4 * width * height
                    ):
                        raise ValueError("Incomplete field tap")
                    pixels[f] = (width, height, file.read_bytes())
        stop = None
        cutoff = {}
        if source == "ares":
            lines = [
                line
                for line in output
                if line.startswith(("V ", "P ", "R ", "B ", "OK "))
            ]
            if (
                b"Vulkan Enabled: using paraLLEl-RDP" not in result.stderr
                or b"No RDP rendering" in result.stderr
                or b"invalid IPL2 checksum" in result.stdout + result.stderr
            ):
                stop = "ares renderer or cartridge boot not verified"
        else:
            trace = root / "behavior.txt"
            lines = trace.read_text().splitlines() if trace.exists() else []
            lines.extend(line for line in output if line.startswith(("R ", "B ")))
            blocked = re.search(
                rb"^BLOCKED field=\d+ reason=[a-zA-Z0-9 /_-]+$",
                result.stderr,
                re.MULTILINE,
            )
            stats = next(
                (line.split()[1:] for line in output if line.startswith("NATIVE ")), []
            )
            cutoff, stop = worker_cutoff(output)
            if blocked:
                stop = blocked[0].decode()
            elif result.returncode:
                stop = f"Worker exit {result.returncode}"
            elif any(
                line.startswith("UNSUPPORTED_VIDEO ")
                or line == "CARTELLO_V1 SAVE failed"
                for line in output
            ):
                stop = "Incomplete display or disposable media error"
            elif (
                len(stats) != 10
                or any(int(stats[i]) <= 0 for i in (0, 3, 7))
                or int(stats[4])
            ):
                stop = "Missing translated execution, RDP completion or cold boot"
        info, data = summarize(lines)
        if cutoff:
            info["cutoff"] = cutoff
        if transfers is not None:
            info["timing"] = timing_summary(output, transfers)
            if not stop and (
                info["timing"]["timed_fields"] != fields or len(transfers) != fields
            ):
                stop = "Incomplete field clocks"
        if result.returncode or stop:
            return info | {"reason": stop or f"Exit {result.returncode}"}, None, data
        try:
            rows = compare.parse(
                lines, pad, region, memory, source=source, private_scanout=True
            )
        except ValueError as e:
            return info | {"reason": str(e)}, None, data
        return info, rows, data


def run(exe, tools, rom, pad, memory, *, timing=False, evidence=False, pak=None):
    timing = timing or evidence
    if (
        not 4096 <= len(rom) <= 64 * 1024 * 1024
        or rom[:4] != bytes.fromhex("80371240")
        or rom[59:62] == b"NCT"
    ):
        raise ValueError("Expected a big-endian cartridge with Controller Pak support")
    if (
        not 61 <= len(pad) // 4 <= 107880
        or len(pad) % 4
        or chr(rom[62]) not in "ACDEFIJKNPSUWXY"
    ):
        raise ValueError("Invalid input length or cartridge region")
    region = "PAL" if chr(rom[62]) in "DFIPSUWXY" else "NTSC"
    report = {
        "schema": 3 if evidence or pak is not None else 2,
        "timing": timing,
        "reference": "ares",
        "revision": tools[2]["revision"],
        "adapter": tools[2]["adapter"],
        "binary": tools[2]["binary"],
        "worker": player.sha(exe.read_bytes()),
        "shader": player.sha((exe.parent / "probe.metallib").read_bytes()),
        "case": player.sha(rom),
        "script": player.sha(pad),
        "region": region,
        "memory": memory,
        "fields": len(pad) // 4,
        "runner": player.sha(Path(__file__).read_bytes()),
        "scope": "input replay" if any(pad) else "neutral boot",
        "runs": [],
        "status": "blocked",
    }
    if evidence:
        report["observer"] = player.sha(Path(trace_contracts.__file__).read_bytes())
    if pak is not None:
        report["controller_pak"] = player.sha(pak)
    valid = {"ares": [], "candidate": []}
    for i in range(compare.RUNS):
        pair, samples, probes = {}, [], []
        counters = {"ares": [], "candidate": []}
        for source, records in valid.items():
            events, returned = [], bytearray()
            summary, rows, raw = boot(
                source,
                exe,
                tools,
                rom,
                pad,
                memory,
                region,
                counters[source] if timing else None,
                edges=(trace_contracts.PROBE, events) if evidence else None,
                pak=(pak, returned) if pak is not None else None,
            )
            if pak is not None and returned:
                summary["media"] = {
                    "after": player.sha(returned),
                    "changed_bytes": sum(
                        x != y for x, y in zip(pak, returned, strict=True)
                    ),
                }
            if rows and evidence:
                try:
                    probe = trace_contracts.Trace(events, raw)
                except ValueError as exc:
                    summary["reason"] = str(exc)
                    rows = None
                else:
                    probes.append(probe)
                    summary["device_checks"] = probe.summary
            print(i + 1, source, summary, flush=True)
            pair[source] = summary
            if raw is not None:
                # Hash canonical events. Callback delivery order across threads
                # cannot create a spurious difference in GPU readback timing.
                pair[source]["events"] = player.sha(
                    json.dumps(raw, sort_keys=True).encode()
                )
            samples.append(raw)
            if rows:
                records.append(rows)
        if None not in samples:
            diagnostics = first_difference(*samples)
            if timing:
                diagnostics["first_pi_request_difference"] = next(
                    (
                        {"field": j, "ares": a[0], "candidate": b[0]}
                        for j, (a, b) in enumerate(
                            zip(counters["ares"], counters["candidate"])
                        )
                        if a != b
                    ),
                    None,
                )
            if len(probes) == 2:
                diagnostics["device_checks"] = trace_contracts.differences(*probes)
            if all("media" in pair[s] for s in valid):
                diagnostics["same_pak_output"] = (
                    pair["ares"]["media"] == pair["candidate"]["media"]
                )
            pair["diagnostic_only"] = diagnostics
        report["runs"].append(pair)
    report["repeatable"] = {
        key: all("events" in result[key] for result in report["runs"])
        and all(result[key] == report["runs"][0][key] for result in report["runs"][1:])
        for key in valid
    }
    if (
        report["worker"] != player.sha(exe.read_bytes())
        or report["shader"] != player.sha((exe.parent / "probe.metallib").read_bytes())
        or report["runner"] != player.sha(Path(__file__).read_bytes())
        or (
            evidence
            and report["observer"]
            != player.sha(Path(trace_contracts.__file__).read_bytes())
        )
    ):
        report["reason"] = "Candidate or observer changed during collection"
    elif player.reference() != tools:
        report["reason"] = "Reference changed during collection"
    elif not all(report["repeatable"].values()):
        report["reason"] = "Incomplete or nonrepeatable trace"
    elif all(len(values) == compare.RUNS for values in valid.values()):
        verdict = compare.assess(valid, interactive=True)
        delta = verdict.get("divergence")
        if delta:
            verdict["divergence"] = {k: delta[k] for k in ("stage", "field")}
        report.update(verdict)
        # The coarse comparison remains unchanged. Never upgrade it
        # when an independent measurement is missing or disagrees.
        if evidence or pak is not None:
            report["coarse"] = report["status"]
        if (
            report["status"] == "pass"
            and pak is not None
            and any(
                not r["diagnostic_only"].get("same_pak_output") for r in report["runs"]
            )
        ):
            report.update(
                status="diverged", reason="Disposable Controller Pak output differs"
            )
        if report["status"] == "pass" and evidence:
            failures = set()
            for pair in report["runs"]:
                for side in valid:
                    device = pair[side]["device_checks"]
                    audio = device["audio"]
                    if device["targets"].get("unknown_binding") or device[
                        "targets"
                    ].get("unpaired_irq"):
                        failures.add("Unresolved color image")
                    if device["audio_sources"].get("unavailable"):
                        failures.add("Audio source unavailable")
                    if any(
                        device["tasks"].get(k)
                        for k in (
                            "unpaired_resume",
                            "changed_resume_pointer",
                            "start_without_break",
                            "duplicate_request",
                            "replaced_yield",
                            "missing_sp_irq",
                        )
                    ):
                        failures.add("Task handoff")
                    if (
                        audio["address_failures"]
                        or not audio["onset_address"]
                        or not audio["bounded"]
                    ):
                        failures.add("AI playback")
                checks = pair["diagnostic_only"]["device_checks"]
                for key in (
                    "PI",
                    "PI_OUT",
                    "AI",
                    "AL",
                    "ACMD",
                    "ASPW",
                    "AQUEUE",
                    "ONSET",
                    "TAIL",
                    "GO",
                    "BREAK",
                    "ADDR",
                    "PCM",
                    "ACTIVE",
                    "SYNC",
                    "bindings",
                    "origin_source",
                    "MODE",
                    "AREA",
                    "scan",
                    "IMAGE",
                ):
                    if checks[key]["first"] is not None:
                        failures.add(key)
            if failures:
                report.update(
                    status="blocked",
                    reason="Unresolved device observations",
                    checks=sorted(failures),
                )
    else:
        report["reason"] = "Incomplete or unsupported boots"
    return report


def control(exe, tools, memory, *, evidence=False):
    # Generated controller exercise with DP output and two AI words per poll.
    pad = player.poll_script(player.FIELDS)
    report = run(
        exe,
        tools,
        # A whole-field RGB comparison needs the new origin before
        # active scanout. The original half-line 256 control is separately
        # checked, including the split, by native_contracts.origin_window.
        player.cartridge(player.mixed_test(poll_line=8 if evidence else 256)),
        pad,
        memory,
        evidence=evidence,
    )
    if report["status"] != "pass" or report.get("polls") != player.FIELDS - 1:
        raise ValueError("Synthetic input control failed")
    print("Verified controller and display control", memory, "MiB", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--timing",
        action="store_true",
        help="record field-relative SI timing and first PI difference in private report",
    )
    parser.add_argument(
        "--evidence",
        action="store_true",
        help="compare passive PI, task, audio and per-field video observations",
    )
    parser.add_argument(
        "--controller-pak",
        type=Path,
        help="seed a temporary copy of one raw 32 KiB Controller Pak on port one",
    )
    parser.add_argument(
        "--control", action="store_true", help="run only the generated input control"
    )
    parser.add_argument(
        "cartridge",
        nargs="?",
        type=Path,
        help="Explicit local .z64 file. Never scans the library.",
    )
    inputs = parser.add_mutually_exclusive_group()
    inputs.add_argument("--fields", type=int, default=900, help="Neutral boot length")
    inputs.add_argument(
        "--inputs",
        type=Path,
        help="Exactly four controller bytes per field, starting at boot",
    )
    parser.add_argument("--memory", type=int, choices=(4, 8), default=8)
    args = parser.parse_args()
    if args.control:
        if args.cartridge or args.inputs or args.timing or args.controller_pak:
            parser.error("Control does not read private files")
        with tempfile.TemporaryDirectory() as build:
            control(
                player.build(Path(build)),
                player.reference(),
                args.memory,
                evidence=args.evidence,
            )
        return 0
    if args.cartridge is None:
        parser.error("Expected a local .z64 or --control")
    if (
        not 61 <= args.fields <= 107880
        or args.cartridge.stat().st_size > 64 << 20
        or args.inputs
        and args.inputs.stat().st_size > 107880 * 4
    ):
        parser.error("Invalid image or replay size")
    pak = None
    if args.controller_pak:
        if (
            not args.controller_pak.is_file()
            or args.controller_pak.stat().st_size != 32768
        ):
            parser.error("Expected a single raw 32 KiB Controller Pak")
        pak = args.controller_pak.read_bytes()
        if len(pak) != 32768 or pak[0x3A] != 1:
            parser.error("Expected an initialized single-bank Controller Pak")
    pad = args.inputs.read_bytes() if args.inputs else bytes(args.fields * 4)
    tools = player.reference()
    with tempfile.TemporaryDirectory() as build:
        exe = player.build(Path(build))
        control(exe, tools, args.memory)
        report = run(
            exe,
            tools,
            args.cartridge.read_bytes(),
            pad,
            args.memory,
            timing=args.timing,
            evidence=args.evidence,
            pak=pak,
        )
    # Identical coarse observations alone do not prove any gameplay milestone.
    report["observations"] = report["status"]
    if report["status"] == "pass":
        report.update(
            status="blocked",
            reason="Scene milestones and persistent writes not verified",
        )
    path = player.ROOT / "target/lab/native-games"
    path.mkdir(parents=True, exist_ok=True)
    dest = Path(tempfile.mkdtemp(dir=path, prefix="run-")) / "report.json"
    dest.write_text(json.dumps(report, indent=2) + "\n")
    print(report["status"], dest, flush=True)
    return 1 if report["status"] == "diverged" else 2


if __name__ == "__main__":
    raise SystemExit(main())
