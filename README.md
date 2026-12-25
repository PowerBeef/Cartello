<p align="center">
  <img src="docs/brand/cartello.webp" width="100%" alt="Cartello — Nintendo 64 emulator for Mac">
</p>

<p align="center">
  <strong>Apple silicon &nbsp;·&nbsp; macOS 27 or later</strong>
</p>

<p align="center">
  <a href="https://github.com/PowerBeef/Cartello/releases/latest/download/Cartello-macOS-arm64.zip"><img src="docs/brand/download.png" width="228" alt="Download Cartello for Mac (Apple silicon ZIP)"></a>
</p>

<p align="center">
  <a href="https://github.com/PowerBeef/Cartello/releases/latest">Release notes</a> &nbsp;·&nbsp;
  <a href="macOS/Release.md#install-and-recover">Verify download</a> &nbsp;·&nbsp;
  <a href="macOS/README.md">Mac guide</a> &nbsp;·&nbsp;
  <a href="#build-on-mac">Build from source</a>
</p>

**Cartello is an independent hard fork of [Gopher64](https://github.com/gopher64/gopher64) for Apple silicon Macs.** It combines a native SwiftUI library and macOS controller support with [Mesa’s KosmicKrisp](https://docs.mesa3d.org/drivers/kosmickrisp.html), a Vulkan driver built on Metal 4.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/library-dark.webp">
    <img src="docs/screenshots/library-light.webp" width="100%" alt="Cartello’s All Games grid with regional covers for Banjo-Tooie, Donkey Kong 64, GoldenEye 007, Mario Kart 64, Super Mario 64 and Super Smash Bros.">
  </picture>
</p>

<p align="center">
  <a href="#start-playing">Get started</a> &nbsp;·&nbsp;
  <a href="#the-pause-menu">Pause menu</a> &nbsp;·&nbsp;
  <a href="#controllers">Controllers</a> &nbsp;·&nbsp;
  <a href="#what-changed-on-mac">Mac optimizations</a> &nbsp;·&nbsp;
  <a href="#help-and-feedback">Help</a>
</p>

## Start playing

1. **Install Cartello.** Unzip the [signed and notarized app](https://github.com/PowerBeef/Cartello/releases/latest/download/Cartello-macOS-arm64.zip) and drag **Cartello.app** to Applications. The graphics driver is included.
2. **Add your games.** Drag files or a folder into the library. Cartello reads Z64, V64, N64, BIN, ZIP and 7Z files in place. Games and commercial covers are not included.
3. **Pick a game.** Click its cover to play in full screen. Press <kbd>⌥ Return</kbd> to switch to a window. The library stays open while you play.

**Moving from Gopher64 Metal?** [Back up your saves](macOS/README.md#library-and-saves), then use **File → Import Previous Data**. Cartello [copies missing data](macOS/README.md#moving-from-gopher64-metal) and leaves the originals in place.

### Make the library yours

Switch between grid and list, mark favorites and pick up where you left off in **Recently Played**. **View → Library Item Size** adjusts the layout automatically or remembers your preferred size.

Turn on **Settings → Library → Download covers automatically** to match by cartridge code and region. [Cover downloads](macOS/README.md#game-covers) are optional and cached offline. Right-click any game and choose **Change Cover…** to use your own artwork.

## The pause menu

Press <kbd>Esc</kbd> or tap your controller’s **Shortcut Button**. Save your place, take a screenshot or return to the library without reaching for the menu bar.

<p align="center">
  <img src="docs/screenshots/pause-fullscreen.webp" width="100%" alt="Cartello paused in full screen during a Mario Kart 64 race, showing the save slot, screenshot, quick settings, cheats and return to library controls">
  <br><sub>Mario Kart 64 running in full screen with Widescreen enabled.</sub>
</p>

- **Ten save slots.** Select a slot with <kbd>⌥0</kbd> through <kbd>⌥9</kbd>. Use <kbd>⌘S</kbd> to save or <kbd>⌘L</kbd> to load. Enable rewind in **Settings → Gameplay** before launch.
- **Quick Settings.** Adjust volume, rumble, fast forward and the frame rate display for this session.
- **Offline cheats.** Search 10,909 entries across 679 cartridge versions or [add GameShark codes](macOS/README.md#custom-gameshark-codes). Keep a clean save before experimenting.

<p align="center">
  <a href="docs/screenshots/super-mario-64.webp"><img src="docs/screenshots/super-mario-64.webp" width="32%" alt="Super Mario 64 outside Peach’s Castle"></a>
  <a href="docs/screenshots/mario-kart-64.webp"><img src="docs/screenshots/mario-kart-64.webp" width="32%" alt="Mario Kart 64 on the starting straight of Luigi Raceway"></a>
  <a href="docs/screenshots/super-smash-bros.webp"><img src="docs/screenshots/super-smash-bros.webp" width="32%" alt="Super Smash Bros. with Yoshi and Link on Hyrule Castle"></a>
  <br><sub>Super Mario 64 · Mario Kart 64 · Super Smash Bros.<br>Captured with Cartello’s Take Screenshot command.</sub>
</p>

[Pause menu controls](macOS/README.md#pause-menu) · [Keyboard shortcuts](macOS/README.md#keyboard-and-shortcuts) · [Cheat catalog](macOS/README.md#offline-cheats)

## Controllers

Play with a keyboard or connect up to four gamepads. Cartello uses Apple’s GameController framework to [select a layout](macOS/README.md#automatic-controller-layouts) as soon as you connect.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/controllers-dark.webp">
    <img src="docs/screenshots/controllers-light.webp" width="100%" alt="Cartello’s native controller editor with four player tabs, an interactive N64 controller and the button mappings for Player 1">
  </picture>
</p>

The **Nintendo Switch Online N64 controller** maps directly, including the rear Z trigger and all four C buttons. Xbox, PlayStation, Switch and 8BitDo layouts depend on the model and connection mode macOS reports.

Press <kbd>⌘4</kbd>, choose a player and click a button on the illustration to remap it. Customize stick sensitivity, dead zones, inversion and rumble. Cartello saves your changes in a [separate profile](macOS/README.md#controller-profiles) and preserves the automatic layout.

## What changed on Mac

**ParaLLEl-RDP → Vulkan → KosmicKrisp → Metal 4**

Cartello keeps Gopher64’s ParaLLEl-RDP renderer. It sends Vulkan commands through the bundled loader to **KosmicKrisp**, the sole graphics driver in the public app. MoltenVK stays in [internal comparison builds](macOS/README.md#internal-comparison-build).

**Display.** Choose native, 2×, 4× or 8× internal resolution independently of macOS display scaling. Turn on the optional CRT filter for a softer picture.

**Memory and performance.** Cartello reuses video buffers and shares emulated memory with the GPU when possible. In [four matched replays on an Apple M6](macOS/KosmicKrisp-Retest.md#throughput-and-physical-footprint), the optimized KosmicKrisp configuration used **239–296 MiB less memory** per game and delivered **3.4% higher uncapped throughput** overall than Cartello’s earlier configuration. Results vary by game and Mac.

**Updates.** The official app checks for [signed updates](macOS/README.md#software-updates) while the library is idle. Review and install them when ready, or choose **Cartello → Check for Updates…**.

## Help and feedback

Compatibility varies by game and revision. Start with [troubleshooting](macOS/README.md#troubleshooting) or [report a bug](https://github.com/PowerBeef/Cartello/issues/new/choose). Include the game title, region, Mac model, macOS version and steps to reproduce. For rendering issues, choose **Game → Copy Graphics Details**. Keep ROMs, saves and personal paths private.

## Build on Mac

Install the [build tools](macOS/README.md#build), then run these commands in Terminal.

```sh
git clone --recurse-submodules https://github.com/PowerBeef/Cartello.git
cd Cartello
./macOS/build.sh
open target/Cartello.app
```

The first build compiles Mesa. Later builds reuse the graphics runtime. [Update an existing checkout](CONTRIBUTING.md#update-an-existing-checkout) or run the [local checks](macOS/Release.md#local-checks) on Apple silicon.

[Contributing](CONTRIBUTING.md) · [N64 hardware and software](docs/n64/README.md) · [Accuracy and profiling](macOS/Development.md) · [Release process](macOS/Release.md)

## Credits and license

Cartello retains Gopher64’s history through [`922368c`](https://github.com/gopher64/gopher64/commit/922368c71c05f7df145b3168c6f6c071b99d8cd5). Thanks to Logan McNaughton and the Gopher64 contributors. Parts of the emulator derive from [Mupen64Plus](https://github.com/mupen64plus/mupen64plus-core/blob/master/LICENSES) and [ares](https://github.com/ares-emulator/ares/blob/master/LICENSE).

The library screenshots show covers matched through [n64-tools](https://github.com/n64-tools/n64-flashcart-menu-metadata), which credits ABeezy for NTSC artwork. Game imagery and trademarks belong to their respective owners.

[GNU GPL v3](LICENSE) · [Third-party sources and credits](THIRD_PARTY.md)
