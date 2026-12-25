# Cartello on macOS 27+

[Play](#run-and-play) · [Updates](#software-updates) · [Covers](#game-covers) · [Controllers](#controllers) · [Saves](#library-and-saves) · [Build](#build) · [Troubleshooting](#troubleshooting) · [Verify](#verify) · [Package](#package-the-public-app)

## Run and play

Open **Cartello.app** on an Apple silicon Mac. If you built it locally, the public app is in `target/Cartello.app`. The library stays open while a separate player runs the game. Choose **Game → Show Game** in the library to return to the player.

| In the library | Shortcut |
| --- | --- |
| Open and play a game | ⌘O |
| Add games without launching them | ⇧⌘O |
| Add a folder and its subfolders | ⌥⌘O |
| Show All Games, Recently Played, Favorites or Controllers | ⌘1, ⌘2, ⌘3 or ⌘4 |
| Open Settings | ⌘, |

You can also drag files or folders into the library. Cartello checks the cartridge header of Z64, V64, N64 and BIN files. The player also accepts ZIP and 7Z archives.

Cartello remembers each file’s location. **Show in Finder** reveals the original. **Remove from Library** removes only the entry and leaves the game and its saves on disk.

| In the player | Shortcut |
| --- | --- |
| Pause menu or resume | Esc or ⌘P |
| Select a state slot | ⌥0 through ⌥9 |
| Save or load the selected slot | ⌘S or ⌘L |
| Rewind when enabled | ⌘R or F6 |
| Toggle fast forward or the frame rate display | ⌘F or ⌘I |
| Toggle full screen | ⌥Return |
| Stop the game | ⌘W |

**Settings → Display → Start games in full screen** is on by default. Cartello keeps your saved choice. Press **⌥Return** to change modes for the current game only. In full screen, the pointer hides after three seconds without movement during play. Moving the mouse or opening the pause menu brings it back.

## Software updates

Cartello checks for stable Mac releases once a day while the library is active. The notice waits until you’ve returned from your game, imports have finished and any save warnings have been addressed. Select **Review Update…** to read what changed. Choose **Install Update** and then **Install and Relaunch** when you’re ready. **Later** dismisses the notice until the next scheduled check. You can also check manually from **Cartello → Check for Updates…**. If you minimize the installer, choose **Cartello → Show Update…**.

In **Settings → Software Update**, you can check the installed version, see the last check and turn automatic checks off. Checks contact GitHub for release information. They never send game names, controller details, library contents or saves. Automatic checks don’t download the app. A failed background check retries after an hour while the library is active. You can keep playing offline.

Official releases use [Sparkle](https://sparkle-project.org/documentation/) to verify the signed release feed and the Mac ZIP before extraction. Save data, controller profiles and custom covers stay outside the app. For a manual reinstall, see [installation and recovery](Release.md#install-and-recover).

A local build without the release public key checks the [GitHub releases API](https://docs.github.com/en/rest/releases/releases#get-the-latest-release) and offers **View Release**. Install the official build once to receive in-app upgrades. Internal comparison, profiling, portable and automated test sessions skip update checks.

## Pause menu

Press **Esc** or tap the **Shortcut Button** to pause the game. The default is usually Select, View, Minus or the Options input reported by macOS. On the Switch Online N64 controller it’s ZR. See [automatic layouts](#automatic-controller-layouts) or change it under **Controllers → Buttons → Shortcuts**. Hold the button with another control to use the [existing shortcuts](#keyboard-and-shortcuts).

| Action | Controller | Keyboard |
| --- | --- | --- |
| Move between items | D-pad or stick | ↑ or ↓ |
| Change slot, adjust volume or choose a side | Left or right, L or R | ← or → |
| Choose | Mapped N64 A | Return or Space |
| Go back, or resume from the main menu | Mapped N64 B | Esc |
| Resume from any page | Tap the Shortcut Button | ⌘P |

The menu follows the game window’s size in macOS points, including when you move between displays or change display scaling. Short, wide windows put the title and hints beside the actions. Narrow windows stack buttons as needed. If a page needs to scroll, it follows your keyboard or controller selection. Changing the game’s rendering resolution leaves the menu size unchanged.

You can also click the controls. The menu opens on **Resume**. Confirmations open on **Cancel**.

- **Save State** writes the paused game to the selected slot (0–9). The slot shows its last save time. The menu asks before replacing an existing state.
- **Load State** is available for occupied slots. Confirm to load and resume. Keep playing from the current state if a load fails.
- **Take Screenshot** saves the game image as a PNG at the selected aspect ratio, without the menu, desktop, FPS counter or CRT filter. Choose **Game → Show Screenshots** in either window to open the folder in Finder.
- **[Cheats](#offline-cheats)** changes the codes saved for the current cartridge. Use left and right to turn pages.
- **Quick Settings** changes volume, frame rate display, fast forward and controller rumble for this session. Controller mappings and Rumble Pak requirements still apply. For future launches, use the library’s Settings window.
- **Return to Library** asks before closing the game. Save first if you want to keep your exact position. The player finishes pending writes before closing.

Enable rewind in **Settings → Gameplay** before starting a game.

## Offline cheats

Cartello includes 10,909 cheats across 679 cartridge versions from the [existing catalog](../data/cheats.json). The library matches both header checksums and the region after converting the cartridge’s byte order. Renaming a file keeps the same choices. Two copies with the same identifier share a profile. ZIP and 7Z games use the same header check. Cheats need no download, account or network connection.

1. **Make a clean save first.** Keep a backup of your [in-game saves](#library-and-saves) and a spare state slot. Some codes change progress permanently or conflict with each other.
2. In the library, right-click the game and choose **Cheats…**. Search names, notes or values. Check a code or choose a value from its menu. **Enabled** filters the list. Click **Save** to keep your changes or **Cancel** to discard them.
3. While playing, open **Pause → Cheats**. Use the D-pad or stick to move, left and right to turn pages, A to toggle or choose a value, and B to go back. The same [pause controls](#pause-menu) work with the keyboard and mouse. Changes here save immediately and apply when you resume. For codes that run at startup, enable them before launching the game.
4. Some codes require the **GameShark button**. Choose **Press GameShark Button** on the Cheats page or press **⌘G** during play. This sends a single press to all enabled button codes.
5. To stop applying codes, use **Disable All**. Loading a state keeps your current selections. Turning cheats off cannot undo earlier changes to game memory or a save file. For a clean session, disable cheats, restart the game and restore a clean save if needed.

### Custom GameShark codes

If the catalog has no exact match, Cartello leaves the list empty. In the library’s Cheats sheet, click **+**, enter a name and paste up to 128 lines in `XXXXXXXX YYYY` format using hexadecimal digits. Add the code, check it when ready and click **Save**. Use the menu beside a custom entry to edit or delete it. A cartridge with both checksum words zero has no usable profile identifier.

Supported types include byte and halfword writes (80, 81, A0, A1), GameShark button writes (88, 89), comparisons (D0–D3) and repeated writes (50). Use codes for your exact game revision. Syntax and address checks cannot verify that a code produces the intended effect. Netplay and hardcore sessions disable cheats.

## Game covers

Cartello uses [n64-tools N64 Flashcart Menu Metadata](https://github.com/n64-tools/n64-flashcart-menu-metadata) as its only automatic artwork source. It reads the four-character code from the cartridge header, including the region. Renaming a game has no effect. For ZIP or 7Z archives, Cartello checks the first supported cartridge. Games that reuse a product code may share a cover.

Cartello checks for an exact regional front first, then a shared front in the same game's parent directory. If neither exists or the image is unavailable, both grid and list show the Cartello cartridge from the welcome banner. The library ignores nearby images and external artwork collections.

**Right-click a game → Change Cover…** to choose a PNG, JPEG, HEIC, WebP or TIFF image. Your choice takes priority and stays with the game’s file location. **Reset Cover** removes only the custom thumbnail and restores the automatic cover or cartridge. The original image stays untouched.

**Settings → Library → Download covers automatically** is off by default. Once enabled, Cartello requests individual static PNG files on GitHub by cartridge code, which can reveal the game being requested. Your ROMs, filenames and local paths stay on this Mac. Downloads need no account or API key and pause in Low Data Mode. The library clears obsolete cover caches on upgrade and keeps newly downloaded thumbnails available offline.

## Window size and display scaling

**Automatic** is the default library item size. It adjusts the grid columns, cover and cartridge sizes, text and spacing to the width and height available in the library. Resizing the window or hiding the sidebar updates the layout immediately.

Use the sliders button next to Grid and List or choose **View → Library Item Size**. Select **Small**, **Medium**, **Large** or **Extra Large** to set a preferred size. Cartello remembers your choice across launches and uses it in both views. You can also change it in **Settings → Library → Item size**. Choose **Automatic** to restore adaptive sizing.

The library and Settings use the usable desktop area in macOS points. With **Larger Text**, you can resize either window or hide the library sidebar. In a narrow library, open **Game controls** (the ellipsis next to Stop) for playback and save-state actions. In Controllers, the player and page selectors stay at the top while the controls scroll. The button editor keeps Save and Cancel visible.

If a window is too large after a display change, Cartello fits it to the available desktop. The game window keeps its proportions. **Internal resolution** affects game rendering independently of the macOS display scale.

## Graphics

**KosmicKrisp is the only graphics driver in the public Mac app.** ParaLLEl-RDP runs through the bundled Vulkan loader and Mesa KosmicKrisp on Metal 4. No system Vulkan SDK or renderer selection is needed. If the bundled driver fails to initialize, Cartello reports the error and stops the player.

Shader compilation can take extra time on first launch. Cartello reuses compatible pipelines, allocates smaller memory blocks and reuses video images. Where possible it imports aligned RDRAM directly. If that import fails, KosmicKrisp can use a copy instead.

In the library, **Game → Copy Graphics Details** copies the driver, API version, memory path, cache status and last failure stage when available. It omits game names and paths. See the [Indiana Jones investigation](KosmicKrisp-Retest.md) for previous measurements and their limits.

## Controllers

Open **Controllers** (⌘4) and select a player. Pair a controller in **System Settings → Bluetooth** or use a supported USB connection. Cartello reads the controls macOS exposes through GameController. The illustration shows the N64 inputs a game receives. Edits are saved on this Mac and apply to the next game.

### Automatic controller layouts

Cartello selects a layout when you connect a controller, including during a game. The labels and symbols come from macOS where available. Some third-party controllers identify themselves as Xbox or Switch gamepads. Changing connection modes can select a different profile.

| Controller reported to Cartello | N64 A / B | C buttons | N64 Z | Shortcut |
| --- | --- | --- | --- | --- |
| Switch Online Nintendo 64 | A / B | Four yellow C buttons | Rear Z | ZR |
| PlayStation DualShock or DualSense | Cross / Square | Right stick, Triangle for up and Circle for right | L2 or R2 | Options input reported by macOS |
| Xbox | A / B | Right stick, top and left face buttons for up and left | LT or RT | View |
| Nintendo Switch and 8BitDo dual-stick gamepads | Printed A / B where identified | Right stick and spare face buttons | Either trigger | Minus or Options |
| Other extended gamepads | Bottom / left face buttons | Right stick and spare face buttons | Either trigger | Options or an available stick click |

For the Switch Online N64 controller, the analog stick, D-pad, L, R and Start also map directly. Cartello recognizes a second direction pad or four separate C inputs. On supported digital-only controllers, **Sticks** switches the D-pad between analog movement and N64 D-pad input. A controller with fewer inputs may leave actions unassigned. A warning beside a binding means the current controller or stick mode cannot use it.

### Controller profiles

- **Automatic** uses the detected layout. Editing it creates a **Custom** profile and preserves the automatic preset. Use the menu below the controller name to switch, create, rename or delete profiles. A new profile starts as a copy of the current controls. The selection follows the model when it moves to another player.
- **Identical controllers** share the model’s profile list and have separate numbered selections. macOS does not provide a reliable serial number through GameController. If identical controllers reconnect in a different order, press a button to identify each player, then select the appropriate profile.
- **Offline editing** saves a player layout for a dual-stick controller. An existing customized player layout takes precedence until you select Automatic or a saved profile for that model. The original A/B swap and dead zone preferences carry over to modern gamepads.
- **Options** lets you disable rumble for a profile on a controller with haptics. The global rumble switch takes precedence.

### Map a gamepad

1. In **Buttons**, click a control on the illustration or a row in the list. The Z trigger is behind the center grip.
2. Press a gamepad button or choose an input from the **Primary** menu. For a second binding, use **Alternate**. The gamepad icon beside each menu starts listening for that input. Choose **Unassigned** to remove an input.
3. Check any other actions listed before clicking **Save**. Assigning an occupied input trades it for the one it replaces. If the slot was empty, the input moves to the new action. **Cancel** keeps the original layout.

Use the **…** menu to swap A and B, copy another player's layout, or return to Automatic. Restoring display and gameplay defaults leaves controller layouts intact.

- **Sticks** lets you choose which stick moves the character, invert either axis, adjust sensitivity and set the dead zone. Increase the dead zone if the stick drifts at rest. The other stick supplies four directional inputs. Its threshold sets how far you move it to press a button.
- **Options** controls rumble, keyboard reservation and the minimum player count for all layouts. The first gamepad normally shares Player 1 with the keyboard. Reserve Player 1 for the keyboard to start gamepads at Player 2. Raise **Minimum players** before launch to leave ports open for late arrivals. Disconnecting a gamepad during play leaves the others on their current ports.

### Keyboard and shortcuts

The keyboard icon in the toolbar opens the keyboard and gamepad shortcut guide. Keyboard bindings stay fixed. The table shows the generic dual-stick layout.

| N64 | Gamepad | Keyboard |
| --- | --- | --- |
| Analog stick | Left stick | Arrow keys |
| D-pad | D-pad | W A S D |
| A / B | Bottom / left face buttons | Left Shift / Left Control |
| C buttons | Right stick, plus top face for up and right face for right | I J K L |
| L / R | Shoulder buttons | X / C |
| Z | Either trigger | Z |
| Start | Menu | Return |
| Change Pak | Hold the shortcut button and press N64 B | Comma |

Games generally start with a Controller Pak. For games that support rumble, enable **Rumble on supported gamepads** before launching, then switch to the Rumble Pak.

Hold the **Shortcut Button** shown under **Buttons → Shortcuts** and press **L** to save, **R** to load, **Z** to toggle fast forward, **C Left** to rewind when enabled, or **Start** to stop. These combinations follow your N64 mappings. If your controller lacks Options, choose another input under **Buttons → Shortcuts**.

## Library and saves

A distribution-signed app stores files in its sandbox. For the table below, replace the leading `~` with `~/Library/Containers/io.github.powerbeef.cartello/Data` for that build. Finder may display the container as Cartello. Unsandboxed local builds share the standard folders listed below. Avoid running the same game in two builds at once. Quit the player before copying or restoring data.

| Data | Default location |
| --- | --- |
| Game locations, favorites and play history | `~/Library/Application Support/Cartello/Library.json` |
| Read-only file and folder bookmarks | `~/Library/Application Support/Cartello/Library.access.json` |
| Cheat selections and custom codes | `~/Library/Application Support/Cartello/Cheats/` |
| Custom cover thumbnails | `~/Library/Application Support/Cartello/Covers/` |
| Downloaded n64-tools thumbnails | `~/Library/Caches/Cartello/Covers/` |
| In-game saves and Controller Paks | `~/Library/Application Support/Cartello/saves/` |
| Emulator save states | `~/Library/Application Support/Cartello/states/` |
| KosmicKrisp pipeline cache | `~/Library/Caches/Cartello/kosmickrisp-pipelines.bin` |

To back up your progress, copy the **Cartello** folder in Application Support. Back up the games themselves separately. Each app variant keeps its own play settings in macOS preferences.

Cartello reads existing `config.json` Transfer Pak paths and `cheats.json` selections without rewriting either file. Saving a cheat profile takes precedence over the legacy selections for that cartridge only, including when all cheats are off. The player skips the bundled catalog when no cheats are selected. Cartridge writes and state snapshots complete in order before the player closes. State files retain the `device`, `saves`, `rdp_state` and `ra_state` members. An offline session carries existing achievement bytes through saves and rewind without advancing progress.

Cartello queues cartridge updates within one second of emulated time from the first write. Pausing, loading a slot or rewinding commits pending cartridge data first. If a write fails, keep the game open, restore access or free space and use **Game → Retry Failed Saves**. A pending write blocks loading and rewinding until the retry succeeds. Force Stop can still lose uncommitted progress.

Loading a state restores the cartridge memory that the game saw at that point. It leaves newer on-disk progress alone until the game writes again. That includes in-game autosaves. Loading a slot also starts a fresh rewind history. Keep a backup before experimenting with older slots or cheats.

If an import is canceled, the unfinished scan adds nothing. Each selected game or folder gets a local bookmark. A separate, temporary grant goes to the player over its private input pipe. **Locate Game** renews access to a single entry and keeps the old manual thumbnail as a backup. Adding the original folder again can reauthorize several games at once. Bookmarks are private and machine-specific. Leave them out of support reports.

For cleanup, quit the app and remove only the downloaded thumbnail folder listed above. This keeps manual choices and saves. To keep the cache empty, turn off automatic downloads first.

Cartello accepts games from 4 KiB to 256 MiB. ZIP and 7Z inputs are capped at 512 MiB and 4,096 members. Use an unencrypted archive with one game. The first supported file wins, even if its header is invalid. The library checks the boot header. The player checks the actual expanded length and supported byte order. State archives are limited to 512 MiB and 16 members. Expanded device, saves, graphics and achievement data are limited to 384, 256, 64 and 64 MiB respectively. Only load trusted states.

### Moving from Gopher64 Metal

For a sandboxed upgrade, first quit the previous app. Use **File → Import Previous Data**. In the folder picker use **⇧⌘G** to navigate to `~/Library/Application Support`. Select the old `Cartello` folder, or repeat with `Gopher64 Metal` for the library and `gopher64` for game data. This copies missing save files, states and custom thumbnails and adds missing games. It skips symbolic links, keeps existing entries and does not copy access tokens, preferences or transfer-device configuration. Import again after fixing permissions if necessary.

On its first normal launch, when it has access, Cartello looks in `~/Library/Application Support/` for `Gopher64 Metal/Library.json`, `gopher64/saves` and `gopher64/states`. It copies each item only if the corresponding Cartello destination is missing. It leaves the originals in place and skips existing directories without merging their contents. It also imports previous play settings if Cartello has none.

The imported library still points to the original game locations. If you moved your games when renaming the checkout, use **Locate Game** on the existing entry to keep its metadata. A fresh Cartello checkout does not require the old project directory.

## Build

Use a [recursive checkout](../README.md#build-on-mac). Run all commands from the repository root in a native arm64 shell.

| Requirement | How to check |
| --- | --- |
| Apple silicon and macOS 27 or later | `uname -m` should show `arm64`. Check `sw_vers -productVersion`. |
| Xcode 27 with its macOS SDK selected | `xcodebuild -version` and `xcrun --sdk macosx --show-sdk-version` |
| Rust and Cargo | `rustc --version` should match [rust-toolchain.toml](../rust-toolchain.toml). The current pin is 1.100.1. |
| Python 3.14+ and the 3.14 interpreter for Mesa | `python3 --version` and `python3.14 --version` |
| LLVM 23.1.x | `/opt/homebrew/opt/llvm/bin/llvm-config --version` |
| CMake, Ninja and pkg-config | `cmake --version`, `ninja --version` and `pkg-config --version` |

With Xcode and Rust installed, the [release workflow](../.github/workflows/build.yml) uses Homebrew for the remaining build tools. If you already have them, skip installation. Verify that the LLVM version matches the lock before compiling Mesa.

```sh
brew install cmake ninja pkgconf python@3.14 llvm
export PATH="$(brew --prefix python@3.14)/libexec/bin:$PATH"
python3 --version
python3.14 --version
/opt/homebrew/opt/llvm/bin/llvm-config --version
```

The [preparation script](Dependencies/prepare.py) checks the LLVM version against [Vulkan.lock.json](Dependencies/Vulkan.lock.json). The first build needs network access to fetch Rust, Sparkle and graphics dependencies and compiles Mesa locally. Later builds reuse `target/vulkan/runtime`.

```sh
git submodule update --init --recursive
./macOS/build.sh
open target/Cartello.app
```

| Variant | Full build | Output | Graphics |
| --- | --- | --- | --- |
| Public | `./macOS/build.sh` | `target/Cartello.app` | KosmicKrisp |
| Internal comparison | `./macOS/build.sh internal` | `target/internal/Cartello.app` | KosmicKrisp and the MoltenVK reference |
| Profiling | `./macOS/build.sh profile` | `target/profile/Cartello.app` | Both drivers with profiling hooks |

The script compiles the Rust core and both Swift executables and signs the bundle ad hoc for local use. Cargo intermediates live under the system temporary directory so the checkout path can contain spaces.

For Swift-only edits, append `swift` to the matching command, for example `./macOS/build.sh swift`. The script verifies the existing app’s core, bridge header, variant and graphics runtime. After a native core or bridge change, run the full build. After a change to the graphics lock or preparation script, first run `python3 macOS/Dependencies/prepare.py`.

### Internal comparison build

To compare against MoltenVK, install it with `brew install molten-vk` or set `MOLTENVK_LIB` to an arm64 `libMoltenVK.dylib`. A Homebrew bottle unpacked under `target/molten-vk/<version>/` also works. Only internal builds need this library.

```sh
./macOS/build.sh internal
open target/internal/Cartello.app
```

The internal app starts with KosmicKrisp. In **Settings → Internal comparison**, choose **MoltenVK (Reference)** for one launch. The choice resets to KosmicKrisp when you launch the game or quit the library. The reference driver uses its own `moltenvk-pipelines.bin` cache. The internal and profiling builds use distinct app identifiers and register no ROM file associations. Both accept an explicit `moltenvk` argument to the player. The public player rejects that argument.

Use `./macOS/build.sh internal swift` to rebuild just the internal Swift code. The public build and archive require no MoltenVK installation. The separate instrumented build is described under [Profile gameplay locally](#profile-gameplay-locally).

### Optional developer services

The normal app, comparison and profiling builds omit the optional gameplay services. Only the internal script mode accepts the following opt-in.

```sh
CARTELLO_DEV_SERVICES=1 ./macOS/build.sh internal
```

This replaces the local comparison app with a service-enabled variant in the same output folder. Use the same flag for a Swift-only rebuild. Run `./macOS/build.sh internal` again to restore the offline comparison app. The public build and archive remain separate.

| Cargo feature | Activation |
| --- | --- |
| `netplay` | The developer player accepts an optional `netplay` object in its settings JSON with `server_addr`, zero-based `player_number`, `number_of_players` and `input_delay`. The old lobby UI is retired. |
| `achievements` | Uses an existing enabled `retroachievements.json` and saved token in softcore mode. Discord presence also requires rich presence enabled and `CARTELLO_DISCORD_APP_ID`. |
| `dev-usb` | Set `emulation.usb` in the legacy config to enable the development bridge. The default listener is `localhost:48646`. Ordinary USB gamepads use GameController independently. |

## Troubleshooting

| Symptom | What to do |
| --- | --- |
| A game disappeared after moving folders | Reconnect its disk, then select **Locate Game** on the existing entry. |
| A save is pending | Keep the player open. Check permissions and free space, then choose **Game → Retry Failed Saves**. A failure leaves the previous file intact. Closing with failed saves can lose new progress. |
| Existing saves cannot be read | Quit Cartello and back up the data directory before fixing permissions or restoring a known-good file. |
| A second controller is connected but cannot join | Open **Controllers** with **⌘4**, inspect its port and raise **Minimum players** before relaunching the game. |
| Startup reports a missing or invalid graphics driver | Keep the whole app bundle together. Reinstall the app or make a full public build. Copy **Game → Copy Graphics Details** from the library if enabled. |
| A Swift-only build refuses a stale or mismatched core | Run the full build for the same variant. Initialize sse2neon, plus rcheevos for developer services. |
| Xcode names an old module cache path after moving the checkout | Quit any build in progress. Move `target/Modules` aside and rebuild using the commands below. |
| A build refuses to replace an app containing `portable_data` | Quit the player and back up that directory outside the bundle before replacing the app. |

For a stale Xcode module cache, run these commands from the new checkout. The first command preserves the old cache under a timestamped name. Run it only if `target/Modules` exists.

```sh
mv target/Modules "target/Modules.previous-$(date +%Y%m%d-%H%M%S)"
./macOS/build.sh
```

## Verify

See the [development and measurement guide](Development.md) for pinned guest accuracy tests, symbolized Instruments captures, independent graphics comparisons, paired KosmicKrisp trials and project-local assistant tools.

### Local checks

A signature check and a bundle audit inspect the existing public build without starting the player.

```sh
codesign --verify --deep --strict target/Cartello.app
python3 -B macOS/Dependencies/package.py audit target/Cartello.app/Contents user
```

For unit checks, run `./macOS/build.sh test`. It builds and runs the Rust library tests and the Swift harness. The optional `./macOS/build.sh benchmark` measures one vector kernel over seven runs. It does not measure game speed.

For the sandbox and release-specific checks, first build the public app. Use a logged-in desktop for the sandbox relaunch and rename tests.

```sh
python3 -B macOS/Tests/invalid_inputs.py
python3 -B macOS/Tests/sandbox_access.py
python3 -B macOS/Tests/updates.py
python3 -B macOS/Dependencies/release.py check
```

### Graphical checks

The smoke test needs an active graphical session, Python 3.14+ with Zstandard support, a built app and its matching test executable. It runs synthetic MIPS and RDP fixtures, checks all 76,800 pixels in saved memory, loads a state, verifies a paused PNG and a second save slot, then stops while paused. The [cheat check](Tests/cheats.py) uses an isolated synthetic game to verify legacy settings, a catalog option, a live change, repeated writes, the GameShark button and loading a state after disabling codes. The [save reliability check](Tests/save_reliability.py) exercises all ten slots, failed writes and retry, a damaged slot, and rewind across cheat and timeline changes. Run each block separately as needed.

Run `python3 -B macOS/Tests/volume_loss.py` separately in a graphical session for the [removable storage check](Tests/volume_loss.py). The runner creates a private 64 MiB HFS+ disk image with a synthetic cartridge and test saves. It detaches and reattaches that image, verifies a blocked load, retries the pending save, and reopens the game. It then exhausts space inside the image and verifies recovery. This exercises the macOS filesystem path. Physical cable removal and sudden power loss still need separate evidence.

```sh
./macOS/build.sh
./macOS/build.sh test
python3 -B macOS/Tests/smoke.py
python3 -B macOS/Tests/cheats.py
python3 -B macOS/Tests/save_reliability.py
python3 -B macOS/Tests/qualification.py --only isolation --app target/Cartello.app
```

The internal suite checks driver isolation, state transfer, memory paths and output scaling using disposable data directories. These checks open player windows.

```sh
./macOS/build.sh internal
./macOS/build.sh internal test
python3 -B macOS/Tests/smoke.py --app target/internal/Cartello.app --internal
python3 -B macOS/Tests/qualification.py
```

To check a save-format change, keep a trusted copy of the previous public app outside `target` before rebuilding. Pass its path to the following command. It uses disposable synthetic cartridges with 4 MiB and 8 MiB emulated memory, transfers a state in both directions and checks its framebuffer, cartridge payload, graphics snapshot and offline achievement bytes.

```sh
python3 -B macOS/Tests/save_compatibility.py --previous "/path/to/previous/Cartello.app"
```

Shader and Vulkan validation additionally need `spirv-tools` and `vulkan-validationlayers`.

```sh
python3 macOS/Dependencies/shaders.py --validate
python3 -B macOS/Tests/qualification.py --only validation
python3 -B macOS/Tests/qualification.py --only metal
```

### Compare renderers

The [comparison tool](Tests/graphics.py) uses the internal app and a synthetic fixture by default. Add `--roms roms` to use your own uncompressed cartridges locally. The optional `--cases` list refers to one-based positions in filename order. The console shows filenames. JSONL records use case numbers and frame hashes. Choose a new output path for each run. A short capture can end during a game's black startup sequence.

```sh
python3 -B macOS/Tests/graphics.py --fields 180 --output target/synthetic.jsonl
python3 -B macOS/Tests/compare.py target/synthetic.jsonl
```

For a separate, optional run with your own games, keep the source directory and the results local.

```sh
python3 -B macOS/Tests/graphics.py --roms roms --fields 1500 --uncapped --output target/local.jsonl
python3 -B macOS/Tests/compare.py target/local.jsonl
```

For pacing, use `--timing` to disable synchronous GPU readback. Specify `--warmup` and `--fields` in VI fields, `--iterations` for alternating launch order, and `--fresh-cache` to start each run with an empty app cache. System caches remain untouched. The timing reports measure emulated fields and host intervals. They do not measure GPU execution time.

## Package the public app

```sh
./macOS/build.sh
python3 -B macOS/Dependencies/archive.py
```

The packager checks the public app, creates the ZIP, extracts it at another path and verifies its signature and dependencies. It writes `target/Cartello-macOS-arm64.zip` and `target/Cartello-macOS-arm64.json` with the archive SHA-256 and build details. A matching `.zip.sha256` file can be checked with `shasum -a 256 -c` from the target directory. The public and profiling builds retain matching dSYMs outside the app. Only the public variant can be packaged. Local builds are ad hoc signed and do not go through notarization.

The [tag release workflow](../.github/workflows/build.yml) runs hosted checks by default. Automated Developer ID signing and notarization are opt-in. They require a dedicated `MACOS_RELEASE_RUNNER` and the protected release environment described in the [release checklist](Release.md). The [manual qualification workflow](../.github/workflows/native-macos.yml) builds both variants on a trusted runner and uploads build information and synthetic results.

## Profile gameplay locally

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
