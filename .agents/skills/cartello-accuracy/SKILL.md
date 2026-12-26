---
name: cartello-accuracy
description: Check Cartello CPU, RSP, RDP, VI, AI or PI behavior against nemu64-test, published hardware measurements and pinned ares. Use after emulated hardware changes, for a behavior mismatch, or to compare a synthetic replay.
---

Read docs/n64/accuracy-evidence.md before interpreting a mismatch. Cite the manual section, state the expected observable and test the smallest generated case that separates the plausible causes.

## Conformance

1. Run `python3 -B macOS/Tools/check.py core`, then `./macOS/build.sh`.
2. Build a missing guest with `python3 -B macOS/Tools/setup.py base`. This downloads pinned sources.
3. Run `python3 -B macOS/Tests/accuracy.py base --baseline macOS/Tests/nemu-base.json`. Add the `timing`, `cycle` and `cop0hazard` groups from macOS/Development.md for CPU timing, interrupt or DMA changes. Report pass and failure counts.
4. Run `python3 -B macOS/Tests/smoke.py` and `python3 -B macOS/Tests/qualification.py --only clipped --app target/Cartello.app` for graphics.
5. For vector changes, the `vectors` lane of the core tier runs the scalar comparison. Keep minimized failing seeds.

## Replay against ares

Pinned ares is the only emulator reference for behavior. Never use upstream Gopher64, an earlier Cartello, another driver or an old capture.

1. Build with `./macOS/build.sh profile`. Install ares with `python3 -B macOS/Tools/setup.py ares` if it is missing.
2. Run `python3 -B macOS/Tests/compare.py synthetic --controller --memory 4`, then `--memory 8`. Each side needs three cold boots.
3. Find the first difference with `python3 -B macOS/Tools/agents.py first_divergence ares-ID`.

Private games need an explicit request for that session. Matching samples do not prove that a scene completed.

Stop on the first new failure, incomplete output, timeout, changed manifest or image difference. Name the first failing case and what remains unchecked. Never regenerate a baseline to clear a failure, and never count partial or unstable evidence as a pass. Native worker checks belong to `cartello-lab`.
