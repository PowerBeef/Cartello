# Third-party sources

Cartello preserves the Git history of [Gopher64](https://github.com/gopher64/gopher64) through commit `922368c71c05f7df145b3168c6f6c071b99d8cd5`. Thanks to Logan McNaughton and all Gopher64 contributors. The original copyright notices in individual source files still apply.

## Source snapshots

The following dependencies are included at the revisions used by the original checkout. Updating them is a Cartello maintenance decision.

| Source and original revision | Local license |
| --- | --- |
| [ParaLLEl-RDP standalone](https://github.com/gopher64/parallel-rdp-standalone/tree/15a327d636f9c975faa2380eec2b3394993f9086) | [LICENSE](parallel-rdp/parallel-rdp-standalone/LICENSE) |
| [libadrenotools](https://github.com/gopher64/libadrenotools/tree/1c49a786bb0442f5192d983eb30138aad878c74b) | [LICENSE](android-project/libadrenotools/LICENSE) |
| [liblinkernsbypass](https://github.com/bylaws/liblinkernsbypass/tree/aa3975893d83ef1bc84c321ec60c65fbf1287887) | [LICENSE](android-project/libadrenotools/lib/linkernsbypass/LICENSE) |

The [remaining submodules](.gitmodules) provide [sse2neon](https://github.com/DLTcollab/sse2neon) and [rcheevos](https://github.com/RetroAchievements/rcheevos). Use a recursive clone to obtain the pinned revisions and their license files.

## Mac graphics

The [Vulkan dependency lock](macOS/Dependencies/Vulkan.lock.json) records the source and build inputs for Mesa KosmicKrisp, the Khronos Vulkan Loader and SPIRV-Tools. Their notices are packaged in `Cartello.app/Contents/Resources/Licenses`. Internal comparison builds also use [MoltenVK](https://github.com/KhronosGroup/MoltenVK).
