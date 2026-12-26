# KosmicKrisp implementation report

> Historical report. Earlier commands, builds and configurations are excluded from the [current comparison protocol](Development.md#game-behavior-with-ares).

> **Current renderer policy** — The [public Mac app](README.md#graphics) uses KosmicKrisp exclusively. MoltenVK is the [internal comparison driver](README.md#internal-comparison-build). This document records the earlier development work.

This report records the first implementation. The [integration retest](KosmicKrisp-Retest.md) covers the newer experimental build with direct RDRAM import and smaller allocation pools.

**24 December 2026 · Local developer build · Apple M6 · macOS 27.3 (26C62)**

[Using the app](README.md#graphics) · [Original plan](KosmicKrisp.md) · [Research and pilot](KosmicKrisp-Research.md)

At this stage MoltenVK was the default and the second build offered Mesa KosmicKrisp for a single launch. The M6 passed the local graphics checks below. Public distribution and broader hardware qualification remain open.

The [follow-up gameplay study](KosmicKrisp-Gameplay.md) expands the screen to 25 cartridges and measures four scripted sessions. It adds physical footprint and Vulkan allocation counters. Use those measurements when estimating memory savings. The RSS figures below describe a different aspect of memory use.

## Graphics and compatibility

The local comparison covered **15 cartridges** from the supplied folder. All produced nonblack video and a successful presentation on both drivers. All **235 pairs of VI image hashes** and **235 pairs of final attachment hashes** matched at the same field, format and size. Of those VI pairs, 218 were nonblack. The tests measure the image submitted for presentation, before macOS display compositing. They cannot detect a rendering error shared by both drivers.

- The run used 2× resolution, VSync, a fixed seed and emulated clock, no controller input and a separate temporary save directory per player. Tests read the original files in place. Only per-driver application caches were shared. The standard app's user data was excluded.
- The short tests covered 540 emulated fields. Perfect Dark was still black at that cutoff on both drivers. Extending it to 1,500 fields produced 42 matching pairs at each capture point. The sample also covered GoldenEye 007, Conker's Bad Fur Day, Resident Evil 2, both Zelda games and a Banjo-Kazooie modification.
- The initial paced run and a repeat with fast forward after shader repair each gave the same match counts. The test samples the first valid scanout and then every 30 fields. It checks boot sequences and early scenes only. It does not certify complete playthroughs.
- A separate NTSC CPU ramp and GPU fill verified all 76,800 RGBA5551 pixels in memory. A PAL interlaced RGBA8888 scissor fixture verified the clipped rectangle, border and an immediate CPU read after the GPU write on both import and copy paths with both drivers.
- The 4 MiB and 8 MiB state tests covered both same-driver loads and both cross-driver directions. They changed the framebuffer to a pattern the ROM cannot generate, loaded and saved again, then compared the mutated memory, RDP snapshot including hidden memory and TMEM, and subsequent VI hashes.
- Video comparisons covered native resolution with VSync off, 2× with CRT and widescreen, 4× with supersampling and integer scaling, and 8×. Each pair matched at both capture points on the synthetic fill.
- Khronos validation caught invalid 8-bit constants in a bundled RDP shader. Offline checks found five affected variants. The native build now prepares a private copy of the shader bank with explicit unsigned conversions immediately before stores. The source submodule is unchanged. All 37 variants passed `spirv-val`. The fill ran through the Khronos layer on KosmicKrisp with synchronization validation requested and no reported validation errors.

## Short timing study

The original CPU ramp ran at 2× with VSync and normal speed. Each row reports medians of five player launches. Each launch used 60 warm-up fields and a 180-field measurement window. Synchronous image capture and the validation layer were off. Cold and warm describe only the emulator's pipeline cache. Time to present includes player startup. The interval columns are medians of each run's percentiles.

| Driver | App cache | First present (s) | Fields/s | p50 / p95 / p99 (ms) | Peak sampled player RSS (MiB) |
|---|---|---:|---:|---:|---:|
| MoltenVK | Cold | 0.745 | 59.83 | 16.71 / 17.18 / 17.51 | 129.0 |
| MoltenVK | Warm | 0.760 | 59.83 | 16.71 / 17.22 / 17.57 | 127.9 |
| KosmicKrisp | Cold | 0.751 | 60.12 | 16.71 / 24.32 / 24.68 | 426.1 |
| KosmicKrisp | Warm | 0.742 | 59.82 | 16.71 / 17.28 / 17.56 | 424.8 |

Warm pacing was similar on this simple workload. KosmicKrisp used roughly 297 MiB more sampled resident memory and showed longer cold-cache tail intervals. RSS includes host-side resources. These short measurements cannot establish performance in complex gameplay or sustained thermal behavior. GPU execution time, power and separate GPU allocations were unavailable in this test.

Reproduce the timing sample with new output filenames each time. The first launch per driver in the shared series counts toward the five cold launches.

```sh
python3 -B macOS/Tests/graphics.py --timing --warmup 60 --fields 180 --iterations 6 --output target/shared.jsonl
python3 -B macOS/Tests/graphics.py --timing --warmup 60 --fields 180 --iterations 4 --fresh-cache --output target/cold.jsonl
python3 -B macOS/Tests/timing.py target/shared.jsonl target/cold.jsonl
```

The [local endurance command](Release.md#local-checks) runs 1,800 warm-up and 7,200 measured fields per launch, followed by 108,000 fields on each driver. It uses the synthetic cartridge and stores results locally.

## Implementation by plan step

| Steps | Delivered here | Remaining qualification |
|---|---|---|
| 1–3 | Baseline, pinned Mesa source build, runtime checksums, dependency and manifest audits, separate bundles, signature and Swift-only rebuild checks. | Clean machine without installed Vulkan tools. Independent rebuild and full redistribution review. |
| 4–6 | A per-process choice, absolute bundled SDL loading, verified driver ID and loaded images, storage and host alignment checks, classified startup and presentation errors. | More device families, real device-loss behavior and resource pressure. |
| 7 | Aligned RDRAM with stable live addresses, compatible serialized bytes, separate bounded caches and verified state transfers. KosmicKrisp defaults to copy. Import remains a test option. | Older user-created states, battery saves, extended rewind and conflict-heavy workloads. |
| 8–10 | SwiftUI next-launch picker, diagnostics, one explicit retry after verified startup failure, Stop and timeout handling, invalid installation tests and simulated GPU error paths. | Manual VoiceOver, sleep, display migration, timeout and physical controller testing. |
| 11–12 | Local game sweep, synthetic fixtures, deterministic image hashes, validation and an alternating timing harness. | Dedicated triangle, depth, texture and blending oracles, longer gameplay, 120-second pacing windows, 30-minute endurance and multi-Mac comparisons. |
| 13–14 | Local ad hoc archives, extracted-bundle verification, manifests and checksums, manual native qualification, rollback and update procedure. | At the time of this pilot, signing, hardened distribution, notarization, Gatekeeper and clean-install tests remained open. See the [current release process](Release.md). |

The recovery test used a disposable app copy with a second invalid ICD manifest. A test assertion originally assumed there had been no previous play of its fixture. The corrected test compares the play timestamp before and after the rejected launch, then verifies a fresh successful MoltenVK session. Assertion failures now exit with a console diagnostic. Five simulated startup faults and a post-present fault all returned the expected classifications and left existing test data and caches untouched.

## Reproduction and rollback

- The base revision was `922368c71c05f7df145b3168c6f6c071b99d8cd5` plus the local changes. ParaLLEl-RDP was pinned at `15a327d636f9c975faa2380eec2b3394993f9086`. The Mac used Xcode 27.3 (27C47), SDK 27.3, deployment target 27.0, Rust 1.100.1 and LLVM 23.1.8.
- MoltenVK 1.4.2 reported driver ID 14, Vulkan 1.4.357 and separate compute and graphics queue families. Mesa 26.3.3 reported ID 28, Vulkan 1.4.363 and a shared family. Both reported timeline semaphores, synchronization2, 32-wide subgroups and 8/16-bit integer arithmetic.
- The [lock](Dependencies/Vulkan.lock.json) pins the source and build inputs. The minimal Mesa build uses the bundled SPIRV-Tools shared library and Khronos loader 1.4.370.0. The original standard app carried neither library. Inspect the JSON beside each ZIP for exact binary and archive hashes.
- During the pilot, switching back to the original app required no save migration. For current driver comparisons use the [internal build](README.md#internal-comparison-build). To update a dependency, revise the lock, regenerate the runtime, verify the generated manifest and recheck [Renderer.swift](Shared/Renderer.swift), then run the [verification commands](README.md#verify) for both builds.
