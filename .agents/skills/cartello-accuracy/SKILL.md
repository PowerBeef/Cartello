---
name: cartello-accuracy
description: Check Cartello CPU, RSP, RDP and VI accuracy after emulator changes. Use for nemu64-test, conformance, deterministic image checks or regression triage.
---

Work at the checkout root. Read AGENTS.md and macOS/Development.md. Use generated fixtures and pinned test software only.

1. Run `python3 -B -m unittest discover -s macOS/Tests`. For a native change, rebuild with `./macOS/build.sh test` and `./macOS/build.sh`.
2. Build missing test tools with `python3 -B macOS/Tools/setup.py base conformance`. Check the guest revision and SHA against macOS/Tests/nemu-base.json. Different images require separate evidence.
3. Run `python3 -B macOS/Tests/accuracy.py base --baseline macOS/Tests/nemu-base.json`. To retain a full comparison, add --output with an unused JSON filename under target/lab. Compare subsequent builds with that full file to catch new failures even when totals improve. Give both pass and failure counts.
4. For graphics, run `python3 -B macOS/Tests/accuracy.py conformance` and `python3 -B macOS/Tests/smoke.py`. Use the internal build and qualification.py --only clipped to check both copy and import paths. Distinguish upstream Angrylion comparisons from Cartello's own renderer checks.
5. For vector changes also run `cargo test --locked --manifest-path macOS/Benchmarks/Cargo.toml --test lanes`. Preserve minimized failing seeds.

Stop on the first new failure, incomplete output, timeout, changed manifest or image discrepancy. Identify the first offending case and what remains unchecked. Never regenerate the baseline to clear a failure. Keep raw guest logs, cartridges and states local.
