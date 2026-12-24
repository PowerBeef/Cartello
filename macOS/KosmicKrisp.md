# Original plan for the KosmicKrisp renderer

> **Current renderer policy** — The [public Mac app](README.md#graphics) uses KosmicKrisp exclusively. MoltenVK is the [internal comparison driver](README.md#internal-comparison-build). This document records the earlier development work.

**Implementation plan • 24 December 2026 • Apple silicon, macOS 27+**

[Research and original pilot](KosmicKrisp-Research.md) · [Implementation status, test results and open release gates](KosmicKrisp-Results.md) · [Current app and build instructions](README.md)

## Original pilot decision

Keep **MoltenVK (Default)** as the direct, bundled Vulkan implementation in every build. Offer **KosmicKrisp (Experimental)** only in a build that deliberately includes it, and initially only for the next game. A normal launch never needs Mesa, a Vulkan SDK, a system driver, or the new loader.

The experiment succeeded on an Apple M6. All twelve temporary player launches passed their saved-framebuffer checks, including real RDP fill commands on both drivers. That establishes feasibility on one Mac. The [test limits](KosmicKrisp-Research.md#1-what-actually-ran) are important. They leave displayed-pixel accuracy, complex games, long-term stability and distribution open.

The user-facing option selects the Vulkan driver under the existing renderer. Keep the SwiftUI library, separate player, GameController, Core Haptics, Rust core, ParaLLEl-RDP, shaders and save format shared.

```text
SwiftUI Library → one new CartelloPlayer process per launch
  → Rust video init → SDL3 Cocoa window → ParaLLEl-RDP / Granite / Volk
      ├─ default       → libMoltenVK.dylib → Metal
      └─ explicit test → libvulkan.1.dylib → sole bundled ICD → KosmicKrisp → Metal 4
```

The ICD is the Vulkan driver installed in the bundle. The loader finds it through a small JSON manifest. The selection must happen **before the first Vulkan window**, once per player process. The SwiftUI process never loads either driver. There is no hot switching.

## Delivery sequence

| Milestone | Steps | Usable result | Release rule |
|---|---|---|---|
| A. Reproducible experiment | 1–3 | Separate developer build and recorded baseline | Default build still has no new runtime files |
| B. Controlled player | 4–8 | Explicit driver selection, identity checks, cache isolation and errors | Internal tests only |
| C. Native opt-in | 9–10 | One-launch SwiftUI option and safe recovery | Expose only after failure tests pass |
| D. Qualification | 11–13 | Correctness, pacing, hardware and package evidence | Experimental distribution only after passing gates |
| E. Maintenance | 14 | Reproducible upgrades and rollback | Default stays MoltenVK |

This is the original design checklist. The [implementation report](KosmicKrisp-Results.md) tracks delivery and outstanding qualification by step. Use the [Mac guide](README.md) for the commands that ship with this checkout.

### 1. Freeze the baseline

- [ ] Record the parent revision, local patch, submodule revisions, Cargo.lock, Xcode and SDK, deployment target, Apple chip, OS build, display mode, power state and binary hashes. Track the local SwiftUI sources with the baseline so another checkout can reproduce it.
- [ ] Build with [build.sh](build.sh), run `./macOS/build.sh test` and `python3 macOS/Tests/smoke.py` in a graphical session. Preserve the current 2× VSync-on run. The existing `benchmark` subcommand measures a CPU vector kernel and cannot rank Vulkan drivers.
- [ ] Add a separate RDP rectangle fixture from the [tested command sequence](KosmicKrisp-Research.md#lab-method). Keep the CPU ramp as a control. Use isolated temporary data and cache roots. Record the expected framebuffer, driver, present mode, successful save, actual restoration and shutdown.
- [ ] Record the current contents and dynamic dependencies of the default app. Add a check that standard builds do not acquire a link to Vulkan, Mesa or Homebrew through either executable or the Rust dylib.

**Exit when** both fixtures pass with direct MoltenVK and a clean default build works without a Vulkan SDK.

### 2. Pin and stage the driver

- [ ] Add a versioned dependency record, for example `macOS/Dependencies/Vulkan.lock.json`, with SHA-256, provenance, platform, build recipe, notices and expected driver ID. Start with Mesa 26.3.3 and loader 1.4.370, the versions used in the [lab](KosmicKrisp-Research.md#inputs-and-provenance). Verify checksums before extraction. Keep binaries under ignored build output.
- [ ] Evaluate a minimal source build first. Use Xcode and its command line tools, a pinned Python environment with Mako, packaging and PyYAML, Meson 1.9.1+, Ninja, CMake, pkg-config, libclc, LLVM 20.1.8+ and a matching SPIRV-LLVM-Translator. Prefer static SPIRV-Tools as [Mesa recommends](https://docs.mesa3d.org/drivers/kosmickrisp.html). Pin the actual working versions, including the compiler. Use arm64 and the app's 27.0 minimum. Keep build tools off the user's machine.
- [ ] Use the following as a **proposed build recipe** with absolute paths for the extracted source, build and empty install prefix. The research ran the packaged driver. This source recipe still needs a clean build. Start with `debug` when diagnosing driver behavior, then produce a separate `release` artifact for qualification.

  ```sh
  export MACOSX_DEPLOYMENT_TARGET=27.0
  export SDKROOT="$(xcrun --sdk macosx --show-sdk-path)"
  meson setup "$BUILD" "$MESA_SRC" --prefix="$STAGE" --buildtype=release \
    -Dplatforms=macos -Dvulkan-drivers=kosmickrisp -Dgallium-drivers= \
    -Dopengl=false -Dzstd=disabled --prefer-static
  meson compile -C "$BUILD"
  meson install -C "$BUILD"
  ```

- [ ] Build or source an arm64 Khronos loader separately using its [pinned build instructions](https://github.com/KhronosGroup/Vulkan-Loader/blob/v1.4.370/BUILD.md). The loader is required only by the experimental path. Keep the vendored Vulkan headers and Volk in [build.rs](../build.rs) for the application. They already contain the KosmicKrisp driver ID.
- [ ] Compare against [LunarG's macOS SDK](https://www.lunarg.com/lunarg-releases-vulkan-sdk-1-4-370-0/) if the source build has unwanted dependencies. Record the actual Mesa build in that SDK and requalify it. The tested Homebrew bottle has X11/XCB, zstd and SPIRV-Tools dependencies. Do not copy it unmodified into a release.
- [ ] Inspect `file`, `lipo -archs`, `vtool -show-build`, `otool -L`, `otool -l`, `dwarfdump --uuid` and `nm -gU`. Follow the dependency graph recursively, including runtime paths. Require arm64, a minimum OS at or below 27.0, a valid build UUID, public loader entry points and ICD entry points. Reject unresolved symbols at load, build-machine paths, Homebrew placeholders and unexpected runtime dependencies.

**Exit when** the staged driver and loader enumerate exactly one KosmicKrisp device on a clean Mac. Save the artifact hashes, manifests, notices and dependency inventory. A development-only bottle can unblock work on steps 4–8 while this gate remains open.

### 3. Produce two isolated app bundles

- [ ] Build the standard and comparison apps in separate, clean staging directories. Alternate between the two configurations and check both Swift-only rebuilds. See the [current build commands](README.md#build). Reject a Swift-only rebuild if the staged core, feature flag or dependency record differs.
- [ ] Make the opt-in a build property shared by the Swift targets, tests and Rust native bridge. Gate new behavior on macOS arm64 **and** a native Apple session. Preserve standalone Cargo, Slint, Android and other platform behavior. Do not make Mesa a normal Cargo dependency.
- [ ] Preserve the existing binaries and resources. In the opted-in variant the relevant layout is

  ```text
  Cartello.app/Contents/
    MacOS/Cartello
    MacOS/CartelloPlayer
    Frameworks/libcartello.dylib
    Frameworks/libMoltenVK.dylib
    Frameworks/libvulkan.1.dylib
    Frameworks/libvulkan_kosmickrisp.dylib
    Resources/vulkan/icd.d/cartello_kk.json
    Resources/Licenses/…
  ```

- [ ] Copy the loader as a real file or preserve a complete internal symlink chain. Rewrite install IDs to `@rpath` and sibling imports to `@loader_path` as needed on staged copies **before** signing. Leave system frameworks intact. Avoid linking the loader or driver eagerly. Removing the optional files from a development build must leave the direct path usable.
- [ ] Parse the installed ICD JSON, preserve the generated API and file format fields and change only the library path. Require exactly one manifest. Do not add a MoltenVK ICD for this design. The [tested package](KosmicKrisp-Research.md#lab-method) produced the following values.

  ```json
  {
    "file_format_version": "1.0.1",
    "ICD": {
      "api_version": "1.4.363",
      "library_path": "../../../Frameworks/libvulkan_kosmickrisp.dylib"
    }
  }
  ```

- [ ] Resolve the path relative to the manifest directory and check that it stays in the same bundle after resolving symlinks. Reject an extra manifest, an external library or a path supplied by a game, preference or arbitrary environment variable. Include the selected binary versions in signed build metadata.

**Exit when** a relocated bundle with spaces and Unicode in its name works without system Vulkan configuration. The standard bundle contains neither the optional loader nor the Mesa driver or JSON.

### 4. Define one immutable launch request

- [ ] Add `macOS/Shared/Renderer.swift` with two stable values, `moltenvk` and `kosmickrisp`. Separate requested, available and active driver states. Compute availability from the build flag, platform and expected signed resources. Treat file presence as a preliminary check only.
- [ ] In [Library.launch](App/Library.swift), snapshot the request with settings and controller assignments. Keep the current ROM and settings arguments. Add an optional validated renderer argument for the helper. A missing argument means MoltenVK. Reject unrecognized explicit values and unavailable experimental requests with a clear error.
- [ ] In [Player.main](Player/Player.swift), update the exact argument-count check. Pass a small fixed-width enum through [Core.h](Player/Core.h) to [cartello_play](../src/ui/apple.rs), versioning the entry point or rebuilding and verifying the pair together. Match the Rust and C widths. Store the selection in the session and nonserialized video runtime state. Resolve bundle paths from the helper executable, never the current directory. Do not use raw dylib paths as API inputs.
- [ ] Leave [PlaySettings](Shared/Controls.swift), persisted library JSON and emulator save-state schemas unchanged. A new required Codable property could discard existing preferences during decoding. Keep the initial choice transient. If persistence is added later, use an independently versioned optional key and an explicit reset.

**Exit when** an old two-argument launch still selects MoltenVK, bad input never starts the GPU, and old preferences and controller assignments round-trip.

### 5. Select the driver before SDL creates the window

- [ ] Build a per-child `Process.environment` in Swift. Remove inherited `SDL_VULKAN_LIBRARY`, `GRANITE_VULKAN_LIBRARY`, device index overrides, driver and layer overrides, API spoofing and Mesa debug or workaround toggles. Cover `VK_DRIVER_FILES`, `VK_ICD_FILENAMES`, `VK_ADD_DRIVER_FILES`, `VK_LOADER_*`, `VK_*LAYER*`, `MESA_VK_VERSION_OVERRIDE` and `MESA_KK_*`. Keep diagnostic overrides behind a development-only switch. Never change global shell settings, system ICDs or the parent environment.
- [ ] For KosmicKrisp only, set `VK_LOADER_SEARCH_ONLY_IN_BUNDLE=1` and disable implicit layers with `VK_LOADER_LAYERS_DISABLE=~implicit~` for normal play. Verify the bundled manifest is the sole candidate. [Khronos discovery rules](https://github.com/KhronosGroup/Vulkan-Loader/blob/v1.4.370/docs/LoaderDriverInterface.md#driver-discovery-on-macos) explain why bundle-only lookup needs clean overrides. Use a single absolute JSON path in `VK_DRIVER_FILES` only for explicitly isolated development tests.
- [ ] On the helper's main thread in [video::init](../src/ui/video.rs), after `SDL_INIT_VIDEO` and before any Vulkan window or extension query, call [SDL_Vulkan_LoadLibrary](https://wiki.libsdl.org/SDL3/SDL_Vulkan_LoadLibrary) with the absolute bundled path. In the dual build, use `libMoltenVK.dylib` for the direct route and `libvulkan.1.dylib` for KosmicKrisp. Keep the standard app's existing direct path. Check the result and preserve SDL's error immediately.
- [ ] Retain high-density and Vulkan window flags, SDL surface creation and pixel sizing in [wsi_platform.cpp](../parallel-rdp/wsi_platform.cpp). Pass the non-null result of `SDL_Vulkan_GetVkGetInstanceProcAddr` to Granite. Fail explicitly on null before `Context::init_loader` can fall back to a system library. Continue using `volkInitializeCustom`. Keep the same dispatch path for surface, instance and device functions.
- [ ] Track the explicit SDL library reference independently of the window's implicit reference. On all successful and partial initialization paths destroy GPU resources, WSI and surface first, then destroy the window and [unload the explicit reference](https://wiki.libsdl.org/SDL3/SDL_Vulkan_UnloadLibrary) once before SDL shutdown. Never reload another driver in the same player.

**Exit when** loader logs and loaded image paths agree with the explicit choice even on a Mac with multiple installed ICDs, and the direct route works with the experimental components unavailable.

### 6. Verify identity, capabilities and presentation

- [ ] In [rdp_init](../parallel-rdp/interface.cpp), retain `wsi->init_simple` for the first implementation. Immediately after it succeeds, **before opening a cache or constructing the command processor**, inspect the actual device and enabled features. Use `VK_DRIVER_ID_MESA_KOSMICKRISP` (28) or `VK_DRIVER_ID_MOLTENVK` (14). Reject a mismatch on the dual path. Verify the expected dylib location too. Never infer the driver from the Apple chip name or Vulkan version.
- [ ] Preserve Granite's negotiated API and conditional portability handling. Check the SDL instance extension list, Metal surface, present-capable queue, swapchain, usable surface format, graphics+compute queue, and enabled 8/16-bit storage. Log selected small-integer, subgroup, queue alias, timeline, synchronization2 and import paths. Use the [measured capability matrix](KosmicKrisp-Research.md#what-the-drivers-reported) as a reference. Query each device at runtime.
- [ ] Make `rdp_new_processor` report failure. Check processor support and required buffer mappings before dereferencing TMEM or hidden memory. Keep failures in the underlying constructor safe. Retain the current Apple event workaround. Audit the supersampling stage-mask predicate separately before any optimization.
- [ ] Check the initial `begin_frame()` and subsequent `end_frame()` and `begin_frame()` results in `rdp_update_screen`. [Granite WSI](../parallel-rdp/parallel-rdp-standalone/vulkan/wsi.cpp) already handles recoverable out-of-date and suboptimal cases. Propagate fatal errors, stop submission and never render into an invalid swapchain. Keep minimized-window handling and use actual pixel size when recreating.
- [ ] If a Vulkan result is lost behind a Boolean, report the exact stage and only the result actually available. Add a narrow diagnostic hook in a pinned submodule revision if needed. Do not leave an untracked edit inside the submodule. Update [interface.hpp](../parallel-rdp/interface.hpp) and [bindgen allowlists](../build.rs) for any new calls.

**Exit when** a deliberately wrong driver, missing storage feature or failed acquisition returns a classified error without writing a cache or starting gameplay.

### 7. Protect RDRAM, states and caches

- [ ] Fix the existing aligned-allocation ownership issue in [rdram.rs](../src/device/rdram.rs) as a separately tested change. Use a stable aligned owner that frees with the original layout, handles allocation failure, exposes a byte slice and serializes exactly the previous byte sequence. Preserve same-size in-place restoration, input validation, rewind snapshots and the RetroAchievements pointer. Test the allocation contract independently before enabling import broadly.
- [ ] Start the experimental qualification with `PARALLEL_RDP_ALLOW_EXTERNAL_HOST=0` scoped to the child. Compare the normal import route using exactly the same workloads. Inspect host handle support for the actual buffer usage, pointer alignment, rounded allocation extent, compatible memory types and coherence. Never round beyond allocated memory. Keep storage alive and unmoved until the last GPU access completes and imported resources are destroyed.
- [ ] Preserve the copy fallback, write mask, synchronous single-thread upload logic and `rdp_check_rdram` timeline waits. Add counters for the actual path, bytes copied, conflicts and waits. Exercise CPU reads after GPU writes and CPU writes after queued reads. Enable normal imports on qualified configurations only when both paths match. A failed import may use the existing copy path without switching drivers.
- [ ] Keep `moltenvk-pipelines.bin` intact. Give KosmicKrisp a distinct path such as `kosmickrisp-pipelines.bin` in the existing cache directory. Select it only after identity verification. Keep the existing UUID/hash checks, bounded 64 MiB read and write, process-specific temporary file and atomic rename. Treat stale, malformed or oversized data as a cold start. Skip cache writes after initialization failure or device loss. Report cache rejection reasons without exposing ROM paths.
- [ ] Keep all driver objects and selection data out of [save states](../src/savestates.rs). Before snapshot or restore, synchronize RDRAM, hidden RDRAM, TMEM and the RDP render snapshot. Compare with [rdp_save_state and rdp_load_state](../parallel-rdp/interface.cpp). On device loss avoid serializing untrusted GPU state or waiting forever. Test battery saves separately from manual states.

**Exit when** copied and imported workloads match, loading a state preserves the live memory address, switching drivers preserves both caches and an older state can be used in either direction.

### 8. Make initialization and recovery explicit

- [ ] Return typed initialization failures through [SDL/TTF helpers](../src/ui.rs), [video](../src/ui/video.rs), [run_game](../src/device.rs), [run](../src/lib.rs) and the Apple bridge. Preserve cleanup for all other callers. Distinguish bad ROM, malformed request, SDL, driver load, identity, feature, surface, processor, font, cache and runtime device failures. Keep cache misses nonfatal. Do not unwind Rust or C++ exceptions across C.
- [ ] Reserve player exit codes for compatibility with the existing `0` success, `1` content/general error and `2` invalid request. For example, use `20` for optional driver unavailable, `21` for mismatch or unsupported features, `22` for graphics initialization and `23` for fatal runtime failure. Record the actual failing stage and any Vulkan or SDL detail. Send bounded, versioned newline-delimited events on stdout. Keep human logs on stderr and drain both if piped.
- [ ] Preserve `CARTELLO_READY` for controller-command readiness and `lastPlayed`. Add separate events for verified identity, graphics initialized, entry into game execution, first successful present and failure. Tag each child with an attempt ID. Emit the execution boundary **before** audio, input, storage initialization and CPU execution once video succeeds. Only a classified video failure returned before that boundary qualifies for a startup retry. Missing readiness alone proves nothing.
- [ ] In [Library.swift](App/Library.swift), reconcile stdout completion and process termination before acting. Retain the current process identity guard. Closing stdin, Stop, library quit or user cancellation always suppress retries. Reap a failed helper and release its pipes and gamepad ownership before starting any replacement. Provide a cancellable startup timeout with diagnostic details. Treat a crash, hang or ambiguous exit as unsafe to replay automatically.
- [ ] In `rdp_close`, make partially created resources safe to release once. Track event-watch registration, font handles, processor, cache validity, surface, WSI and SDL ownership. Clear the last frame and haptics. A fatal in-game error must stop GPU submission, preserve valid existing saves, avoid an automatic replacement state and report the last known phase.

| Situation | User-visible behavior |
|---|---|
| No opt-in, old preferences or standard build | Launch directly with MoltenVK. |
| Optional files missing before launch | Mark the option unavailable. Keep the regular Play action available. |
| Verified pre-game KosmicKrisp failure | Show the cause and offer **Play with MoltenVK** once in a fresh process. Clear the experimental choice. |
| ROM, input or settings error | Report the real cause. No driver retry. |
| Crash, timeout, device loss or failure after game execution starts | Return to the library with diagnostics. Let the user start a new session explicitly. |
| MoltenVK failure or cancelled launch | Report the failure or honor cancellation. Never escalate to KosmicKrisp. |

**Exit when** no failure can start two players, overwrite good saves, increment play history twice, or produce a retry loop.

### 9. Add the native SwiftUI control

- [ ] In [Preferences](App/Settings.swift), place a native `Picker` labeled **Renderer for next game** in Display. Show **MoltenVK (Default)** and **KosmicKrisp (Experimental)** only when the build includes the feature. Give a short unavailable reason for incomplete installations. Keep the common action a single Play command.
- [ ] Explain the scope in a footer. Suggested copy is “Try KosmicKrisp for one game. Shader compilation may cause brief pauses. Later games will use MoltenVK.” Consume the choice for one attempt, reset it on failure, Restore Defaults and app restart, and disable changes to the active session. Make the fixed-height settings form scroll if necessary. Support keyboard navigation and VoiceOver.
- [ ] Show the verified active renderer in player diagnostics or the game menu. Distinguish the current session from the next-launch choice. Provide **Copy Graphics Details** with version, driver, GPU family, API, memory path, cache status and last failure. Omit file paths, game names and personal identifiers.
- [ ] Keep the player on the Cocoa main thread. Preserve keyboard commands, pad assignment, haptics, pause, fullscreen and stop. Do not add a second rendering view or a second controller poller.

**Exit when** a user can try one game, tell which driver actually ran, and return to the default on the next launch without editing files.

### 10. Automate failure and isolation tests

- [ ] Extend [MacTests.swift](Tests/MacTests.swift) with pure tests for missing or unknown renderer input, legacy JSON, feature availability, option consumption, default restoration and sanitized environments. Simulate event reordering, duplicate lines, termination before pipe EOF, stale attempt IDs, Stop during startup, crash after entry and retry failure.
- [ ] Extend [smoke.py](Tests/smoke.py) to accept app path and route, copy the loader **and Resources**, verify active driver ID, assert the correct cache path and test cold, warm and alternating launches in one shared test cache. Use a separate test data root outside the bundle for signed tests. The current portable marker and writes under `Contents/MacOS` must stay confined to disposable copies.
- [ ] In disposable developer fixtures, inject missing loader, malformed JSON, extra ICD, wrong library, wrong architecture, broken dependency, wrong driver ID, unsupported storage, rejected host import, bad cache, invalid surface, failed acquisition and device loss. Simulate dangerous GPU faults through a test seam. Check the resulting status, player count, save hashes, cache hashes and retry count.
- [ ] Include conflicting system ICDs, installed SDK variables, validation-layer overrides, paths with spaces and Unicode, normal/experimental builds in both orders, and a clean machine with no Vulkan runtime. In a distribution build, signature tampering may prevent launch entirely. Test that separately from recoverable development failures.

**Exit when** all deterministic failures have the intended result and every standard launch uses direct MoltenVK even with a competing ICD installed.

### 11. Qualify rendering and state correctness

Use original homebrew fixtures, recordings generated by the project or locally authorized games. Do not include commercial ROMs, proprietary dumps or game-specific caches in CI. Preserve a reproducible seed, controller trace, VI count and expected output for every case.

| Test area | Workload | Acceptance |
|---|---|---|
| Basic graphics | CPU ramp, RDP fill, scissored edges, texture upload and TLUT, textured and shaded triangles, depth, blending, framebuffer feedback, 16/32-bit targets | Exact expected memory and guard bytes for deterministic cases. Investigate every unexplained difference. |
| Final image | Add a test-only synchronized readback after VI and a separate capture of the final render pass. Use a readable offscreen attachment if the swapchain lacks transfer-source usage. | Check first nonblank and subsequent frames. Normalize channel order, orientation, stride, colour space and alpha. Exact integer checks, predeclared tolerance only for documented filtering differences. |
| Synchronization | 4/8 MiB, direct import and forced copy, repeated CPU/GPU conflicts, fast-forward, paused save, rewind, alternating drivers | Match RDRAM, hidden memory, TMEM and subsequent deterministic frame hashes. No stale pixels, deadlock or growth in outstanding work. |
| State compatibility | Save on each driver, mutate state, load on each driver, then run the same fixed input. Include an existing pre-change state and battery saves. | All four source/destination combinations restore the same expected state and subsequent output. An issued load command alone is insufficient. |
| Video modes | NTSC and PAL, progressive and interlaced, 1×/2×/4×/8×, VSync on/off, CRT, SSAA, widescreen, integer scaling and overlay | Correct aspect, timing, crop, colours and overlay. High-resolution resource exhaustion produces a useful error. |
| Window and input | Retina and external display, resize, display migration, minimization, fullscreen, sleep/wake, controller reconnect, 1–4 pads, rumble, quit while paused | No blank window after restoration, orphan player, double input, stuck rumble, hang or audio regression. |
| Hardware | At minimum one early M1/M2, one M3/M4 and one M5/M6 family Mac, including low-memory hardware. Test macOS 27.0 and the current 27.x release where supported. | Publish results by exact machine, OS and driver build. Leave untested combinations explicitly unqualified. |

Run per-commit smoke coverage at 1× and 2× and a larger nightly matrix with representative option pairs. Include repeated launch/stop and a sustained session. For hard failures reduce to a short command stream. `PARALLEL_RDP_DUMP_PATH` enables a writer in the submodule. Build or verify a matching replay reader separately, and use only redistributable test data.

**Exit when** deterministic comparison and state tests pass, there are no unexplained visual differences, and sustained runs show no hangs, GPU errors or corrupt saves. A discrepancy with MoltenVK requires an independent fixture or reference before attributing fault.

### 12. Measure performance and tune only demonstrated bottlenecks

- [ ] Capture monotonic timestamps for spawn, driver load, device creation, processor creation, first command callback, first present and first nonblank frame. Track frame and VI rates separately, p50/p95/p99 frame intervals, missed intervals, shader stalls, CPU wait and GPU duration, audio underruns, resident and GPU memory, cache growth, power and thermals. Report unsupported GPU timing as unavailable.
- [ ] Use the same app build, deterministic content, settings, display refresh, power source and thermal starting conditions. Alternate driver order. Proposed minimum per hardware/workload pair is five fresh application-cache launches and five warm runs per driver, with a 30-second warm-up and 120-second measured segment for pacing. Add a 30-minute sustained run and 20 launch/stop cycles. Record run-level variation. Do not clear system-wide caches.
- [ ] Compare VSync-on play against the title's expected VI cadence and measure uncapped throughput separately. Start at 1× and 2×, then test higher scales. Use matched scenes for compute-heavy rendering, CPU-bound execution, framebuffer reads and shader compilation. A faster uncapped result cannot compensate for incorrect pixels or worse gameplay pacing.
- [ ] For diagnosis, use the Khronos validation layer first, then synchronization validation and targeted GPU-assisted validation. Use [Mesa capture controls](https://docs.mesa3d.org/drivers/kosmickrisp.html#environment-variables) in debug runs only. Set `MESA_KK_GPU_CAPTURE=1` with labels, optionally `MESA_KK_GPU_CAPTURE_IMMEDIATELY=1` for a bounded fixture and a writable `MESA_KK_GPU_CAPTURE_DIRECTORY`. Use `MESA_KK_DEBUG=msl` for a minimized shader case. Leave `MESA_KK_EXPERIMENTAL` and `MESA_KK_DISABLE_WORKAROUNDS` unset. Exclude capture and validation from benchmarks.
- [ ] Investigate one change at a time. Compare `PARALLEL_RDP_SUBGROUP=0`, `PARALLEL_RDP_SMALL_TYPES=0` and the forced-copy path with normal operation. Check fixed subgroup handling, compile stalls, queue aliasing, event barriers and present waits. Scope any necessary workaround to a verified driver/version with its own regression test. Keep command threading and upstream synchronization unchanged until evidence supports a change.

**Exit when** an A/B report includes correctness, absolute timings, tail latency, memory and limitations. Publish any regressions. Require repeatable improvement beyond run variability before claiming an optimization. This milestone does not authorize a default change.

### 13. Package and release an optional build

- [ ] Add a separate native CI job using an arm64 Mac and Xcode suitable for macOS 27. Keep the [existing cross-platform workflow](../.github/workflows/build.yml) independent. Separate headless compilation and unit tests from active graphical-session tests. Archive sanitized results, checksums, symbols and build provenance.
- [ ] Audit licenses for the exact loader, Mesa objects, linked libraries, generated code and bundled artifacts. Include applicable notices and review any redistribution obligations. [Mesa licensing](https://docs.mesa3d.org/license.html) varies by component. Check the [Khronos loader license](https://github.com/KhronosGroup/Vulkan-Loader/blob/v1.4.370/LICENSE.txt) and the chosen SDK terms separately.
- [ ] Sign nested code from the inside out after all path fixes. Retain ad hoc signatures for local work. For external distribution, use consistent Developer ID signing, hardened runtime and timestamps, then verify, notarize and staple the distribution artifact as applicable. Keep library validation enabled. Follow [Apple's bundle guidance](https://developer.apple.com/documentation/xcode/embedding-nonstandard-code-structures-in-a-bundle) and [notarization instructions](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution).
- [ ] Verify `codesign --verify --deep --strict --verbose=2` and Gatekeeper assessment on the distributed artifact. Test an actual downloaded, relocated, read-only installation on a clean Mac without Xcode, Homebrew, SDK or preinstalled drivers. Confirm no bundle writes, no extra manifests, no validation layers and the expected loaded images.
- [ ] Update [native user documentation](README.md) with the experimental label, prerequisites, verified hardware, known regressions, diagnostics, cache location and return-to-default steps. Keep the standard build available separately.

**Release gate.** Block public experimental distribution for unresolved data corruption, crashes, renderer misidentification, dependency leaks, missing notices, signing failures or unexplained rendering errors. If hardware or performance coverage is incomplete, keep it a developer build and record the gaps.

### 14. Roll back and maintain

1. A user can launch normally with MoltenVK after any experiment. Resetting defaults also clears pending experiments.
2. For a bad driver release, rebuild from a clean standard staging directory with the optional flag off. Remove the opt-in UI and optional artifacts together. Recheck default identity, existing states and the original cache. No save migration or system driver removal is needed.
3. For an upgrade, change one dependency at a time. Reinspect exports, manifests, linked libraries, build UUIDs, driver properties, new workarounds and release notes. Rerun both build variants, the negative tests, state matrix and hardware benchmarks. Retain the last known-good lock record.
4. Keep any future decision to change the default separate from this work. **Completing every step still leaves MoltenVK as the default.**
