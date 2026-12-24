<p align="center">
  <img src="data/icon/cartello_256x256.png" width="144" alt="Cartello cartridge">
</p>

# Cartello

Cartello is an independent Nintendo 64 emulator for **Apple silicon Macs running macOS 27 or later**. Organize games in a SwiftUI library, play with the keyboard or up to four controllers, and pick up where you left off with save states.

[Mac guide](macOS/README.md) · [Controls](macOS/README.md#controllers) · [Saves and migration](macOS/README.md#library-and-saves) · [Contributing](CONTRIBUTING.md) · [Report a problem](https://github.com/PowerBeef/Cartello/issues/new/choose)

## Play on Mac

If you already have `Cartello.app`, open it and press **⌘O** to play a game. Press **⌥⌘O** to add a folder to the library. Cartello references your files in place. It accepts Z64, V64, N64, BIN, ZIP and 7Z files. Games are supplied by the player.

The public app bundles its graphics libraries. ParaLLEl-RDP runs through **Mesa KosmicKrisp** and Metal 4. There is no renderer setup or system Vulkan SDK requirement. MoltenVK is reserved for [internal comparisons](macOS/README.md#internal-comparison-build).

## Build on Mac

Start with the [toolchain checklist](macOS/README.md#build). Use a recursive Git clone so you get the two pinned submodules and the version history used by the build. The first build downloads graphics dependencies and compiles Mesa.

```sh
git clone --recurse-submodules https://github.com/PowerBeef/Cartello.git
cd Cartello
./macOS/build.sh
open target/Cartello.app
```

If you have an existing checkout, follow the [update instructions](CONTRIBUTING.md#update-an-existing-checkout). The [Mac build guide](macOS/README.md#build) explains the public, comparison and profiling builds, Swift-only rebuilds, and [ZIP packaging](macOS/README.md#package-the-public-app).

## Portable frontend

The Rust and Slint frontend includes netplay, cheat editing, Transfer Pak setup and RetroAchievements configuration. On Linux, install the [SDL build dependencies](https://wiki.libsdl.org/SDL3/README-linux#build-dependencies), Rust, Clang, LLVM and CMake. From the repository root, run the following commands with your own game path.

```sh
cargo build --locked --release
./target/release/cartello /path/to/game.z64
```

A file named `portable.txt` beside the portable executable keeps game data in a local `portable_data` directory. The Android project uses `ANDROID_HOME` for the SDK and the application ID `io.github.powerbeef.cartello`.

The portable frontend checks [Cartello releases](https://github.com/PowerBeef/Cartello/releases) for updates. Multiplayer requires a compatible lobby configured with `CARTELLO_NETPLAY_SERVER_URL`. The existing `NETPLAY_SERVER_URL` override also works. The lobby operator can receive network and session details. Discord Rich Presence requires `CARTELLO_DISCORD_APP_ID`. Optional RetroAchievements integration uses the [RetroAchievements service](https://retroachievements.org/terms).

## Project history and license

Cartello is independently maintained at [PowerBeef/Cartello](https://github.com/PowerBeef/Cartello). It continues [Gopher64](https://github.com/gopher64/gopher64) from [revision 922368c](https://github.com/gopher64/gopher64/commit/922368c71c05f7df145b3168c6f6c071b99d8cd5) and preserves the original commit history and contributor credits.

Cartello retains the [GNU GPL v3 license](LICENSE). Parts of the emulator derive from [Mupen64Plus](https://github.com/mupen64plus/mupen64plus-core/blob/master/LICENSES) and [ares](https://github.com/ares-emulator/ares/blob/master/LICENSE). See [Third-party sources](THIRD_PARTY.md) for the graphics and platform dependencies.
