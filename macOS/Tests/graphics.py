"""Local Vulkan qualification. No game images or states are exported. Use Python 3.14+."""
from pathlib import Path
import argparse
import json
import os
import queue
import statistics
import subprocess
import tempfile
import threading
import time

from smoke import video_test

APP = Path(__file__).resolve().parents[2] / "target/internal/Cartello.app"
DRIVERS = {"kosmickrisp": "28"}


def run(app, game, driver, root, fields=180, readback=True, extra=None, options=None,
        warmup=0, load=False, save=False, timeout=60, expected_fault=None, uncapped=False,
        legacy=False, on_ready=None, stop_when=None, on_regions=None, field_commands=None,
        on_save_status=None):
    if driver not in DRIVERS:
        raise ValueError("Unexpected candidate renderer")
    if not (root / ".cartello-test").is_file() or not root.resolve().is_relative_to(
            Path(tempfile.gettempdir()).resolve()):
        raise ValueError("Use a marked temporary directory")
    helper = app / "Contents/MacOS/CartelloPlayer"
    settings = dict(upscale=2, crt=False, vsync=True, widescreen=False, fullscreen=False,
                    integer_scaling=False, ssaa=False, overclock=False, rewind=False,
                    volume=0.0, players=1, deadzone=10.0, rumble=False, swapAB=False, keyboardOnly=True)
    settings.update(options or {})
    env = {k: v for k, v in os.environ.items()
           if not k.startswith(("CARTELLO_", "VK_", "MESA_", "GRANITE_", "PARALLEL_RDP_", "SDL_VULKAN",
                                "MTL_", "METAL_", "DYLD_INSERT_LIBRARIES"))}
    env.update(CARTELLO_TEST_DATA=str(root), CARTELLO_DIAGNOSTICS="1", CARTELLO_READBACK=str(int(readback)))
    env.update(extra or {})
    if expected_fault:
        env["CARTELLO_TEST_FAULT"] = expected_fault[0]
    # Keep driver logs and game state local and disposable.
    log = root / "player.log"
    start = time.monotonic()
    with log.open("w") as stream:
        arguments = [helper, game, json.dumps(settings)]
        if not legacy:
            arguments.append(driver)
        process = subprocess.Popen(arguments, env=env,
                                   stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=stream,
                                   text=True, errors="replace")
        lines = queue.Queue()

        def drain():
            for line in process.stdout:
                lines.put((time.monotonic() - start, line.strip()))
            lines.put((0, None))

        thread = threading.Thread(target=drain, daemon=True)
        thread.start()
        timings, images, stamps, gpu, errors, capabilities = {}, {}, [], [], [], {}
        samples, profile, allocator = [], [], None
        costs, calls, allocations = {}, [], {}
        deadline = start + timeout
        # Once playback has started, a stalled field must not leave a frozen
        # test window up for the entire length of an endurance run.
        progress_deadline = deadline
        audio_queue, load_count, failed_loads = None, 0, 0
        valid, waits, rss, audio_empty = 0, None, 0, None
        try:
            while True:
                try:
                    remaining = min(deadline, progress_deadline) - time.monotonic()
                    if remaining <= 0:
                        raise queue.Empty
                    t, line = lines.get(timeout=remaining)
                except queue.Empty:
                    raise TimeoutError(f"Player timed out after {len(stamps)} measured fields")
                if line is None:
                    break
                if "VK_LOADER_LAYERS_ENABLE" in env and not line.startswith("CARTELLO"):
                    stream.write(line + "\n")
                # With no debug messenger the Khronos layer may use stdout.
                if len(errors) < 5 and any(marker in line for marker in ("VUID-", "Validation Error", "SYNC-HAZARD")):
                    errors.append(line[:400])
                if line == "CARTELLO_READY":
                    timings["ready"] = t
                    if on_ready:
                        on_ready(process.pid)
                    progress_deadline = time.monotonic() + 15
                    if uncapped:
                        process.stdin.write(chr(4))
                        process.stdin.flush()
                    if load:
                        process.stdin.write(chr(2))
                        process.stdin.flush()
                    continue
                if not line.startswith("CARTELLO_V1 "):
                    continue
                kind, *parts = line.split()[1:]
                if kind == "GPU":
                    gpu = parts
                    timings["device"] = t
                elif kind == "PROFILE":
                    profile = list(map(int, parts))
                elif kind == "ALLOCATOR":
                    allocator, = parts
                elif kind == "ALLOC":
                    allocations[int(parts[0])] = tuple(map(int, parts[1:]))
                elif kind == "COST":
                    costs[int(parts[0])] = tuple(map(int, parts[1:]))
                elif kind == "CALL":
                    calls.append((parts[0], int(parts[1]), int(parts[2])))
                elif kind == "SAMPLE":
                    keys = ("field", "footprint", "rss", "tracked", "cpu_us", "triangles", "rectangles")
                    if len(parts) > len(keys):
                        keys += ("conflicts", "conflict_ns", "render_ns", "present_ns")
                    values = dict(zip(keys, map(int, parts), strict=True))
                    if values["field"] in allocations:
                        values["allocations"], values["allocated_bytes"] = allocations.pop(values["field"])
                    samples.append(values)
                    rss = max(rss, values["rss"] // 1024)
                elif kind == "CAPS":
                    keys = ("subgroup_size", "int8", "int16", "sync2", "swapchain_format")
                    capabilities = dict(zip(keys, map(int, parts), strict=True))
                elif kind == "SAVE":
                    if on_save_status and parts in (["pending"], ["recovered"]):
                        on_save_status(parts[0])
                    elif parts != ["recovered"]:
                        errors.append("save-" + "-".join(parts))
                elif kind == "ERROR":
                    errors.append(" ".join(parts))
                elif kind in ("PRESENT", "RUNNING", "INITIALIZED"):
                    timings[kind.lower()] = t
                elif kind == "LOAD" and parts == ["ok"]:
                    timings["load"] = t
                    load_count += 1
                elif kind == "LOAD" and parts == ["failed"]:
                    failed_loads += 1
                elif kind == "AUDIO_QUEUE":
                    keys = ("submissions", "initial_empty", "later_empty", "overruns", "total_us", "peak_us")
                    audio_queue = dict(zip(keys, map(int, parts), strict=True))
                elif kind == "AUDIO_EMPTY":
                    audio_empty = int(parts[0])
                elif kind == "WAITS":
                    waits = int(parts[0])
                elif kind == "REGIONS" and on_regions is not None:
                    index, rgb = parts
                    on_regions(int(index), bytes.fromhex(rgb))
                elif kind == "IMAGE":
                    stage, index, size, fmt, lit, signature = parts
                    if int(lit):
                        timings.setdefault("first_lit_" + stage, t)
                    images.setdefault(stage, []).append([int(index), size, fmt, int(lit), signature])
                elif kind == "FIELD":
                    progress_deadline = time.monotonic() + 15
                    index, ns, lit = map(int, parts)
                    if warmup <= index < warmup + fields:
                        stamps.append(ns)
                        valid += lit
                    if not profile and index % 120 == 60:
                        mem = subprocess.run(["ps", "-o", "rss=", "-p", str(process.pid)],
                                             capture_output=True, text=True)
                        if mem.stdout.strip().isdigit():
                            rss = max(rss, int(mem.stdout))
                    if field_commands and (commands := field_commands(index)):
                        process.stdin.buffer.write(commands)
                        process.stdin.buffer.flush()
                    if save and index == fields + warmup - 25:
                        process.stdin.write(chr(1))
                        process.stdin.flush()
                    if stop_when and not process.stdin.closed and stop_when():
                        process.stdin.close()
                    if index + 1 >= warmup + fields and not process.stdin.closed:
                        process.stdin.close()
            status = process.wait(timeout=10)
        finally:
            if not process.stdin.closed:
                process.stdin.close()
            if process.poll() is None:
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
            thread.join(timeout=2)
            process.stdout.close()
    messages = log.read_text(errors="replace")
    markers = ("VUID-", "Validation Error", "SYNC-HAZARD")
    for i, line in enumerate(messages.splitlines()):
        if any(k in line for k in markers):
            raise RuntimeError("Validation failure: " + "\n".join(messages.splitlines()[i:i+6])[:1600])
    if expected_fault:
        stage, code = expected_fault
        if (status != code or errors != [stage]
                or any((phase in timings) != (code == 23) for phase in ("running", "ready", "present"))):
            raise RuntimeError(f"Unexpected exit for {stage}: {status}, {timings}, {errors}")
        return
    if stop_when:
        if status or errors or not gpu or gpu[0] != DRIVERS[driver] or not stop_when():
            raise RuntimeError(f"Incomplete guest test (exit {status}, errors {errors})")
        return
    if status or errors or not gpu or gpu[0] != DRIVERS[driver] or len(stamps) < fields or "present" not in timings:
        raise RuntimeError(f"Exit {status}, events {timings}, errors {errors}, fields {len(stamps)}")
    if load and "load" not in timings:
        raise RuntimeError("State load was not acknowledged")
    if readback and ("first_lit_final" not in timings or "first_lit_vi" not in timings):
        raise RuntimeError("No nonblack GPU readback")
    intervals = [(b-a)/1e6 for a, b in zip(stamps, stamps[1:])]
    slow = []
    for i, ms in enumerate(intervals):
        if ms < 25:
            continue
        field = warmup + i + 1
        detail = dict(field=field, ms=round(ms, 3))
        if field in costs and field-1 in costs:
            for label, previous, current in zip(('conflict_ms', 'render_ms', 'present_ms'),
                                                costs[field-1], costs[field], strict=True):
                detail[label] = round((current-previous)/1e6, 3)
            # Calls can overlap on different threads. Do not sum their durations.
            detail["calls"] = [[name, round((start-stamps[i])/1e6, 3), round((end-start)/1e6, 3)]
                               for name, start, end in calls if end > stamps[i] and start < stamps[i+1]]
        slow.append(detail)
    quantiles = statistics.quantiles(intervals, n=100, method="inclusive")
    cache = root / "cache" / (driver + "-pipelines.bin")
    return dict(driver=driver, gpu=" ".join(gpu), caps=capabilities, fields=len(stamps),
                profile=profile, allocator=allocator, samples=samples, slow_fields=slow,
                over_25ms=sum(x > 25 for x in intervals),
                over_50ms=sum(x > 50 for x in intervals), worst_ms=round(max(intervals), 3),
                duration_s=round((stamps[-1]-stamps[0])/1e9, 4),
                scale=settings["upscale"], vsync=settings["vsync"],
                warmup=warmup, requested_fields=fields, uncapped=uncapped, scanouts=valid,
                times={k: round(v, 4) for k, v in timings.items()}, waits=waits, images=images,
                cache_bytes=cache.stat().st_size if cache.exists() else 0, peak_sample_kib=rss,
                audio_queue=audio_queue, load_count=load_count, failed_loads=failed_loads,
                audio_empty=audio_empty, stalls=messages.count("Stalled compile"), vi_per_s=round(1000/statistics.mean(intervals), 2),
                intervals_ms=[round(quantiles[i-1], 3) for i in (50, 95, 99)])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--app", type=Path, default=APP,
                        choices=[APP, APP.parent.parent / "Cartello.app", Path("target/Cartello.app"),
                                 Path("target/internal/Cartello.app")])
    parser.add_argument("--roms", type=Path, help="Local directory of uncompressed ROMs")
    parser.add_argument("--fields", type=int, default=600)
    parser.add_argument("--cases", type=int, nargs="+", help="One-based indices in sorted ROM order")
    parser.add_argument("--warmup", type=int, default=0)
    parser.add_argument("--iterations", type=int, default=1)
    parser.add_argument("--scale", type=int, default=2, choices=(1, 2, 4, 8))
    parser.add_argument("--timing", action="store_true", help="Disable synchronous image readback")
    parser.add_argument("--uncapped", action="store_true", help="Toggle fast forward at player readiness")
    parser.add_argument("--fresh-cache", action="store_true", help="Give each launch an empty application cache")
    parser.add_argument("--no-subgroup", action="store_true")
    parser.add_argument("--no-small-types", action="store_true")
    parser.add_argument("--import-host", action="store_true")
    parser.add_argument("--output", type=Path, help="Local JSONL results, without filenames")
    args = parser.parse_args()
    if args.fields < 4 or args.warmup < 0 or args.iterations < 1:
        parser.error("Invalid field count or repetitions")
    if args.output:
        args.output.open("x").close()
    failures = 0
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        (root / ".cartello-test").touch()
        if args.roms:
            games = sorted(g for g in args.roms.iterdir() if g.suffix.lower() in (".z64", ".n64", ".v64", ".bin"))
            if not games:
                parser.error("No uncompressed cartridges found")
        else:
            games = [root / "Test.z64"]
            games[0].write_bytes(video_test())
        if args.cases and any(n < 1 or n > len(games) for n in args.cases):
            parser.error("Case number outside the selected cartridge list")
        for number, game in enumerate(games):
            if args.cases and number+1 not in args.cases:
                continue
            for n in range(args.iterations):
                for driver in DRIVERS:
                    record = dict(case=number+1, run=n+1, driver=driver)
                    print(f"{number+1:02}/{len(games)} {game.stem} {driver}", end=" ", flush=True)
                    try:
                        extra = {"PARALLEL_RDP_ALLOW_EXTERNAL_HOST": "1"} if args.import_host else {}
                        if args.no_subgroup:
                            extra["PARALLEL_RDP_SUBGROUP"] = "0"
                        if args.no_small_types:
                            extra["PARALLEL_RDP_SMALL_TYPES"] = "0"
                        session = root / f"{number}-{n}-{driver}"
                        session.mkdir()
                        (session / ".cartello-test").touch()
                        # Share the per-driver caches only, never prior sessions' saves.
                        if not args.fresh_cache:
                            (root / "cache").mkdir(exist_ok=True)
                            (session / "cache").symlink_to(root / "cache", target_is_directory=True)
                        record.update(run(args.app, game, driver, session, args.fields, not args.timing,
                                          extra, {"upscale": args.scale}, args.warmup,
                                          uncapped=args.uncapped,
                                          timeout=60+(args.fields+args.warmup)/20))
                        print("OK", record["fields"], record["times"], flush=True)
                    except (RuntimeError, TimeoutError, OSError, subprocess.SubprocessError) as error:
                        failures += 1
                        record["error"] = str(error)
                        print("FAIL", error, flush=True)
                    if args.output:
                        with args.output.open("a") as file:
                            print(json.dumps(record), file=file)
    if failures:
        raise SystemExit(f"{failures} player sessions failed")


if __name__ == "__main__":
    main()
