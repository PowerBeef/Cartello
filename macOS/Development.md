# Cartello development and measurement guide

Run these commands from the checkout root on an Apple silicon Mac with a graphical session. Start with the [native build prerequisites](README.md#build). Use Python 3.14+ for the test runners. The optional developer tools use uv, CMake, Ninja, LLVM 23 and Xcode 27. The build script remains the entry point for the signed app. Only the internal and profile variants include MoltenVK.

## Current validation status

The native worker is frozen and its validation is paused. The shipping player is active, and its synthetic checks and measurements continue. Start with `python3 -B macOS/Tools/check.py`, which chooses checks from the changed files. The rest of this section applies to the native worker.

Read the [roadmap](../docs/n64/apple-silicon-core-plan.md), [M6 checkpoint](../docs/n64/native-progress.md#accuracy-checkpoint) and [evidence rules](../docs/n64/accuracy-evidence.md) before resuming. The paired synthetic suite finished at both capacities. The independent 8 MiB shader sweep and private gameplay qualification paused before completion. Keep their logs distinct from completed runs.

On resumption, check the recorded source, tool and input identities. If any changed, start a new series in a fresh directory. An interrupted attempt remains in the record. Count a new run only when all required observations are present. Verify the first disagreement before optimizing. Never apply a timing offset selected by cartridge.

## 1. Establish accuracy before measuring speed

[setup.py](Tools/setup.py) downloads and builds the requested components in ignored `target/lab` directories. It uses a private rustup installation, Rust 1.100.1, nightly-2026-07-16 and nust64 0.4.1. It leaves shell profiles unchanged. Use a trusted checkout and network access for setup. Review changes to pinned revisions before updating them.

```sh
./macOS/build.sh test
./macOS/build.sh
python3 -B -m unittest discover -s macOS/Tests
python3 -B macOS/Tools/setup.py base timing cycle cop0hazard
python3 -B macOS/Tests/accuracy.py base --baseline macOS/Tests/nemu-base.json
python3 -B macOS/Tests/accuracy.py timing --baseline macOS/Tests/nemu-timing.json
python3 -B macOS/Tests/accuracy.py cycle --baseline macOS/Tests/nemu-cycle.json
python3 -B macOS/Tests/accuracy.py cop0hazard --baseline macOS/Tests/nemu-base-cop0hazard.json
python3 -B macOS/Tests/accuracy.py cop0hazard --isolated --baseline macOS/Tests/nemu-isolated-cop0hazard.json
python3 -B macOS/Tests/accuracy.py cop0hazard --timer --baseline macOS/Tests/nemu-timer-cop0hazard.json
```

The pinned [nemu64-test](https://github.com/thelemmy/nemu64-test/tree/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b) base suite runs in a public KosmicKrisp helper against disposable storage. The ISViewer adapter requires a marked test root and explicit opt-in. It writes at most 8 MiB of guest text outside the control stream. No diagnostic fields enter the saved device.

The [reviewed baseline](Tests/nemu-base.json) has **4,689 passes and zero failures**. Two runs agreed on the guest image, test names, counts and empty set of failure IDs. Keep the image and names digests fixed when comparing results. Treat any new failure as a regression. Preserve the toolchain and path remapping when reproducing the image.

The [timing baseline](Tests/nemu-timing.json) has **1,616 passes** and the [cycle baseline](Tests/nemu-cycle.json) has **9 passes**. Both have zero failures. These suites measure guest behavior. They provide limited coverage of the CPU pipeline and memory system. The [PI regression](../docs/n64/pi-dma.md) includes an optional hardware capture sweep.

For COP1 changes, run the longer arithmetic guest separately. The [stress fingerprint](Tests/nemu-cop1-stress.json) records all twelve ordered operation groups at the same pinned revision. The guest exercises 28 million randomized cases. Allow up to 1,800 seconds by default, with a ceiling of 360,000 video fields. Partial output cannot pass.

```sh
python3 -B macOS/Tools/setup.py cop1_stress_test
python3 -B macOS/Tests/accuracy.py cop1_stress_test --baseline macOS/Tests/nemu-cop1-stress.json
```

The [COP0 check](Tests/nemu-base-cop0hazard.json) enables `cop0hazard` alongside the upstream default base tests. It checks both sections in a single boot, with **4,689 base passes and 5 hazard passes**. Base includes Compare writes that acknowledge the timer between the Count wrap and software interrupt tests. Run `python3 -B macOS/Tools/setup.py cop0hazard` once to build the four configurations. The [isolated diagnostic](Tests/nemu-isolated-cop0hazard.json) exports tracked files to a temporary directory and applies the [Count cleanup](../docs/n64/nemu-count-hazards.patch) there. It acknowledges only a timer newly raised by the Count test. The original five hazards must run in order and all five must pass. The guest and patch have separate fingerprints.

The [timer handoff test](Tests/timer_handoff.rs) runs immediately after the unmodified Count test in a separate six-test image. It requires IP7 to survive Count restoration and a simultaneous IP0 interrupt. It checks full Cause, status, vector and exact EPC before acknowledging the timer through Compare. All five original tests then have their normal preconditions. The [manifest](Tests/nemu-timer-cop0hazard.json) identifies this added test, the guest and the order of the six checks.

For the public player’s original diagnostic, use `python3 -B macOS/Tests/accuracy.py cop0hazard --standalone`. With base disabled, the [pending timer](../docs/n64/cpu-memory.md#cp0-hazards-and-timer-state) remains visible and the command still exits with two failures. Keep the images, reports and fingerprints separate. A standalone report cannot serve as a baseline for the combined guest.

An optional `--output` writes a local diagnostic record to an unused path. Only checked-in guest manifests are accepted by `--baseline`. Any failed guest assertion fails the command. Retain failures separately from the game report.

The base suite exposed stores to the read-only PIF boot ROM, partial and doubleword MI repeat writes and cached kernel physical addressing. The fixes preserve the serialized register and memory layout. See [save transfer and driver tests](README.md#graphical-checks) for the separate release checks.

### Game behavior with ares

Use the [pinned ares adapter](Tests/ares_reference.py) as the sole game behavior reference. Each case uses three cold boots per participant. The standard comparison uses the current Cartello profile. The isolated native worker has separate generated checks and an explicit local qualification tool. Earlier applications, checkpoints, reports, presets and other drivers have no role in this suite. Hardware measurements and guest assertions inform component research separately.

```sh
# Install base once for the open-source guest boot tool. Build ares after adapter changes.
python3 -B macOS/Tools/setup.py base ares
./macOS/build.sh profile
python3 -B macOS/Tests/compare.py synthetic
python3 -B macOS/Tests/compare.py synthetic --controller --memory 4
python3 -B macOS/Tests/compare.py synthetic --controller --memory 8
```

The adapter builds from [ares v148](https://github.com/ares-emulator/ares/tree/0aafd85789215e84e1e43415c07d4c88461b7899) in ignored storage. Its own renderer dependency stays in that build. A changed executable, dependency, adapter, core or missing image invalidates the evidence. The generated controller test reads port one, selects a framebuffer using the A button and transfers two known stereo words every field after initialization. A successful 90-field exercise requires 89 polls and 178 words. The local **ares-** report records the case, script, runner, build identities, disabled boot fields, per-run digests and first differing observation.

For an explicitly authorized local case run `python3 -B macOS/Tests/compare.py game "$GAME" "$PAD" --memory 8`. Supply a big-endian image and a fresh binary script containing one little-endian 32-bit Cartello button and stick word per active VI field, 61 through 107880 fields. The runner preflights the synthetic input and audio exercise. Active field zero begins on the first enabled VI. The candidate may issue earlier disabled callbacks. An input poll, active audio or a changed startup offset during this interval invalidates alignment. No wall-clock alignment, saved state or user data enters the replay.

For the isolated native worker use [qualify_native.py](Tools/qualify_native.py). It accepts one explicit local cartridge and runs the generated controller check before private tests. Use the same input encoding as above. By default this starts with blank media. The tool never scans the library or opens a live slot.

```sh
python3 -B macOS/Tools/qualify_native.py --control --memory 4
python3 -B macOS/Tools/qualify_native.py --control --memory 8 --evidence
python3 -B macOS/Tools/qualify_native.py "$GAME" --fields 900 --timing
python3 -B macOS/Tools/qualify_native.py "$GAME" --inputs "$PAD" --memory 8
python3 -B macOS/Tools/qualify_native.py "$GAME" --inputs "$PAD" --evidence --controller-pak "$PAK"
```

Each participant boots three times with independent disposable media. Media start blank unless a Controller Pak seed is specified. The local summary in `target/lab/native-games/` records repeatability, first observed differences and reasons for incomplete trials. Field indices start at zero. Controller ordinals start at one. The field pair for a differing poll lists ares first. The generated control returns zero on success. Private runs return 1 on observed divergence or 2 for incomplete qualification. A matching input trace alone cannot certify a game. Verify scene milestones and media separately. Keep the ignored report local.

Use `--timing` to record the fields of the first SI request and controller sample, their CPU clocks since the preceding VI, the first four fields of VI interrupt activity and the first difference in cumulative PI requests or bytes. These counters are diagnostic only. The normal verdict compares field events without realignment. The report also distinguishes the count of fields with different audio lengths from peak cumulative drift in stereo words. An equal total can hide many misplaced words.

The private runner accepts an explicit closed horizontal window as a blank event. It rejects missing images, duplicate samples and traces that never show visible pixels. A fixed cutoff can leave an interrupt pending after the worker joins Metal. A partial command list prevents qualification. Both conditions appear in the report. Neither causes an extra guest interrupt.

Use `--evidence` for the [five-part accuracy checks](../docs/n64/accuracy-evidence.md). This adds passive PI and task records, absolute audio and source-address digests, first-signal-relative blocks, task command lists and outgoing audio DMA digests, FullSync records with per-target draw runs, programmed origin associations, VI settings, safe RAM samples and exact RGB digests per captured field. Repeats must agree within each worker. The ares frontend waits for each screen callback in this mode to prevent overlapping the next guest field with a GPU read. This mode increases host work. Use it only for diagnosis. A field with neither worker supplying a memory sample gives no evidence of equality. A conditional agreement cannot rescue an earlier divergence.

The optional `--controller-pak` accepts an explicit raw 32 KiB port-one bank. Use an offline copy. The adapter seeds a new temporary filesystem for every trial, checks the original seed and summarizes the returned data by hash and number of changed bytes. Cartello reopens the save through its regular loader and verifies the other three ports. This tool never installs a personal save, converts a backup wrapper or replaces a four-port file. Reports and fingerprints under ignored `target/lab/native-games` stay local. Every private result requires a separate review of scene and write behavior, even when its observed values agree. The generated control can succeed independently.

The standard comparison covers selected VI registers, controller replies, counts and checksums of active AI words and an 8 × 6 RGB grid every 30 fields. A mismatch gives the first observed field. Missing or nonrepeatable evidence cannot pass. Coarse images miss fine detail. Commercial scenes remain unqualified until boot state, scene anchors, timing and persistent writes are verified. See [implementation status](../docs/n64/native-progress.md) before interpreting results. Keep private cases, reports, screenshots and identifiers local.

### Rechecking pacing and memory

Use a fresh boot and one fixed input script for each candidate repetition. Check triangle and rectangle counts before interpreting performance changes, especially after cartridge timing edits. Collect uncapped throughput separately from real-time intervals with VSync. Report fields per second, CPU milliseconds per field, the 99th percentile interval and gaps over 25 ms. A 50 Hz game on a 60 Hz panel can still alternate presentation intervals.

For CPU measurements use the same field range and compare process CPU time per field, including helper threads. The VR4300 instruction cache holds predecoded register dependencies alongside each handler. Both are rebuilt from guest words on restore. Changes to instruction issue need the CPU register tests, timing and cycle suites, and the immutable save fixtures.

For audio, use a separate real-time pass with an active output device. Muting the player leaves SDL running. `AUDIO_EMPTY` counts submissions that found no playable output, including the first submission to an empty stream and any starts after loading. It covers warmup as well as the measurement window. A single observation on a fresh stream can be normal. The counter cannot tell how long a gap lasted or prove it was audible. Compare identical startup and load sequences and investigate repeated observations in a separate trace.

Marked test runs also return an optional `audio_queue` object from [graphics.py](Tests/graphics.py). The `CARTELLO_V1 AUDIO_QUEUE` fields in order are submissions, initial empty observations, subsequent empty observations, backlog resets, total queued microseconds and peak queued microseconds. Only the first submission after an open or stream reset counts as initial. The two empty counts sum to `AUDIO_EMPTY`. Divide `total_us` by submissions and 1,000 to estimate average queued **source** milliseconds before each submission. Skip the calculation when submissions are zero. SDL resampling and the output device add their own buffering, so this does not measure end-to-end latency. Do not compare accelerated audio with real-time playback.

Use `python3 -B macOS/Tests/gameplay.py --audio-trace --fields 600 --output target/lab/audio.jsonl` for a diagnostic run with a new output filename. Add `--game` and a private cartridge path for a game session. Each `audio_events` entry gives the field, time since the prior submission, intervening fields without submissions, device period and padding. Timings are in microseconds. An interval between submissions does not measure the duration of silence. The runner checks the original counts and retains every empty observation, including starts.

For the raw per-submission data, add `CARTELLO_TEST_AUDIO_TRACE=1` to the `extra` arguments of a marked [player run](Tests/graphics.py). Read `audio-queue.csv` inside that temporary root before cleanup. It records field number, elapsed microseconds, guest rate, incoming and queued stereo frames, playable output bytes, inserted silence frames and the host pull period. It records no audio samples. The audio field counter begins at one. Match field 22 to zero-based video field 21. In a separate profiling pass, use `CARTELLO_PROFILE_TRACE=1` with zero warmup to check early renderer calls. Leave both traces off for timed comparisons.

A 1,024-frame output buffer at 44.1 kHz pulls about 23.2 ms of audio in one callback. The recovery reserve covers one host pull plus 1.25 guest fields, bounded to two through three fields. Cartello checks the output format on open and seek. Only a stream with no playable output gets its shortfall padded. Smaller buffers and fast-forward retain the two-field minimum. This can increase start or recovery delay by at most one field.

[Pipeline preparation](../parallel-rdp/apple_pipelines.hpp) uses ParaLLEl-RDP's existing worker on KosmicKrisp to build common compute pipelines before the first draw. It covers native and selected scale, including the 16-bit color path. The worker submits no rendering. Check the constants against the pinned renderer after upgrades. Use a fresh app cache and a reused one to distinguish first-use compilation from persistent stalls. System driver caches can remain warm across both runs.

Offline playback collects the consumed part of each AI transfer at the field boundary. AI register reads, transfer completion and field boundaries share one cursor. After opening or loading, the first batch waits one additional field for real samples. Fast-forward batches three fields to replenish the stream when a stale backlog is discarded. Its queue counts are separate from real-time playback. Netplay retains immediate submission and suppresses replayed audio.

For retained memory, repeat the same input block and reload the same state inside one process. Check each load acknowledgement and compare the last six footprint samples of each block with the first block and the tracked Vulkan heap. A fresh process on every repeat cannot show retained allocations. The direct RDRAM tracker now uses one four-byte write stamp per 32-byte sector and keeps eight-byte read resolution. The savings are 1.5 MiB for 4 MiB RDRAM or 3 MiB for 8 MiB. The fallback path keeps its page retirement logic.

[Save memory](Tests/save_memory.py) runs 24 disk loads and 24 paused saves on the synthetic game. Run `./macOS/build.sh profile` and then `python3 -B macOS/Tests/save_memory.py`. It reports median process footprint and tracked Vulkan memory in the first and last six samples after startup. Treat these as measurements, since allocator behavior and system pressure vary.

Disk saves and loads share one spare snapshot with the writer. A capture owns its buffers until the write completes. In-place decoding only touches the spare and a failed decode discards it. The running RDRAM allocation stays aligned and retains its address. The snapshot and its encoded buffer are transient. Rewind entries and netplay rollback keep separate storage.

## 2. Diagnose one field or stage

```sh
./macOS/build.sh profile
python3 -B macOS/Tests/profile_player.py time
```

The profile build keeps UUID-indexed Swift, Rust and C++ dSYMs outside the app in `target/profile/Symbols`. It generates a clangd compilation database from the profile compiler arguments. A full profile build refreshes the database when the native sources change. Keep generated shader sources in Cargo's build directory available while indexing.

Choose one mode per question. The [runner](Tests/profile_player.py) creates a local ID under `target/lab/traces`. It verifies matching helper and core UUIDs, waits for readiness and attaches Instruments to that specific CartelloPlayer PID for four seconds. It launches only the generated graphics fixture. A capture can require local Instruments permission.

| Mode | Use |
| --- | --- |
| `time`, `cpu`, `counters` | Identify native stacks, sample CPU work or investigate a hot instruction sequence. |
| `metal`, `game`, `system` | Locate command submission, scheduling or presentation waits. |
| `memory`, `allocations` | Compare resident memory and live allocation patterns. GPU resources may be absent from allocation totals. |
| `calls` | Record host call durations and per-field CPU costs without GPU timestamps. |
| `control`, `timers-1`, `timers-2` | Check diagnostic overhead and Granite stage timing. |

Read `tracks.txt` for track names. For a Time Profiler trace, substitute the printed ID in the first line.

```sh
trace=target/lab/traces/RUN_ID/player.trace
xcrun xctrace show "$trace" --track 'Time Profiler' --calltree Profile --top-functions
xcrun xctrace show "$trace" --track 'Points of Interest' --list 'List: Regions of Interest'
```

Use the VI field number to correlate render, scanout, RDRAM conflicts and present/acquire intervals. A host call can block while waiting for something else. Inclusive sample weights and nested GPU intervals overlap. The Instruments MCP report and Xcode call tree aggregate samples differently. Prefer native frames for attribution.

## 3. Check graphics independently

```sh
python3 -B macOS/Tests/smoke.py
python3 -B macOS/Tests/qualification.py --only clipped --app target/Cartello.app
python3 -B macOS/Tests/save_compatibility.py
python3 -B macOS/Tests/native_execution.py
python3 -B macOS/Tests/native_contracts.py
MTL_DEBUG_LAYER=1 MTL_SHADER_VALIDATION=0 python3 -B macOS/Tests/native_metal.py
```

For a single local evidence directory, run `python3 -B macOS/Tests/native_checks.py` after building both the public and profile players and setting up ares. It verifies the two fixtures, the profile replay cases, the signed service, the 12-point timer probe and the integrated Metal worker on this M6. The integrated runs compare generated cartridges only with pinned ares. The collector defaults to sequential execution. For correctness runs on the M6, `--jobs 6` runs two scenes concurrently with three isolated cold boots per scene. Results are consumed in scene order. The public app is used separately to test save decoding.

The first three commands above use the current public bundle. The last two run isolated prototypes using the installed Xcode Metal Toolchain and Rust. Neither is packaged. The XPC probe signs temporary bundles ad hoc by default and checks entitlement denial before testing an entitled service. The Metal probe checks word packing, scanout, transfer deadlines and restoration of both verified synthetic fixtures. Successful prototypes do not authorize entitlement or driver changes.

### Integrated native development

Build the ares adapter again after an adapter change. Run the standalone worker checks from the repository root.

```sh
python3 -B macOS/Tests/ares_reference.py
python3 -B macOS/Tests/native_player.py
python3 -B macOS/Tests/native_sandbox.py
python3 -B macOS/Tests/native_assertions.py base timing cycle
python3 -B macOS/Tests/native_assertions.py base-cop0hazard isolated-cop0hazard cop0hazard
python3 -B macOS/Tests/native_assertions.py cop1_stress_test
```

Use the normal guest setup commands for missing groups. The assertion runner verifies the pinned guest revision and digest and parses the guest's own checks. The worker now passes all five unmodified standalone hazards. Run the guest timer probe against fresh ares boots at both capacities. It checks zero rollover, positive matches, pending interrupt bits and acknowledgement. The separate timer handoff command below exits nonzero on the worker because its added test requires an interrupt on zero rollover. Keep its original six-case manifest unchanged. See [the timer evidence](../docs/n64/cpu-memory.md#cp0-hazards-and-timer-state).

```sh
python3 -B macOS/Tests/timer_probe.py
# Separate hardware hypothesis, currently 5/6 on the native worker
python3 -B macOS/Tests/native_assertions.py timer-cop0hazard
```

The [mixed replay](../docs/n64/native-progress.md#arm64-execution-in-the-worker) exercises TLB remapping, partial transfers, HI/LO arithmetic, all four rounding modes, a separate nonzero Compare match and fault delivery. It checks exception codes, addresses and destination preservation. Each controller poll updates an FPR and reads the mapped page across the save boundary. The long COP1 job has an independent 30-minute timeout.

Read the `lowered` counters to check which paths ran. `mapped_data` is a subset of loads and stores. `mapped_blocks` counts multiword blocks fetched through the TLB. `fp` counts calls to emitted floating-point code. The worker also reports `chains.steps` for continuations, `chains.depth` for the longest chain including its first unit and `chains.hits` for verified integer successor hits. The `bus` counters include guest boot. `before_completion` counts beats delivered to observers before the last deadline. Compare the extra work in the [queued DMA guest](../docs/n64/native-bus.md) with the common synthetic prefix to isolate its transfers. These counts measure execution coverage. Use a separate timed run to evaluate performance.

The `schedule` counters describe the [native memory and RSP model](../docs/n64/native-bus.md). `restarts` counts partial data refills. `line_stalls` counts later requests that find the index locked with a future beat pending. `posted` counts queued CPU stores and `contended` counts CPU requests deferred by SP, the five other clients, dirty row replacement or refresh, including retries. RSP issue clocks equal `slots - idle`. Add `dual` to obtain the total instructions issued. `overlap` counts issue clocks during DMA. The scheduler guest must show paired instructions, overlap and 32 additional SP beats.

Read `grants.served` and `grants.waits` for video, audio, serial, cartridge and raster traffic. Each wait is a deferred CPU request. The rest of `contended` includes SP and bank stalls. Read `grants.banks` for refresh count, dirty replacements and stalled grant attempts. The last count includes CPU and peripheral retries, so it cannot be subtracted from the CPU total. `grants.local` counts RSP issue clocks with scalar DMEM access during active DMA. Require one or more such clocks in the scheduler guest. ROM reads and SI replies publish bytes on grants. Check partial visibility, cancellation and the interrupt independently in the [bus tests](../docs/n64/native-bus.md#when-a-dma-becomes-visible).

The 181 generated cartridges each get three independent pairings at each memory size. The runner checks packed pixels, the unfiltered RGBA8 expansion and guest events for every field. The [display cases](Tests/raster_extensions.py) and [two alternating-origin scenes](Tests/raster_pipeline.py) add post-VI capture for all 90 fields. Compare each field index, dimensions, active area and borders at 640 × 240 for NTSC or 640 × 288 for PAL. A fresh ares boot supplies the output for each trial. Treat a missing, empty, duplicated or truncated field as a failure.

For a separate [Metal API and shader validation run](Tools/validate_raster.py), use the following commands. With no scene filter the tool checks 175 scenes. It launches fresh ares and worker processes for each case and verifies that both Apple validation layers were active in the worker. A single run checks correctness only. Keep validation off during performance measurements.

```sh
python3 -B macOS/Tools/validate_raster.py --memory 8
python3 -B macOS/Tools/validate_raster.py --memory 4 --scene mixed-front --scene mixed-behind
python3 -B macOS/Tools/validate_raster.py --memory 8 --phase-sweep
python3 -B macOS/Tools/validate_raster.py --divider
python3 -B macOS/Tools/validate_raster.py --transfers --memory 8
python3 -B macOS/Tools/validate_raster.py --lines --memory 4
python3 -B macOS/Tools/validate_raster.py --preview --scene field-scale
```

The thirteen transfer checks cover clipped 512 × 240 and 640 × 480 offscreen targets, texture feedback, an intensity upload, a register-only target switch and three fractional row steps. They also exercise six fractional mip origins, two loader choices for an indexed subregion with a palette offset, independent loader and render tiles, first-cycle alpha comparison and repeated partial clears across a batch split. Each case compares packed memory, expanded pixels and events for 90 fields.

The divider probe compiles the same shader function and checks all 30,720 reachable inputs per RGB lane against the pinned ares revision. The line sweep checks each row of 22 display scenes, including the seven [packed-color cases](Tests/raster_targets.py). The alternating mid-field case uses two fresh ares fields as source controls. Its transition row is an internal timing assertion. The preview requires a graphical session and at least one confirmed Metal presentation. It opens a temporary window with the generated cartridge only.

The offset sweep checks the horizontal interpolation threshold. It changes the odd-field offset while keeping the draw, write timing and even fields fixed. Both sub-threshold offsets must produce the same output. Each larger offset must change every odd field.

The two JIT denial checks use a separate temporary signature. Normal worker jobs require translated execution. The [sandbox check](Tests/native_sandbox.py) runs the complete machine with a fixed signed test resource in an XPC service and a scalar child under the inherited app sandbox. It compares the events and both image streams with a fresh ares reference. Only the service holds JIT rights. The launcher also recovers from a missing player executable. Never add JIT entitlements to the shipping inherited child.

The default is one boot at a time. On the M6, `python3 -B macOS/Tests/native_checks.py --jobs 3` runs three independent cold boots of each native scene concurrently. The runner preserves trial order in the report and isolates game data, home directories and output files. Treat worker durations as diagnostic data only. Run performance checks separately.

The [raster guests](Tests/raster_guests.py) exercise each new mode separately, then combine perspective-correct filtering, shade modulation and a depth plane in one draw. The reuse case must issue two FullSync commands. Its CPU overwrites the source texels after the first interrupt. Delayed draws beyond fills must refuse a checkpoint without creating a slot. Mixed, queued DMA, scheduled RSP and clipped saves must restore successfully.

Run `python3 -B macOS/Tools/probe_loading.py` to isolate [guest loading costs](../docs/n64/native-bus.md#isolating-loading-costs). This generated cartridge measures Count around cached loops and four PI transfers. The tool runs three fresh pairs at each RAM size. It exits with status 1 for unequal timings, which remain under investigation. It never reads private games or uses a saved baseline.

The machine suite also runs [DP counter guests](Tests/native_dp.py) with image reads enabled and disabled. For an optional [component timing comparison](../docs/n64/native-bus.md#distinguish-command-activity-from-pixel-throughput), supply the unchanged [sample data](https://github.com/Thar0/RDP-Timing-Tests/blob/a81ced93b28d51b920b5f9470d0bcc5f03726ae4/sample_results.txt) from that revision. The tool checks the input digest and prints the pipe error for the full set of 100 cases. Keep the file outside the source tree.

```sh
python3 -B macOS/Tests/native_dp.py --sample /path/to/sample_results.txt
```

For a separate [PI component sweep](../docs/n64/pi-dma.md), point `CARTELLO_PI_CAPTURE` at the pinned checkout’s `data` directory. Run the command below with that variable exported. It checks a digest over all 64 files before replaying them through the native DMA scheduler at 4 and 8 MiB. The console captures measure the PI component only. They never enter the game comparison suite.

```sh
python3 -B macOS/Tests/native_pi.py
```

The worker is a development executable with an ad hoc JIT signature and a private copy of the test ROM. It has no library or save-folder access through the test harness. Its supported display lists are deliberately narrow. See [native progress](../docs/n64/native-progress.md#integrated-worker) for coverage and limits.

## 4. Evaluate one candidate

Use [compare_runs.py](Tests/compare_runs.py) for absolute measurements of this checkout only. The initial graphics check runs separately from timing. The runner writes a manifest, raw observations and summary below `target/lab/results/measure-*`. Keep power, display and thermal conditions stable and record their values alongside any result. Repetitions describe variability of the current build. They cannot support a speedup claim on their own. A before and after claim needs alternating runs of both builds, described below. Cartello 1.0 is the baseline for speed and saves, never for correct behavior. See the [hardware matrix](../docs/n64/apple-silicon-core-plan.md#candidate-only-performance-targets) for qualification.

### Compare with Cartello 1.0

```bash
python3 -B macOS/Tools/setup.py reference
python3 -B macOS/Tests/compare_builds.py --fast
```

The first command builds the profile player from the `v1.0.0` tag in `target/reference`. It is needed once. The [comparison](Tests/compare_builds.py) alternates that build and this checkout on four generated programs: an idle loop, CPU work, framebuffer reads and audio polling. Uncapped runs compare fields per second. Without `--fast`, both builds run at display speed and the comparison uses host CPU time per field. Results go to `target/lab/results/pair-*`.

A verdict needs at least five pairs that all agree, a median change of 3% and no overlap between the two sides. Anything else reads as no clear difference, which is not proof of equal speed. The `check` list names other figures that rose, including a CPU cost that throughput hides. `noisy` means that the pairs agreed but the sides overlapped. The idle program at display speed is the noisiest, because the CPU changes clock speed under light load. These programs do not predict the speed of a game.

[Save exchange](Tests/save_exchange.py) loads states from 1.0 in the candidate and states from the candidate in 1.0, at 4 and 8 MiB, while the guest runs from mapped memory. Add `--released /Applications/Cartello.app` to use the signed 1.0 app. The test works on a temporary copy.

### VR4300 interpreter and player tests

Run `./macOS/build.sh benchmark-cpu` to execute the [fixed programs](../src/device/cpu/bench.rs) on one test thread. Each `VR4300` row gives the case, instructions, guest clocks, final-state hash and elapsed nanoseconds. Each `REMAP` row gives the page size in bytes, rewrite count, serialized CP0 byte count, hash and elapsed nanoseconds. The timer excludes setup and hashing. The tests exclude the renderer. Compare equal inputs, clocks and hashes before comparing elapsed time.

For a player measurement, build the current profile. The [CPU fixture](Tests/smoke.py) runs a cached MIPS program that converts and multiplies values, writes back dirty pixels and flips VI buffers. The check requires changing nonblack images at both stages. The default `--workload fill16` remains a separate rendering and idle-loop control. Run each workload both uncapped and paced. Keep diagnostic traces out of these runs.

```sh
./macOS/build.sh profile
python3 -B macOS/Tests/compare_runs.py --workload cpu --fast --repeat 5 --fields 600
python3 -B macOS/Tests/compare_runs.py --workload cpu --repeat 5 --fields 600
```

See the [CPU measurements and limits](../docs/n64/vr4300-measurements.md) for how to interpret guest clocks, host CPU time, field rate and changing game images.

### Vector arithmetic, assembly and coverage

```sh
./macOS/build.sh benchmark
cargo test --locked --manifest-path macOS/Benchmarks/Cargo.toml --test lanes
cargo bench --locked --manifest-path macOS/Benchmarks/Cargo.toml --bench vector
python3 -B macOS/Tools/setup.py rust-tools
bash macOS/Tools/rust_checks.sh assembly
bash macOS/Tools/rust_checks.sh coverage
```

For [local CodSpeed wall-time results](https://codspeed.io/docs/ai/coding-agents), the macOS runner uses Homebrew Bash for Samply profiling. The script checks for `/opt/homebrew/bin/bash` first. Install the optional project tools and run the isolated workload with

```sh
python3 -B macOS/Tools/setup.py codspeed
bash macOS/Tools/rust_checks.sh codspeed
```

The project pins cargo-codspeed 6.2.0 and the arm64 runner 5.8.3. It always passes `--skip-upload`. The wrapper checks that a new result contains the expected benchmark and valid timing rounds. Inspect the local JSON and Samply profile in the private directory printed under `target/lab`. Keep the entire directory local, including environment metadata. The benchmark name describes one batch of 256 vector operations. Criterion may compare a run with a previous local invocation even when the binary or conditions changed. Treat those historical deltas as diagnostic only.

The [developer crate](Benchmarks/Cargo.toml) imports the actual private NEON helpers. It compares saturation, accumulator slices, unsigned products and shuffles against independent scalar results. Retain minimized Proptest cases. The CodSpeed-compatible Criterion benchmark checks a dependent batch of 256 VMUDH kernels before timing. It excludes emulator dispatch. The developer crate has a separate lockfile and contributes no player dependencies.

The assembly check prints the linked VMUDH function, compiler output and an LLVM MCA estimate for the shipping apple-m1 target. Verify estimates on hardware. The coverage command instruments Rust library unit tests with a private matching toolchain and an independent Cargo directory. It excludes graphical integration runs, Swift and C++. For build timings use `cargo build --timings --locked --lib --release` with the [native build environment](README.md#build). Keep profile-guided optimization disabled until representative CPU evidence and separate held-out workloads justify a trial.

## Local assistant tools

```sh
python3 -B macOS/Tools/setup.py agents
target/lab/instruments/.venv/bin/python -B macOS/Tools/check_mcp.py
```

Claude Code needs no tool server. It reads results with `python3 -B macOS/Tools/agents.py list_runs`, `compare_runs ID`, `first_divergence ID` and `summarize_hitches ID`. For Codex, open a new trusted session rooted at Cartello after setup. The [project configuration](../.codex/config.toml) defines the following tools. Run the check with a completed synthetic ares or measurement ID and a Time Profiler ID as two extra arguments to exercise analysis as well as discovery. No hosted credentials are needed for this check.

| Service | Scope |
| --- | --- |
| Cartello results | Four read-only tools list synthetic IDs, detect the first differing stage, summarize hitches and recheck candidate measurements. Private game reports are excluded. |
| Cartello Instruments | The pinned [Apple Instruments MCP](https://github.com/dogo/apple-instruments-mcp/tree/7396354ddce802fe9ffe39e745fca02fc8a6f1e3) analyzes existing time and allocation traces. The wrapper accepts local run IDs only. Capture stays in the reviewed runner. |
| Serena | Read-only symbol navigation for Rust and C++ with rust-analyzer and clangd. The first startup can download the pinned language server. Generated results and cartridge folders are ignored. Use the existing Swift tools for SwiftUI. |
| Bencher | Hosted history is disabled by default. Only project, benchmark, testbed and performance queries are configured. No submission tools or account tokens are included. |
| CodSpeed | The local adapter runs without uploading results. The connected plugin can query already available hosted results. No CI upload is configured. |

Use the existing Apple graphics skills for targeted captures, Axiom for SwiftUI and concurrency, Sosumi and Context7 for documentation, and the [local release tool](Release.md#local-checks) for build, audit and graphics checks. Keep private game data, saves, account material, traces, symbols and raw logs out of reports and CI.

The project skills are [checks](../.agents/skills/cartello-check/SKILL.md), [performance](../.agents/skills/cartello-perf/SKILL.md), [accuracy](../.agents/skills/cartello-accuracy/SKILL.md), [release](../.agents/skills/cartello-release/SKILL.md) and [native lab](../.agents/skills/cartello-lab/SKILL.md). Claude Code reads the same files through links in `.claude/skills`. Its [settings](../.claude/settings.json) also run a [guard](../.claude/hooks/guard.py) that refuses to stage private paths or open reserved cases, and asks before a command uses `roms/`. The guard catches mistakes. It is not a security boundary, so still review the staged paths.
