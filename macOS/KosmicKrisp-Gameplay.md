# Gameplay and memory study

> Historical report. Earlier commands, builds and configurations are excluded from the [current comparison protocol](Development.md#game-behavior-with-ares).

> **Current renderer policy** — The [public Mac app](README.md#graphics) uses KosmicKrisp exclusively. MoltenVK is the [internal comparison driver](README.md#internal-comparison-build). This document records the earlier development work.

This study covers the original profiling experiments. See the [integration retest](KosmicKrisp-Retest.md) for image pooling and subsequent measurements.

**24 December 2026 · Apple M6 · 16 GiB unified memory · macOS 27.3 · MoltenVK 1.4.2 · Mesa KosmicKrisp 26.3.3**

[Build and replay](README.md#profile-gameplay-locally) · [Initial graphics checks](KosmicKrisp-Results.md) · [Pinned dependencies](Dependencies/Vulkan.lock.json)

MoltenVK had the higher uncapped throughput in all four games. The most promising KosmicKrisp memory change is to use Granite’s existing smaller allocation blocks. Direct RDRAM import helped the most in Killer Instinct Gold. Together they saved **252–312 MiB** of median physical footprint in the long throughput tests. The speed benefit varied by game, and short Indiana Jones tests exposed pauses worth tracing before rollout. Both experiments remain confined to diagnostic testing.

All **27 timed gameplay sessions** completed without a crash. They covered **139,200 measured fields** in 20 minutes and 25 seconds of total measured wall time. The initial tests, setup, warm-up, synthetic tests and image comparisons are excluded from those totals.

## Workloads

The initial test launched all 25 supplied cartridges on both drivers. All 50 sessions presented an image and exited normally. Screening used a short boot window with no input, so presentation alone says little about gameplay. The three highest KosmicKrisp counts of CPU waits for pending RDP memory operations were Indiana Jones (11,210), Killer Instinct Gold (4,713) and GoldenEye (2,843). World Driver Championship added a sustained triangle-heavy racing workload. Wait counts cover the whole screening session and change with the scene. These short runs were used only to select the games.

| US cartridge | Replay | Save at field | Input and starting scene |
|---|---|---:|---|
| World Driver Championship | `race` | 2,160 | Accelerate and steer during a race |
| GoldenEye 007 | `golden` | 2,400 | Move, turn and fire on the Dam |
| Indiana Jones and the Infernal Machine | `indy` | 6,000 | Move, turn and press A in the opening canyon |
| Killer Instinct Gold Rev 2 | `killer` | 2,400 | Move and cycle attacks in a fight |

The [replay tool](Tests/gameplay.py) uses one pad word per emulated field. Each timed comparison loads a common disposable MoltenVK state, skips 360 fields and measures 7,200 fields at 2× in a fresh process. These are scripted sequences. They can include transitions, deaths, results or menus after the initial scene. The tests used a fixed clock and seed, 8 MiB RDRAM, muted sound, no rewind or overclock, separate temporary saves and an empty application pipeline cache at every launch. System and driver caches were left intact. All timed players ran serially with synchronous readback disabled.

The same instrumentation was used across drivers within each comparison. `molten` uses MoltenVK with direct RDRAM import. `stock` uses KosmicKrisp with the existing copy path. `lean` uses smaller Granite allocations with copying, `import` uses direct import with default allocation sizes and `both` combines the two. Each player reports its driver ID, active memory path and allocator options. Only the separate profiling build exposes the allocation switches.

## Normal speed in Killer Instinct Gold

Killer Instinct had the lowest throughput and the most memory conflicts during the replays. Each configuration ran the same fight with VSync and the emulator's speed limiter enabled, for 7,200 fields after warm-up. Each generated exactly 2,585,221 triangles and 658,687 textured rectangles.

| Configuration | Seconds | Fields/s | p95 / p99 (ms) | >25 / >50 ms | Worst (ms) | Footprint median / peak (MiB) |
|---|---:|---:|---:|---:|---:|---:|
| MoltenVK | 122.30 | 58.86 | 27.82 / 32.84 | 784 / 2 | 51.07 | 841 / 862 |
| KosmicKrisp stock | 122.53 | 58.75 | 24.57 / 28.25 | 318 / 0 | 44.69 | 964 / 1,134 |
| KosmicKrisp both | 120.39 | 59.80 | 25.06 / 28.75 | 366 / 0 | 39.08 | 655 / 710 |

**The combined option was closest to real time. Stock KosmicKrisp had the fewest long intervals.** Of 7,199 intervals, 10.9% exceeded 25 ms on MoltenVK, 4.4% on stock KosmicKrisp and 5.1% with both changes. Host scheduling, the speed limiter and presentation all affect these intervals. They do not directly measure what the monitor displayed.

All three windows recorded 330,305 RDRAM conflicts. The average time spent resolving them fell from 10.54 ms per field on stock KosmicKrisp to 9.25 ms with both changes. Whole-session counts of an empty playable audio queue were 61 on MoltenVK, 81 on stock and 7 with both changes. These counts include startup. Audio was muted and no listening test was performed.

## Extended throughput

The 12 timed sessions completed 86,400 measured fields in 594 seconds. Each 7,200-field window represents about two minutes of emulated NTSC time. With fast forward enabled and VSync off, individual windows took 23–95 seconds of wall time. A field is a video interrupt. Games may reuse a frame across multiple fields, so fields/s measures emulation headroom and cannot be read as game FPS.

For each game the triangle and textured rectangle totals matched **exactly** across all three variants. The race issued 3.27 million triangles and Indiana Jones issued 1.31 million textured rectangles. Killer Instinct returned valid images on 7,112 of 7,200 fields for all three configurations. All other sessions returned an image every field. An available image can still contain black pixels.

| Game | Variant | Fields/s | p99 (ms) | >25 / >50 ms | Worst (ms) | Physical median / peak (MiB) | Tracked median (MiB) |
|---|---|---:|---:|---:|---:|---:|---:|
| World Driver | MoltenVK | 312.36 | 15.71 | 9 / 8 | 104.86 | 793 / 801 | 584 |
| | Stock | 271.71 | 18.20 | 0 / 0 | 24.32 | 819 / 823 | 576 |
| | Both | 266.58 | 18.15 | 0 / 0 | 20.81 | 562 / 565 | 317 |
| GoldenEye | MoltenVK | 198.58 | 14.08 | 17 / 14 | 524.82 | 784 / 794 | 585 |
| | Stock | 177.16 | 17.74 | 0 / 0 | 20.85 | 822 / 855 | 576 |
| | Both | 178.99 | 17.34 | 0 / 0 | 23.31 | 569 / 601 | 321 |
| Indiana Jones | MoltenVK | 184.03 | 13.25 | 3 / 3 | 82.60 | 835 / 844 | 591 |
| | Stock | 156.96 | 17.93 | 0 / 0 | 22.26 | 932 / 938 | 640 |
| | Both | 152.78 | 17.95 | 0 / 0 | 20.67 | 652 / 661 | 347 |
| Killer Instinct | MoltenVK | 80.12 | 21.71 | 8 / 4 | 117.77 | 841 / 865 | 648 |
| | Stock | 75.94 | 23.97 | 56 / 0 | 37.35 | 964 / 1,133 | 704 |
| | Both | 86.39 | 19.56 | 5 / 1 | 164.18 | 652 / 708 | 393 |

Intervals are between consecutive host field events. Each >50 ms interval is also counted in >25 ms. The p99 is the 99th percentile of host intervals and can hide rare long pauses. These are single passes per game and configuration with varied launch order. Small differences need repeat measurements.

- MoltenVK had higher throughput than stock KosmicKrisp in all four games. It also had 29 intervals above 50 ms across the four runs. Stock KosmicKrisp had zero. GoldenEye on MoltenVK had the longest single interval and 47 slow compile messages over the session. [Granite logs non-background compiles taking at least 5 ms](../parallel-rdp/parallel-rdp-standalone/vulkan/command_buffer.cpp#L1131). The counts were not timestamped against the pauses, so the cause remains unconfirmed.
- Combining smaller allocations and import reduced median footprint by **252–312 MiB** relative to stock KosmicKrisp. Throughput changed by −1.9% in World Driver, +1.0% in GoldenEye, −2.7% in Indiana Jones and **+13.8%** in Killer Instinct. The last case also had a 164 ms outlier.
- Indiana Jones grew from 576 to 640 MiB of tracked memory and then stabilized. With both changes it went from 319 to 347 MiB. Killer Instinct grew from 704 to 832 MiB on stock and 389 to 413 MiB with both changes. The latter game ended at 1,127 MiB physical on stock. These windows show scene-dependent growth. They cannot establish long-term leak behavior.

## Which change helps

The follow-up player timed three sections on the emulation thread. The conflict timer includes a submission if needed and [the wait for the RDP timeline](../parallel-rdp/interface.cpp#L1205). Render covers the final scanout path. Present covers ending one WSI frame and beginning the next. None measures the GPU alone. CPU time sums user and system time across player threads and can overlap these intervals.

Killer Instinct used two 1,800-field runs per option in forward and reverse order. The table shows both rates and medians across the two runs. These shorter runs cover the start of the same fight, so compare them to one another. They do not include the heavier later part of the 7,200-field replay.

| KosmicKrisp | Fields/s by pass | Footprint (MiB) | Tracked (MiB) | CPU ms/field | Conflict ms/field | Present ms/field |
|---|---:|---:|---:|---:|---:|---:|
| Stock | 91.06 / 86.26 | 958 | 704 | 8.79 | 7.91 | 0.43 |
| Smaller allocations | 90.46 / 85.80 | 703 | 445 | 8.95 | 7.92 | 0.48 |
| Direct import | 96.70 / 95.69 | 896 | 640 | 7.73 | 6.81 | 0.64 |
| Both changes | 97.63 / 96.42 | 646 | 389 | 7.74 | 6.71 | 0.65 |

All eight measured windows had 73,715 conflicts each, about 41 per field. The changes affected the **cost per conflict**. The stock path spent about 193 µs per conflict compared with 164 µs for both changes. The latter saved 1.20 ms per field in the conflict path, while presentation took 0.23 ms longer. Smaller blocks alone saved 256 MiB with a 0.6% throughput decrease. Direct import alone raised throughput by 8.5% with a 63 MiB saving. Both together yielded 9.4% more throughput and saved 312 MiB.

Indiana Jones used one 4,200-field run per configuration to include the large allocation step. All four windows had 3,116 conflicts. The stock path spent just 0.26 ms per field resolving them. The import path reduced this to 0.18 ms. With little time to recover, import alone barely changed throughput. The 60-field samples show the most conflict time in fields 3,960–4,020, close to the change in allocated capacity.

| KosmicKrisp | Fields/s | Footprint median / peak (MiB) | CPU ms/field | Present ms/field | p99 / worst (ms) |
|---|---:|---:|---:|---:|---:|
| Stock | 156.04 | 855 / 942 | 5.28 | 1.70 | 18.29 / 22.60 |
| Smaller allocations | 148.27 | 640 / 735 | 5.66 | 1.83 | 17.71 / 123.34 |
| Direct import | 156.14 | 852 / 874 | 5.06 | 1.80 | 18.12 / 23.20 |
| Both changes | 152.64 | 605 / 658 | 5.42 | 1.74 | 17.81 / 203.90 |

Both runs with smaller allocations had a single interval over 100 ms. The longer combined run did not reproduce that pause. Further trials need per-field timestamps around allocations, compile events and waits before assigning a cause.

## What the memory numbers mean

The [profiling code](../parallel-rdp/apple_profile.hpp) samples the player every 60 fields. Physical footprint is the macOS task's `phys_footprint`, RSS is its resident size, and tracked memory sums Granite's `HeapBudget.tracked_usage` across Vulkan heaps. Tracked memory measures allocator capacity and can include unused space. These counters overlap and should never be added. Neither the SwiftUI library process nor system-wide memory use is included. Peaks are sampled and can miss transient allocations.

A separate synthetic 2× fill illustrates why the [earlier RSS comparison](KosmicKrisp-Results.md#short-timing-study) needs context. These are medians during 240 fields after 60 warm-up fields.

| Configuration | RSS (MiB) | Physical footprint (MiB) | Tracked (MiB) |
|---|---:|---:|---:|
| MoltenVK | 140.4 | 667.4 | 519.8 |
| KosmicKrisp stock | 460.0 | 682.0 | 512.0 |
| Smaller allocations | 459.3 | 505.8 | 333.0 |
| Direct import | 441.7 | 678.3 | 512.0 |
| Both changes | 443.4 | 483.9 | 309.0 |
| Disable separate allocation priorities | 460.0 | 619.3 | 448.0 |

On this fill the RSS gap was 319.6 MiB and the footprint gap was 14.7 MiB. Smaller allocations reduced footprint by 176.3 MiB while RSS moved by less than 1 MiB. RSS alone would have missed almost all of the savings.

### Where the savings come from

1. [Granite's allocator](../parallel-rdp/parallel-rdp-standalone/vulkan/memory_allocator.cpp#L285) normally uses a top class of 32 × 2 MiB per block. Its existing lean mode skips that class, limits the chunk allocator to 4 MiB blocks and [prefers dedicated allocations for images of at least 2 MiB](../parallel-rdp/parallel-rdp-standalone/vulkan/memory_allocator.cpp#L450). This can reduce unused capacity across pools. More frequent allocation and release could cost CPU time in changing scenes.
2. In the pinned Mesa source, `src/kosmickrisp/vulkan/kk_physical_device.c` exposes a shared host-visible, coherent, cached, device-local memory type. `kk_bo.c` backs ordinary buffer objects with Metal heaps and adds those heaps to the residency set. Reducing a Vulkan allocation can therefore change physical footprint independently of the RSS trend.
3. The [ParaLLEl-RDP copy path](../parallel-rdp/parallel-rdp-standalone/parallel-rdp/rdp_device.cpp#L100) uses a 16 MiB device buffer for 8 MiB RDRAM plus its write mask, with a separate [8 MiB upload staging buffer](../parallel-rdp/parallel-rdp-standalone/parallel-rdp/rdp_renderer.cpp#L625). Direct host import can avoid these buffers and associated copy work. The resulting physical savings depend on allocation granularity. Import still requires a stable aligned address, correct ordering and a working fallback.

## Recommended next changes

1. **Qualify smaller blocks with copying first.** This option produced most of the memory saving while retaining the existing RDRAM path. Keep it limited to KosmicKrisp. Trace each pool expansion and dedicated image allocation with field and duration. Repeat Indiana Jones through the allocation step with alternating order, fresh and warm caches, at least five times per variant. If long pauses recur, test reusing image allocations across transitions or a block size between 4 and 64 MiB. Measure tail latency, allocation count and high-water footprint together.
2. **Qualify direct import separately for heavy CPU/GPU interaction.** Keep the copy fallback if import is unavailable or fails. Track time spent submitting pending work separately from time blocked on timeline completion. Preserve [overlap and sector checks](../parallel-rdp/rdram_tracker.hpp). The measurements support making each wait cheaper, with no evidence that discarding waits would be correct. Test the imported path with 4 and 8 MiB, state restores in both directions, rewind, rapid resets, and mixed CPU framebuffer reads and writes on several Apple GPU families.
3. **Investigate pacing and shader compilation independently.** Correlate field outliers with pipeline compilation and Metal submission times. Compare warm launches with the existing per-driver pipeline caches before changing cache policy. Include a 30-minute repeatable loop, memory pressure, changing resolutions and another Mac. Verify that allocation totals plateau across repeated scene changes, capture peaks and record input-to-display latency before shipping a new default.

## Correctness and limits

Separate runs compared nonblack VI and final attachment samples at the same field, size and format. All **69 VI samples and 69 final samples** matched across MoltenVK, stock KosmicKrisp and the combined experiment. The smaller-allocation copy path also matched in the first three games below. The final profiling build restored a synthetic fill and matched four samples at each stage across all five configurations, including import alone.

| Replay | Checkpoint | Skipped fields | Checked window | Sample period | Matches per stage |
|---|---:|---:|---:|---:|---:|
| `race` | 2,160 | 240 | 960 | 120 | 8 |
| `golden` | From boot | 2,520 | 1,560 | 60 | 26 |
| `indy` | 6,000 | 360 | 1,200 | 60 | 20 |
| `killer` | 2,400 | 360 | 900 | 60 | 15 |

The checks cover samples early in the scripts. They cannot certify every field, later gameplay, display compositing or accuracy shared by both drivers. One Mac and one resolution cannot establish performance on other GPUs, at 4× or 8×, or after extended thermal load. No power readings or direct GPU timestamps were collected.

## Repeat the study

Start with the [profile build](README.md#profile-gameplay-locally) and the local US versions listed above. Use a new output file each time. Repeat the first command for each replay with its corresponding cartridge and checkpoint. Launch orders were `molten stock both` for the race, `both stock molten` for GoldenEye, `stock molten both` for Indiana Jones and `molten both stock` for Killer Instinct. Remove `--fast` to measure normal pacing. To compare pixels, add `--check --sample-every N` and use the shorter windows above.

```sh
python3 -B macOS/Tests/gameplay.py --scene race --game roms/World*.z64 \
  --checkpoint 2160 --skip 360 --fields 7200 --fast \
  --variants molten stock both --output target/race-long.jsonl

python3 -B macOS/Tests/gameplay.py --scene killer --game roms/Killer*.z64 \
  --checkpoint 2400 --skip 360 --fields 1800 --fast --repeat 2 \
  --variants stock lean import both --output target/killer-variants.jsonl

python3 -B macOS/Tests/gameplay.py --scene indy --game roms/Indiana*.z64 \
  --checkpoint 6000 --skip 360 --fields 4200 --fast \
  --variants both import lean stock --output target/indy-variants.jsonl

python3 -B macOS/Tests/gameplay.py --scene killer --game roms/Killer*.z64 \
  --checkpoint 2400 --skip 360 --fields 7200 \
  --variants stock molten both --output target/killer-paced.jsonl
```

Each JSONL row holds one session. `footprint`, `tracked` and `rss` list first, median, sampled maximum and last values in MiB. `intervals_ms` lists p50, p95 and p99. `waits`, `stalls` and `audio_empty` are whole-session counts, including startup. `conflicts` and the per-field costs refer to the sampled window. The detailed conflict, render and presentation timers were added after the 12 long throughput runs and are present in the follow-up and paced runs only.
