# Nintendo 64 research for Cartello

Use this guide to turn a hardware question into a test that can distinguish two explanations. It connects console observations, guest software, Cartello code and possible regression cases. The [source catalog](sources.csv) lists 240 distinct external links. Filter it by subject, project, evidence type and revision.

**[Cartridge DMA](pi-dma.md) now matches all 24,512 captured records** for the checked RAM and register values. The chapter shows how the original two-byte agreement concealed an error on the next transfer. It includes both the original source model and a compiled regression test.

**[All 4,689 base cases pass](cpu-memory.md)** on the pinned guest, up from 2,802 in the original review. The last 153 fixes cover translation, memory access, nested branches and [peripheral writes](io.md). The [timing and pipeline checks](cpu-memory.md#timing-work) now pass 1,616/1,616 and 9/9 respectively. The [CP0 hazard checks](cpu-memory.md#cp0-hazards-and-timer-state) pass 5/5 with the upstream default base suite. The native worker also passes the unmodified standalone 5/5 and agrees with ares on twelve timer observations. The public player scores 3/5 there. A separate test that requires IP7 on zero rollover scores 5/6 on the native worker and 6/6 on the public player.

**[Apple silicon and Metal 4.1 roadmap](apple-silicon-core-plan.md)** · [Current phase gates](native-progress.md#what-has-evidence) · [Five accuracy investigations](native-progress.md#accuracy-checkpoint)

Development paused during validation. The native worker passed the integrated synthetic suite on M6. The separate 8 MiB shader sweep and gameplay qualification remain incomplete. The public app continues to use KosmicKrisp.

[Trace an accuracy difference](accuracy-evidence.md) from CPU and DMA through task suspension, audio playback and video output. The [worked bus example](native-bus.md) and [DP counter study](native-bus.md#distinguish-command-activity-from-pixel-throughput) separate measured behavior from model assumptions.

## Find an investigation

| Symptom or task | Read first | Evidence to seek |
| --- | --- | --- |
| Wrong branch, physics divergence, exception loop | [CPU, FPU, TLB and caches](cpu-memory.md) | Raw operands, CP0/FCSR changes, fault address and first incorrect instruction |
| Streaming corruption or unexpected DMA completion | [PI case study](pi-dma.md) | Destination guards, post-transfer registers, follow-up transfer |
| Geometry defects, texture seams, wrong colors, missed fields | [RSP, RDP and VI](rcp.md) | Task state, command stream, memory, scanout and host image in order |
| Audio crackle, input loss, Pak or save issue | [Register map and interfaces](io.md) | Addresses, transfer boundaries, interrupts, replies and persistent bytes |
| A game stalls while waiting for work | [Guest scheduling and SDK calls](software.md) | Event delivery, yields, queue processing and buffer ownership |
| Need a reproducible workload without a commercial game | [Homebrew and tools](software.md) | Original small test, build manifest, fixed inputs and expected observations |

The 24 December 2026 review used [Cartello 3bc4a19](https://github.com/PowerBeef/Cartello/tree/3bc4a194c01ea983519c7f0ab5ae23fc9b5d72eb). Local links track the checkout. Recheck the code when using these observations after a change. See [the measurement guide](../../macOS/Development.md) for the current runners, test isolation and build variants.

## What each starting point contributed

| Source | Scope of this review | Best use |
| --- | --- | --- |
| [n64.dev](https://n64.dev/) and its [source list](https://github.com/command-tab/awesome-n64-development/blob/a9630100fbbc52a6b29e1f1ee3e1e2b14b0da19a/README.md) | Inventory of 338 distinct external lead links in list entries, 258 on GitHub. Followed selected technical links to manuals, test sources and measurements. | Discovery. A directory listing does not verify the linked project. |
| [n64-tools](https://github.com/n64-tools) | All 13 public repositories classified. Five archived. | Trace the 240p suite upstream, inspect metadata conventions and find older hardware tools. |
| [Pyrite64](https://github.com/HailToDodongo/pyrite64) | Editor build and CLI notes, three guest overlays, three renderer paths and dependencies. | Create original, layered graphics workloads after individual operations have been isolated. |
| [n64decomp](https://github.com/n64decomp) | All 13 public repositories classified. Followed library and game scheduling code, mirrors and archived Zelda projects to their successors. | Find guest assumptions about preemption, caching, DMA, audio and display. Derive tests from the observations. |

For n64.dev the inventory counted the first external HTTP(S) link directly inside each list item. The categories were community 5, documentation 17, videos 9, toolchains 9, assemblers 5, emulators 25, hardware 14, tools and libraries 75, reverse engineering 97 and programming 82. These are directory counts. Only the selected sources discussed here were investigated further. The catalog groups repeated URLs. Its Revision column records pinned commits and inspected N64brew revision IDs where available. Blank revisions identify live references. The Guide pages column lists every chapter that cites that URL. Recheck mutable links and fork relationships when refreshing it.

## Recommended additions in order

1. **Use existing hardware evidence first.** [PI captures](https://github.com/rasky/n64_pi_dma_test/blob/fea460b063f6f3069c67ff8c6c200455f2224db0/README.md) provide expected bytes and register values. [nemu64-test](https://github.com/thelemmy/nemu64-test) already runs in Cartello. Keep its [pinned baseline](../../macOS/Tests/nemu-base.json) separate from the [older directory entry](https://github.com/lemmy-64/n64-systemtest). The register tests now run against the core. The next targeted hardware check is [Count wrap and pending interrupts](cpu-memory.md#cp0-hazards-and-timer-state).
2. **Add guest-side diagnostics when needed.** [RDK](https://github.com/n64brew/realitydevkit/blob/db6698d2dcf744353053bdfde152761b6e0e3275/README.md), [rdpvalidate](https://github.com/n64brew/realitydevkit/blob/db6698d2dcf744353053bdfde152761b6e0e3275/tools/rdpvalidate/rdpvalidate.c), [rsp-ruination](https://github.com/Dillonb/rsp-ruination/blob/511b8385f922591b976122beeb95a210590d707e/README.md) and [systembench](https://github.com/rasky/n64-systembench/blob/845635c68c759c92595edaf5369e76332ebb321d/src/main.c) cover command validity, vector operations and timing questions. Keep these tools separate from the shipped Mac app.
3. **Build a small graphics progression.** Start with one [tiny3d quad](https://github.com/HailToDodongo/tiny3d/blob/f81bd5b04628331bd80ac9dbdca089c9e0055149/examples/00_quad/main.c), then an offscreen target and finally the same effect under Pyrite64. Confirm VI and final output before comparing performance. Keep KosmicKrisp public and MoltenVK internal.
4. **Collect missing evidence on hardware.** Prioritize a case where sources disagree, such as a guest task interrupted near completion. Record console and accessory model, region, RAM size, clock source, exact workload and capture method. Start with ordinary, bounded workloads. Retain raw captures privately and publish only the minimal permitted facts.

## Programmer manual reading paths

The [Nintendo 64 Programming Manual](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/pro-man/index.htm) is useful for the intended SDK model. Consult the [VR4300 manual](https://n64brew.dev/wiki/File:VR4300-Users-Manual.pdf) for CPU architecture and [N64brew](https://n64brew.dev/wiki/Main_Page) for community research into unusual hardware behavior.

| Question | Chapters to read together |
| --- | --- |
| Which processor or thread owns the work? | [Hardware architecture](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/pro-man/pro03/index.htm), [runtime architecture](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/pro-man/pro04/index.htm), [OS functionality](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/pro-man/pro07/index.htm) and [audio and graphics scheduling](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/pro-man/pro22/index.htm) |
| What must be visible before a DMA begins? | [I/O](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/pro-man/pro08/index.htm), [memory basics](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/pro-man/pro09/index.htm), [advanced memory management](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/pro-man/pro10/index.htm) and [EPI and extension devices](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/pro-man/pro27/index.htm) |
| Where do graphics instructions change meaning? | [RSP programming](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/pro-man/pro11/index.htm), [graphics microcode](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/pro-man/pro25/index.htm), [RDP programming](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/pro-man/pro12/index.htm) and [texture mapping](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/pro-man/pro13/index.htm) |
| Does an error appear during blending or scanout? | [Antialiasing and blending](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/pro-man/pro15/index.htm) and [video interface](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/pro-man/pro29/index.htm) |
| Who establishes audio and input cadence? | [Audio library](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/pro-man/pro17/index.htm), [scheduling](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/pro-man/pro22/index.htm) and [SI devices](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/pro-man/pro26/index.htm) |
| Is a technique improving guest or host throughput? | [Guest performance tuning](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/pro-man/pro24/index.htm) and [Cartello host measurements](../../macOS/Development.md) |

## Evidence rules

| Source type | What it can support | Important limit |
| --- | --- | --- |
| Measured console behavior | Values observed for a stated workload and setup | Record conditions and provenance. A wiki explanation of the same capture is one evidence family. |
| Hardware or programming manual | Architectural rules or an API contract | The SDK may avoid quirks a direct register test exposes. |
| Homebrew tests and community notes | Executable hypotheses and reported exceptions | Check the expected-value origin and actual loop bounds. Separate timing from functional checks. |
| Reconstructed guest source | Why software waits, polls or compensates | Multiple games can use the same SDK code. Verify the relevant revision. |
| Reference emulator or renderer | A differential comparison | Shared code, generated expectations and emulator screenshots can agree on the same error. |
| Cartello observation | Reproducible behavior of a specified build | Separate reading code, a source model, a compiled test and a measured host profile. |

## Adding a finding

Create a short Markdown page or extend the matching chapter. Link it from this index and add the source to [the catalog](sources.csv). Keep a reproducible negative result when it rules out a plausible explanation.

| Field | Record |
| --- | --- |
| Question | One observable claim and an alternative that predicts a different result. |
| Evidence | Direct link, source lineage, revision, section or case name, hardware conditions and contradictions. |
| Fixture | Original minimal inputs, relevant memory and register values, run order and expected controls. |
| Cartello | Commit, subsystem and function, actual observation, first mismatch and remaining unknowns. |
| Verification | Guest test ID, image stage or candidate measurement, stop condition and compatibility check. |
| Status | Proposed, reproduced in model, reproduced in core, measured on hardware, contradicted or unresolved. Name the observer. |

Link to original sources and summarize in new prose. Check licenses before importing any code, data or artwork. Keep ROMs, save files, traces and credentials local. Preserve the state format and existing save identities. An accuracy correction needs its own regression evidence before it becomes a performance baseline.
