# Third-party sources

Cartello preserves the Git history of [Gopher64](https://github.com/gopher64/gopher64) through commit `922368c71c05f7df145b3168c6f6c071b99d8cd5`. Thanks to Logan McNaughton and all Gopher64 contributors. The original copyright notices in individual source files still apply.

## Source snapshots

Cartello maintains local changes to the renderer snapshot below. They include RDRAM synchronization, texture snapshots and color-only depth bindings for coherent upscaled passes. The upstream revision remains pinned.

| Source and original revision | Local license |
| --- | --- |
| [ParaLLEl-RDP standalone](https://github.com/gopher64/parallel-rdp-standalone/tree/15a327d636f9c975faa2380eec2b3394993f9086) | [LICENSE](parallel-rdp/parallel-rdp-standalone/LICENSE) |

Historical Android code from [libadrenotools](https://github.com/gopher64/libadrenotools/tree/1c49a786bb0442f5192d983eb30138aad878c74b) and [liblinkernsbypass](https://github.com/bylaws/liblinkernsbypass/tree/aa3975893d83ef1bc84c321ec60c65fbf1287887) was retired with the Android target. Their original notices remain in Git history.

The [remaining submodules](.gitmodules) provide [sse2neon](https://github.com/DLTcollab/sse2neon) and [rcheevos](https://github.com/RetroAchievements/rcheevos). Use a recursive clone to obtain the pinned revisions and their license files.

## Mac graphics

The [Vulkan dependency lock](macOS/Dependencies/Vulkan.lock.json) records the source and build inputs for Mesa KosmicKrisp, the Khronos Vulkan Loader and SPIRV-Tools. Their notices are packaged in `Cartello.app/Contents/Resources/Licenses`. Internal comparison builds also use [MoltenVK](https://github.com/KhronosGroup/MoltenVK).

## Software updates

The public Mac library uses [Sparkle 2.11.1](https://github.com/sparkle-project/Sparkle/releases/tag/2.11.1). The [build script](macOS/Dependencies/sparkle.py) verifies the upstream distribution by SHA-256, keeps only the required arm64 components and packages the upstream license and bundled dependency notices in `Contents/Resources/Licenses/Sparkle.txt`.

## Library cover art

Cartello indexes only the `boxart_front.png` paths published by [n64-tools N64 Flashcart Menu Metadata](https://github.com/n64-tools/n64-flashcart-menu-metadata/tree/1ac11a23a686855ab364b145027186f2f3060658). The project credits [ABeezy](https://forums.launchbox-app.com/files/file/2606-abeezys-nintendo-64-box-fronts/) for the NTSC artwork. Its software uses the [Unlicense](https://github.com/n64-tools/n64-flashcart-menu-metadata/blob/main/LICENSE). The artwork belongs to its respective rights holders. Cartello packages the [path index](macOS/Covers/FrontCovers.json) and [credits](macOS/Covers/CoverCredits.txt) and downloads images individually for the local library. Do not bundle third-party covers with the app.

## Controller illustration

The [controller artwork](macOS/App/Controller.svg) was drawn for Cartello using Evan-Amos’s public-domain [front view](https://commons.wikimedia.org/wiki/File:Nintendo-64-Controller-Gray-Flat.jpg) and [rear view](https://commons.wikimedia.org/wiki/File:N64-Controller-Gray-Back.jpg) as visual references. The photos are not bundled.

## Public app notices

[Roboto Mono](https://github.com/googlefonts/RobotoMono) is embedded under the [SIL Open Font License 1.1](data/ui/RobotoMono-OFL.txt). The public app includes the ParaLLEl-RDP and sse2neon licenses. Portions of this software are copyright © The FreeType Project (www.freetype.org). All rights reserved.

[Notice generation](macOS/Dependencies/notices.py) reads the public Apple silicon dependency graph from the locked Cargo sources, collects Rust package notices and includes the upstream SDL, SDL_ttf, FreeType and Zstandard license texts. The package audit compares these notices byte-for-byte to the inputs. The [cheat catalog](data/cheats.json) came through Gopher64 history in commits `8f6c6f1`, `7b400a0` and `6c6d0f3`. The [packaging step](macOS/Dependencies/package.py) splits the catalog by cartridge, merges identical aliases and omits empty records and one out-of-range entry. The project icon was supplied for Cartello and added in `69888f1`. These provenance notes do not establish third-party rights. Review distribution permissions before publishing.

The public build uses postcard’s standard-library backend without heapless and fatfs with std and alloc. The emulator uses fatfs to format empty SC64 media. Without chrono, a file created by the library uses the minimum FAT date of 1980-01-01. Existing disk images are read as bytes. Cartello does not rewrite their timestamps as a migration step.
