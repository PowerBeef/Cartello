# Cartello project instructions

Cartello is an independent Nintendo 64 emulator. The canonical repository is [PowerBeef/Cartello](https://github.com/PowerBeef/Cartello). Use the root of the current checkout for commands and paths. See [CONTRIBUTING.md](CONTRIBUTING.md) for the source map and [macOS/README.md](macOS/README.md) for build and verification commands.

## Native core work

Start with the [roadmap](docs/n64/apple-silicon-core-plan.md), [current gates](docs/n64/native-progress.md#accuracy-checkpoint) and [evidence guide](docs/n64/accuracy-evidence.md). Validation is paused. Documentation, Git and packaging work do not resume gameplay, benchmarks or incomplete sweeps. Preserve the existing logs. When work resumes, distinguish completed, interrupted, blocked and unstarted cases. Never credit a partial trace as a pass.

- Use Nintendo and processor manuals for documented behavior. Record edition and section. Check timing against published hardware measurements with matching assumptions. The current setup has no physical N64. Record gaps explicitly.
- Derive predictions from revision-matched software locally. Verify them with generated guests and fresh observations. Use pinned ares as the sole emulator for game comparisons. Preserve disagreements and investigate the first causal difference. Keep any game-specific addresses and timing constants out of the core.
- Protect the test design. Freeze revisions, inputs and criteria before opening held-out cases. A case used to tune the candidate becomes a development case. Do not combine results from different candidates or count a reused capture as another trial.
- Keep commercial research under ignored `Research.local/` or outside the checkout. Use `target/lab/` for generated evidence. Check ignored paths before staging. Never publish a private inventory, manual mirror, source checkout, dump, game-specific script, screenshot, hash or save. Inspect every new binary. The two immutable generated v1 fixtures are documented in [their provenance notes](macOS/Tests/Fixtures/README.md).

## Native Mac app

- Target Apple silicon and macOS 27+. Use `./macOS/build.sh` for the SwiftUI app. Cargo builds the arm64 library only. SwiftUI is the sole frontend. Keep optional services out of public builds.
- Keep KosmicKrisp as the sole public graphics driver. The public player rejects MoltenVK requests and reports startup errors without changing drivers. The internal and profiling builds use `CARTELLO_INTERNAL` in Swift and the `internal-moltenvk` Cargo feature.
- Keep the library and the game player in separate processes. The player owns the SDL window and polls GameController. Match changes to `macOS/Player/Core.h` with `src/ui/apple.rs`. Coordinate changes to `CARTELLO_V1` messages and `CARTELLO_READY` across producers, the Swift parser and the Python tools.
- Use a full build after Rust, C++, bridge, dependency or build-script changes. Use `./macOS/build.sh swift` only with a matching existing public bundle. The internal equivalent is `./macOS/build.sh internal swift`.
- Only package the public app with `python3 -B macOS/Dependencies/archive.py`. Internal and profiling apps have separate identifiers and output folders.

Run checks on the local Mac. Use `python3 -B macOS/Dependencies/release.py all` for portable tests, fresh RustSec audits of both lockfiles, native builds and synthetic graphics. For release builds, follow [the local release checklist](macOS/Release.md). Keep signed releases and credentials outside the checkout. Keep private evidence in the locations above. Signing, draft creation and publication are separate operations. Keep app-scoped read access local. The player reads the short-lived resource bookmark from stdin before command bytes. The retry command is byte 8 and the Rust bridge handles it before SDL. Exercise initial access, relaunch and bookmark renewal with `python3 -B macOS/Tests/sandbox_access.py` and check rejection of malformed files with `python3 -B macOS/Tests/invalid_inputs.py`.

## Data and dependencies

- Preserve the one-time migration from Gopher64 Metal and the original data. Keep legacy settings read-only. Preserve controller bit mappings, the serialized device layout and all four state members, including opaque `ra_state` when offline. Drain pending writes before closing the player.
- Use the supplied synthetic fixtures and disposable test directories for routine graphics checks. Keep local cartridges, saves, credentials, traces and build products out of commits, CI and reports. Gameplay runs and endurance benchmarks are separate from compilation and documentation work.
- Keep the two submodules pinned. ParaLLEl-RDP is a vendored snapshot. Preserve its notices and update [THIRD_PARTY.md](THIRD_PARTY.md) when revisions change.
- Keep the graphics lock, preparation recipe, manifest validation and package checks consistent. If the recipe or lock changes, rebuild the runtime with `python3 macOS/Dependencies/prepare.py` before building the app.

## Verification

Choose checks that exercise the affected area. For save changes, use [the immutable 4 and 8 MiB fixtures](macOS/Tests/save_compatibility.py) with the current public player. Distinguish compilation, bundle verification, synthetic rendering, gameplay and measured performance in reports. For documentation work, check links and command examples against the checkout. Before committing, review the staged paths and run `git diff --cached --check`.

## Accuracy and performance work

Use the [development guide](macOS/Development.md) and the repository skills `$cartello-accuracy`, `$cartello-profile`, `$cartello-compare` and `$cartello-compatibility`. Run `python3 -B -m unittest discover -s macOS/Tests` after changing the tools. Use [pinned ares](macOS/Development.md#game-behavior-with-ares) exclusively for game behavior. Never use upstream Gopher64, previous Cartello builds, checkpoints, saved captures, other drivers or old configurations as references. Record absolute performance on the current candidate separately. Use guest assertions, source predictions and console measurements for component investigation only. Disclose outstanding failures. Keep traces, validation, timestamps and image readback separate from timed runs. Keep experimental native code isolated until the [acceptance gates](docs/n64/native-progress.md) pass. Preserve the shipping entitlements. Never upload a local benchmark or enable hosted submission as a side effect of testing.
