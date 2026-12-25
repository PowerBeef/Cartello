# Cartello project instructions

Cartello is an independent Nintendo 64 emulator. The canonical repository is [PowerBeef/Cartello](https://github.com/PowerBeef/Cartello). Use the root of the current checkout for commands and paths. See [CONTRIBUTING.md](CONTRIBUTING.md) for the source map and [macOS/README.md](macOS/README.md) for build and verification commands.

## Native Mac app

- Target Apple silicon and macOS 27+. Use `./macOS/build.sh` for the SwiftUI app. Cargo builds the arm64 library only. SwiftUI is the sole frontend. Keep optional services out of public builds.
- Keep KosmicKrisp as the sole public graphics driver. The public player rejects MoltenVK requests and reports startup errors without changing drivers. The comparison and profiling builds use `CARTELLO_INTERNAL` in Swift and the `internal-moltenvk` Cargo feature.
- Keep the library and the game player in separate processes. The player owns the SDL window and polls GameController. Match changes to `macOS/Player/Core.h` with `src/ui/apple.rs`. Coordinate changes to `CARTELLO_V1` messages and `CARTELLO_READY` across producers, the Swift parser and the Python tools.
- Use a full build after Rust, C++, bridge, dependency or build-script changes. Use `./macOS/build.sh swift` only with a matching existing public bundle. The internal equivalent is `./macOS/build.sh internal swift`.
- Only package the public app with `python3 -B macOS/Dependencies/archive.py`. Internal and profiling apps have separate identifiers and output folders.

Run checks on the local Mac. Use `python3 -B macOS/Dependencies/release.py all` for portable tests, fresh RustSec audits of both lockfiles, native builds and synthetic graphics. For release builds, follow [the local release checklist](macOS/Release.md). Keep signed releases, credentials and compatibility references outside the checkout. Signing, draft creation and publication are separate operations. Keep app-scoped read access local. The player reads the short-lived resource bookmark from stdin before command bytes. The retry command is byte 8 and the Rust bridge handles it before SDL. Exercise initial access, relaunch and bookmark renewal with `python3 -B macOS/Tests/sandbox_access.py` and check rejection of malformed files with `python3 -B macOS/Tests/invalid_inputs.py`.

## Data and dependencies

- Preserve the one-time migration from Gopher64 Metal and the original data. Keep legacy settings read-only. Preserve controller bit mappings, the serialized device layout and all four state members, including opaque `ra_state` when offline. Drain pending writes before closing the player.
- Use the supplied synthetic fixtures and disposable test directories for routine graphics checks. Keep local cartridges, saves, credentials, traces and build products out of commits, CI and reports. Gameplay runs and endurance benchmarks are separate from compilation and documentation work.
- Keep the two submodules pinned. ParaLLEl-RDP is a vendored snapshot. Preserve its notices and update [THIRD_PARTY.md](THIRD_PARTY.md) when revisions change.
- Keep the graphics lock, preparation recipe, manifest validation and package checks consistent. If the recipe or lock changes, rebuild the runtime with `python3 macOS/Dependencies/prepare.py` before building the app.

## Verification

Choose checks that exercise the affected area. For save changes, use [the cross-version fixture](macOS/Tests/save_compatibility.py) with a prior app kept outside the build output. Distinguish compilation, bundle verification, synthetic rendering, gameplay and measured performance in reports. For documentation work, check links and command examples against the checkout. Before committing, review the staged paths and run `git diff --cached --check`.

## Accuracy and performance work

Use the [development guide](macOS/Development.md) and the repository skills `$cartello-accuracy`, `$cartello-profile`, `$cartello-compare` and `$cartello-compatibility`. Run `python3 -B -m unittest discover -s macOS/Tests` after changing the tools. Treat a matching guest baseline as a regression check and disclose outstanding failures. Keep traces, validation, timestamps and image readback separate from timed runs. Keep the VI image-view trial profile-only unless matched evidence justifies promotion. Never upload a local benchmark or enable hosted submission as a side effect of testing.
