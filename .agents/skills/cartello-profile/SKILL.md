---
name: cartello-profile
description: Investigate a CartelloPlayer pause, GPU stage, CPU cost or memory increase on Apple silicon with one bounded synthetic Instruments trace or Granite diagnostic.
---

Read macOS/Development.md. Choose one question. Use the synthetic fill and the normal profile build produced by `./macOS/build.sh profile`. Never launch a library game automatically.

Use docs/n64/native-progress.md for the scope of measured hardware. Keep guest fields, game updates, host throughput and displayed frames distinct. A paused run or trace with capture enabled cannot support a speed or efficiency claim.

1. Pick one mode for `python3 -B macOS/Tests/profile_player.py MODE`. Use time for native CPU stacks, metal for scheduling, memory for footprint, allocations for live objects or calls for host waits. Use timers-1 or timers-2 to inspect existing GPU intervals. Use control for a single uninstrumented observation. Measure the current candidate alone. Only pinned ares serves as a game behavior reference, in a separate replay.
2. The runner checks UUIDs and attaches to the ready helper PID. Do not attach to the library or all processes. Use the reported ID with cartello-results summarize_hitches and cartello-instruments analyze_time or analyze_allocations as applicable. Without MCP, inspect the run's tracks.txt and the named detail with xcrun xctrace show.
3. Tie the slow field to the observed wait, submission, scanout or presentation interval. Distinguish elapsed host waits, CPU sample weights and GPU intervals. Do not sum nested intervals or add overlapping memory measures.
4. Report mode, field window, measured units, evidence and remaining uncertainty. Exclude diagnostic observations from speed comparisons. Keep traces and symbols on this Mac.

Stop after one usable capture or one failure. Preserve the reason for any failed attachment, unresolved symbols or unsupported timestamp. Leave global Metal shader validation off on affected systems.
