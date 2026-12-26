# Checking accuracy across the CPU, RCP and output

Use this workflow when two cold boots disagree. A [pinned ares run](../../macOS/Development.md#game-behavior-with-ares) supplies the only game comparison. A CPU or memory timing decision also needs a component test. A game can request exactly the right DMA operations and still reach an input sample a field early or late.

The [generated probes](../../macOS/Tests/native_contracts.py) use original guest programs at 4 and 8 MiB. The [collector](../../macOS/Tests/native_checks.py) runs them alongside the public save fixtures, guest replay, CPU, timer, Metal and sandbox checks. All observations here apply to the isolated development worker. The shipping player has its own acceptance tests.

## Choose evidence for the question

| Question | Evidence to collect | Limit |
| --- | --- | --- |
| What should the game ask for? | Exact revision, compilation choices and control flow from a matching source project. Derive transfer order, alignment and final size from the local image before reading the trace. | A source match can leave timing and device responses unspecified. |
| What should the hardware do? | NEC pipeline rules, Nintendo's programmer documentation and measured console tests with known configuration. Change one variable in a generated guest. | SDK calls describe software obligations. Measurements constrain only the hardware cases exercised. |
| Did both boots reach the same event? | Same image, region, installed RAM, accessory, initial media, ordered input and a fresh ares boot for each trial. | A controller read alone cannot prove a particular scene. |
| What changed on screen? | FullSync, source memory, VI registers and parity, followed by full RGB at the same producer field. | A matching RAM window cannot recover hidden coverage or earlier scanlines. |
| Did the change improve performance? | An independent run of the current candidate with all capture and validation disabled. | Guest clocks, callbacks and field counts do not measure host speed. |

Keep source checkouts, game-specific symbols, scripts, recordings, images, local manuals and reports out of version control. No game may select a timing rule. If evidence conflicts, report both results and shrink the disagreement to a small control.

## 1. Attribute the loading interval

Count every PI request, device interrupt and acknowledgement. Split the interval at transfer start, device completion, software interrupt handling, message receipt, return to the caller, decompression and the next request. Use monotonically increasing CPU clocks. Detect Count writes and interrupt entries inside each interval. One architectural Count tick spans two CPU clocks. Do not charge a page with time spent in the next page or an unrelated handler.

[VR4300 manual, sections 4.6.5 and 4.6.7](https://datasheets.chipdb.org/NEC/Vr-Series/Vr43xx/U10504EJ7V0UMJ1.pdf#page=110) describes separate interlocks for using a loaded value immediately and accessing the data cache immediately after a store. The [cache](../../src/device/cache.rs) waits for a whole line on store allocation. A load can restart at the critical word. The worker retains the write-back conflict across an instruction-chain boundary.

The probe holds branch position, iteration count and instruction offsets fixed. It compares 1,024 iterations with a warm baseline. Each column gives extra guest Count ticks. Both capacities gave the same results on M6 in three fresh pairs.

| Sequence | Expected from the pipeline model | Native | ares v148 |
| --- | ---: | ---: | ---: |
| Independent word load | 0 | 0 | 512 |
| Load and immediate consumer | 512 | 512 | 512 |
| Two independent loads | 0 | 0 | 1,024 |
| Store followed by load | 512 | 512 | 1,024 |
| Store, independent ALU, load | 0 | 0 | 1,024 |
| Store, load, immediate consumer | 1,024 | 1,024 | 1,024 |

The [NEC branch summary, p. 78](https://datasheets.chipdb.org/NEC/Vr-Series/Vr43xx/U10504EJ7V0UMJ1.pdf#page=78) assigns a slot to branches and invalidates the instruction on a failed likely condition. Check both the register side effect and the clock delta.

The last row agrees despite the two models charging different stages. The adjacent cases distinguish them. A false branch-likely nullifies its poison instruction on both. Its relative cost differs by 512 Count ticks over 1,024 iterations. Keep that observation separate from cache timing. See the [streaming test and limitations](native-bus.md#isolating-loading-costs).

The PI program crosses a 2 KiB DRAM boundary, leaves a clean stale alias in cache, invalidates it, then reads a page and tail. It checks the interrupt latch separately from the contents. Nintendo's [cache maintenance rules](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/pro-man/pro09/09-08.htm) explain why the alias matters. Distinguish cartridge I/O stores from a PI DMA. A programmed store must preserve an active DMA deadline. The [published PI captures](pi-dma.md) are an independent check on the cases they cover.

A separate [streaming test](../../macOS/Tests/native_contracts.py) polls the transfer address before completion. It checks both address registers, a still-unpublished word, the busy bit, and the final data and interrupt. The candidate and ares disagree during transfer. Keep the [register model](native-bus.md#when-a-dma-becomes-visible) provisional. Matching a completed transfer cannot certify the intermediate addresses.

## 2. Follow a task from request to completion

Nintendo's [osSpTaskYielded](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/n64man/os/osSpTaskYielded.htm) distinguishes successful suspension from work that already finished. [gDPFullSync](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/n64man/gdp/gDPFullSync.htm) signals completion on a different processor.

The [boundary guest](../../macOS/Native/boundaries.rs) moves the CPU request across the RSP flag read and BREAK. Fifty windows per memory size exercise both interrupt acknowledgement orders, four confirmed resumes and 46 normal finishes. A completed job must never be resumed. The MI pending bit tracks masked sources even when the CPU cannot yet take an interrupt.

For recognized SDK tasks, track each graphics launch, request, response flag at BREAK, intervening audio job and resumed data pointer. Pair SP interrupts and DP completions separately. Check pending work at the cutoff. A custom microcode task can use another memory layout. Treat an unrecognized start or unexpected task flag as an investigation, never as proof of a lost task. Buffer ownership also requires evidence of the VI swap.

For a request outside a known graphics job, record whether a normal completion, an SP interrupt and an acknowledgement have already happened. Observe what actually starts next. Retain unclassified requests, unpaired resumptions, changes of data pointer and jobs still open at cutoff as separate counts.

## 3. Separate audio placement from content

[AI FIFO and carry](io.md#ai-queue-and-the-8-kib-boundary) describe the device questions. Record accepted descriptors and their queue positions, interrupts, the cumulative number of stereo words consumed, the first nonzero word and its source address. Test changes to memory both before and after an eight-byte bus grant.

The line worker records guest words before host resampling. [Independent address generation](../../macOS/Tools/trace_contracts.py) predicts complete 256-word address blocks, including the carry when a descriptor ends on an 8 KiB boundary. The control starts eight bytes before the boundary case, exactly on it and eight bytes after it. Each variant produces 22,784 words with known values in 89 fields after initialization. The third write to a full FIFO must have no effect. Track partial blocks and queued words at cutoff.

Use the [Nintendo AI status and length definitions](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/n64man/os/osAiGetLength.htm) to reconstruct the application's queue decisions. A remaining-byte read, an accepted descriptor and a sample consumed by the DAC describe three different events. Check the lag in complete application updates. Count reads with a full FIFO and note any intervening changes.

| Observation | What the worker captures | What it leaves open |
| --- | --- | --- |
| Audio task launch | Size and digest of the task's command list at GO | A later CPU edit or referenced sample data can differ. |
| SP output | Byte count and address-sensitive digest of outgoing DMA words through BREAK | The digest covers the task's other writes too. |
| AI submission | Size and digest at the requested address at queue time | A hardware address carry or a later write can change the actual samples. |
| AI playback | Absolute address and sample blocks, the first nonzero location and each field's unfinished block | Output resampling and speaker timing are outside this test. |

A missing snapshot is an explicit failure of observation. Reject a missing producer, wrong length or invalid order. A sentinel on both sides cannot establish agreement.

Compare absolute word positions first. State how many blocks contain any signal. A separate comparison starts once at the first nonzero word. It can distinguish a shift in the initial silence from a content difference. It never moves samples within the comparison, erases later silences or changes a failing verdict. Equal rolling hashes can localize a discrepancy. Compare raw bytes for a definitive equality check.

## 4. Localize a display difference

Collect these observations in order. Never align two independent fields by looking for similar images.

1. Record the order and digest of command bytes at FullSync. Group successive primitives by the active [color image](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/n64man/gdp/gDPSetColorImage.htm). Skip every argument of multiword commands, even across split END writes. A register-only change contributes zero draws. An equal command digest alone says nothing about the contents of a texture source.
2. Sample packed RAM at a safe field boundary. The fixed 240-row window can include padding and omit PAL rows. The separate support window includes the active vertical range and neighboring filter rows over the full pitch. An incomplete command list, overlapping submission or unsafe address leaves a gap. Count the missing observation.
3. Match origin, pitch, depth, VI flags, scales, active area, half-line count and post-wrap parity. Keep these checks even when two frames look alike. Do not use a source mismatch to infer a VI defect.
4. Compare the unscaled, post-filter RGB digest at each producer field. Count black images, explicit closed windows and missing images separately. Full-pixel capture in the reference frontend waits for the screen callback before the next guest field. Otherwise, a guest writing the top row of an active surface can race an asynchronous host read. The optional wait spends no guest clocks. A missing callback stops collection.

Track the last compatible draw by physical address, pitch and RGBA depth. Pair its FullSync ordinal with the DP interrupt and the programmed VI origin. Keep a one-row offset separate from an exact match. These are candidate producers. A scissor can reject every pixel, a CPU can overwrite the surface, and a full-screen effect can draw intermediate surfaces.

The [swap control](../../macOS/Tests/native_contracts.py) paints A red, B blue and A green, then selects B without drawing. VI alternates at blanking. At each capacity, three fresh pairs agree on all 62 fields, including the first green image, the second blue image and the alternating origin. Six raw taps check the center colors and every byte on both sides. An additional boot of each worker with observation off checks guest clocks and standard output.

The pitch control uses 1,024, 1,280 and 4,092 pixels per row, including interlaced PAL. Three fixed settings matched. Two other programs change pitch at VI_CURRENT 256 in opposite directions. The native row prediction changes at output row 111. Both workers observed the correct register order, but zero of the 372 live field digests matched at each capacity. Keep that disagreement visible. The per-line test checks the candidate model and does not establish the physical latch point.

[osViSwapBuffer](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/n64man/os/osViSwapBuffer.htm) requests a change for a retrace. A direct VI register write can occur during active display. The progressive input guest has two schedules. With the switch in vertical blank, all 90 complete RGB observations agree. With a read started at VI_CURRENT 256, the observed origin write occurs after row 137 starts and before row 138. Visible row zero samples at 18. The worker must preserve rows 0–119 of the old image and use the new one below. Nine sampled fields check the split against two fresh whole-field ares observations, including three unmistakable transitions. This tests a beam model. The reference presents whole fields and cannot establish the physical switch time.

## 5. Reserve and verify

Freeze the build, exact reference revision and adapter, inputs, region, media and stopping point before opening reserved cases. Separate software families, PAL, modified images and homebrew. Keep neutral boot results separate from interactive attempts. Use three independent boots on each side. A different field schedule, nonrepeatable record, truncated stream or partial list at cutoff prevents qualification. Record the failure even when later experiments complete.

For a scene, identify a source-predicted transition and a visible response to a specific input. Check both workers. Review stalls, audio and image differences regardless of whether the milestone was reached. With media enabled, start with a separate copy for every run. Verify the returned bytes, other ports and a fresh reopen. A successful write in one process cannot prove persistence in the next.

The mixed save test compares the entire v1 renderer member with a constructed expectation. It validates the variable busy clock separately, then predicts one hidden byte per RDRAM halfword from [Nintendo's hidden-bit rule](https://ultra64.ca/files/documentation/online-manuals/man/pro-man/pro15/15-05.html). Both colors in this test's fill have their low bit set. The [libdragon boot code](https://github.com/DragonMinded/libdragon/blob/trunk/boot/ipl3.c#L289-L309) probes the first word and clears memory above the boot area. The generated exception handler writes 13 words at 0x180. Preserve the initial coverage for untouched lanes. This prediction applies only to these generated guests. Restoring an existing v1 file must preserve its actual hidden bytes, including values that cannot be reconstructed from ordinary RAM.

Use the [local commands](../../macOS/Development.md#game-behavior-with-ares) to run the generated controls. Keep private boots separate. Do not turn a diagnostic result into a release claim. The [save contracts and outstanding acceptance work](native-progress.md#save-and-feature-contracts) still apply.
