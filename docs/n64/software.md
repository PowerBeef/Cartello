# Guest software and development tools

[Research index](README.md) · [RSP and graphics](rcp.md) · [Interfaces](io.md)

## From an SDK call to a hardware test

A decompilation shows one build's software choices. It may include reconstructed names, version-specific workarounds and assumptions about interrupts. Match the guest version, read the API contract, find the guest's observable dependency, then express that dependency as a small original test. Preserve source links and findings. Leave commercial code, binaries, build outputs and assets outside Cartello.

| Question | SDK and implementation | What to record |
| --- | --- | --- |
| Did graphics yield to audio? | [Request yield](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/n64man/os/osSpTaskYield.htm), [check result](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/n64man/os/osSpTaskYielded.htm), [task load](https://github.com/n64decomp/libreultra/blob/1aca5c13ca041cef86f8dc194b727361dad9c09b/src/io/sptask.c), [request](https://github.com/n64decomp/libreultra/blob/1aca5c13ca041cef86f8dc194b727361dad9c09b/src/io/sptaskyield.c), [result](https://github.com/n64decomp/libreultra/blob/1aca5c13ca041cef86f8dc194b727361dad9c09b/src/io/sptaskyielded.c) | A request can race normal completion. Record request, SP interrupt, yielded state and whether the original task resumed. |
| Did a completed task reach its consumer? | [Event API](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/n64man/os/osSetEventMesg.htm), [event table](https://github.com/n64decomp/libreultra/blob/1aca5c13ca041cef86f8dc194b727361dad9c09b/src/os/seteventmesg.c), [receive](https://github.com/n64decomp/libreultra/blob/1aca5c13ca041cef86f8dc194b727361dad9c09b/src/os/recvmesg.c) | Interrupt, acknowledgment, message queue capacity and receiver wakeup. Keep SP and DP messages distinct. |
| Why did an asset arrive stale? | [PI manager API](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/n64man/os/osPiStartDma.htm), [raw PI](https://github.com/n64decomp/libreultra/blob/1aca5c13ca041cef86f8dc194b727361dad9c09b/src/io/pirawdma.c), [writeback](https://github.com/n64decomp/libreultra/blob/1aca5c13ca041cef86f8dc194b727361dad9c09b/src/os/writebackdcache.s), [invalidation](https://github.com/n64decomp/libreultra/blob/1aca5c13ca041cef86f8dc194b727361dad9c09b/src/os/invaldcache.s) | Owner of each cache line, direction, physical addresses, completion, consumed byte range and first read. |
| Why is the same image shown twice? | [VI request](https://github.com/n64decomp/libreultra/blob/1aca5c13ca041cef86f8dc194b727361dad9c09b/src/io/viswapbuf.c), [VI context update](https://github.com/n64decomp/libreultra/blob/1aca5c13ca041cef86f8dc194b727361dad9c09b/src/io/viswapcontext.c) | Request time, pending and active framebuffer, DP completion and retrace count. A repeated field can be deliberate. |

### A scheduler investigation

Generate a graphics task and a short audio task. Request preemption once just before and once just after normal SP completion. For each, trace the task ID, SP status/interrupt, yield result, audio start/end, graphics resume if needed, DP completion and first VI field showing the new buffer. Verify each completed task is consumed once. A present wait has a different signature from waiting for a guest event. A retail title's pause is an investigation lead until a matching sequence is observed.

## The 13 repositories at n64decomp

The [organization](https://github.com/n64decomp) mixes library code, applications, archived projects and historical build tools. The links below identify the material reviewed. Pinned files are starting points for reading, without requiring a game build.

| Project | Useful location and purpose |
| --- | --- |
| [libreultra](https://github.com/n64decomp/libreultra) | Start with [I/O](https://github.com/n64decomp/libreultra/tree/1aca5c13ca041cef86f8dc194b727361dad9c09b/src/io) and [OS](https://github.com/n64decomp/libreultra/tree/1aca5c13ca041cef86f8dc194b727361dad9c09b/src/os). Match the library version before generalizing an implementation detail. |
| [sm64](https://github.com/n64decomp/sm64) | [Main loop](https://github.com/n64decomp/sm64/blob/9921382a68bb0c865e5e45eb594d9c64db59b1af/src/game/main.c) for graphics yield, audio scheduling and message order. |
| [mk64](https://github.com/n64decomp/mk64) | [Main loop](https://github.com/n64decomp/mk64/blob/58cfcb022e10f83bc3b889d7e97508cae6837098/src/main.c) for SP/DP events, input and buffer exchange. Check frame cadence independently of rendering speed. |
| [pw64](https://github.com/n64decomp/pw64) | [Scheduler](https://github.com/n64decomp/pw64/blob/4104217140bf8d51d9d5075f97e527a69367261f/src/kernel/sched.c) for task selection, loads and yields. |
| [perfect_dark](https://github.com/n64decomp/perfect_dark) | [Original project](https://gitlab.com/ryandwyer/perfect-dark) mirrored on GitHub. Follow [scheduler](https://github.com/n64decomp/perfect_dark/blob/169ed48bdcbfb3b568b028bd5bebb27680073514/src/lib/sched.c), [audio refill](https://github.com/n64decomp/perfect_dark/blob/169ed48bdcbfb3b568b028bd5bebb27680073514/src/lib/audiomgr.c) and [DMA](https://github.com/n64decomp/perfect_dark/blob/169ed48bdcbfb3b568b028bd5bebb27680073514/src/lib/dma.c) together. Test interaction between refill deadlines and streaming. |
| [007](https://github.com/n64decomp/007) | [Original project](https://gitlab.com/kholdfuzion/goldeneye_src) mirrored on GitHub. The [scheduler](https://github.com/n64decomp/007/blob/c4356466796c697dfd298010b9bed261f9ed8c6a/src/sched.c) connects yield decisions to current and pending VI buffers. |
| [banjo-kazooie](https://github.com/n64decomp/banjo-kazooie) | [Original project](https://gitlab.com/banjo.decomp/banjo-kazooie) mirrored on GitHub. Read [audio library](https://github.com/n64decomp/banjo-kazooie/tree/18dc6d2e0bc99d26fb824dee25e1684f07a07798/src/core1/n_audio) and [memory management](https://github.com/n64decomp/banjo-kazooie/blob/18dc6d2e0bc99d26fb824dee25e1684f07a07798/src/core1/memory.c) to identify guest allocations and buffer lifetimes. |
| [oot](https://github.com/n64decomp/oot) | Archived. Use zeldaret's [scheduler](https://github.com/zeldaret/oot/blob/9c488d1fc73b1706eeabaf6cda76798161ca1ede/src/code/sched.c), [IRQ manager](https://github.com/zeldaret/oot/blob/9c488d1fc73b1706eeabaf6cda76798161ca1ede/src/code/irqmgr.c), [graphics](https://github.com/zeldaret/oot/blob/9c488d1fc73b1706eeabaf6cda76798161ca1ede/src/code/graph.c) and [pad manager](https://github.com/zeldaret/oot/blob/9c488d1fc73b1706eeabaf6cda76798161ca1ede/src/code/padmgr.c). |
| [majora](https://github.com/n64decomp/majora) | Archived. Compare zeldaret/mm's [scheduler](https://github.com/zeldaret/mm/blob/c632c7afa7c1501e44cff42e5f45f8ef14d40b69/src/code/sched.c), [boot IRQ manager](https://github.com/zeldaret/mm/blob/c632c7afa7c1501e44cff42e5f45f8ef14d40b69/src/boot/irqmgr.c), [graphics](https://github.com/zeldaret/mm/blob/c632c7afa7c1501e44cff42e5f45f8ef14d40b69/src/code/graph.c) and [pad manager](https://github.com/zeldaret/mm/blob/c632c7afa7c1501e44cff42e5f45f8ef14d40b69/src/code/padmgr.c). |
| [sdk-tools](https://github.com/n64decomp/sdk-tools) | Historical host utilities. Useful for interpreting build artifacts or formats. |
| [ido](https://github.com/n64decomp/ido) | Compiler investigations. Consult when code generation affects the instruction sequence under test. |
| [ido5.3_cc](https://github.com/n64decomp/ido5.3_cc) | Legacy binary compiler package. No need to install for source review. |
| [qemu-irix](https://github.com/n64decomp/qemu-irix) | IRIX userland tooling fork. Its execution model does not cover the RCP or console timings. |

## The 13 repositories at n64-tools

The [organization](https://github.com/n64-tools) is most useful as a directory of historical projects and forks. Five repositories were archived at review time.

| Project | Recommendation |
| --- | --- |
| [n64-flashcart-menu-metadata](https://github.com/n64-tools/n64-flashcart-menu-metadata) | Compare catalog structure and regional identifiers against the [storage rules](io.md). Verify each discrepancy independently. |
| [240pTestSuite](https://github.com/n64-tools/240pTestSuite) | Fork. Read the [upstream N64 implementation](https://github.com/ArtemioUrbina/240pTestSuite/tree/6db773d654f287bd8ac13759d27d2b41a9495568/240psuite/N64) for motion and scaling tests. |
| [libreultra](https://github.com/n64-tools/libreultra) | Fork. Prefer the n64decomp tree above for citations. Count matching code once. |
| [ED64](https://github.com/n64-tools/ED64) | Historical flashcart fork. Consult for a matching hardware revision or older protocol. |
| [UnfDebugDotNet](https://github.com/n64-tools/UnfDebugDotNet) | C# host-side debugging reference. Compare with [UNFLoader](https://github.com/buu342/N64-UNFLoader) if building a physical capture station. Verify cart and macOS support first. |
| [ED64-UnofficialOS-binaries](https://github.com/n64-tools/ED64-UnofficialOS-binaries) | Menu binaries. Low value for a source-based hardware reference. |
| [modern-n64sdk](https://github.com/n64-tools/modern-n64sdk) | Historical patches associated with an external SDK. Prefer a reproducible homebrew toolchain for new tests. |
| [libyaml](https://github.com/n64-tools/libyaml) | Porting example. Little direct hardware evidence. |
| [libdragon](https://github.com/n64-tools/libdragon) | Archived. Use the [RDK project](https://github.com/n64brew/realitydevkit/blob/db6698d2dcf744353053bdfde152761b6e0e3275/README.md) for current APIs. |
| [cmake-demo-rom](https://github.com/n64-tools/cmake-demo-rom) | Archived CMake sample. Keep only as a build-history reference. |
| [gcc-toolchain-mips64](https://github.com/n64-tools/gcc-toolchain-mips64) | Archived cross-compiler tooling. Avoid mixing with a modern guest toolchain. |
| [libmad](https://github.com/n64-tools/libmad) | Archived decoder port. A possible historical CPU workload, weak evidence for AI behavior. |
| [libmikmod](https://github.com/n64-tools/libmikmod) | Archived audio library. Same distinction between software mixing and AI hardware. |

## Build original workloads with RDK, tiny3d and Pyrite64

[Pyrite64's README](https://github.com/HailToDodongo/pyrite64/blob/d24bed38acc25592d063b4bd3d98e95c33586e67/Readme.md) identifies RDK and tiny3d. [Reality Development Kit](https://github.com/n64brew/realitydevkit/blob/db6698d2dcf744353053bdfde152761b6e0e3275/README.md) documents the move and rename from libdragon. Search both names. [tiny3d](https://github.com/HailToDodongo/tiny3d/blob/f81bd5b04628331bd80ac9dbdca089c9e0055149/README.md) specifically requests the `preview` branch of RDK and uses RSPL for microcode. The RDK links here pin reading material. They do not establish a compatible build set. Pin the actual preview commit, compiler, RSPL, tiny3d and editor revisions together for each generated fixture.

| Stage | Starting points | Single change to make | Observable |
| --- | --- | --- | --- |
| A | [tiny3d quad](https://github.com/HailToDodongo/tiny3d/blob/f81bd5b04628331bd80ac9dbdca089c9e0055149/examples/00_quad/main.c) | Use a fixed camera and generated vertex colors. | Stable task count, first visible field and output hash. |
| B | [Offscreen](https://github.com/HailToDodongo/tiny3d/blob/f81bd5b04628331bd80ac9dbdca089c9e0055149/examples/06_offscreen/main.c) | Render to a second buffer and sample it on a quad. | First stale texel, attachment lifetime, DP sync and memory conflicts. |
| C | [Split screen](https://github.com/HailToDodongo/tiny3d/blob/f81bd5b04628331bd80ac9dbdca089c9e0055149/examples/05_splitscreen/main.c), [mipmaps](https://github.com/HailToDodongo/tiny3d/blob/f81bd5b04628331bd80ac9dbdca089c9e0055149/examples/20_mipmaps/main.c) | Change viewport or texture level independently. | Scissor boundaries, TMEM loads and level selection. |
| D | [Large textures](https://github.com/HailToDodongo/tiny3d/tree/f81bd5b04628331bd80ac9dbdca089c9e0055149/examples/22_bigtex), [HDR bloom](https://github.com/HailToDodongo/tiny3d/tree/f81bd5b04628331bd80ac9dbdca089c9e0055149/examples/24_hdr_bloom) | Increase tile traffic or add one pass. | Command count, intermediate image and peak memory. |
| E | Pyrite64 [default](https://github.com/HailToDodongo/pyrite64/blob/d24bed38acc25592d063b4bd3d98e95c33586e67/n64/engine/src/renderer/pipelineDefault.cpp), [large textures](https://github.com/HailToDodongo/pyrite64/blob/d24bed38acc25592d063b4bd3d98e95c33586e67/n64/engine/src/renderer/pipelineBigTex.cpp) and [bloom](https://github.com/HailToDodongo/pyrite64/blob/d24bed38acc25592d063b4bd3d98e95c33586e67/n64/engine/src/renderer/pipelineHDRBloom.cpp) | Use one original scene with a fixed seed. Enable one pipeline feature per variant. | Determine whether the small test still predicts behavior under an engine scheduler. |

[The editor CLI](https://github.com/HailToDodongo/pyrite64/blob/d24bed38acc25592d063b4bd3d98e95c33586e67/docs/docs/manual/cli.md) documents `./pyrite64 --cli --cmd build /path/to/project.p64proj`. This builds a guest project from an editor installation. Cartello would still need to launch, observe and terminate the resulting workload. The [build notes](https://github.com/HailToDodongo/pyrite64/blob/d24bed38acc25592d063b4bd3d98e95c33586e67/docs/docs/dev/build.rst) include macOS and require GCC. Neither the editor nor its toolchain was built as part of this review.

Read the [CPU](https://github.com/HailToDodongo/pyrite64/blob/d24bed38acc25592d063b4bd3d98e95c33586e67/n64/engine/src/debug/overlay/ovlCPU.cpp), [audio](https://github.com/HailToDodongo/pyrite64/blob/d24bed38acc25592d063b4bd3d98e95c33586e67/n64/engine/src/debug/overlay/ovlAudio.cpp) and [memory](https://github.com/HailToDodongo/pyrite64/blob/d24bed38acc25592d063b4bd3d98e95c33586e67/n64/engine/src/debug/overlay/ovlMemory.cpp) overlays as guest observations. Guest ticks, allocated/playing channels and heap use answer different questions from Mac CPU samples, audio underruns and process footprint. Disable overlays for timed runs. Keep guest symbol files locally with [n64sym](https://github.com/n64brew/realitydevkit/tree/db6698d2dcf744353053bdfde152761b6e0e3275/tools/n64sym).

## Inspect generated code

Use [Rabbitizer](https://github.com/Decompollaborate/rabbitizer) to decode an instruction, [spimdisasm](https://github.com/Decompollaborate/spimdisasm) to recover instruction context, [splat](https://github.com/ethteck/splat) for section and symbol mapping, and [asm-differ](https://github.com/simonlindholm/asm-differ) for two builds of a minimized fixture. Record the guest ISA, CPU versus RSP, endianness, VRAM base, compiler flags and tool revisions. Start with a generated object and its map. Decode agreement alone cannot validate exception timing or pipeline behavior.
