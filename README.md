<div align="center">

<p align="center">
  <picture>
    <source media="(max-width: 700px)" srcset="docs/brand/hero-narrow.svg">
    <img src="docs/brand/hero.svg" width="100%" alt="Cartello — Play Nintendo 64 games on Apple silicon Macs with macOS 27 or later. One to four players.">
  </picture>
</p>

<a href="https://github.com/PowerBeef/Cartello/releases/latest/download/Cartello-macOS-arm64.zip"><img src="docs/brand/download-mac.svg" width="246" alt="Download Cartello for Mac · Apple silicon · macOS 27+"></a>

[Release notes](https://github.com/PowerBeef/Cartello/releases/latest) · [Verify download](macOS/Release.md#install-and-recover) · [Mac guide](macOS/README.md)

**[Play](#start-playing)** · **[Controllers](#controllers)** · **[Performance](#performance)** · **[Build](#build-on-mac)**

</div>

## What is Cartello?

Cartello is a **Nintendo 64 emulator for Apple silicon Macs** and an independent hard fork of [Gopher64](https://github.com/gopher64/gopher64). Browse your games in a native SwiftUI library, connect up to four controllers and play in full screen.

The [pause menu](#the-pause-menu) lets you save before a tricky jump, grab a screenshot or head back to the library without putting down your controller. Cartello [renders games](#built-for-apple-silicon) through Mesa’s KosmicKrisp driver on Metal 4.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/library-dark.webp">
    <img src="docs/screenshots/library-light.webp" width="100%" alt="Cartello’s All Games grid with covers for Banjo-Tooie, Donkey Kong 64, GoldenEye 007, Mario Kart 64, Super Mario 64 and Super Smash Bros.">
  </picture>
</p>

## Start playing

1. **Install Cartello.** [Download the signed and notarized Mac app](https://github.com/PowerBeef/Cartello/releases/latest/download/Cartello-macOS-arm64.zip), unzip it and drag **Cartello.app** to Applications. You’ll need an Apple silicon Mac running macOS 27 or later.
2. **Add your own games.** Drag files or a folder into the library. Cartello reads Z64, V64, N64 and BIN files in place. For ZIP or 7Z, use one game per unencrypted archive. Games and commercial cover art are not included.
3. **Click a game to play.** Games open in full screen by default. Press <kbd>⌥ Return</kbd> to switch to a window. The library stays open while you play.

**Want the covers shown above?** Turn on **Settings → Library → Download covers automatically**. Cartello looks up each cartridge code and region on GitHub and caches the [matching cover](macOS/README.md#game-covers) for offline use. Right-click a game and choose **Change Cover…** to use your own artwork.

Switch between grid and list, mark favorites or jump back into **Recently Played**. The library adjusts to your window. Choose **View → Library Item Size** to set your own scale.

## The pause menu

Press <kbd>Esc</kbd> or tap your controller’s **Shortcut Button**. Use the D-pad or stick to pick an action. **Quick Settings** lets you change volume, rumble, fast forward and the frame rate display for the current session.

<p align="center">
  <img src="docs/screenshots/pause-fullscreen.webp" width="100%" alt="Cartello paused in full screen during a Mario Kart 64 race, with Save State, Load State, Take Screenshot, Quick Settings, Cheats and Return to Library.">
  <br><sub><b>Mario Kart 64</b> · Full screen with Widescreen enabled</sub>
</p>

<p align="center">
  <picture>
    <source media="(max-width: 700px)" srcset="docs/brand/play-narrow.svg">
    <img src="docs/brand/play.svg" width="100%" alt="Save and load ten states per game, rewind to retry a tricky section and use offline cheats for 679 cartridge versions.">
  </picture>
</p>

- **Save and load.** Pick a slot with <kbd>⌥0</kbd> through <kbd>⌥9</kbd>. Press <kbd>⌘S</kbd> to save or <kbd>⌘L</kbd> to load.
- **Rewind.** Turn it on in **Settings → Gameplay** before starting a game, then press <kbd>⌘R</kbd> to rewind.
- **Cheats.** Search [10,909 bundled codes](macOS/README.md#offline-cheats) or [add your own GameShark codes](macOS/README.md#custom-gameshark-codes). Keep a clean save before experimenting.

[Pause menu controls](macOS/README.md#pause-menu) · [Keyboard shortcuts](macOS/README.md#keyboard-and-shortcuts) · [Back up your saves](macOS/README.md#library-and-saves)

## Controllers

Play with a keyboard or connect a gamepad over Bluetooth or USB. Cartello uses Apple’s **GameController** framework to select a layout when you connect, even in the middle of a game.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/controllers-dark.webp">
    <img src="docs/screenshots/controllers-light.webp" width="100%" alt="Cartello’s controller editor showing the four player tabs, interactive N64 controller and Player 1 button mappings.">
  </picture>
</p>

The **Nintendo Switch Online N64 controller** maps directly to the original layout, including the rear Z trigger and all four C buttons. Tap **ZR** to pause. [Xbox, PlayStation, Switch and 8BitDo layouts](macOS/README.md#automatic-controller-layouts) depend on the model and connection mode macOS reports.

Press <kbd>⌘4</kbd>, choose a player and click a button on the illustration to remap it. Tune stick sensitivity, dead zones, inversion and rumble. Cartello keeps a [separate profile](macOS/README.md#controller-profiles) for each controller.

## Built for Apple silicon

Choose native, 2×, 4× or 8× internal resolution independently of macOS display scaling. Enable the CRT filter for a softer picture. **Take Screenshot** captures the game without the menu, frame counter or filter.

<p align="center">
  <a href="docs/screenshots/super-mario-64.webp"><img src="docs/screenshots/super-mario-64.webp" width="32%" alt="Super Mario 64 outside Peach’s Castle"></a>
  <a href="docs/screenshots/mario-kart-64.webp"><img src="docs/screenshots/mario-kart-64.webp" width="32%" alt="Mario Kart 64 on the starting straight of Luigi Raceway"></a>
  <a href="docs/screenshots/super-smash-bros.webp"><img src="docs/screenshots/super-smash-bros.webp" width="32%" alt="Super Smash Bros. with Yoshi and Link on Hyrule Castle"></a>
  <br><sub><b>Super Mario 64</b> · <b>Mario Kart 64</b> · <b>Super Smash Bros.</b><br>Captured in Cartello</sub>
</p>

### How Cartello renders a frame

<p align="center">
  <picture>
    <source media="(max-width: 700px)" srcset="docs/brand/graphics-narrow.svg">
    <img src="docs/brand/graphics.svg" width="100%" alt="ParaLLEl-RDP issues Vulkan commands. Mesa’s KosmicKrisp translates them to Metal 4 for the Apple GPU.">
  </picture>
</p>

Cartello keeps Gopher64’s **ParaLLEl-RDP** renderer. The app bundles the Vulkan loader and [Mesa’s KosmicKrisp](https://docs.mesa3d.org/drivers/kosmickrisp.html), the only graphics driver in the public build. There’s nothing else to install. MoltenVK is reserved for [internal comparisons](macOS/README.md#internal-comparison-build).

## Performance

Cartello reuses video buffers and lets the GPU read emulated memory directly when possible. Across four matched replays, the optimized KosmicKrisp configuration used **239–296 MiB less memory** per game than the stock configuration. Overall uncapped throughput rose **3.4%**.

<p align="center">
  <picture>
    <source media="(max-width: 700px)" srcset="docs/brand/memory-narrow.svg">
    <img src="docs/brand/memory.svg" width="100%" alt="Median player memory in MiB, stock to optimized KosmicKrisp. Indiana Jones 935.2 to 654.4, GoldenEye 007 821.3 to 582.6, World Driver Championship 820.1 to 563.8 and Killer Instinct Gold 963.9 to 667.5.">
  </picture>
</p>

The [replay tests](macOS/KosmicKrisp-Retest.md#throughput-and-physical-footprint) ran at 2× resolution on one **Apple M6 with 16 GiB of memory**. Each pair used the same inputs and measured 7,200 video fields after warm-up. Uncapped throughput measures how fast the emulator runs with the speed limit off. Results vary by game and Mac.

## Help and feedback

- **Game won’t start?** Check [troubleshooting](macOS/README.md#troubleshooting). If the file moved, right-click its entry and choose **Locate Game**.
- **Found a bug?** [Open a report](https://github.com/PowerBeef/Cartello/issues/new/choose) with the game title, region, Mac model, macOS version and steps to reproduce. For graphics issues, use **Game → Copy Graphics Details**. Keep game files, saves and personal paths private.
- **Looking for updates?** The official app checks for [signed updates](macOS/README.md#software-updates) from the library. You can also choose **Cartello → Check for Updates…**.

## Build on Mac

Install the [build tools](macOS/README.md#build), then run these commands in Terminal.

```sh
git clone --recurse-submodules https://github.com/PowerBeef/Cartello.git
cd Cartello
./macOS/build.sh
open target/Cartello.app
```

The first build compiles Mesa. Later builds reuse the graphics runtime. [Update an existing checkout](CONTRIBUTING.md#update-an-existing-checkout) or run the [local checks](macOS/Release.md#local-checks) on Apple silicon.

The [native core roadmap](docs/n64/apple-silicon-core-plan.md) covers the experimental ARM64 and Metal 4.1 worker. The [verification log](docs/n64/native-progress.md#accuracy-checkpoint) tracks what has passed on M6 and what remains open. The public app still uses KosmicKrisp.

[Contributing](CONTRIBUTING.md) · [N64 hardware and software](docs/n64/README.md) · [Accuracy and profiling](macOS/Development.md) · [Release process](macOS/Release.md)

## Credits and license

Cartello retains Gopher64’s history through [`922368c`](https://github.com/gopher64/gopher64/commit/922368c71c05f7df145b3168c6f6c071b99d8cd5). Thanks to Logan McNaughton and the Gopher64 contributors. Parts of the emulator derive from [Mupen64Plus](https://github.com/mupen64plus/mupen64plus-core/blob/master/LICENSES) and [ares](https://github.com/ares-emulator/ares/blob/master/LICENSE).

The library screenshots show covers matched through [n64-tools](https://github.com/n64-tools/n64-flashcart-menu-metadata), which credits ABeezy for NTSC artwork. Game imagery and trademarks belong to their respective owners.

[GNU GPL v3](LICENSE) · [Third-party sources and credits](THIRD_PARTY.md)
