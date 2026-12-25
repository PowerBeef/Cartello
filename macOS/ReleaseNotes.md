# Cartello 1.0 — First public release

**Apple silicon · macOS 27 or later · Version 1.0.0 · Build 3**

Welcome to Cartello, a Nintendo 64 emulator built for Apple silicon Macs. This independent hard fork of [Gopher64](https://github.com/gopher64/gopher64) brings a native SwiftUI library and macOS controller support to your games.

Cartello runs ParaLLEl-RDP through [Mesa’s KosmicKrisp](https://docs.mesa3d.org/drivers/kosmickrisp.html), a Vulkan driver built on Metal 4.

## Play your first game

1. [Download Cartello for Mac](https://github.com/PowerBeef/Cartello/releases/download/v1.0.0/Cartello-macOS-arm64.zip). Unzip the signed and notarized app and drag it to **Applications**.
2. Open Cartello and drag your own game files or a folder into the library. Cartello reads them in place. Games and commercial covers are not included.
3. Click a game to play in full screen. Press **Esc** or tap your controller’s **Shortcut Button** to pause.

## Explore Cartello 1.0

- **Personalize your library.** Switch between grid and list, mark favorites and see recently played games. Choose your own covers or enable automatic downloads in **Settings → Library**. This optional feature sends the cartridge code and region to GitHub. Downloaded covers work offline.
- **Set up your controls.** Play with a keyboard or connect up to four controllers. Press **⌘4** to remap buttons, adjust stick sensitivity and save a profile for each controller.
- **Pick up where you left off.** Use the pause menu to save or load a state in any of ten slots, take a screenshot or adjust the volume. Enable rewind in **Settings → Gameplay** before you play.
- **Browse cheats offline.** Search 10,909 entries across 679 cartridge versions or add your own GameShark codes.

## Known limitations

Compatibility varies by game. You may notice a brief pause the first time Cartello prepares graphics for a scene. Controller features depend on the model and connection mode. For ZIP and 7Z files, use one game per unencrypted archive.

[See Cartello in action](https://github.com/PowerBeef/Cartello#readme) · [Mac guide](https://github.com/PowerBeef/Cartello/blob/main/macOS/README.md) · [Report a problem](https://github.com/PowerBeef/Cartello/issues/new/choose)

## Verify the download

Compare the Mac ZIP with its [SHA-256 checksum](https://github.com/PowerBeef/Cartello/releases/download/v1.0.0/Cartello-macOS-arm64.zip.sha256).

`0ab2909ff0de539b000c5d168e6d857727f8baa70cd3e41c44d84eb6ce7cc512`

For developers, the [source archive](https://github.com/PowerBeef/Cartello/releases/download/v1.0.0/Cartello-source.zip) includes both pinned submodules.
