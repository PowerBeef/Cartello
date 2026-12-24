<p align="center">
  <img src="data/icon/cartello_256x256.png" width="144" alt="Cartello cartridge">
</p>

# Cartello

Cartello is an independent Nintendo 64 emulator for Apple silicon Macs running macOS 27 or later. The native SwiftUI library opens games in a separate player and supports up to four controllers through Apple’s GameController framework.

The Mac app bundles Mesa KosmicKrisp and its Vulkan loader. ParaLLEl-RDP renders through Metal 4. MoltenVK is available only in a separate [internal comparison build](macOS/README.md#internal-comparison-build).

## Build on Mac

First check the [toolchain and graphics prerequisites](macOS/README.md#build). The first build compiles Mesa and downloads the pinned dependencies.

```sh
git clone --recurse-submodules https://github.com/PowerBeef/Cartello.git
cd Cartello
./macOS/build.sh
open target/Cartello.app
```

Press **⌘O** to play a game from your collection, or drag a folder into the library. Use **⌘,** to configure video and gameplay. The [Mac guide](macOS/README.md) covers controller mappings, saves, library import, troubleshooting and packaging. Cartello includes no games.

## Other platforms

The portable Rust frontend is built with Cargo and Slint. After installing Rust, Clang, LLVM and the [SDL build dependencies](https://wiki.libsdl.org/SDL3/README-linux#build-dependencies), run these commands from a recursive checkout.

```sh
cargo build --locked --release
./target/release/cartello /path/to/game.z64
```

A file named `portable.txt` beside the executable keeps game data in a local `portable_data` directory. The Android project uses `ANDROID_HOME` for the SDK and the application ID `io.github.powerbeef.cartello`.

The portable frontend checks [Cartello releases](https://github.com/PowerBeef/Cartello/releases) for updates. Online multiplayer requires a compatible lobby configured with `CARTELLO_NETPLAY_SERVER_URL`. The existing `NETPLAY_SERVER_URL` override also works. The lobby operator can receive network and session details. Discord Rich Presence requires a configured `CARTELLO_DISCORD_APP_ID`. Optional RetroAchievements integration uses the [RetroAchievements service](https://retroachievements.org/terms).

## Project history and license

Cartello is an independent continuation of [Gopher64](https://github.com/gopher64/gopher64) from [revision 922368c](https://github.com/gopher64/gopher64/commit/922368c71c05f7df145b3168c6f6c071b99d8cd5). The original Git history and contributor credits are preserved. Report Cartello issues in the [Cartello tracker](https://github.com/PowerBeef/Cartello/issues).

Cartello retains the [GNU GPL v3 license](LICENSE). Parts of the emulator derive from [Mupen64Plus](https://github.com/mupen64plus/mupen64plus-core/blob/master/LICENSES) and [ares](https://github.com/ares-emulator/ares/blob/master/LICENSE). See [Third-party sources](THIRD_PARTY.md) for the graphics and platform dependencies.
