---
name: cartello-accuracy
description: Check Cartello CPU, RSP, RDP and VI accuracy after emulator changes. Use for nemu64-test, hardware probes, deterministic image checks or regression triage.
---

Work at the checkout root. Read AGENTS.md and macOS/Development.md. Use generated fixtures and pinned test software only.

Before interpreting a mismatch, use docs/n64/accuracy-evidence.md. Cite the manual section, state the expected observable and test the smallest generated case that distinguishes plausible causes. Separate published component measurements from fresh ares game comparisons.

1. Run `python3 -B -m unittest discover -s macOS/Tests`. For a native change, rebuild with `./macOS/build.sh test` and `./macOS/build.sh`.
2. Build missing test tools with `python3 -B macOS/Tools/setup.py base`. Check the guest revision and SHA against macOS/Tests/nemu-base.json. Different images require separate evidence.
3. Run `python3 -B macOS/Tests/accuracy.py base --baseline macOS/Tests/nemu-base.json`. To retain a full comparison, add --output with an unused JSON filename under target/lab. Use only the tracked guest manifest. Historical runs and files in target/lab cannot establish accuracy. Give both pass and failure counts.
4. Run `python3 -B macOS/Tests/smoke.py` and `python3 -B macOS/Tests/qualification.py --only clipped --app target/Cartello.app`. For the native experiment run `python3 -B macOS/Tests/native_metal.py`. Only pinned ares can supply game behavior evidence.
5. For vector changes also run `cargo test --locked --manifest-path macOS/Benchmarks/Cargo.toml --test lanes`. Preserve minimized failing seeds.

Stop on the first new failure, incomplete output, timeout, changed manifest or image discrepancy. Identify the first offending case and what remains unchecked. Never regenerate the baseline to clear a failure. Keep raw guest logs, cartridges and states local.
