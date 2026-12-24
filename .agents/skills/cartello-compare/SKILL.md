---
name: cartello-compare
description: Compare two Cartello profile builds on KosmicKrisp using paired synthetic performance runs, VI and final image equality, tail latency and memory checks.
---

Read macOS/Development.md. Choose a single change and metric. Preserve the reference before rebuilding and use two signed profile bundles on the same machine and locked graphics runtime.

1. Review the build inputs and candidate scope. For the included VI view trial use the documented normal and CARTELLO_TRIAL_UNORM profile builds. Keep the same power mode and window conditions. Close unrelated heavy work.
2. Run `python3 -B macOS/Tests/compare_runs.py --reference target/profile/Cartello.app --candidate target/lab/unorm/Cartello.app --fast --pairs 5 --fields 600` for that trial. Substitute the actual paths for other changes. Use a separate invocation without --fast for pacing.
3. The runner checks both image stages before timing. On mismatch use cartello-results first_divergence with the run ID or inspect check.json. Stop there. Never mix traced runs, timers, validation, readback, driver changes, stale builds or incomplete pairs.
4. Read summary.json or use cartello-results compare_runs. Report all paired deltas, median, CPU microseconds per field, P99, stalls, audio gaps and peak footprint. A candidate still needs accuracy and compatibility checks. Mixed results or too few pairs are inconclusive. Preserve that verdict without retrying for a favorable number.

For isolated RSP vector work, run `bash macOS/Tools/rust_checks.sh codspeed` after setup. Check that the 256-vector batch has a structured result. Keep the runner’s skip-upload option and its profile directory private.

Keep JSONL, Bencher files and traces local. Distinguish isolated vector or synthetic improvements from gameplay performance.
