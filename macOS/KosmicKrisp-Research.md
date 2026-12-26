# KosmicKrisp on Apple silicon • Research and test results

> Historical report. Earlier commands, builds and configurations are excluded from the [current comparison protocol](Development.md#game-behavior-with-ares).

> **Current renderer policy** — The [public Mac app](README.md#graphics) uses KosmicKrisp exclusively. MoltenVK is the [internal comparison driver](README.md#internal-comparison-build). This document records experiments from before the Cartello rename. Historical filenames identify the binaries measured at that time.

**24 December 2026 UTC** · [Implementation plan](KosmicKrisp.md) · [Current native app](README.md)

**Finding.** Gopher64 can run its existing ParaLLEl-RDP renderer through Mesa KosmicKrisp on this Mac. The working route is SDL3 → Khronos Vulkan loader → KosmicKrisp → Metal 4. At the pilot stage, we recommended keeping direct MoltenVK as the default while implementing separate loader selection, caches, diagnostics and recovery. No changes to rendering algorithms, SPIR-V assets, SwiftUI window ownership or controller polling were necessary for these experiments.

**Scope.** I inspected the native working tree based on `922368c71c05f7df145b3168c6f6c071b99d8cd5`, including local SwiftUI changes. A clean checkout of that commit alone does not include this front end. The [renderer submodule](https://github.com/gopher64/parallel-rdp-standalone/tree/15a327d636f9c975faa2380eec2b3394993f9086) is at `15a327d636f9c975faa2380eec2b3394993f9086`. Tests used existing local release binaries in temporary copies. The tests used original synthetic ROMs and left the app, installed packages and system Vulkan configuration unchanged.

## 1. What actually ran

One Apple M6, arm64, macOS 27.3 build 26C62, 16 KiB pages. The pilot app shipped its own MoltenVK 1.4.2. The experiment used the Homebrew arm64 macOS 27 Mesa 26.3.3 package, the local Khronos loader 1.4.370 and, in one pair, Khronos validation 1.4.370.0. I verified both the upstream source and the binary package against their separate published SHA-256 values. The Mesa package was unpacked in a temporary directory. I repaired install names on temporary copies and signed them ad hoc. They used local dependencies. A self-contained release still needs verification on a clean Mac.

Each row below is one pair of launches. The second reused the first launch's application pipeline cache. Every launch used the real library process controller, player, Rust core, Vulkan renderer, 2× internal scale, VSync on, a 1280 × 960 three-image swapchain and a temporary portable data directory. The harness sent save, load, pause and stop, then verified the saved memory. Loader traces identified the selected KosmicKrisp dylib on each experimental launch.

| Workload and route | First / second ready time, s | First / second cache size, bytes | Saved pixel check |
|---|---:|---:|---|
| CPU colour ramp, KosmicKrisp | 2.947 / 0.466 | 98,705 / 98,701 | Both passed |
| RDP fill, direct MoltenVK | 0.724 / 0.464 | 437,547 / 437,547 | Both passed |
| RDP fill, KosmicKrisp, normal import policy | 0.934 / 0.463 | 3,529,660 / 3,529,660 | Both passed |
| RDP fill, KosmicKrisp, forced copy path | 0.929 / 0.466 | 3,532,132 / 3,539,404 | Both passed |
| RDP fill, KosmicKrisp, validation layer enabled | 1.276 / 0.566 | 3,529,660 / 3,529,660 | Both passed |
| RDP fill, KosmicKrisp, bundle-only discovery | 1.494 / 0.565 | 3,529,660 / 3,529,660 | Both passed |

**Interpretation.** Twelve launches completed. Each saved framebuffer contained the expected 76,800 pixels. ParaLLEl-RDP logged the copy fallback when forced and no fallback on the normal runs. Instrument the actual import result before claiming zero-copy. Validation loaded and produced no observed Vulkan validation ID errors in that pair. Both drivers logged compute compilation stalls. The validation run included a synchronous compile above 500 ms. MoltenVK also logged a calibrated-timestamp time-domain error while continuing successfully. Use a monotonic CPU clock for comparable launch and frame timings.

These timings cannot establish a speed ranking. Tests ran in a fixed order, Metal and OS caches remained intact, and the Swift harness polls every 50 ms. `G64_READY` measures the first command callback. This does not measure first visible pixel or frame pacing. The fill cache was about eight times larger on KosmicKrisp in this test. A cache file by itself proves neither successful reuse of every pipeline nor absence of later compilation.

**Still unverified.** Final displayed pixels, restored state contents after the load command, triangle rendering, texturing, depth, real gameplay, long sessions, other Mac generations, macOS 27.0, power use, hardened-runtime distribution and a clean machine without Homebrew. The test did not enable synchronization validation or GPU-assisted validation. No performance advantage or general game compatibility has been established.

## 2. Reproducing the evidence

### Inputs and provenance

| Input | Identifier or source |
|---|---|
| Mesa source | [26.3.3 archive](https://archive.mesa3d.org/mesa-26.3.3.tar.xz) · [release checksums](https://docs.mesa3d.org/relnotes/26.3.3.html) · SHA-256 `36d5dd6f96244ceb3ab27e93cd20da63c8c57800151d032955d4d7adc81df025` |
| Mesa arm64 macOS 27 bottle | [Homebrew formula at inspection](https://github.com/Homebrew/homebrew-core/blob/431a1c7a2a49e19b5756fe42d017dd47eabb9a08/Formula/m/mesa.rb) · SHA-256 `44760941440970da51393ca6adfbb6494a20219f60ba05dc578cb871546acaf2` |
| Additional temporary dependency | [xcb-util-keysyms](https://formulae.brew.sh/formula/xcb-util-keysyms) 0.4.1 · arm64 macOS 27 bottle SHA-256 `5cb22b2679fb2355215fbcc6b68357796a9bda85c1a4863f48bf563c9a8f89c8` |
| Original local loader | `libvulkan.1.4.370.dylib` · SHA-256 `e9e29f8aaf81e935fb8a989eba7ae93d62d58044a8aee13b453458558a520e46` |
| Local helper | `Gopher64Player` · SHA-256 `b75bc380df053204d88681362e9f39775afc061a6f002c685c021cc958ac1792` |
| Local core | `libgopher64.dylib` · SHA-256 `11b83835270d07e6a221fb6f501f9456f2c16ef1925caaf5a14768473a978a82` |
| Local default | `libMoltenVK.dylib` · SHA-256 `4d7d734f96c1ad6a1044aea653554202bec89f18d2cb2db78b8ff1e90a3f7d8b` |

### Lab method

1. Use the built native app, `target/MacTests` and a graphical session. [The test runner](Tests/MacTests.swift) drives the player via [Library.swift](App/Library.swift). [smoke.py](Tests/smoke.py) supplies an original ROM, a temporary helper layout, portable storage and a Zstandard-capable state reader. Keep the experiments in separate temporary roots. **Do not launch the normal player with experimental variables against real saves.** Current macOS code always names the cache `moltenvk-pipelines.bin`.
2. Stage a loader, KosmicKrisp and its dependencies in a temporary `Contents/Frameworks`. For this bottle the original manifest is `share/vulkan/icd.d/kosmickrisp_mesa_icd.aarch64.json`. Preserve its version fields. Set only `ICD.library_path` to `../../../Frameworks/libvulkan_kosmickrisp.dylib` and save as `Contents/Resources/vulkan/icd.d/g64_kk.json`. Check `otool -L`, resolve Homebrew placeholders, set local install IDs, sign copies, and confirm the loader exports `vkGetInstanceProcAddr`. Details for a portable build are in [steps 2–3](KosmicKrisp.md#2-pin-and-stage-the-driver).
3. The following is the **lab-only** route for the existing ramp test. Set `LAB` to the temporary directory containing the staged `Contents`. Use a clean environment without other Vulkan overrides. The temporary player still contains MoltenVK.

   ```sh
   env SDL_VULKAN_LIBRARY="$LAB/Contents/Frameworks/libvulkan.1.dylib" \
       VK_DRIVER_FILES="$LAB/Contents/Resources/vulkan/icd.d/g64_kk.json" \
       VK_LOADER_LAYERS_DISABLE='~implicit~' VK_LOADER_DEBUG=error,warn,driver \
       python3 macOS/Tests/smoke.py
   ```

4. For the stronger fill test, use a temporary variant of the same harness. Keep its ROM header, VI register writes and final loop. Replace the MIPS colour-ramp stores with uncached 32-bit stores of the following big-endian RDP word pairs to `0xA0200000`. Write `0x00200000` and `0x00200030` to DPC START and END at `0xA4100000` and `0xA4100004`. Then set the VI base register pointer to `0xA4400000` and continue the original VI setup. The CPU writes the command list and never paints the expected framebuffer.

   | RDP command | Word 0 | Word 1 |
   |---|---|---|
   | SetColorImage, RGBA16, width 320 | `FF10013F` | `00100000` |
   | SetScissor, 320 × 240 | `ED000000` | `005003C0` |
   | SetOtherModes, fill cycle | `EF300000` | `00000000` |
   | SetFillColor, alternating red and green | `F7000000` | `F80107C1` |
   | FillRectangle, inclusive last pixel (319, 239) | `F64FC3BC` | `00000000` |
   | SyncFull | `E9000000` | `00000000` |

   The saved `device` entry must contain `struct.pack("<I", 0xf80107c1) * 38400` as one contiguous run. The original ramp has a different expected pattern. This check catches missing GPU writes and many byte-order or extent errors. For CI, decode the RDRAM field at the precise offset and check guard pixels too.
5. Run that fixture once per pair with the unchanged MoltenVK launch, the lab route, and the lab route plus `PARALLEL_RDP_ALLOW_EXTERNAL_HOST=0`. For the validation variant, use a development-only explicit layer manifest with a resolved library path, `VK_LAYER_PATH` and `VK_LOADER_LAYERS_ENABLE=VK_LAYER_KHRONOS_validation`. Verify the active layer in the log. Keep layers out of timing runs.
6. For bundle-only discovery, put both driver libraries, the loader, one KosmicKrisp JSON, Info.plist and executables in the **same** temporary `.app`. I used a path containing a space and `é`. Remove `VK_DRIVER_FILES`, set `VK_LOADER_SEARCH_ONLY_IN_BUNDLE=1` and point SDL at the copied loader. Logs showed only that bundle's manifest directory and selected its driver. The temporary layout passed ad hoc signature verification **before** the portable marker and ROM were added for the harness. A signed, immutable install needs a separate external-data test.
7. Independently, a temporary C probe compiled with the submodule's headers used `dlopen` on each route, resolved functions through `vkGetInstanceProcAddr`, requested surface and Metal surface extensions, enumerated the GPU and queried features, properties, extensions and queue families. In the restricted shell Metal enumeration failed. It succeeded in a normal Mac session. A headless CI failure alone is inconclusive.

## 3. Compatibility audit

### What the drivers reported

| Vulkan property on the M6 | Direct MoltenVK | Loader + KosmicKrisp |
|---|---|---|
| Driver identity | MoltenVK 1.4.2, ID 14 | KosmicKrisp, Mesa 26.3.3, ID 28 |
| Global / physical device API | 1.4.357 / 1.4.357 | 1.4.370 / 1.4.363 |
| Reported conformance version | 1.4.4.0 | 1.4.6.2 |
| Portability subset advertised | Yes | No |
| Storage buffers, 8 and 16 bits | Both | Both |
| Integer arithmetic, 8 and 16 bits | Both | Both |
| Timeline semaphores, synchronization2, buffer device address | All three | All three |
| Compute subgroup width and range | 32, range 4–32 | 32, fixed 32 |
| Full compute subgroups / required-size stage mask | Yes / zero | Yes / zero |
| Max workgroup invocations / shared bytes | 1,024 / 32,768 | 1,024 / 32,768 |
| Max push constants / storage buffer range, bytes | 4,096 / 4,294,967,295 | 256 / 4,294,967,295 |
| Queue family count / first family | 4 / one graphics+compute+transfer queue | 1 / one graphics+compute+transfer queue |
| Host pointer import / minimum alignment | Yes / 16,384 bytes | Yes / 16,384 bytes |
| Swapchain, present ID and wait, including v2 | Advertised | Advertised |

These are **advertised** capabilities of this device and these builds. Check the enabled feature chain and surface support on every launch. Driver ID is the stable discriminator in [Vulkan driver properties](https://docs.vulkan.org/refpages/latest/refpages/source/VkPhysicalDeviceDriverProperties.html). Both paths returned the same GPU name. The submodule already defines both IDs in its version 363 [Vulkan header](../parallel-rdp/parallel-rdp-standalone/vulkan-headers/include/vulkan/vulkan_core.h).

### Why this path fits the renderer

- **Architecture.** [Mesa's driver documentation](https://docs.mesa3d.org/drivers/kosmickrisp.html) targets Apple silicon and Metal 4 on macOS 26+. This project keeps its 27.0 deployment target. [Khronos](https://www.khronos.org/news/permalink/kosmickrisp-achieves-vulkan-1.4-conformance-on-apple-silicon) and [LunarG](https://www.lunarg.com/kosmickrisp-achieves-vulkan-1-4-conformance-on-apple-silicon/) report Vulkan 1.4 conformance. The inspected Mesa `src/kosmickrisp/vulkan/kk_shader.c` converts through NIR and generates MSL for Metal. The app keeps its Vulkan compute kernels, render passes and VI pipeline. Conformance does not validate emulator-specific memory ordering or performance.
- **Loading.** [SDL 3.4.22 Cocoa](https://github.com/libsdl-org/SDL/blob/release-3.4.22/src/video/cocoa/SDL_cocoavulkan.m) checks the hint and existing symbols, then puts the bundled MoltenVK first in its default path list. The [SDL API](https://wiki.libsdl.org/SDL3/SDL_Vulkan_LoadLibrary) allows explicit selection between video init and window creation. The Mesa binary exports `vk_icdGetInstanceProcAddr`, `vk_icdGetPhysicalDeviceProcAddr` and `vk_icdNegotiateLoaderICDInterfaceVersion`. It lacks the public `vkGetInstanceProcAddr` SDL resolves. A JSON override alone cannot redirect a direct MoltenVK load. Renaming the Mesa library cannot supply the missing entry point.
- **API version.** In the [26.3.3 source archive](https://archive.mesa3d.org/mesa-26.3.3.tar.xz), `kk_instance.c` returns 1.3 for its own instance-version query, while `kk_physical_device.c` and `src/kosmickrisp/vulkan/meson.build` specify 1.4 for the device and manifest. The loader exposes its own global version. [Granite context](../parallel-rdp/parallel-rdp-standalone/vulkan/context.cpp) negotiates the common API and extensions. Avoid requiring identical loader, device and header patch numbers or spoofing the version.
- **Feature gates.** [Renderer initialization](../parallel-rdp/parallel-rdp-standalone/parallel-rdp/rdp_renderer.cpp) rejects missing `storageBuffer8BitAccess` or `storageBuffer16BitAccess`. Missing small integer arithmetic can use 32-bit arithmetic. Tile binning checks compute-stage ballot, basic, vote and arithmetic operations plus subgroup-size support. A fixed 32-lane subgroup can use the varying-size branch even with a zero required-size stage mask. Inspect the supersampled depth/blend predicate independently. It currently tests a stage bit against the operations mask. Both drivers pass these masks here, which can hide that defect. The [Granite push constant limit](../parallel-rdp/parallel-rdp-standalone/vulkan/limits.hpp) is 128 bytes, within both measured limits.
- **Queue and event behavior.** [Context queue selection](../parallel-rdp/parallel-rdp-standalone/vulkan/context.cpp) aliases compute and transfer if queues are scarce. KosmicKrisp's single queue makes ordering and CPU wait time particularly important. [Device workarounds](../parallel-rdp/parallel-rdp-standalone/vulkan/device.cpp) use an Apple-wide event-as-barrier rule and log a push-descriptor warning. Preserve current behavior for the first pass. Confirm actual descriptor use before changing it. A log message alone is insufficient.
- **Presentation.** Cocoa asks for `VK_KHR_surface` and `VK_EXT_metal_surface`. Mesa's `src/vulkan/wsi/wsi_common_metal.c` offers FIFO and immediate and reports three images in this revision. [Granite WSI](../parallel-rdp/parallel-rdp-standalone/vulkan/wsi.cpp) can fall back from the app's no-tearing preference to FIFO, which was selected here. Query actual surface formats, usage, extent, present support and wait features. There is no reason to force mailbox, add a separate Metal view or assume immediate mode tears on every display.
- **Memory.** [CommandProcessor](../parallel-rdp/parallel-rdp-standalone/parallel-rdp/rdp_device.cpp) tries host import and can allocate double-sized RDRAM storage for the copy path and write mask. [Rust RDRAM](../src/device/rdram.rs) requests 64 KiB alignment for 4 or 8 MiB. That meets this Mac's numeric requirement. Its current conversion of an over-aligned allocation to `Vec<u8>` raises a separate ownership issue. [Rust's allocation contract](https://doc.rust-lang.org/std/vec/struct.Vec.html#method.from_raw_parts) requires matching allocation and deallocation layouts. Audit and correct this independently. [Vulkan's host import rules](https://docs.vulkan.org/refpages/latest/refpages/source/VkImportMemoryHostPointerInfoEXT.html) also require the entire imported range to remain accessible until released. [State restoration](../src/savestates.rs) already checks sizes and intends to preserve the allocation.
- **Caches.** [Granite](../parallel-rdp/parallel-rdp-standalone/vulkan/device.cpp) checks the pipeline cache UUID and a payload hash on its normal cache path. [Gopher64](../parallel-rdp/interface.cpp) adds a 64 MiB limit and temporary-file rename. The relevant UUID is [pipelineCacheUUID](https://docs.vulkan.org/refpages/latest/refpages/source/VkPipelineCacheHeaderVersionOne.html), distinct from the physical device UUID. Mixing drivers in one filename still causes replacement and recompilation. Mesa derives the cache UUID from its build identity. Its `kk_shader.c` serializes intermediate shader data, so measured compilation stalls after a warm start deserve tracking.

## 4. Packaging and alternatives

| Choice | Evidence and tradeoff | Decision |
|---|---|---|
| Direct MoltenVK plus a private loader for KosmicKrisp | Preserves the existing direct route. One app-local manifest, no system ICD installation. Verified in the temporary bundle. | **Use this.** |
| Put both drivers behind one loader | [LunarG's macOS bundle guide](https://www.lunarg.com/the-state-of-vulkan-on-apple-oct-2026/) describes this option. Requires portability enumeration for MoltenVK, explicit device selection and changes to the safe path. | Defer. |
| Load the ICD directly or use `VK_LUNARG_direct_driver_loading` | The former lacks SDL's exported symbol. The latter supplies drivers at instance creation, after SDL's pre-instance extension enumeration. [Khronos documents the limitation](https://github.com/KhronosGroup/Vulkan-Loader/blob/v1.4.370/docs/LoaderDriverInterface.md#limitations-of-vk_lunarg_direct_driver_loading). | Avoid a custom loader shim. |
| Ship the tested Homebrew bottle unchanged | Its library references X11/XCB, xcb-util-keysyms, zstd and SPIRV-Tools, with Homebrew placeholders and a Cellar path in JSON. The formula enables multiple drivers. | Lab only. |
| Use LunarG SDK binaries | [SDK 1.4.370.0](https://www.lunarg.com/lunarg-releases-vulkan-sdk-1-4-370-0/) reports subgroup, synchronization, resource-failure and capture improvements. [SDK file index](https://vulkan.lunarg.com/sdk/files.json) lists its macOS archive. SDK and Mesa release numbers do not imply identical code. | Evaluate as a simpler portable binary candidate. Verify dependencies, redistribution and rerun all tests. |
| Build a macOS-only Mesa ICD from pinned source | [Mesa build guide](https://docs.mesa3d.org/drivers/kosmickrisp.html) permits selecting only KosmicKrisp. Reduces unwanted drivers and X11 dependencies, with extra LLVM and build maintenance. | Preferred reproducible release candidate if dependency audit passes. |
| Replace ParaLLEl-RDP with native Metal | Would require reimplementing compute, VI, host-memory synchronization and state handling. The successful Vulkan experiment already reaches Metal 4. | Outside this plan. |

**Why pin the patch level.** The [26.3.0 notes](https://docs.mesa3d.org/relnotes/26.3.0.html) record changes in drawable availability, Metal 4 presentation, imported host-buffer offsets and the ICD API version. [26.3.1](https://docs.mesa3d.org/relnotes/26.3.1.html) and [26.3.2](https://docs.mesa3d.org/relnotes/26.3.2.html) include further driver changes. Compare against the verified 26.3.3 package on every update. Leave Mesa's workarounds and experimental features at upstream defaults.

**Discovery constraints.** The [loader driver interface](https://github.com/KhronosGroup/Vulkan-Loader/blob/v1.4.370/docs/LoaderDriverInterface.md#driver-discovery-on-macos) and [implementation](https://github.com/KhronosGroup/Vulkan-Loader/blob/v1.4.370/loader/loader.c#L3048-L3206) show that explicit and additive search variables can affect discovery before normal bundle selection. Remove inherited overrides in the helper. Use only the single bundled manifest in release. For an isolated lab, an absolute `VK_DRIVER_FILES` overrides discovery, takes precedence over legacy `VK_ICD_FILENAMES` and is colon-delimited on macOS. Layer discovery is separate and has [its own controls](https://github.com/KhronosGroup/Vulkan-Loader/blob/v1.4.370/docs/LoaderLayerInterface.md). Recheck both behaviors when bumping the loader.
