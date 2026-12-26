---
name: cartello-lab
description: Work on the frozen Cartello native worker, meaning the ARM64 translator, bus timing model and Metal 4.1 renderer. Use only when the user explicitly asks to resume, measure, move or retire it.
---

The native worker is frozen. `cartello_native`, `macOS/Native`, `src/native_lab.rs` and `src/device/bus` are outside product work. A documentation, Git or product task never resumes it.

1. Get an explicit request in this session that names the experiment. The next planned one is a short timing test that decides whether the worker continues.
2. Read docs/n64/apple-silicon-core-plan.md, docs/n64/native-progress.md and docs/n64/accuracy-evidence.md. For the private handoff, read `PAUSED.md` in the ignored research folder.
3. The tag `checkpoint/native-core-2026-12-26` holds the source as it was paused. Recorded evidence belongs to that source. After any change, start a new series in a fresh directory.
4. Leave the reserved cases unopened. The guard blocks them. Only the user can release them, by editing the private list the guard reads.
5. Run synthetic checks with `python3 -B macOS/Tests/native_checks.py` and `python3 -B macOS/Tests/native_metal.py`. Treat runs with capture, validation or concurrent workers as correctness evidence, never as timing. `native_metal.py` takes no options and starts GPU work at once, even with `--help`.

Separate completed, interrupted, blocked and unstarted cases. Keep logs. Never add worker code, entitlements or drivers to the public app. When the worker reveals a bug in the shipping player, fix that in its own product commit with a generated test.
