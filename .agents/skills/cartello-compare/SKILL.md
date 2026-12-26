---
name: cartello-compare
description: Check Cartello behavior against pinned ares and measure performance separately on the current candidate.
---

Read macOS/Development.md and docs/n64/native-progress.md. Use the checkout root. Keep all outputs local.

Review docs/n64/accuracy-evidence.md. Keep source predictions, inputs and held-out cases in ignored local storage. Record interrupted trials without counting a pass. Keep controls and scene checks separate. A paused comparison stays paused during documentation and publication work.

1. Build the current profile with `./macOS/build.sh profile`. Install the missing test tools with `python3 -B macOS/Tools/setup.py base ares`. Never use an earlier app, driver, settings profile, upstream fork, checkpoint or saved game trace as a reference.
2. Run `python3 -B macOS/Tests/compare.py synthetic --controller` with both 4 and 8 MiB using `--memory`. Require three cold boots of each participant per case. Inspect the first difference with cartello-results first_divergence or the local report. Treat missing evidence and unstable replays as blockers.
3. Only use an authorized private cartridge and new field script for an explicit game investigation. Never infer a completed scene from matching video samples or use a matching prefix for release approval.
4. Measure absolute performance separately with `python3 -B macOS/Tests/compare_runs.py --workload cpu --repeat 5 --fields 600`. Repeat with `--fast` for uncapped throughput. Keep Instruments, image readback and ares out of timed runs. Report repetitions, CPU time per field, interval tails, stalls, audio gaps and memory. Use cartello-results compare_runs for the local measurement ID.

Keep synthetic results distinct from gameplay. Never upload traces, cartridge identifiers or measurements.
