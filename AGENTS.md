# Cartello project instructions

Cartello is an independent Nintendo 64 emulator for Apple silicon Macs. The canonical repository is [PowerBeef/Cartello](https://github.com/PowerBeef/Cartello). Run commands from the root of the current checkout. See [CONTRIBUTING.md](CONTRIBUTING.md) for the source map and [macOS/README.md](macOS/README.md) for build commands.

## Two lanes

| | Product | Lab |
| --- | --- | --- |
| What | The shipping player: Rust interpreter, ParaLLEl-RDP on KosmicKrisp, SwiftUI app | The native worker: ARM64 translator, bus timing model, Metal 4.1 renderer |
| Where | Everything outside the lab paths | `macOS/Native`, `src/native_lab.rs`, `src/device/bus` and code under `cartello_native` |
| State | **Active** | **Frozen.** Work resumes only on an explicit request that names the experiment |

- Product work includes synthetic checks and synthetic speed measurements. Private games still need an explicit request each time.
- Take an idea from the lab into the product only when a measurement shows that it helps. Keep it small and give it its own test.
- Do not add lab hooks to shared files.

## How changes land

1. Work directly on `main`. Give each commit one purpose and keep it small enough to review in one sitting. Commit and push only when asked.
2. Run `python3 -B macOS/Tools/check.py`. It chooses checks from the files not yet pushed and names any runtime check still needed. No hosted checks run, so do this before every push.
3. For a change to the emulated device, renderer, audio or video code, record a before and after speed result. No core change ships without one.
4. Before committing, review the staged paths and run `git diff --cached --check`.

Report compilation, bundle verification, synthetic rendering, gameplay and measured speed as separate things. Say what was not run and disclose outstanding failures. Never credit a partial or interrupted run as a pass, and never count a reused capture as another trial.

For documentation work, check links and command examples against the checkout.

## References

- **Correct behavior:** Nintendo and processor manuals, published hardware measurements, and pinned ares as the only emulator reference. Never use upstream Gopher64, an earlier Cartello, another driver or an old capture as evidence of correctness.
- **Speed and saves:** the released Cartello 1.0 is the baseline. Compare alternating runs of generated programs on the same Mac. Saves must load in both directions.
- **Component work:** guest assertions, source predictions and console measurements investigate one component. They do not prove game behavior.
- Preserve disagreements and investigate the first causal difference. Never regenerate a baseline or fixture to clear a failure.

## Always

- **Private data stays private.** Keep commercial research in ignored `Research.local/` or outside the checkout, games in ignored `roms/`, and generated evidence in `target/`. Keep cartridges, saves, credentials, traces, dumps, build products, private screenshots, hashes, inventories, manual mirrors, source checkouts and game-specific scripts out of commits, uploads, CI and reports. Check ignored paths before staging. Inspect every new binary. Leave the reserved validation cases unopened.
- **Public builds use KosmicKrisp only.** MoltenVK stays in the internal and profile builds. Optional services stay out of public builds.
- **User data is safe.** Preserve the one-time migration from Gopher64 Metal, the original data, controller mappings and the save-state layout.
- **Dependencies stay pinned.** Keep both submodules at their recorded revisions. Update [THIRD_PARTY.md](THIRD_PARTY.md) when a vendored revision changes.
- **Release steps are separate.** Signing, drafting and publishing each need their own approval. Keep credentials and signed output outside the checkout. Preserve the shipping entitlements. Never upload a benchmark or enable hosted submission as a side effect.
- Keep game-specific addresses and timing constants out of the core.

## Rules and skills

Read the matching file before editing an area. Claude Code loads these by path.

| Area | Rules |
| --- | --- |
| Emulated device, CPU, saves | [core](.claude/rules/core.md) |
| Renderer, drivers, shaders | [graphics](.claude/rules/graphics.md) |
| SwiftUI app and player process | [app](.claude/rules/app.md) |
| Packaging and release tools | [release](.claude/rules/release.md) |
| Native worker and its guides | [lab](.claude/rules/lab.md) |

Skills live in `.agents/skills` and are linked from `.claude/skills`: `cartello-check`, `cartello-perf`, `cartello-accuracy`, `cartello-release` (by name only) and `cartello-lab`.
