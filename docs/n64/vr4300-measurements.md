# Measuring VR4300 work

Use [the current build](../../macOS/Development.md#vr4300-interpreter-and-player-tests) for host measurements. Use [ares](../../macOS/Development.md#game-behavior-with-ares) exclusively for game behavior. Keep these questions separate.

| Question | Workload | What to record |
| --- | --- | --- |
| How much CPU work completed? | `./macOS/build.sh benchmark-cpu` runs [fixed guest programs](../../src/device/cpu/bench.rs). | The VR4300 rows contain workload, issued instructions, guest clocks, final hash and host nanoseconds. Divide elapsed ns by issued instructions only for this workload. Guest interlocks or cache misses can change clocks independently. |
| How expensive are mappings? | The REMAP cases rewrite a TLB entry and exercise overlapping ASIDs. | Record page size, iterations, serialized COP0 size, final hash and host nanoseconds. Serialization occurs after the measured loop. |
| Does the packaged player keep up? | `python3 -B macOS/Tests/compare_runs.py --workload cpu --repeat 5 --fields 600` after a profile build. | Check changing output in the separate preflight. Record paced VI/s, p99, stalls, queue starvation, CPU microseconds per field and peak process footprint. Use a separate invocation with `--fast` for headroom. |
| Did the game produce a new image? | Run a fresh authorized script via the ares protocol and use a separate candidate-only cadence pass. | VI origin writes can occur more than once per field. A game can also update a buffer in place. Inspect guest events and actual scanout before drawing an FPS conclusion. |
| Can it resume? | `python3 -B macOS/Tests/save_compatibility.py` and `python3 -B macOS/Tests/save_reliability.py`. | Record slot integrity, pending writes, recovery, distinct memory sizes, original framebuffer and renderer bytes. A successful load acknowledgement alone is insufficient. |

## Initial M6 exercise

The current interpreter ran eight fixed instruction workloads and three mapping workloads. In one release-mode invocation, the integer case issued 16,777,217 guest instructions in 16,777,313 guest clocks. Each of the three dependent load cases issued 16,777,217 instructions in 20,971,658 clocks. This checks exercise coverage. No historical or alternate-profile timing enters the acceptance suite.

A separate single paced player measurement on the synthetic CPU program returned 59.83 fields/s with an 18.627 ms p99 interval, 6,002.82 CPU microseconds per field and 236.31 MiB peak sampled footprint. The 240 measured fields contained no intervals over 25 ms. The audio queue reported no empty submissions. The synthetic program has no audio workload, so this gives no evidence about real audio starvation. The measured player uses the existing interpreter. These figures do not measure the experimental translator or any commercial game.

See [the native work log](native-progress.md) for experimental coverage and [the qualification plan](apple-silicon-core-plan.md#candidate-only-performance-targets) for repeated measurements, thermal tests and additional Macs.
