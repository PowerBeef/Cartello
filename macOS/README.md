# Cartello on macOS 27+

## Run and play

Open `target/Cartello.app` on an Apple silicon Mac. Press **⌘O** to open and play one game or use **Add Games** and **Add Folder** to build a library. The app references the files in place. Removing an item from the library keeps the ROM and its saves on disk.

The library recognizes Z64, V64, N64 and BIN files by their cartridge headers. ZIP and 7Z contents are checked when you launch a game. For local cover art, put a JPEG, PNG or HEIC file beside the ROM with the same base name, such as `Demo.z64` and `Demo.jpg`.

- **⌘1–4** switches between all games, recent games, favorites and controllers.
- **⌘,** opens Settings. The default is 2× rendering with vertical sync. Adjust the resolution, CRT filter, scaling, volume, rewind or emulated CPU speed before launching.
- **⌘P** pauses or resumes. **⌘S** saves and **⌘L** loads. Use **Option + 0–9** in the player to pick a save slot. Resume after a paused save or load to process it.
- In the player, **⌘F** toggles fast forward, **⌘I** shows frame rate and **⌘W** stops play. **Option + Return** toggles full screen.

## Graphics

**KosmicKrisp is the only graphics driver in the Mac app.** ParaLLEl-RDP runs through the bundled Vulkan loader and Mesa KosmicKrisp on Metal 4. You can launch any game without selecting a renderer or installing a Vulkan SDK.

Shader compilation can take extra time on first launch. The player reuses compatible pipelines from `~/Library/Caches/Cartello/kosmickrisp-pipelines.bin`. It uses smaller memory blocks and reuses video images. When possible, it imports aligned RDRAM directly. If the driver rejects the import, the same driver can use a copy instead.

**Game → Copy Graphics Details** copies the active driver, API version, memory path, cache status and last reported failure stage. It excludes game names and paths. If the bundled driver or manifest is invalid, the player reports the problem and stops. Reinstall the app to restore the graphics files. There is no automatic switch to another renderer.

See the [Indiana Jones investigation and comparison results](KosmicKrisp-Retest.md) for measurements and limitations on the M6.

## Controllers

Pair an extended gamepad in macOS Bluetooth settings or connect it via USB. Open **Controllers** to check button presses, test the sticks and adjust the dead zone. The player uses Apple's GameController framework for up to four controllers and Core Haptics for Rumble Pak output where supported.

The first gamepad shares player one with the keyboard. Reserve player one for the keyboard to start gamepads at player two. The number of emulated ports is set at launch. Raise **Minimum players** in advance if more people will join during play. A disconnected controller leaves its port available without renumbering the remaining players.

| N64 | Gamepad | Keyboard |
| --- | --- | --- |
| Analog stick | Left stick | Arrow keys |
| D-pad | D-pad | W A S D |
| A / B | Bottom / left face buttons | Left Shift / Left Control |
| C buttons | Right stick | I J K L |
| L / R | Shoulder buttons | X / C |
| Z | Either trigger | Z |
| Start | Menu | Return |
| Change Pak | Hold Options and press the button mapped to N64 B | Comma |

Games generally start with a Controller Pak. Switch to the Rumble Pak in games that support it. The GameController Options button also acts as a modifier for save, load and fast forward with L, R and Z respectively.

## Build

Use an Apple silicon Mac with Xcode 27 selected, Rust 1.100.1, CMake, Ninja, pkg-config, Python 3.14+ as `python3`, `python3.14` and LLVM 23.1.x at `/opt/homebrew/opt/llvm`. Run these commands from the repository root.

```sh
git submodule update --init --recursive
./macOS/build.sh
open target/Cartello.app
```

The first build downloads the [pinned inputs](Dependencies/Vulkan.lock.json) and compiles Mesa locally. Subsequent builds reuse `target/vulkan/runtime`. After updating the lock or preparation script, run `python3 macOS/Dependencies/prepare.py` first.

The script uses Apple’s compiler and linker, targets the M1 instruction set and keeps Cargo output in a per-checkout temporary directory to accommodate paths with spaces. It embeds the Rust core, builds both Swift executables and signs the app ad hoc for local use. For Swift-only changes use `./macOS/build.sh swift`. This checks the core source and binary hashes, build variant, bridge header and runtime metadata. Run a full build if any check fails.

### Internal comparison build

To compare against MoltenVK, install it with `brew install molten-vk` or set `MOLTENVK_LIB` to an arm64 `libMoltenVK.dylib`. A Homebrew bottle unpacked under `target/molten-vk/<version>/` also works. Only internal builds need this library.

```sh
./macOS/build.sh internal
open target/internal/Cartello.app
```

The internal app starts with KosmicKrisp. In **Settings → Internal comparison**, choose **MoltenVK (Reference)** for one launch. The choice resets to KosmicKrisp when you launch the game or quit the library. The reference driver uses its own `moltenvk-pipelines.bin` cache. The internal and profiling builds use distinct app identifiers and register no ROM file associations. Both accept an explicit `moltenvk` argument to the player. The public player rejects that argument.

Use `./macOS/build.sh internal swift` to rebuild just the internal Swift code. The public build and archive require no MoltenVK installation. The separate instrumented build is described under [Profile gameplay locally](#profile-gameplay-locally).

### Library and saves

The SwiftUI library launches a separate player so the SDL Cocoa event loop can run on its own main thread. The player passes controller input and commands to the Rust core through [Core.h](Player/Core.h).

The builds share game and save data. Library metadata lives in `~/Library/Application Support/Cartello/Library.json`. The core stores saves and states under `~/Library/Application Support/Cartello/`. On first launch the Mac app copies the Gopher64 Metal library, saves and states into missing locations and imports the old play settings when available. The original files stay in place. Avoid running the same game in two instances at once. The native app stores its preferences separately and applies them for each session. The cross-platform frontend remains available for netplay, cheat editing, Transfer Pak setup and RetroAchievements account management.

## Verify

```sh
./macOS/build.sh test
./macOS/build.sh benchmark
python3 macOS/Tests/smoke.py
```

The tests compare the inline NEON operations with the original C implementation and exercise ROM conversion, GameController snapshots, port assignment and library persistence. The benchmark compares one multiply-and-pack kernel over seven runs. Its timing excludes the rest of the emulator.

The smoke test requires a graphical Mac session, Python 3.14+ with Zstandard support, a built app and the matching test executable. It runs an original MIPS colour ramp and an RDP fill, checks all 76,800 pixels in saved memory, waits for a state load and stops while paused. The extended suite checks recovery, file isolation, cross-driver state restoration, copy and import, PAL interlace and output at 1× through 8×. It creates temporary data directories and may briefly open several player windows.

```sh
./macOS/build.sh internal
./macOS/build.sh internal test
python3 -B macOS/Tests/smoke.py --app target/internal/Cartello.app --internal
python3 -B macOS/Tests/qualification.py
# These two checks additionally need spirv-tools and vulkan-validationlayers.
python3 macOS/Dependencies/shaders.py --validate
python3 -B macOS/Tests/qualification.py --only validation
```

The [comparison tool](Tests/graphics.py) uses a synthetic test by default. Add `--roms roms` to use your own uncompressed cartridges locally. The optional `--cases` list refers to one-based positions in filename order. The console shows filenames. JSONL records use case numbers and frame hashes. Choose a new output path for each run. A short capture can end during a game's black startup sequence.

```sh
python3 -B macOS/Tests/graphics.py --fields 180 --output target/synthetic.jsonl
python3 -B macOS/Tests/compare.py target/synthetic.jsonl
python3 -B macOS/Tests/graphics.py --roms roms --fields 1500 --uncapped --output target/local.jsonl
python3 -B macOS/Tests/compare.py target/local.jsonl
```

For pacing, use `--timing` to disable synchronous GPU readback. Specify `--warmup` and `--fields` in VI fields, `--iterations` for alternating launch order, and `--fresh-cache` to start each run with an empty app cache. System caches remain untouched. The timing reports measure emulated fields and host intervals. They do not measure GPU execution time.

### Package the public app

Run `python3 -B macOS/Dependencies/archive.py` after a full public build. It checks the bundle, extracts and verifies the ZIP, then writes `target/Cartello-macOS-arm64.zip` and a JSON file with its SHA-256 and build details. The packager accepts only the public app. It rejects additional drivers, internal builds and personal game data. Local builds use ad hoc signatures.

The tag release workflow uses the same public build and archive checks with Developer ID signing and notarization. It defaults to `macos-latest`. Set the repository variable `MACOS_RELEASE_RUNNER` if a different Apple silicon runner is needed for the macOS 27 SDK and LLVM 23.1.x. The separate manual qualification workflow builds both variants and uploads build information and synthetic results. Keep personal ROMs, saves and local logs out of commits and CI.

### Profile gameplay locally

The [gameplay report](KosmicKrisp-Gameplay.md) covers controller replays, memory accounting and renderer tradeoffs. Build a separate instrumented player under `target/profile`. Start with the synthetic RDP fill to check that both drivers restore the same state and render matching samples.

```sh
./macOS/build.sh profile
python3 -B macOS/Tests/gameplay.py --checkpoint 180 --skip 300 --fields 240 \
  --check --fast --sample-every 60 --variants molten stock lean import both copy kk \
  --output target/profile-check.jsonl
```

The [replay tool](Tests/gameplay.py) runs each case in a fresh, muted player with disposable saves. A checkpoint comes from one MoltenVK setup run. Each measured player loads it and continues the same input sequence. Use a new output file for every invocation. For example, with a local US copy of World Driver Championship, run a paced comparison with

```sh
python3 -B macOS/Tests/gameplay.py --scene race --game roms/World*.z64 \
  --checkpoint 2160 --skip 360 --fields 7200 --variants molten stock kk \
  --output target/race-paced.jsonl
```

Use `--fast` for throughput with VSync and the speed limiter disabled. Use `--repeat 2` to reverse the order on the second pass. Keep `--check` for separate correctness tests because synchronous readback changes performance. A game with a different region or revision may need a different input sequence.

The default comparison uses `molten` and `kk` for the internal reference and public configuration, respectively. For KosmicKrisp, `stock` reproduces the old allocator and copying, `lean` and `import` isolate the original experiments, and `both` combines them without the new image pool. Use `copy` to test the new pool without direct import. Add `--trace` to collect Vulkan allocation counts and slow-call timings, and `--reuse-cache` to keep a separate temporary pipeline cache per variant across repetitions. Leave tracing off for the main speed comparison.
