# Cartello development and measurement guide

Run these commands from the checkout root on an Apple silicon Mac with a graphical session. Start with the [native build prerequisites](README.md#build). Use Python 3.14+ for the test runners. The optional developer tools use uv, CMake, Ninja, LLVM 23 and Xcode 27. The build script remains the entry point for the signed app. Only the internal and profile variants include MoltenVK.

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
```

The pinned [nemu64-test](https://github.com/thelemmy/nemu64-test/tree/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b) base suite runs in a public KosmicKrisp helper against disposable storage. The ISViewer adapter requires a marked test root and explicit opt-in. It writes at most 8 MiB of guest text outside the control stream. No diagnostic fields enter the saved device.

The [reviewed baseline](Tests/nemu-base.json) has **4,689 passes and zero failures**. Two runs agreed on the guest image, test names, counts and empty set of failure IDs. Keep the image and names digests fixed when comparing results. Treat any new failure as a regression. Preserve the toolchain and path remapping when reproducing the image.

The [timing baseline](Tests/nemu-timing.json) has **1,616 passes** and the [cycle baseline](Tests/nemu-cycle.json) has **9 passes**. Both have zero failures. These suites measure guest behavior. They provide limited coverage of the CPU pipeline and memory system. The [PI regression](../docs/n64/pi-dma.md) includes an optional hardware capture sweep.

The [COP0 check](Tests/nemu-base-cop0hazard.json) enables `cop0hazard` alongside the upstream default base tests. It checks both sections in a single boot, with **4,689 base passes and 5 hazard passes**. Base includes Compare writes that acknowledge the timer between the Count wrap and software interrupt tests. Run `python3 -B macOS/Tools/setup.py cop0hazard` once to build all three configurations. The [isolated diagnostic](Tests/nemu-isolated-cop0hazard.json) exports tracked files to a temporary directory and applies the [Count cleanup](../docs/n64/nemu-count-hazards.patch) there. It acknowledges only a timer newly raised by the Count test. The original five hazards must run in order and all five must pass. The guest and patch have separate fingerprints.

For the original diagnostic, use `python3 -B macOS/Tests/accuracy.py cop0hazard --standalone`. With base disabled, the [pending timer](../docs/n64/cpu-memory.md#cp0-hazards-and-timer-state) remains visible and the command still exits with two failures. Keep the images, reports and fingerprints separate. A standalone report cannot serve as a baseline for the combined guest.

Add `--output target/lab/before.json` on a reference run to retain the failure IDs. Use an unused filename. On the candidate run, use `--baseline target/lab/before.json --output target/lab/after.json`. A full baseline allows improvements and rejects added failures. The compact tracked fingerprint requires review for *any* change. An unbaselined run returns failure if the guest reports failures. Empty, incomplete, timed-out or mismatched runs cannot pass. Compare each group against its own input and test manifest. See the [RSP timing notes](../docs/n64/rcp.md) for counter interpretation.

The base suite exposed stores to the read-only PIF boot ROM, partial and doubleword MI repeat writes and cached kernel physical addressing. The fixes preserve the serialized register and memory layout. See [save transfer and driver tests](README.md#graphical-checks) for the separate release checks.

### Checkpoint comparisons

After loading a state, the player draws a 500 ms notice using a wall-clock timer. Fast-forward can move the notice across different fields. For checkpoint-based exact image comparisons, run both sides at normal speed with the same settings, allow at least 90 fields after startup and compare aligned VI and final samples. Investigate discrepancies at each stage. Keep the original failed result. Use a separate replay without readback for timing.

### Comparing a replay with console video

Use [hardware_reference.py](Tests/hardware_reference.py) on private, aligned captures. It requires a freshly built profile app, a big-endian cartridge and one little-endian 32-bit Cartello controller word per field. It cold boots with empty saves at 1× on KosmicKrisp. It measures VI output before presentation. All data stays local.

```sh
python3 -B macOS/Tests/hardware_reference.py "$GAME" "$PAD" --fields 12000
python3 -B macOS/Tests/hardware_reference.py "$GAME" "$PAD" --fields 12000 --reference "$MANIFEST"
```

For the Ocarina of Time US revision 2 opening regression, replay the local opening inputs from a fresh boot with `--fields 12000 --triangles-after 3900`. This rejects the former failure where VI fields continued while triangle submission stopped. Use this check only for recordings known to have 3D activity beyond the selected field. Triangle counts alone cannot establish correct rendering.

The first command checks collection and reports `unverified`. The second requires a local JSON manifest. Use real hardware and match the boot state and input sequence. Record the machine revision, video chain, crop, field order and how you aligned console fields to the emulator. Use SHA-256 of each complete file, the numeric country byte at cartridge offset 62 and revision byte at offset 63. Example structure with placeholder values follows.

```json
{
  "source": "n64-console",
  "console": "board and memory configuration",
  "capture_chain": "output, digitizer, range, crop and field order",
  "alignment": "boot landmark and measured field offset",
  "rom_sha256": "<cartridge digest>",
  "pad_sha256": "<input digest>",
  "country": 69,
  "revision": 2,
  "frames": [
    {"field": 360, "file": "field-360.ppm", "sha256": "<frame digest>"}
  ]
}
```

Store each image beside the manifest as an 8-bit binary P6 PPM with no comments and one newline after 255. Crop to the same VI extent, including any game-drawn borders. Choose zero-based fields divisible by 30 with active video. The profile-only `REGIONS` message carries an 8 × 6 grid of RGB means when explicitly requested in a marked test session. The runner reports mean and maximum absolute channel differences across those cells on a 0–255 scale. Missing samples fail the comparison. Provenance and alignment are supplied by the operator. The metric can miss fine texture errors and can change with analog noise, color conversion or a one-field offset. Keep it separate from timing runs and from exact driver hash comparisons.

### Rechecking pacing and memory

Use the same checkpoint and input offset for both builds. Check triangle and rectangle counts before interpreting performance changes, especially after cartridge timing edits. Collect uncapped throughput separately from real-time intervals with VSync. Report fields per second, CPU milliseconds per field, the 99th percentile interval and gaps over 25 ms. A 50 Hz game on a 60 Hz panel can still alternate presentation intervals.

For CPU comparisons use the same field range and compare process CPU time per field, including helper threads. The VR4300 instruction cache holds predecoded register dependencies alongside each handler. Both are rebuilt from guest words on restore. Changes to instruction issue need the CPU register tests, timing and cycle suites, and the cross-version save fixture.

For audio, use a separate real-time pass with an active output device. Muting the player leaves SDL running. `AUDIO_EMPTY` counts submissions that found no playable output, including the first submission to an empty stream and any starts after loading. It covers warmup as well as the measurement window. A single observation on a fresh stream can be normal. The counter cannot tell how long a gap lasted or prove it was audible. Compare identical startup and load sequences and investigate repeated observations in a separate trace.

Marked test runs also return an optional `audio_queue` object from [graphics.py](Tests/graphics.py). The `CARTELLO_V1 AUDIO_QUEUE` fields in order are submissions, initial empty observations, subsequent empty observations, backlog resets, total queued microseconds and peak queued microseconds. Only the first submission after an open or stream reset counts as initial. The two empty counts sum to `AUDIO_EMPTY`. Divide `total_us` by submissions and 1,000 to estimate average queued **source** milliseconds before each submission. Skip the calculation when submissions are zero. SDL resampling and the output device add their own buffering, so this does not measure end-to-end latency. Do not compare accelerated audio with real-time playback.

Use `python3 -B macOS/Tests/gameplay.py --variants kk --audio-trace --fields 600 --output target/lab/audio.jsonl` for a diagnostic run with a new output filename. Add `--game` and a private cartridge path for a game session. Each `audio_events` entry gives the field, time since the prior submission, intervening fields without submissions, device period and padding. Timings are in microseconds. An interval between submissions does not measure the duration of silence. The runner checks the original counts and retains every empty observation, including starts.

For the raw per-submission data, add `CARTELLO_TEST_AUDIO_TRACE=1` to the `extra` arguments of a marked [player run](Tests/graphics.py). Read `audio-queue.csv` inside that temporary root before cleanup. It records field number, elapsed microseconds, guest rate, incoming and queued stereo frames, playable output bytes, inserted silence frames and the host pull period. It records no audio samples. The audio field counter begins at one. Match field 22 to zero-based video field 21. In a separate profiling pass, use `CARTELLO_PROFILE_TRACE=1` with zero warmup to check early renderer calls. Leave both traces off for timed comparisons.

A 1,024-frame output buffer at 44.1 kHz pulls about 23.2 ms of audio in one callback. The recovery reserve covers one host pull plus 1.25 guest fields, bounded to two through three fields. Cartello checks the output format on open and seek. Only a stream with no playable output gets its shortfall padded. Smaller buffers and fast-forward retain the two-field minimum. This can increase start or recovery delay by at most one field.

[Pipeline preparation](../parallel-rdp/apple_pipelines.hpp) uses ParaLLEl-RDP's existing worker on KosmicKrisp to build common compute pipelines before the first draw. It covers native and selected scale, including the 16-bit color path. The worker submits no rendering. Check the constants against the pinned renderer after upgrades. Use a fresh app cache and a reused one to distinguish first-use compilation from persistent stalls. System driver caches can remain warm across both runs.

Offline playback collects the consumed part of each AI transfer at the field boundary. AI register reads, transfer completion and field boundaries share one cursor. After opening or loading, the first batch waits one additional field for real samples. Fast-forward batches three fields to replenish the stream when a stale backlog is discarded. Its queue counts are separate from real-time playback. Netplay retains immediate submission and suppresses replayed audio.

For retained memory, repeat the same input block and reload the same state inside one process. Check each load acknowledgement and compare the last six footprint samples of each block with the first block and the tracked Vulkan heap. A fresh process on every repeat cannot show retained allocations. The direct RDRAM tracker now uses one four-byte write stamp per 32-byte sector and keeps eight-byte read resolution. The savings are 1.5 MiB for 4 MiB RDRAM or 3 MiB for 8 MiB. The fallback path keeps its page retirement logic.

[Save memory](Tests/save_memory.py) runs 24 disk loads and 24 paused saves on the synthetic game. Run `./macOS/build.sh profile` and then `python3 -B macOS/Tests/save_memory.py`. Use `--app` to compare an older profile build. It reports median process footprint and tracked Vulkan memory in the first and last six samples after startup. Treat these as measurements, since allocator behavior and system pressure vary.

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
python3 -B macOS/Tools/setup.py conformance
python3 -B macOS/Tests/accuracy.py conformance
./macOS/build.sh internal test
./macOS/build.sh internal
python3 -B macOS/Tests/smoke.py
python3 -B macOS/Tests/smoke.py --app target/internal/Cartello.app --internal
python3 -B macOS/Tests/qualification.py
python3 -B macOS/Dependencies/shaders.py --validate
python3 -B macOS/Tests/qualification.py --only validation
python3 -B macOS/Tests/qualification.py --only metal
```

The conformance runner builds [upstream ParaLLEl-RDP](https://github.com/Themaister/parallel-rdp/tree/1cecd042b2619bc505c12bfdc713808386f2b54d) separately with its Angrylion reference. It selects the public bundle's Vulkan loader and KosmicKrisp manifest. The runner checks the driver, suite name and explicit success. Twelve raster and VI suites each require three iterations. The texture tile loader runs its own fixed TMEM matrix with one final verdict. The reference checks include fills, textures, depth, coverage, scaling and divot filtering. These results describe the pinned external implementation on the packaged driver. Cartello's own vendored integration is exercised by the smoke and qualification commands.

The Vulkan validation lane covers fill and interlaced SSAA save/restore. The Metal lane requires an explicit API validation activation message. **Keep global Metal shader validation off on this configuration.** With both validators enabled, the internal helper crashed on macOS 27.3 during MetalTools heap tracking in MTL4GPUDebugCommandBuffer preCommit. The cause is unresolved. An API-only pass gives no assurance about shader memory accesses.

Granite diagnostics require the profile helper, a test directory, KosmicKrisp and a validated level. The runner requests 60 warmup fields, checks timestamp support on both queue families and rejects missing or invalid intervals. Results include microseconds per call and per frame context. On one M6 fill run, control measured 395 VI/s and the two timer levels measured 262 and 248 VI/s. Keep diagnostic, readback and timing runs separate.

## 4. Evaluate one change

The included profile-only trial omits mutable sRGB views on three VI image paths where Cartello samples the UNORM view. The change is applied to staged C++ sources. Pinned upstream files remain unchanged. The public and internal builds retain the original policy.

```sh
./macOS/build.sh profile
CARTELLO_TRIAL_UNORM=1 ./macOS/build.sh profile
python3 -B macOS/Tests/compare_runs.py --reference target/profile/Cartello.app \
  --candidate target/lab/unorm/Cartello.app --fast --fields 600 --pairs 5
```

Use the same profile bundle on both sides and one short pair to check harness noise. Use a separate invocation without `--fast` for pacing. Keep power mode, display, thermal state and competing workloads steady. The runner records host conditions at the start and compares them at the end. The display value is the main screen's maximum refresh rate. The application cache is fresh each launch. OS caches are uncontrolled.

The [paired runner](Tests/compare_runs.py) verifies build identity and runtime metadata, checks VI and final hashes before timing, then alternates AB and BA with readback disabled. It writes a manifest, check result, JSONL rows, summary and local Bencher metrics below `target/lab/results`. A missing summary means the comparison did not complete. Keep each run directory intact.

The screening rule needs at least five uncapped pairs. All paired VI/s gains must reach the predeclared minimum (default 3%) and pass tail, memory, audio and stall checks. This rule does not provide a confidence interval. In the first five-pair M6 trial, both image stages matched, paired changes ranged from −4.9% to +7.5%, and their median was −4.1%. **Inconclusive.** Leave the optimization off. This synthetic workload cannot establish gameplay performance.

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

The project pins cargo-codspeed 6.2.0 and the arm64 runner 5.8.3. It always passes `--skip-upload`. The wrapper checks that a new result contains the expected benchmark and valid timing rounds. Inspect the local JSON and Samply profile in the private directory printed under `target/lab`. Keep the entire directory local, including environment metadata. The benchmark name describes one batch of 256 vector operations. Criterion may compare a run with a previous local invocation even when the binary or conditions changed. Use matched builds for any speedup claim.

The [developer crate](Benchmarks/Cargo.toml) imports the actual private NEON helpers. It compares saturation, accumulator slices, unsigned products and shuffles against independent scalar results. Retain minimized Proptest cases. The CodSpeed-compatible Criterion benchmark checks a dependent batch of 256 VMUDH kernels before timing. It excludes emulator dispatch. The developer crate has a separate lockfile and contributes no player dependencies.

The assembly check prints the linked VMUDH function, compiler output and an LLVM MCA estimate for the shipping apple-m1 target. Verify estimates on hardware. The coverage command instruments Rust library unit tests with a private matching toolchain and an independent Cargo directory. It excludes graphical integration runs, Swift and C++. For build timings use `cargo build --timings --locked --lib --release` with the [native build environment](README.md#build). Keep profile-guided optimization disabled until representative CPU evidence and separate held-out workloads justify a trial.

## Local assistant tools

```sh
python3 -B macOS/Tools/setup.py agents
target/lab/instruments/.venv/bin/python -B macOS/Tools/check_mcp.py
```

Use a new trusted Codex session rooted at Cartello after setup. The [project configuration](../.codex/config.toml) defines the following tools. Run the check with a completed pair ID and a Time Profiler ID as two extra arguments to exercise analysis as well as discovery. No hosted credentials are needed for this check.

| Service | Scope |
| --- | --- |
| Cartello results | Four read-only tools list synthetic IDs, detect the first differing stage, summarize hitches and recheck paired rows. DuckDB runs in memory with external access disabled. |
| Cartello Instruments | The pinned [Apple Instruments MCP](https://github.com/dogo/apple-instruments-mcp/tree/7396354ddce802fe9ffe39e745fca02fc8a6f1e3) analyzes existing time and allocation traces. The wrapper accepts local run IDs only. Capture stays in the reviewed runner. |
| Serena | Read-only symbol navigation for Rust and C++ with rust-analyzer and clangd. The first startup can download the pinned language server. Generated results and cartridge folders are ignored. Use the existing Swift tools for SwiftUI. |
| Bencher | Hosted history is disabled by default. Only project, benchmark, testbed and performance queries are configured. No submission tools or account tokens are included. |
| CodSpeed | The local adapter runs without uploading results. The connected plugin can query already available hosted results. No CI upload is configured. |

Use the existing Apple graphics skills for targeted captures, Axiom for SwiftUI and concurrency, Sosumi and Context7 for documentation, and the [local release tool](Release.md#local-checks) for build, audit and graphics checks. Keep private game data, saves, account material, traces, symbols and raw logs out of reports and CI.

The four project skills are [accuracy](../.agents/skills/cartello-accuracy/SKILL.md), [profiling](../.agents/skills/cartello-profile/SKILL.md), [comparison](../.agents/skills/cartello-compare/SKILL.md) and [compatibility](../.agents/skills/cartello-compatibility/SKILL.md). The manual native workflow runs negative parser fixtures and scalar vector checks before the existing Mac build and graphics checks.
