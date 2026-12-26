---
name: cartello-perf
description: Measure Cartello player speed, compare a candidate with the released 1.0, or explain a pause, GPU wait, CPU cost or memory increase with one Instruments trace. Use before and after changes to the emulated device, renderer, audio or video code.
---

Read section 4 of macOS/Development.md. Use generated programs only. Never launch a library game without an explicit request.

## Measure

1. Build with `./macOS/build.sh profile`.
2. Run `python3 -B macOS/Tests/compare_runs.py --workload cpu --fast --repeat 5 --fields 600` for throughput. Drop `--fast` for pacing. Repeat both with `--workload fill16`, which also covers a guest idle loop.
3. Read a result with `python3 -B macOS/Tools/agents.py compare_runs measure-ID`. `list_runs` shows the IDs.
4. For interpreter-only work, run `./macOS/build.sh benchmark-cpu` on both revisions. Compare rows only when instructions, clocks and state hashes agree.

`compare_runs.py` measures one build. It cannot prove a speedup by itself. A before and after claim needs both builds run alternately on the same Mac, power state, display and settings, with the spread of each side reported. The runner that alternates 1.0 and a candidate is phase 2 work. Until it exists, say that the 1.0 comparison was not made. `git show v1.0.0:macOS/Tests/compare_runs.py` holds the earlier paired runner. `benchmark-cpu` does not exist in 1.0.

Version 1.0 is a baseline for speed and saves only. It is never evidence of correct emulation.

## Explain

1. Choose one question and one mode for `python3 -B macOS/Tests/profile_player.py MODE`: `time` for CPU stacks, `metal` for GPU scheduling, `calls` for host waits, `memory` or `allocations` for footprint, `timers-1` or `timers-2` for GPU intervals, `control` for no instrumentation.
2. Use the reported ID with `python3 -B macOS/Tools/agents.py summarize_hitches ID`. Analyze the `.trace` with Axiom's `xcprof` or `xcrun xctrace export`.
3. Tie the slow field to one wait, submission, scanout or presentation interval. Do not add nested intervals or overlapping memory figures.

Stop after one usable capture or one failure. Traced, validated or image-reading runs never count as timings. Report guest fields, new game images, host throughput and displayed frames separately. Keep traces, symbols and results on this Mac.
