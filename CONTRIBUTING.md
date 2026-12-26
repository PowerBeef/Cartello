# Working on Cartello

The canonical repository is [PowerBeef/Cartello](https://github.com/PowerBeef/Cartello). Start with the [recursive clone instructions](README.md#build-on-mac) or update an existing checkout. Run the commands below from the repository root.

## Update an existing checkout

Check the current branch, local edits and remote before updating. If you have uncommitted work, save it on a branch before switching branches.

```sh
git status --short --branch
git remote -v
```

If `origin` still points to `PowerBeef/gopher64-metal`, update its URL once. Keep your own fork as `origin` if that is how you contribute.

```sh
git remote set-url origin https://github.com/PowerBeef/Cartello.git
```

For a clean checkout tracking Cartello directly, fast-forward `main` and initialize its pinned dependencies. If the fast-forward fails, inspect the local commits before reconciling them.

```sh
git switch main
git pull --ff-only
git submodule update --init --recursive
git submodule status --recursive
```

The native build uses `src/compat/sse2neon` for ARM wrappers and NEON reference tests. `retroachievements/rcheevos` is pinned for the optional achievements service. ParaLLEl-RDP is a [vendored snapshot](THIRD_PARTY.md#source-snapshots). Preserve any local submodule changes when updating old checkouts.

After moving a checkout, open the new folder in your editor. See the [Mac troubleshooting guide](macOS/README.md#troubleshooting) for cached compiler paths and moved ROMs.

## Where changes belong

| Area | Start here |
| --- | --- |
| SwiftUI library, settings, artwork and launch errors | [macOS/App](macOS/App) |
| Offline cheats and GameShark codes | [CheatSheet.swift](macOS/App/CheatSheet.swift), [Cheats.swift](macOS/Shared/Cheats.swift), [execution](src/cheats.rs) and [integration test](macOS/Tests/cheats.py) |
| Native controller discovery, mapping and profiles | [NativePad.swift](macOS/Shared/NativePad.swift), [PadMapping.swift](macOS/Shared/PadMapping.swift), [ControllerProfiles.swift](macOS/Shared/ControllerProfiles.swift) |
| Port assignment, settings encoding and renderer selection | [macOS/Shared](macOS/Shared) |
| Player process and Swift-to-Rust interface | [macOS/Player](macOS/Player) and [src/ui/apple.rs](src/ui/apple.rs) |
| Nintendo 64 hardware, SDK behavior and test sources | [Research guide](docs/n64/README.md) and [source catalog](docs/n64/sources.csv) |
| Emulated hardware, input and persistence | [src/device](src/device), [src/ui](src/ui) and [src/savestates.rs](src/savestates.rs) |
| Graphics initialization, memory use and shader preparation | [src/ui/video.rs](src/ui/video.rs), [parallel-rdp/interface.cpp](parallel-rdp/interface.cpp) and [build.rs](build.rs) |
| Mac dependency preparation and bundle checks | [macOS/Dependencies](macOS/Dependencies) |
| Optional services | [Feature declarations](Cargo.toml) and [internal setup](macOS/README.md#optional-developer-services) |
| Save compatibility | [Persistent data](src/ui/storage.rs) and [immutable format checks](macOS/Tests/save_compatibility.py) |
| Software updates | [Checks and prompts](macOS/App/SoftwareUpdates.swift) · [Version policy](macOS/App/UpdatePolicy.swift) · [Feed signing](macOS/Dependencies/sparkle.py) · [Release setup](macOS/Release.md#release-mac-setup) |
| Project logo and Mac app icon | [Source artwork](data/icon/artwork.jpg) · [Icon generator](data/icon/generate.swift) |

To update the logo, replace [the square sRGB artwork](data/icon/artwork.jpg) with a JPEG at least 1024 pixels wide. Run [`./data/icon/generate.sh`](data/icon/generate.sh) from the repository root. Keep the README logo and Mac icon PNGs together with the source artwork. Both full and Swift-only builds regenerate all ten icon sizes. The package audit checks the app’s icon reference, the complete size set and the 1024-pixel image against the Mac icon PNG.

After updating the icon, controller illustration or published replay table, run `python3 -B docs/brand/generate.py` to refresh the [README graphics](docs/brand). Check the wide and narrow layouts together. The [memory chart](README.md#performance) reads the stock and optimized KosmicKrisp columns from the [matched replays](macOS/KosmicKrisp-Retest.md#throughput-and-physical-footprint). Keep the chart description in the README in sync with the data.

## Native core contributions

The native worker is frozen. Discuss a change to it in an issue first. Contributions to the shipping player are welcome.

Check the [roadmap](docs/n64/apple-silicon-core-plan.md) and [progress record](docs/n64/native-progress.md) before changing a device. The isolated worker targets ARM64 and Metal 4.1. The public SwiftUI player still uses KosmicKrisp. Keep lab entitlements, test adapters and alternate drivers outside the distributed app.

Follow the [accuracy guide](docs/n64/accuracy-evidence.md). State which manual or measurement supports a prediction, reduce it to a generated test, and record the first disagreement. Run fresh paired boots only for explicitly requested comparisons. Keep source-derived game details, manual copies and test media local. A documentation or Git task does not start a gameplay suite.

## Choose checks for the change

| Change | Suggested verification |
| --- | --- |
| Documentation | Check relative links, headings, paths and command examples. Run `git diff --check`. |
| Rust | Run `cargo fmt --all -- --check`, `cargo clippy --locked --lib --tests -- -D warnings` and `./macOS/build.sh test`. Repeat Clippy with `--all-features` before `--` for service changes. |
| Swift | Run `xcrun swift-format lint --strict --recursive macOS` and rebuild the affected [Mac variant](macOS/README.md#build). |
| Native bridge or shared graphics code | Build the public and internal apps. Check the settings keys, driver IDs and player messages on both sides of the bridge. See [verification](macOS/README.md#verify) for separate runtime checks. |
| Packaging | Build the public app and follow [the archive instructions](macOS/README.md#package-the-public-app). Check the extracted bundle and the recorded SHA-256. |

Run `python3 -B macOS/Tools/check.py` before sharing a change. It chooses checks from the files that differ from `origin/main`, runs independent ones in parallel and names any runtime check still needed. For a release, use `release.py` in `macOS/Dependencies`. Its `portable` command covers formatting and Python tests. Use `build` to check the core, dependency tree, Swift and Clippy. Use `all` on an Apple silicon Mac with an active desktop to include both RustSec audits, both native variants, sandbox tests and synthetic rendering. The [local checks](macOS/Release.md#local-checks) run on demand. No hosted job runs when you open a pull request. Keep game replays and long timing runs separate.

## Retired frontend resources

The previous [localization files](https://github.com/PowerBeef/Cartello/tree/3e79727b4298e73a59c7b25db5580359ab4f48ea/data/translations) and [game database](https://github.com/PowerBeef/Cartello/tree/3e79727b4298e73a59c7b25db5580359ab4f48ea/data/ui) remain in Git history for future SwiftUI work. They are outside the current build.

The presentation shaders are embedded in `parallel-rdp/spirv.hpp` and `parallel-rdp/spirv_crt.hpp`. Run `bash data/shader/output.sh` with `glslc` and `spirv-val` to validate the embedded and locally compiled modules. Use `--out /tmp/cartello-shaders` to write candidate headers for review. Bytecode can differ between compilers. Keep the shipped arrays until the differences have been reviewed. The separate vendor shader bank uses `macOS/Dependencies/shaders.py`.

## Share a change

Use [pinned ares](macOS/Development.md#game-behavior-with-ares) exclusively for game behavior. Measure speed in a separate run. For core, renderer, audio or video changes, include a before and after result. Keep each pull request focused. Describe the behavior, affected platforms and checks performed. For graphics changes, distinguish frame comparisons from timing runs and include the build variant, hardware, resolution, VSync and cache state.

Keep local games in `roms/` or outside the checkout. Use ignored `Research.local/` for private work. Use `target/` for generated apps, ZIPs and local reports. Review `git diff --cached --stat` and `git diff --cached --check` before committing. Exclude game files, save data, credentials and personal paths from commits, issue reports and CI uploads.

Use the [issue tracker](https://github.com/PowerBeef/Cartello/issues/new/choose) for reproducible bugs. Include the game title, region, revision if known, and the shortest steps that show the problem. On Mac, **Game → Copy Graphics Details** collects renderer information without including the game path.

## Cover index

Builds use the checked-in [n64-tools front-cover index](macOS/Covers/FrontCovers.json) offline. Run `python3 -B macOS/Tools/cover_index.py` to regenerate it with Git and Python 3. The generator reads the pinned Git tree and selects regional and shared `boxart_front.png` paths. It never scans a local game library. When updating the pinned revision, check the path conventions, [credits](macOS/Covers/CoverCredits.txt) and upstream terms.

Run `./macOS/build.sh test` for synthetic cover and cache tests, then `./macOS/build.sh` for resource and package checks. Keep the welcome banner and missing-cover preview on the same SwiftUI cartridge view. Keep downloaded images and personal game details out of source, logs and release bundles.
