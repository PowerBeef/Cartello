# KosmicKrisp integration and Indiana Jones retest

> Historical report. Earlier commands, builds and configurations are excluded from the [current comparison protocol](Development.md#game-behavior-with-ares).

> **Current renderer policy** — The [public Mac app](README.md#graphics) uses KosmicKrisp exclusively. MoltenVK is the [internal comparison driver](README.md#internal-comparison-build). This document records the earlier development work.

**24 December 2026 · Apple M6 · 16 GiB · macOS 27.3 · MoltenVK 1.4.2 · Mesa KosmicKrisp 26.3.3**

[Current build instructions](README.md#build) · [Previous measurements](KosmicKrisp-Gameplay.md) · [Replay harness](Tests/gameplay.py)

The integrated KosmicKrisp build reduced memory use in all four games. Its equal-weight geometric mean across the four uncapped replays was **161.15 fields/s**, 3.4% above the previous KosmicKrisp settings (155.89) and 5.9% below MoltenVK (171.28). The performance criterion used during this retest was higher overall throughput with at least equivalent rendering accuracy. KosmicKrisp became the public driver by project decision after the retest. Normal-speed pacing and rare stalls were checked separately. No individual game controlled the choice.

## Throughput and physical footprint

Each launch loaded the same disposable checkpoint for its game, replayed the same controller input, skipped 360 fields and measured 7,200 at 2× with fast forward and VSync off. The 12 runs used a fresh application pipeline cache each time. They ran one at a time with neither readback nor Vulkan tracing enabled. Stock reproduces the former KosmicKrisp configuration with large allocation blocks and RDRAM copying. Integrated uses direct host import, lean blocks and the image pool. Timings came from the separate profiling player using the same allocation policy as the experimental app.

| Game | MoltenVK fields/s | Stock fields/s | Integrated fields/s | MoltenVK MiB | Stock MiB | Integrated MiB |
|---|---:|---:|---:|---:|---:|---:|
| Indiana Jones and the Infernal Machine | 161.76 | 160.38 | 161.87 | 835.5 | 935.2 | 654.4 |
| GoldenEye 007 | 201.22 | 177.88 | 179.02 | 785.8 | 821.3 | 582.6 |
| World Driver Championship | 326.65 | 273.37 | 275.34 | 793.9 | 820.1 | 563.8 |
| Killer Instinct Gold | 80.95 | 75.72 | 84.53 | 840.9 | 963.9 | 667.5 |

MiB values are median player physical footprints sampled every 60 fields. The integrated version saved 239–296 MiB relative to stock. The largest speed gain came in Killer Instinct Gold (+11.6% relative to stock). Indiana Jones was effectively tied with MoltenVK. All variants issued exactly the same triangle and textured rectangle counts per game. All had 7,200 valid scanouts for each replay except Killer Instinct, which had 7,112 across each variant.

Emulated fields per second measure throughput. A game can display the same frame for several fields. Host field intervals include CPU emulation, rendering and presentation. They cannot measure controller latency or physical display timing directly. These results cover scripts, including transitions, on one Mac. They provide no evidence of long-term thermal behavior or complete game compatibility.

| Game | MoltenVK p99 / worst (ms) | Stock p99 / worst (ms) | Integrated p99 / worst (ms) |
|---|---:|---:|---:|
| Indiana Jones | 13.31 / 1,002.96 | 17.58 / 29.05 | 17.88 / 29.24 |
| GoldenEye | 14.01 / 1,020.31 | 17.99 / 27.25 | 17.65 / 20.64 |
| World Driver | 15.43 / 21.62 | 18.30 / 20.89 | 17.97 / 20.98 |
| Killer Instinct | 21.34 / 30.84 | 24.15 / 37.45 | 20.62 / 31.89 |

Both one-second MoltenVK intervals are included. The surrounding 60-field windows spent 1,144 and 1,057 ms respectively in frame presentation and acquisition, with no time in RDRAM conflicts. These outliers lowered MoltenVK's measured throughput. The two KosmicKrisp configurations had no interval above 50 ms in this series.

A further 7,200-field run of each affected game with tracing enabled did not reproduce those one-second delays. Indiana Jones peaked at 20.74 ms on MoltenVK and 24.14 ms on KosmicKrisp. GoldenEye peaked at 29.73 and 33.29 ms respectively. The main comparison retains the original observations.

## Normal-speed replays

With VSync and the speed limiter on, Indiana Jones ran at essentially the same speed on both drivers. KosmicKrisp used 220 MiB less median physical memory. The earlier long Indiana Jones pauses did not recur in this test. Killer Instinct favored integrated KosmicKrisp for throughput. The stock driver had fewer intervals over 25 ms despite its lower average speed.

| Game | Configuration | Fields/s | p99 / worst (ms) | >25 / >50 ms | Median MiB |
|---|---|---:|---:|---:|---:|
| Indiana Jones | MoltenVK | 60.00 | 26.23 / 28.79 | 132 / 0 | 830 |
| Indiana Jones | Integrated | 59.99 | 26.19 / 27.66 | 153 / 0 | 610 |
| Killer Instinct | MoltenVK | 59.14 | 31.41 / 53.03 | 793 / 1 | 841 |
| Killer Instinct | Stock | 58.69 | 28.11 / 44.11 | 295 / 0 | 965 |
| Killer Instinct | Integrated | 59.79 | 28.75 / 40.70 | 390 / 0 | 656 |

Indiana Jones used 4,200 fields per run. Killer Instinct used 7,200. The counts are over 4,199 and 7,199 consecutive intervals respectively. Intervals above 50 ms also count toward the 25 ms threshold. Together, the 12 throughput and five paced sessions covered 116,400 measured fields in 18 minutes and 19 seconds. Setup, warm-up, call traces and separate image checks are excluded.

## Indiana Jones investigation

The [initial study](KosmicKrisp-Gameplay.md#which-change-helps) saw worst intervals of 123 and 204 ms with smaller allocation blocks. The four original cold-cache reproductions in this follow-up peaked at 21.6–33.8 ms. The long pauses were intermittent even before the fix. In the slowest traced field, 28.9 ms went to `vkAcquireNextImageKHR`. The [new trace](../parallel-rdp/apple_trace.hpp) measures host calls and counts Vulkan memory requests. Worker calls may overlap, so their durations cannot simply be added.

The investigation found a separate repeatable cost. Granite’s low-memory policy asked for dedicated allocations for images of at least 2 MiB. ParaLLEl-RDP [creates intermediate images every field](../parallel-rdp/parallel-rdp-standalone/parallel-rdp/video_interface.cpp#L440). Dedicated allocations bypassed recycling and produced nearly three new Vulkan allocations per field.

### Allocation experiment

A common MoltenVK checkpoint at field 6,000 started each comparison. The same single-player input drove each replay for 360 warm-up and 4,200 measured fields, at 2× with fast forward, no VSync and no synchronous readback. The following three series each had one fresh and two reused application-cache trials. Counts were identical across the three repetitions of each variant. The render column is the median across runs of mean host time in the final scanout and blit code.

| KosmicKrisp configuration with direct import | Allocation calls | Cumulative MiB requested | Render µs/field | Median fields/s | Worst interval across trials |
|---|---:|---:|---:|---:|---:|
| Prior lean allocation policy | 12,561 | 44,332 | 163.7 | 154.7 | 29.2 ms |
| Reuse up to 4 MiB | 4,207 | 19,716 | 74.7 | 156.3 | 19.7 ms |
| Reuse up to 16 MiB | 7 | 28 | 61.1 | 159.4 | 29.1 ms |

Cumulative bytes count repeated allocations during play. They are separate from concurrent memory use. In the cold runs, median physical footprint went from 607.5 to 614.0 MiB between the prior lean policy and the 16 MiB option. The extra 6.5 MiB bought a 99.94% reduction in allocation requests and about 63% less host time in final scanout. This directly addresses churn. The timing samples do not prove it caused the earlier 100–200 ms outliers.

The [integrated allocator](../parallel-rdp/apple_allocator.hpp) keeps small allocations in the existing lean pools. Only KosmicKrisp’s optimal image pools get a separate 16 MiB class divided into 32 blocks. It preserves driver-required and preferred dedicated allocations, external-image handling and the original behavior for larger images. The [build script](../build.rs) applies two checked insertions to a private copy of the pinned Granite source. The submodule is unchanged. The driver can import aligned RDRAM. ParaLLEl-RDP retains its copy path for unsupported or failed imports, with the existing alignment and memory hazard checks.

### Discarded presentation experiment

A separate prototype delayed acquiring the next display image until after CPU emulation work. The first test froze during warm-up. A process sample showed the player’s main thread blocked in a condition-variable wait. The test process was stopped, the change removed and the original order of `end_frame()` followed immediately by `begin_frame()` restored. No measurements from that experiment enter the comparison. A progress timeout now closes stalled test players after a 15-second gap in field events plus the shutdown grace period. The timeout operates only in the Python harness.

## Rendering evidence and stopping point

The integrated configuration and MoltenVK matched at **136 VI samples and 136 final attachment samples** in separate readback runs. This covered 70 samples in Indiana Jones through the transition, 26 in GoldenEye, 20 in World Driver and 20 in Killer Instinct. The checks compare field index, size, format, lit pixel count and full image hash. Both drivers can share an error. The tests do not establish agreement with original hardware or accuracy in untested scenes.

Testing was paused by request. The timed comparisons and sampled image checks used the profiling player with the retained allocator and original display timing. The release test sequence stopped during the standard build's unit-test step. This round ended before the release smoke test, Vulkan validation pass, 25-cartridge sweep or archive refresh. The subsequent packaging change did not resume gameplay tests.

The [profile instructions](README.md#profile-gameplay-locally) describe the variants. The long runs use the [previous checkpoints and controller scripts](KosmicKrisp-Gameplay.md#workloads) with 360 warm-up fields. The allocation trace used the Indiana Jones replay with 4,200 measured fields, three repetitions, tracing and per-variant cache reuse. The intermediate 4 MiB variant was a development comparison. The retained policy uses 16 MiB for the extra image class.
