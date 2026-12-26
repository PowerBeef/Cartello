# When a CPU load and SP DMA overlap

This page describes Cartello's **experimental native worker**. It separates register behavior, data visibility and elapsed time so that a replay can disprove one assumption at a time. See the [reproduction commands](../../macOS/Development.md#integrated-native-development) and [current gates](native-progress.md).

## What the sources change

[Rodrigo Copetti's architecture overview](https://www.copetti.org/writings/consoles/nintendo-64/) traces the path from separate CPU caches across a narrower external bus to shared memory behind the RCP. A load hitting a resident line, a miss going to RDRAM and a DMA writing the same address are three different observations. A host pointer to RAM cannot stand in for all three.

| Evidence | Decision for the worker | Question still open |
| --- | --- | --- |
| [VR4300 interlocks](https://n64brew.dev/wiki/VR4300) | Check the encoded register fields on the first word after a load, even when a destination field appears to overwrite it. Keep the zero GPR exempt. | Which operations outside the tested sequences need additional stalls? |
| [SysAD signaling](https://n64brew.dev/wiki/SysAD_Interface) | Use a 32-bit data path with 1, 2, 4 or 8 beats for a word, doubleword, D-cache line or I-cache line. | How do turnaround and stalls move the first valid beat? |
| [MI](https://n64brew.dev/wiki/MIPS_Interface) and [RDRAM](https://n64brew.dev/wiki/RDRAM) | Keep CPU words separate from the aligned 64-bit transfers on the memory side. Apply byte order at the boundary. | When do concurrent requests change lane delivery? |
| [SP registers and DMA](https://n64brew.dev/wiki/Reality_Signal_Processor/Interface) | Keep one active and one queued descriptor. Stage the next addresses separately. Advance aligned eight-byte chunks, wrap within the selected 4 KiB bank and apply SKIP between rows. | Measure the lead time of FULL clearing and simultaneous access to single-ported SP memory. |
| [RI bank tracking](https://n64brew.dev/wiki/RDRAM_Interface) | Track valid and dirty rows, schedule refresh from horizontal sync and preserve the measured unloaded access times. | Which bank transitions and refresh delays are observable by the CPU? |

The [source catalog](sources.csv) records the reviewed revisions. These references inform hardware hypotheses. **Only a fresh pinned ares run supplies expected game behavior.** An internally consistent timing test or agreement on the final pixels cannot establish the order of intermediate console signals.

## Guarding the next instruction

The [scheduler](../../src/device/cpu.rs) starts with an architectural fetch. It can issue up to 32 units in one call. A unit is a bounded integer block or one separately issued native operation. The next PC can cross a branch, delay slot or page boundary only after retirement. [Resident lookup](../../src/device/memory.rs) checks alignment, mode, mapping, cacheability, lane order and the physical tag without filling a TLB entry or invoking a register handler. A miss returns to normal fetch. The CPU retains authority over traps, CP0 Random, interlocks, event deadlines and the save boundary.

The [publisher](../../macOS/Native/execution.c) caches one successor hint per integer slot. The hint contains a generation and a slot index. Dispatch checks the source, destination, length and every guest word before calling code. Changing a page, replacing code or shortening a block at a deadline can invalidate a prediction. [Publisher checks](../../macOS/Native/link_test.c) force different bytes, a full collision set, a cache reset and generation rollover. Nothing in a v1 state names a host code address.

### Looking ahead during a write

The [fetch pipeline](../../src/device/cache.rs) can sample the next opcode for a CTC1 exception or retain an instruction line before a CPU store overwrites it. A cache hit returns the resident word. For a cold RAM observation, publish due SP beats and join any overlapping Metal writes without issuing a second guest read. A data-cache writeback already includes the burst latency when the snapshot is requested. Sample at its first beat to avoid pulling the remaining SP data forward.

The integrated test writes one instruction by DMA, then overwrites it with a buffered CPU store before the second SP beat. After the refill, the guest executes the older instruction. RAM retains the CPU replacement and the later DMA words. A separate writeback check verifies all four words in RAM and all eight words in the retained instruction line.

## Which word arrives first?

The [NEC VR4300 manual, section 12.2.1](https://n64dev.org/p/U10504EJ7V0UMJ1.pdf#page=289) and [section 12.12.2](https://n64dev.org/p/U10504EJ7V0UMJ1.pdf#page=339) distinguish data reads from instruction reads and block writes. The [refill](../../src/device/cache.rs) keeps the initiating physical address separate from the aligned line base.

| Request | Order of byte offsets from the line base |
| --- | --- |
| D-cache miss at offsets 0–7 | 0, 4, 8, 12 |
| D-cache miss at offsets 8–15 | 8, 12, 0, 4 |
| I-cache miss at any offset | 0, 4, 8, 12, 16, 20, 24, 28 |
| Writeback | Increasing addresses from the line base |

Place each word at its original offset. [NEC's cache description](https://n64dev.org/p/U10504EJ7V0UMJ1.pdf#page=280) permits the processor to resume before a line is complete. The worker models one outstanding data refill in installed RAM. The requested word determines when the load can return. The tag alone cannot establish a hit while other words are still in flight.

## Early restart

The [NEC interlock diagrams](https://datasheets.chipdb.org/NEC/Vr-Series/Vr43xx/U10504EJ7V0UMJ1.pdf#page=110) distinguish a load-use dependency from a busy data-cache port. Allocate the complete line on a store miss. Reserve the port for store write-back when the immediately following instruction accesses the data cache. A separating ALU operation normally avoids the conflict. [Independent guest loops](accuracy-evidence.md#1-attribute-the-loading-interval) exercise both paths and different access widths.

The [refill record](../../macOS/Native/bus.rs) keeps the cache index, RAM offset, issue number, order and next deadline. Independent arithmetic and hits at other indices can proceed. A translated transfer cannot use a partial line. Another instruction touching that index, including an eviction, must wait for the tail. One doubleword instruction can request its own second word as soon as it arrives. A new bus request or SYNC drains outstanding CPU work as needed.

[Bus math](../../src/device/bus.rs) uses two ticks per 93.75 MHz CPU clock and three per 62.5 MHz bus clock. For a conventional burst of N words ending at clock E, sample word i at tick `2E − 3(N − 1 − i)`, starting at zero. A restartable D-cache load uses the existing measured first-word latency L instead. From issue, its initial beat is at tick `2L − 1`. Subsequent beats follow every three ticks unless a contention delay intervenes. Round up only at a CPU boundary.

The half-clock phase is an assumption. The [cache measurements](cpu-memory.md) observe a load becoming usable, which does not establish when each remaining beat arrives. In a quiet fixture with L = 41 the four samples occur at 40.5, 42, 43.5 and 45 clocks. Test the first and second words of each doubleword separately.

## Posted CPU stores and bus arbitration

The worker queues up to four uncached stores to installed RDRAM. A doubleword occupies one entry with two masked 32-bit writes. A fifth store waits for space. RAM and DMA see only delivered words. The instruction snapshot taken before a younger store merges older CPU writes in queue order without exposing them to DMA. This preserves self-modifying code when several uncached stores precede instruction fetch. MI repeat writes and addresses outside installed RAM keep the existing handlers.

The [SP observer](../../macOS/Native/bus.rs) distributes a row's beats over the direction-dependent [DMA estimate](../../src/device/rsp_interface.rs), excluding the 37-cycle setup allowance. A queued request starts at the previous nominal end even during a CPU miss. Rewriting Count preserves the bus phase and remaining deadlines. Pending Metal writes must be coherent before overlapping accesses. The DP interrupt keeps its own deadline.

The [bandwidth scheduler](../../src/device/bus/traffic.rs) assigns one 64-bit opportunity per RCP clock. An announced SP transfer wins first. Next come video, audio, serial, cartridge, color writes and CPU, in that provisional order. The scheduler keeps the losing beat for the next slot and skips empty slots. Each stream uses its original duration and byte count to compute deadlines. A CPU request retries one slot later. Once a doubleword wins, its second SysAD word needs no further grant.

| Source | Requests charged | Remaining uncertainty |
| --- | --- | --- |
| [VI](../../src/device/vi.rs) | Source width, pixel size and visible half-lines between vertical start and stop | Filtering, horizontal blanking, resampling and individual fetch groups |
| [AI](../../src/device/ai.rs) | Active sample bytes over the programmed duration | FIFO prefetch and exact latency |
| [SI](../../src/device/si.rs) | Eight grants near packet issue or reply completion | Exact PIF transfer timing |
| [PI](../../src/device/pi.rs) | ROM spans delivered by aligned grants over the active duration, cancelled by PI reset | Buffer refill, partial writes and page timing |
| [DP](../../macOS/Native/machine.rs) | Color surface, rectangle image reads, independent Z directions and tile loads | Exact overdraw, command reads, hidden bits and individual sample ordering |

### Row state and horizontal refresh

The [bank tracker](../../src/device/bus/banks.rs) divides the first 8 MiB into eight 1 MiB banks. The low 11 bits address a byte in the current row. Bits 11–19 select one of 512 rows. The worker tracks the valid and dirty bits exposed by RI_BANK_STATUS. A read of another open bank cannot clear the first bank. A write sets dirty. A different row replaces the current one. A status write invalidates all rows and sets the dirty mask. The worker does not simulate corruption after a forced desynchronization.

A clean activation is part of the measured access time. A CPU request replacing a dirty row retries once. The SP keeps its existing descriptor deadline. VI and AI grants advance along their source addresses. PI and SI destinations update row state as they become visible. Raster grants currently account for byte volume only.

The initial refresh register is 0x63634. Horizontal sync is active even with video output disabled. The period in half CPU clocks is `2 × CPU clock × (H_SYNC[11:0] + 1) / VI clock`. Carry the remainder between lines and across Count rewrites. A long idle interval can skip several refreshes arithmetically. A refresh closes the rows, toggles the bank indicator and reserves the programmed clean or dirty delay. Disabling refresh stops the schedule. Impossible guest timings leave at least one service slot. The timing model assumes that one dirty row selects the longer delay globally.

The first experiment added the complete delay to an already timed CPU transaction. Seven uncached cases with the VI off and the CPU/RDP clock test failed. Overlapping the existing 31 CPU clocks of setup with refresh restored all 1,616 timing assertions. This is a provisional timing choice. A passing aggregate timing test does not measure controller overlap, bank optimization or the dirty penalty on a console.

### When a DMA becomes visible

The [PI transfer](../../src/device/pi.rs) retains the original ROM byte layout, including page boundaries, masked bytes and a short first buffer. The native worker stages source and destination spans. One grant consumes at most the rest of the aligned eight-byte beat. The [bus observer](../../macOS/Native/bus.rs) publishes due bytes in grant order before an overlapping SP transfer or CPU sample. It can combine contiguous grants from one producer. Reset discards the suffix and cancels the event. Save media and flashcart commands keep the existing device paths.

The [ROM read scheduler](../../src/device/bus/traffic/cartridge.rs) groups eligible bytes into buffers of up to 128 bytes, accounting for a masked head and the 2 KiB boundary. It places cartridge reads before RDRAM grants and scales their relative costs to the existing transfer deadline. While busy, the destination cursor points to the first ungranted byte. The source cursor can advance by halfwords while that destination remains fixed. A cancelled transfer retains the observed cursor and only its granted prefix. This is a model of intermediate progress. The [SDK completion contract](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/n64man/os/osPiStartDma.htm) and the final contents of a buffer do not specify every register transition.

An outbound [SI packet](../../src/device/si.rs) still takes its snapshot at issue. An inbound reply becomes visible across eight grants near completion. In line mode the [PIF](../../src/device/pif.rs) estimates packet length and disconnected-port timeouts before starting the exchange. It runs the command handlers once at the first reply grant. A request can cross a field boundary, so sampling input at issue can return the previous field’s buttons. The event checks the remaining requests before clearing busy and raising the interrupt. A collision defers the event. The [boundary tests](../../macOS/Native/boundaries.rs) exercise a partial ROM copy, cancellation, a misaligned write with a gap, a competing video request and a partial SI reply. A separate test places a grant exactly inside refresh and rejects delivery one slot before release.

The [audio path](../../src/device/ai.rs) limits consumption to the samples both due on the DAC clock and available from completed grants. This applies to length reads and field drains. The line worker schedules one stereo word per DAC edge with an [integer phase accumulator](../../macOS/Native/clock.rs). Its period in master ticks is `187,500,000 × (AI_DACRATE + 1) / video_frequency`. The 128-bit numerator retains the fraction until the actual bus or CPU deadline. A rate write lets the current countdown finish. Each bus grant latches two words from RDRAM, so a subsequent CPU overwrite cannot change a word already fetched. A stop between them preserves the second word. A zero-length descriptor can take a FIFO slot without advancing the sample address or the 8 KiB carry. Rewriting Count translates the pending edge and the completion deadline. The AI callback retries before popping the FIFO if any audio beat remains. The [DP callback](../../src/device/rdp.rs) likewise delays clearing busy and asserting MI.DP until all raster grants complete. A CPU load can already have joined the Metal work at that point. A host wait does not advance Count.

A boundary test schedules a single video read, audio read and raster write for the same slot. It invokes AI and DP in each order. The video read wins under the current policy. Both callbacks rearm. AI retains its last eight bytes and busy bit. The next grant permits the audio pop. The raster grant then permits exactly one completion and MI.DP. These are internal ordering checks. Physical priority and the delay from final write to interrupt remain unmeasured.

The [native PI sweep](../../macOS/Tests/native_pi.py) repeats the [pinned component experiment](pi-dma.md) through the staged DMA path. For each RAM size, all 24,512 records matched the 512-byte windows, three register values and follow-up copy. The timing calculation uses the same shared PI cost function and 8,064 differences of observed minima. With the previously inferred cartridge offset, the median absolute error was three Count ticks and p95 was nine. Assuming a page-aligned cartridge produced four and 62 respectively. This constrains the transfer cost model without identifying the absolute interrupt edge.

The video source still uses an aggregate interval. The exact timing of PI bursts, SI transport, SP priority, VI blanking and raster timing need further measurements. A five-way collision still requires five distinct CPU retries.

The pinned load sweep constrains the median separately. A test with the fixed VI costs removed failed both VI-enabled load-miss cases and the uncached read from the scanout bank. The worker retains one additional clock for a data refill with VI active and three for a same-bank uncached word before checking for a contested slot. Three consecutive runs then passed all 1,616 timing checks. The [measurement section](cpu-memory.md#timing-work) describes the guest and its limits.

Count writes move the refresh phase and the remaining requests together. Before a native save, wait for transient SI, PI and color traffic as well as CPU and SP work. An active AI window can be saved when its remaining beat count can be reconstructed from the deadline. A collision that leaves a backlog defers the checkpoint. On load, discard pending native spans, restart horizontal refresh with closed rows and rebuild only the future part of the current video and audio intervals from v1 device registers and event deadlines. The grant history and host counters remain outside the save. Exact subclock contention across an arbitrary legacy save remains unverified.

### Distinguish command activity from pixel throughput

The [SDK counter call](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/n64man/os/osDpGetCounters.htm) and the [SGI RSP guide, pp. 91–93](https://ultra64.ca/files/documentation/silicon-graphics/SGI_Nintendo_64_RSP_Programmers_Guide.pdf#page=91) distinguish elapsed time, command buffering, pipeline activity and texture loads. The worker [samples activity](../../src/device/rdp/counters.rs) in RCP time. A PIPE interval starts with work and includes gaps between submissions through FullSync. CMD uses the decoded work window. TMEM uses served texture beats. The counters wrap at 24 bits. Clearing a counter during work keeps the remaining interval active. These intervals approximate the internal state. They cannot locate FIFO bubbles. They never use host submission latency.

The [programming manual, §12.1](https://ultra64.ca/files/documentation/online-manuals/man/pro-man/pro12/12-01.html) gives peak rates. The [rectangle estimator](../../macOS/Native/pipeline.rs) uses the integer interior after clipping and field selection. Each row requires at least one clock per pixel in one-cycle mode and two in two-cycle mode. The copy path works in groups of four. A color image read adds a separate demand per row. The [submission budget](../../macOS/Native/machine.rs) accumulates this work across host splits and takes the larger of that floor and the existing surface estimate. Z compare reserves a read and Z update reserves a write. Triangle spans, subpixel edges, rejected writes and [prefetch](https://ultra64.ca/files/documentation/online-manuals/man/pro-man/pro12/12-02.html) need finer models.

The [counter guest](../../macOS/Tests/native_dp.py) separates setup and clearing from the timed 320 × 240 rectangle. It polls MI, captures the color, samples the counters twice and clears them. Four combinations of cycle count and image reads run three times per memory size. The third run adds a host delay. Both emulators returned the expected colors, interrupts and controller traffic. The reference reported zeros for all three busy counters. CMD and PIPE on M6 matched each other. The 4 MiB results were 76,800 and 153,600 clocks, the 8 MiB results 76,865 and 153,601. TMEM stayed zero for these untextured draws. The zero values in ares cannot settle the activity of an actual chip.

A separate diagnostic maps [100 published configurations](https://github.com/Thar0/RDP-Timing-Tests/tree/a81ced93b28d51b920b5f9470d0bcc5f03726ae4) to original guests with and without VI, alternate bank placements, depth compare and write, alpha rejection and color reads. All 100 observations met the color, interrupt, traffic, readback and counter-clear checks. Every PIPE result was below the corresponding published mean. Relative error ranged from −80.603% to −0.934%, with a median of −28.306%. For the one-cycle draw with VI and depth disabled, enabling color reads shifted the published mean from roughly 80,506 to 163,579 RCP clocks. The 8 MiB model returned 76,865 in both cases. Accounting for traffic volume alone has not reproduced the latency of a direction change. This compares one emulated draw with each reported **mean**. The published harness, interrupt path and scan phase differ. Preserve the residuals as evidence of missing stalls. Do not calibrate a global multiplier from this experiment. Future comparisons should isolate direction changes, [bank conflicts](https://ultra64.ca/files/documentation/online-manuals/man/pro-man/pro04/04-03.html) and per-span scheduling.

### Isolating loading costs

The [generated loading guest](../../macOS/Tools/probe_loading.py) writes ten Count deltas into an unused part of its alternate framebuffer before enabling VI. Each CPU loop executes 1,024 iterations. Independent and dependent loads differ by the input register on the following instruction. The streaming loops advance 16 bytes per iteration. The PI cases read offset zero of the generated image into RAM and poll PI_STATUS. Each measurement includes the loop or register setup, instruction fetches and the sampling instructions. The PI values include the final idle poll. One Count tick spans two CPU clocks.

Three fresh pairs per capacity on M6 gave the following results. Values are for this fixture alone. These are guest ticks, independent of wall time.

| Operation | ares v148 at both sizes | Native 4 MiB | Native 8 MiB |
| --- | ---: | ---: | ---: |
| Integer loop | 2,585 | 2,561 | 2,561 |
| Independent load | 3,097 | 2,588 | 2,588 |
| Immediate load consumer | 3,097 | 3,098 | 3,099 |
| Store | 3,097 | 2,585 | 2,585 |
| Read successive lines | 23,066 | 23,752 | 23,752 |
| Write successive lines | 33,286 | 35,646 | 35,639 |
| PI 128 bytes | 1,226 | 1,239 | 1,240 |
| PI 1,000 bytes | 9,176 | 8,973 | 8,974 |
| PI 2,608 bytes | 23,264 | 23,324 | 23,325 |
| PI 32,768 bytes | 291,689 | 291,837 | 291,837 |

The ares v148 interpreter in `ares/n64/cpu/dcache.cpp` charges for a resident read or write. The [worker](../../src/device/cpu.rs) interlocks a load with its immediate consumer. Adding a clock on every hit on top of the interlock failed 377 guest timing assertions. A second isolated experiment paid once per resident access and suppressed the following load interlock. It still failed 214 of 1,616 checks, including 193 register-dependency cases and 19 warm-cache cases. Both experiments were discarded. PI and cache deltas vary in sign. Neither a constant field offset nor a uniform memory penalty can reconcile these results. The [event ledger](../../macOS/Native/edges.rs) records issue counts, cache hits, misses, write-backs, dependent stalls and refill clocks. Group matching code intervals by interrupt activity. The [isolation procedure](accuracy-evidence.md) keeps differences in executed work separate from clock attribution. A coarse field summary alone cannot assign a game’s drift to one component.

### Worked collision

Start with four zero words in RDRAM. SP writes words 1 through 4 in two beats. In the [test fixture](../../macOS/Native/boundaries.rs), shift SP four CPU clocks later and request word zero of a cold data line.

| CPU clock | Event | Value sampled by the CPU |
| ---: | --- | --- |
| 40.5 | CPU reads word 0 | 0 |
| 41 | CPU can resume independent work | |
| 42 | CPU reads word 1 | 0 |
| 42.5 | SP writes words 0 and 1 | |
| 43.5 | CPU loses the slot spanning 43.5 up to 45 | |
| 44 | SP writes words 2 and 3 | |
| 45 | CPU reads word 2 | 3 |
| 46.5 | CPU reads word 3 and unlocks the line | 4 |

The cache holds `[0, 0, 3, 4]` while RAM holds `[1, 2, 3, 4]`. Requesting offset 8 or 12 instead yields `[1, 2, 0, 0]` in cache. A reverse-direction check places an SP read at clock 40 and a posted write at 39. The CPU loses the slot from 39 to 40.5. SP reads the old value and RAM changes at 40.5.

## Scheduling the RSP

A cooperative request can race a normal finish. The [yield test](accuracy-evidence.md#2-follow-a-task-from-request-to-completion) checks the signal response before allowing a resume, services audio first and acknowledges SP and DP independently. [MI](../../src/device/mi.rs) updates the CPU's pending IP2 bit from the enabled MI sources even when EXL, ERL or the CPU interrupt mask delays delivery. A CPU store to cartridge I/O uses the PI I/O busy latch. Its completion must neither create a DMA interrupt nor remove an outstanding DMA event.

The [scheduler](../../macOS/Native/signal.rs) issues one RCP clock at a time. It carries fractional time across callbacks and uses nominal deadlines even when the CPU arrives late. It catches up only while SP is the next event. A CPU register write can halt an otherwise unbounded RSP loop. Reading the semaphore once must produce one side effect, even if the result stalls a later consumer.

The [issue rules](../../src/device/rsp_cpu/pipeline.rs) follow [N64brew's RSP pipeline observations](https://n64brew.dev/wiki/Reality_Signal_Processor/CPU_Pipeline). The worker tracks scalar and vector destinations across callbacks. It models one-clock scalar arithmetic, three-clock loads into scalar registers and four-clock vector results. A ready scalar instruction and vector instruction may pair when their register dependencies, control flow and single-step state permit. Tests cover control-register reads, delayed branches, target alignment, store port conflicts and transposed vector groups.

Pair selection precedes the readiness check. If either instruction needs an unavailable result or memory port, both wait. Control transfers to or from VCO, VCC and VCE block pairing with a vector instruction that uses the same flags. The second-slot detector treats a single-lane element field as another vector source for pairing only.

During DMEM DMA, scalar accesses can use free clocks when their exact byte range avoids every unfinished beat. Check a circular 4 KiB interval across all remaining rows. Only the RDRAM address observes the row skip. Vector memory operations still wait for the transfer to end, and IMEM DMA blocks fetch. The model does not reproduce simultaneous VR4300 and RSP port corruption.

The [SP interface](../../src/device/rsp_interface.rs) lets the pending descriptor enter preparation one RCP clock before completion. This is a provisional lead. FULL can clear while BUSY remains set, and the final word and visible addresses still belong to the original transfer. A new submission during this interval must leave both earlier descriptors intact. The boundary check verifies three consecutive destinations and the last beat of each. Measure the actual lead, port conflicts and interrupt edge on a console.

## Independent checks and remaining work

- Sweep all 20 deadline positions of a loop with a dependent load, a branch and a delayed store. Check PC, cycles, registers, memory and branch state after each exit. Follow a load with LUI using the same destination, then check that a load to register zero adds no dependency stall.
- Run the [DMA cartridge](../../macOS/Tests/native_player.py) at both memory capacities. It reads two 128-byte rows separated by 16 bytes through DMEM starting at 0xff8, then queues a contiguous write back. Sample both sides of the wrap and row gap, the last word and an untouched guard. Require two extra transfers, 64 extra beats and one extra queue operation over the common startup work. Compare every field against a newly booted ares.
- Run the scheduling cartridge. The RSP starts a 256-byte read, pairs ORI with VXOR, polls BUSY, loads the transferred word and adds 0x55. A separate store writes 0x55 outside the DMA region during the transfer. PI reads 128 cartridge bytes. Check 0x1289, the SP interrupt, the store and a cartridge header word against ares. Require 32 extra beats, idle clocks, paired instructions and traffic from all five clients.
- Defer checkpoints through partial lines, posted stores, active RSP execution and queued transfers. Discard all host deadlines on restore. Reject unsubmitted staged addresses before opening the slot. Earlier v1 states already contain committed SP and PI bytes. A pending legacy SI read still uses its stored completion event. Replaying those bytes could overwrite subsequent stores. No new timing or translation fields enter the state.

## Next console experiments

Keep the [zero-rollover hardware question](cpu-memory.md#cp0-hazards-and-timer-state) visible. Before changing any more delays, gather independent hardware observations. Use a generated guest with a fixed warm instruction stream, a reserved scratch region in installed memory and identical initial state. Record memory capacity, region, actual addresses, alignment, initial cache state and the counter used. Repeat each offset. Preserve the distribution and the raw markers privately.

| Question | Change one input | What would distinguish the models? |
| --- | --- | --- |
| How long is a partial line locked? | Sweep the number of independent integer instructions between a cold load and an access to the opposite half of that line. Repeat with an already warm, unrelated line. | A penalty specific to the opposite half that vanishes with spacing would constrain the lifetime of an unfinished line. |
| When is a queued descriptor accepted? | Use separate buffers for two transfers, vary the first length and sample FULL, BUSY and the active pointers on separate runs. Record the last changed RAM marker. | A repeatable lead between FULL clearing and the final write would require a distinct queue-availability event. Register polling also consumes time. |
| Is a delay specific to an open row? | Alternate accesses within a 2 KiB row, across two rows in one 1 MiB bank and across banks. Keep cache conflicts and transfer lengths fixed. Repeat separately with a preceding write. | A delay that follows row changes with equal transfer counts can constrain a row transition. Changes common to every case need a separate explanation. |
| Which store reaches RAM first? | Place a posted CPU write at different distances from an SP read of the same address. Use a second, unrelated destination as a control. | A returned old value isolates the remaining visibility window. A timing change in both cases also implicates shared bandwidth. |

These experiments test components. Run paired game qualification separately with fresh ares boots.
