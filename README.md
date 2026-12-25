<p align="center">
  <img src="data/icon/cartello_256x256.png" alt="" width="112" height="112">
</p>

<h1 align="center">Cartello</h1>

<p align="center">
  A Nintendo 64 emulator for <strong>Apple silicon Macs running macOS 27 or later</strong>.
</p>

<p align="center">
  <a href="#build-on-mac"><strong>Build from source</strong></a> &nbsp;·&nbsp;
  <a href="macOS/README.md">Mac guide</a> &nbsp;·&nbsp;
  <a href="#controllers">Controllers</a> &nbsp;·&nbsp;
  <a href="macOS/README.md#library-and-saves">Saves</a> &nbsp;·&nbsp;
  <a href="https://github.com/PowerBeef/Cartello/issues/new/choose">Report a bug</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/library-dark.webp">
    <img src="docs/screenshots/library-light.webp" width="840" alt="Cartello’s SwiftUI library with a cartridge above the console slot and buttons to add games or a folder">
  </picture>
</p>

Drag a folder into Cartello to browse your games, mark favorites and jump back into recently played titles. The library stays open while you play in a separate window. Use the keyboard or connect up to four controllers.

## Install Cartello

[Download Cartello for Apple silicon](https://github.com/PowerBeef/Cartello/releases/latest) and choose `Cartello-macOS-arm64.zip`. Cartello requires macOS 27 or later. [Verify the download and back up existing saves](macOS/Release.md#install-and-recover) before upgrading.

## Build on Mac

Follow the [toolchain checklist](macOS/README.md#build) to set up Xcode 27, Rust, Python and the graphics build tools. Then run these commands in Terminal.

```sh
git clone --recurse-submodules https://github.com/PowerBeef/Cartello.git
cd Cartello
./macOS/build.sh
open target/Cartello.app
```

The first build downloads dependencies and compiles Mesa. Later builds reuse the graphics runtime. Already cloned Cartello? [Update your checkout](CONTRIBUTING.md#update-an-existing-checkout).

## Software updates

Cartello checks for stable releases while the library is idle. Choose **Review Update…** when a new version is available, or use **Cartello → Check for Updates…**. Official builds verify and install updates with your approval. Local builds link to GitHub releases. You can turn off automatic checks in [Settings → Software Update](macOS/README.md#software-updates).

## Play your first game

Bring your own game files. Cartello reads **Z64, V64, N64, BIN, ZIP and 7Z** files in place. Removing a library entry leaves the original file and its saves on disk.

**Press Esc or tap the controller’s Shortcut Button to pause.** Choose a state slot, save or load, take a screenshot, adjust quick settings or return to the library. See the [pause menu controls](macOS/README.md#pause-menu).

**Right-click a game and choose Cheats…** to search the [offline catalog](macOS/README.md#offline-cheats), pick a value or add a custom GameShark code. During play, open **Pause → Cheats** to make changes with your controller. Keep a separate clean save before experimenting.

Games start in full screen by default. To start in a window, turn off **Settings → Display → Start games in full screen**. In full screen the pointer hides after three seconds of inactivity and reappears when you move it.

| Action | Shortcut |
| --- | --- |
| Open a game and play immediately | ⌘O |
| Add games without launching them | ⇧⌘O |
| Scan a folder and its subfolders | ⌥⌘O |
| Pause menu or resume | Esc or ⌘P |
| Trigger enabled GameShark button codes | ⌘G |
| Choose one of ten save slots | ⌥0 through ⌥9 |
| Save or load the selected slot | ⌘S or ⌘L |
| Rewind after enabling it in **Settings → Gameplay** | ⌘R or F6 |
| Toggle full screen | ⌥Return |

[Keyboard and gamepad shortcuts](macOS/README.md#keyboard-and-shortcuts) · [Back up your saves](macOS/README.md#library-and-saves) · [Move from Gopher64 Metal](macOS/README.md#moving-from-gopher64-metal)

## Make the library yours

**Grid and list.** Choose **View → Library Item Size** or click the sliders beside the view switcher. **Automatic** adjusts covers, text and spacing as you resize the window. Choose **Small**, **Medium**, **Large** or **Extra Large** to save a preferred size for both views.

**Cover art.** Cartello uses each game’s cartridge code and region to [find its front cover](macOS/README.md#game-covers) in [n64-tools](https://github.com/n64-tools/n64-flashcart-menu-metadata). Covers stay available offline. If there’s no match, you’ll see the Cartello cartridge. Right-click a game to **Change Cover…** or **Reset Cover**.

**Privacy.** Automatic downloads are off by default. Each image request to GitHub can identify a game by its cartridge code. Your files, filenames and local paths stay on your Mac. To opt in, enable **Settings → Library → Download covers automatically**.

**Moving from an earlier build?** [Back up and import existing saves](macOS/README.md#library-and-saves) before playing. If a game moves, choose **Locate Game** from its context menu to keep its favorite status, play history and custom cover.

## Controllers

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/controllers-dark.webp">
    <img src="docs/screenshots/controllers-light.webp" width="840" alt="Cartello’s controller editor showing the four player tabs, an interactive N64 controller and the action and C button mappings">
  </picture>
</p>

Press **⌘4** and choose a player. Click a button on the illustration, then press the input you want to assign. You can also edit a layout before connecting a gamepad. Changes apply to the next game.

Cartello selects a layout using Apple’s GameController framework. The **Nintendo Switch Online N64 controller** has a one-to-one layout, including all four C buttons and the rear Z trigger. Xbox, PlayStation, Switch and 8BitDo layouts depend on the model and connection mode macOS reports.

Editing an [automatic layout](macOS/README.md#automatic-controller-layouts) creates a [custom profile](macOS/README.md#controller-profiles), preserving the preset. You can adjust sensitivity, dead zones, axis inversion and rumble for each profile.

## Graphics and compatibility

The public app runs **ParaLLEl-RDP** through **Mesa KosmicKrisp** on **Metal 4**. The graphics runtime ships with the app, so you can play without installing a Vulkan SDK. MoltenVK is reserved for [internal comparisons](macOS/README.md#internal-comparison-build).

The default is 2× internal resolution with vertical sync enabled. Use **Settings → Display** to change game rendering independently of library sizing. The first launch can take longer while shaders compile. [Troubleshoot startup and display issues](macOS/README.md#troubleshooting).

The public player runs locally. Netplay, RetroAchievements, Discord presence and the USB development bridge are [internal features](macOS/README.md#optional-developer-services). The player still reads [legacy cheat selections and Transfer Pak paths](macOS/README.md#library-and-saves).

See the [release checklist](macOS/Release.md) for installation, verification, supported hardware tests and recovery.

## Help improve Cartello

- **Found a bug?** [Open a report](https://github.com/PowerBeef/Cartello/issues/new/choose) with the game title, region, Mac model, macOS version and steps to reproduce. For rendering problems, include **Game → Copy Graphics Details**. Keep game files, saves and personal paths private.
- **Investigating accuracy?** The [N64 hardware and software guide](docs/n64/README.md) connects console behavior to source code and tests. The [measurement guide](macOS/Development.md) explains how to reproduce accuracy checks and compare performance.
- **Changing the code?** Start with the [source map and contribution guide](CONTRIBUTING.md), then run the [checks for your change](CONTRIBUTING.md#choose-checks-for-the-change).

## History and license

Cartello is an independent continuation of [Gopher64 at revision 922368c](https://github.com/gopher64/gopher64/commit/922368c71c05f7df145b3168c6f6c071b99d8cd5). It preserves the original history and contributor credits. Parts of the emulator derive from [Mupen64Plus](https://github.com/mupen64plus/mupen64plus-core/blob/master/LICENSES) and [ares](https://github.com/ares-emulator/ares/blob/master/LICENSE).

Cartello is licensed under the [GNU GPL v3](LICENSE). See [third-party sources and credits](THIRD_PARTY.md) for the renderer, platform libraries, controller illustration and cover metadata.
