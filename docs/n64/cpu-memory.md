# VR4300, memory and timing

[Research index](README.md) · [Cartridge DMA](pi-dma.md) · [RCP](rcp.md)

## Verified changes since the original review

The public app now passes **4,689 of 4,689** base cases. The original review recorded 1,887 failures. A later build had 153 remaining. Every subsequent step used the same guest image and test manifest, and each comparison removed failures without introducing new ones.

| Change | Previous failures removed |
| --- | ---: |
| Cartridge ROM DMA | 61 |
| COP1 comparisons | 576 |
| COP0 access in user and supervisor modes | 2 |
| Other COP1-prefixed cases | 1,083 |
| Quick randomized arithmetic and conversion checks | 12 |
| Address translation, fault registers, alignment and partial word loads | 86 |
| Branch and jump cascades | 37 |
| Reverse-endian lanes and 64-bit instruction privileges | 8 |
| Cartridge bus, PIF RAM, RDRAM registers and SP memory | 22 |

The [CPU decoder](../../src/device/cpu/decode.rs) defers the [COP0 access check](../../src/device/cop0.rs) until execution. A cached instruction may run under a new privilege level after ERET. Without that check a user-mode MFC0 could fall through into unrelated memory, which surfaced as an exception storm during the comparison work.

[Row-by-row guest tests](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/cop1/mod.rs) and [randomized cases](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/cop1/randomized.rs) check the arithmetic path. Guest causes are replaced per operation. Disabled exceptions accrue sticky flags. A trap preserves the destination. MOV preserves raw data and FCSR. For ordinary ADD.S, SUB.S and MUL.S the [single-precision arithmetic](../../src/device/fpu_instructions/single.rs) keeps the full 24 × 24-bit product or an aligned sum with guard, round and sticky bits in one arm64 integer register. It rounds once under FCSR and reports Inexact through the same exception path. Integer conversions to single use the same rounding rule. Cancellation to zero, exponent boundaries and exceptional inputs retain the existing handling. For operations requiring a native floating-point instruction, the [scoped arm64 path](../../src/device/fpu_instructions.rs) saves and restores [FPCR](https://support.arm.com/documentation/ddi0601/2023-12/AArch64-Registers/FPCR--Floating-point-Control-Register) and FPSR. The core handles console-specific NaN encodings, tiny inputs and results, and conversion limits separately. State restoration uses the saved guest FCSR without changing the thread's floating-point control register.

The public helper ran twice with zero base failures. This covers the pinned guest assertions. It leaves other programs, cycle counts, and gameplay performance open.

## Instruction boundaries on Apple silicon

For the experimental worker, see [ARM64 instruction coverage and guard conditions](native-progress.md#arm64-execution-in-the-worker). The same architectural handlers service cache misses, exceptions and fallback execution.

[CPU issue and retirement](../../src/device/cpu.rs) share one path for instruction-cache hits, refills, prefetched words and uncached reads. Each decoded word carries its handler and register dependencies. The handler still checks guest mode at execution. A fetch fault enters the exception vector without retiring a word. Loads to register zero can still fill a line or fault. The CPU discards the result before an event can observe it.

The [NEC interrupt description](https://datasheets.chipdb.org/NEC/Vr-Series/Vr43xx/U10504EJ7V0UMJ1.pdf#page=199) and [Cause register](https://datasheets.chipdb.org/NEC/Vr-Series/Vr43xx/U10504EJ7V0UMJ1.pdf#page=171) guide the [exception path](../../src/device/exceptions.rs). A synchronous exception redirects the instruction in flight. An interrupt delivered after retirement already has the next PC, including any pending delay slot. Reusing the synchronous redirect flag here used to execute the first vector instruction twice. The regression increments a register on entry and checks EPC, BD, Count and Random for ordinary instructions and both branch outcomes.

Branches back to the same PC now fetch their delay slots. Reading a word from the next physical address could miss an instruction resident in the I-cache or hide a translation fault across a page boundary. The old jump to an event deadline also changed Random and the number of instructions actually issued. Busy loops can therefore cost more host time. The [signed doubleword divide](../../src/device/cpu_instructions.rs) uses native 64-bit quotient and remainder, with explicit zero-divisor handling and wrapping overflow. It retains the guest latency.

A [cache transfer](../../src/device/cache.rs) can use one [synchronized range](../../src/device/rdram.rs) for an aligned line wholly inside installed RDRAM. It checks all 32 instruction bytes or 16 data bytes against pending RDP writes, preserves per-beat rounding and waits for buffered writes. MMIO, missing memory and MI repeat writes retain ordered word handlers. Instruction lookahead checks renderer ownership without charging another guest read. The [native bus model](native-bus.md) shows how a competing SP transfer can change individual words during a refill. The [measurement notes](vr4300-measurements.md) separate interpreter timing, player cadence and save interchange.

## Failure groups at 3bc4a19

The [tracked base fingerprint](../../macOS/Tests/nemu-base.json) identifies [nemu64-test](https://github.com/thelemmy/nemu64-test/tree/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests) at `4e5d72c`. At 3bc4a19 the same guest image and test manifest reported **2,802 passes and 1,887 failures out of 4,689**. The full result is local. Only the aggregate is recorded here.

| Disjoint group from the full result | Failures | First question |
| --- | ---: | --- |
| Names starting with `COP1 C.` | 576 | Do NaN signaling and FCSR state differ when predicate bit 3 changes? |
| Other names starting with `COP1` | 1,083 | Which inputs first diverge in result bits, cause, flags or trapping? |
| Two 64-bit TLB cases below | 62 | Does the original virtual address reach the exception handler? |
| Three `cart_memory: DMA CART -> RDRAM` cases | 61 | What happened to guard bytes and both post-transfer addresses? |
| Remaining names | 105 | Split randomized operations, branch delay and other cases before assigning causes. |

The 142 distinct failing names are labels for groups of assertions. The `COP1` prefix accounts for **1,659 failures (87.9%)**. Some randomized floating-point cases have other names. These counts do not measure the number of defects, instruction frequency, gameplay severity or potential speedup.

To repeat the grouping, follow [the existing guest workflow](../../macOS/Development.md) with an unused `--output` path for the full report. Verify all baseline fields. The failure fingerprint is SHA-256 of the UTF-8 encoding of Python's `json.dumps(report["failures"], sort_keys=True)`. Sum the counts in `by_test`, rather than counting keys. Compare full failure IDs between builds. The compact fingerprint alone cannot explain a change. The [runner](../../macOS/Tests/accuracy.py) distinguishes a new failure from an improvement when given a full reference.

## COP1 comparison case

Two predicates agree on ordinary equality. Which inputs produce different exception behavior?

1. Start with the [NEC VR4300 manual](https://n64brew.dev/wiki/File:VR4300-Users-Manual.pdf), chapter 8, for the floating-point registers, FCR31 and exception model. Use [N64brew's comparison table](https://n64brew.dev/wiki/COP1#Comparisons) and [raw encoding notes](https://n64brew.dev/wiki/COP1#Floating_Point_Numbers) for console-specific cases. The quiet/signaling NaN convention differs from modern IEEE interchange formats. Construct test operands from bits before the host can quiet a NaN.
2. In [Cartello's dispatcher](../../src/device/cop1.rs) follow `C.EQ` and `C.SEQ` to [`c_cond`](../../src/device/fpu_instructions.rs). The function maps unordered, equal and less to bits 0–2. Its explicit write updates the condition bit. The corrected implementation uses bit 3 and both raw NaN classes to decide whether to signal Invalid before committing the condition. Control-register writes elsewhere have their own exception logic.
3. The [guest comparison tests](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/cop1/compares.rs) inspect more than the boolean result. In the pre-change output the eight low-half predicates each had 26 failures and the eight high-half predicates each had 46. This is consistent with a signaling difference. It cannot attribute all 576 failures to one missing check.
4. Run the following experiment in both single and double precision with distinct source registers. Set the previous condition bit to both values. Toggle Invalid enable independently of accrued flags. Read FCSR immediately after a normal result or in the exception handler, before another FP instruction changes it.

| Input pair | Contrast to check in `C.EQ` and `C.SEQ` |
| --- | --- |
| Equal finite values, opposite signed zero, unequal finite values | Same equality result. Check previous cause bits independently of sticky flags. |
| Quiet NaN in each operand position | Both are unordered. The signaling predicate requests Invalid. |
| Signaling NaN in each position | Both request Invalid. Separate disabled exception handling from a trap. |
| Infinity, smallest normal, subnormal | Establish controls and resolve special cases against the guest tests. Avoid importing arithmetic rules into comparisons. |

Record operand bit strings, opcode, status `CU1` and `FR`, FCSR before and after, CP0 Cause, EPC and delay-slot flag. Check that a trapped instruction commits only the architecturally allowed state. Extend to all 16 predicates after the pair is understood. **Acceptance** requires every intended case to agree on condition, flags, cause and exception path, without new guest failures.

### Other floating-point cases

- [Full and half register mode tests](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/cop1/full_vs_half_mode.rs) and [the register map](https://n64brew.dev/wiki/COP1#Full_Mode_vs_Half_Mode) help separate register aliasing from arithmetic. Seed both halves of an even/odd pair with different patterns. Exercise transfers, toggles and destination preservation independently.
- Use [randomized tests](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/cop1/randomized.rs) to find seeds. Minimize to one operation and raw operands. Confirm rounding mode, flush mode, inexact, underflow, overflow and unimplemented-operation handling. A host result alone cannot specify FCSR.
- [Reality Development Kit COP1 tests](https://github.com/n64brew/realitydevkit/blob/db6698d2dcf744353053bdfde152761b6e0e3275/tests/test_cop1.c) provide a smaller software cross-check. [Berkeley SoftFloat](https://www.jhauser.us/arithmetic/SoftFloat.html) can check ordinary arithmetic in isolation. Resolve NaN classification, unimplemented operations and VR4300 trap semantics separately before considering any runtime dependency.

## Translation and exception priority

Read [virtual and physical maps](https://n64brew.dev/wiki/Memory_map), the VR4300 manual's address translation and exception chapters, then the [64-bit guest cases](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/tlb64/exceptions.rs). In the saved result `LW TLB Miss or Address Exception (64 bit addressing mode)` had 34 failures and `TLB: Expect TLB miss on R mismatch (64 bit addressing mode)` had 28. Other TLB tests are outside that subtotal.

Follow [segment selection and alignment](../../src/device/memory.rs), [TLB lookup](../../src/device/tlb.rs) and [fault handling](../../src/device/exceptions.rs) in that order. A zero-extended address with bit 31 set can be mapped in extended mode, even when the sign-extended version bypasses translation. The old low-word lookup lost this distinction.

- Probe and translation compare the region and masked VPN2. A global entry ignores the ASID. Three host lookup tables cache successful fetches, loads and stores separately. Each has 16 slots keyed on the entire virtual page and ASID. A load hit cannot grant write permission. All three clear on TLB writes and disk restore. Misses consult the same [32 guest entries](https://n64dev.org/p/U10504EJ7V0UMJ1.pdf#page=106).
- [Legacy saves](../../src/device/tlb/legacy.rs) store separate read and write maps indexed by the low virtual address. Overlapping regions and ASIDs make their write order significant. The live core tracks those edits as ranges and expands them in sorted page order when writing a state. The decoder accepts unordered maps from older versions.
- An unmatched address selects the normal or extended refill vector. Invalid pages, clean-page stores and faults under EXL use the general vector. Capture BadVAddr, EntryHi, Context and XContext together. The [privilege matrix](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/privilege/mod.rs) includes noncanonical upper bits in 32-bit user mode.
- [Reverse-endian cases](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/endian_re/mod.rs) exercise both instruction fetch and data access. Translate and check alignment first. Select the physical lane within the doubleword by XOR with 7, 6, 4 or 0 for widths 1, 2, 4 or 8. A failed access must still report the original fault address.

### Checks for future translation changes

- Hold the low word fixed. Change the upper address to another legal mapped region for the selected mode, then to an illegal address. Start with one valid mapping and no global bit. Check the address exception versus miss, exception vector, `BadVAddr`, `EntryHi`, `Context`, `XContext`, EPC and BD.
- Vary ASID, global bit, even/odd page, page mask, valid and dirty bits separately. Include a store modification fault. Test a direct-mapped address as a bypass control. Keep the original address available until exception state is complete.
- Exercise [cross-page instruction fetch](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/tlb/cross_page_exec.rs) and a delay slot across a boundary. A lookup optimization must also survive remapping and state restore. Check [CP0 writes](../../src/device/cop0.rs) before changing the cached translation representation.

## Nested branches

Use the [jump matrix](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/jumps/jump_delay_matrix.rs), [conditionals](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/jumps/conditionals.rs) and [exception probes](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/jumps/delay_slot_exceptions.rs) with [CPU retirement](../../src/device/cpu.rs). If a jump at `0x1000` targets `0x2000` and a JAL at `0x1004` targets `0x3000`, execution visits `0x1000 → 0x1004 → 0x2000 → 0x3000`. The link is `0x2004`. A trap at `0x2000` sets Cause.BD and records `0x1004` in EPC. Subtracting four from the trap address would give the wrong origin.

The origin lives in the running CPU and rewind copy. [Disk saves](../../src/savestates.rs) keep the existing schema. If a manual save coincides with a nonsequential delay slot, it stays pending until a field boundary where the origin can be reconstructed. Ordinary slots and old states use the sequential fallback.

## Timing work

The [pinned timing guest](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/timing/mod.rs) went from **630 to 1,616 passes out of 1,616**. All 4,689 base cases still pass. The [timing fingerprint](../../macOS/Tests/nemu-timing.json) fixes the guest revision, image and test names. Run the [development checks](../../macOS/Development.md) before comparing results from a different build.

| Formerly failing timing cases | Count | What changed |
| --- | ---: | --- |
| COP1 instructions, double and single precision | 253 + 230 | Select issue interval from the operand class, precision and operation. |
| CPU register dependencies | 220 | Charge one clock for an immediate consumer of a load or CP0 transfer. Ignore writes to register zero. |
| Exception timing | 135 | Distinguish decode, execution and interrupt entry costs. Account for ERET separately. |
| COP1 register dependencies | 75 | Check encoded source fields for floating-point results, loads, moves and stores. |
| Other timings | 73 | Account for annulled slots, Count, Random, cache operations, writes and refills. |

**Issue and completion.** [CPU dispatch](../../src/device/cpu.rs) charges one clock per instruction. [COP1](../../src/device/fpu_instructions.rs) adds the remaining clocks. For example, a normal single-precision multiply with two nonzero fractions takes five clocks including issue. A power-of-two operand shortens it to two. A dependent instruction can add another clock in either case. Zero, subnormal, infinity and NaN inputs take short paths. Check destination bits and FCSR alongside elapsed Count. In particular, word conversion overflow between 2³¹ and 2³² still pays the full rounding cost. The [CP0 model](../../src/device/cop0.rs) advances Random once per issued instruction, even across long arithmetic operations. Count advances at half CPU frequency. Writes to Count rebase outstanding bus and event deadlines.

**Public player memory estimates.** The [write buffer](../../src/device/memory.rs) tracks four completion times. An uncached RDRAM doubleword takes one entry and two bus beats. RAM changes immediately so DMA and saved memory see the bytes. A full buffer stalls the next store. SYNC, uncached reads, MMIO writes and cache transfers wait for completion. The [refill model](../../src/device/rdram.rs) charges five extra clocks once per 16-byte data line and one more during VI scanout. Uncached word reads in the active 1 MiB VI bank add three clocks. These values approximate the aggregate [cache measurements](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/timing/cache.rs). Row selection, refresh and exact arbitration remain open. The [native worker](native-bus.md#early-restart) uses the first-word observation to start a partial line, defers posted writes until the bus delivers them and arbitrates CPU access against SP, video, audio, serial, cartridge and raster traffic. Its [row tracker](native-bus.md#row-state-and-horizontal-refresh) models dirty replacements and horizontal refresh separately from the public estimates. Measure host speed and gameplay separately.

**Instruction visibility.** The [cycle guest](../../macOS/Tests/nemu-cycle.json) improved from 0/9 to **9/9**. [Self-modifying code](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/cache/icache.rs) can execute a word already decoded before invalidation. [Instruction fetch](../../src/device/cache.rs) retains the old line when a buffered write overlaps either of the next two fetches, or a data-cache writeback overlaps the next fetch. CTC1 traps sample the following coprocessor selector for Cause.CE. Lookahead covers the direct kernel segments and the current mapped page, without speculative MMIO or TLB exceptions. This is limited coverage of the pipeline.

**States.** Pending register dependencies, forwarding, prefetched bytes and write deadlines are transient. Cloning the running device retains them. Disk loads start with empty transient state so the existing serialized layout remains readable in both directions. An immediate instruction-level replay across a disk restore can differ within that short window.

### CP0 hazards and timer state

The [pinned guest](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/Cargo.toml) enables the base tests by default. Adding `--features cop0hazard` passes **5/5 hazards and 4,689/4,689 base cases**. The [combined fingerprint](../../macOS/Tests/nemu-base-cop0hazard.json) records the image, ordered names and section counts. The software-interrupt assertions depend on timer state left behind by earlier tests.

| Configuration | Native development worker | Public player |
| --- | ---: | ---: |
| Default base plus hazards | 4,689 + 5 passed | 4,689 + 5 passed |
| Original standalone hazards | **5/5** | **3/5** |
| [Timer handoff](../../macOS/Tests/timer_handoff.rs) including the programmed-zero assertion | **5/6** | **6/6** |
| Standalone diagnostic with Compare acknowledgement | 5/5 | 5/5 |

**Why the results differ.** The [Count forwarding guest](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/cop0/mod.rs) writes values up to `0xffffffff`. The boot code writes zero to Cause, Count and Compare at `0xa400006c`, `0xa4000070` and `0xa4000074`. When Count rolls through zero the public player latches IP7. Restoring Count preserves the latch. In the [combined suite](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/testlist.rs) the intervening [Compare tests](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/cop0/compare.rs) acknowledge it. The standalone suite goes directly to [software interrupts](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/exception_instructions/mod.rs). SoftwareInterrupt1 and SoftwareInterrupt12 observe Cause `0x8100` where they expect `0x0100`.

The [pinned ares timer](https://github.com/ares-emulator/ares/blob/0aafd85789215e84e1e43415c07d4c88461b7899/ares/n64/cpu/cpu.cpp#L102-L106) requires an upward crossing from below the target. Zero has no smaller unsigned predecessor. The [native worker](../../src/device/cop0.rs) keeps the modular event deadline for v1 interchange but skips latching a new interrupt at zero. An already pending IP7 survives. The [standalone clock](../../macOS/Native/clock.rs) likewise advances through zero without a new latch. This policy applies to every guest in the worker.

The [NEC manual](https://datasheets.chipdb.org/NEC/Vr-Series/Vr43xx/U10504EJ7V0UMJ1.pdf#page=165) distinguishes cold reset from a programmed timer. The [timer description](https://n64dev.org/p/U10504EJ7V0UMJ1.pdf#page=354) specifies equality and the [Compare write](https://n64dev.org/p/U10504EJ7V0UMJ1.pdf#page=165) acknowledges the interrupt. Only IP0 and IP1 are software-writable in [Cause](https://n64dev.org/p/U10504EJ7V0UMJ1.pdf#page=171). A console trace is still needed to settle zero at rollover. The public player retains the equality model.

**Preserved conflicting test.** The unchanged [handoff guest](../../macOS/Tests/timer_handoff.rs) explicitly requires the programmed-zero interrupt to be pending across the Count restore. Its additional assertion fails on the worker. All five original assertions pass. Keep the existing source, digest and failure visible. To reproduce, run `python3 -B macOS/Tests/native_assertions.py timer-cop0hazard` and separately `python3 -B macOS/Tests/accuracy.py cop0hazard --timer --baseline macOS/Tests/nemu-timer-cop0hazard.json`. Keep the local image `target/lab/timer-cop0hazard.z64` and any console capture outside Git.

**Independent positive control.** The [boundary checks](../../macOS/Native/boundaries.rs) create a real timer interrupt at Compare `0x40`, rewrite Count, and enable IP0 with IP7 masked. One instruction after raising IP0, check the general vector, exact EPC, Status `0x103` and Cause `0x8100`. Clearing IP0 leaves `0x8000`. Only the subsequent Compare write clears it. The public [Postcard regression](../../src/device/cop0.rs) preserves both a scheduled and a pending timer at four target values.

The [guest probe](../../macOS/Tests/timer_probe.py) now records twelve observations in the guest framebuffer. Each row below matched fresh pinned ares boots at 4 and 8 MiB, three per size. A failed control, unstable result, incomplete capture or mismatch exits nonzero.

| Observations | Both ares and native worker |
| --- | --- |
| Boot Compare and initial IP7 | Both zero |
| Programmed zero, Count restore and Compare acknowledgement | Clear throughout |
| Nonzero match and Count restore | IP7 remains set |
| Raise IP0, clear IP0, acknowledge Compare | `0x8100`, `0x8000`, zero |
| Cross zero, reach positive Compare, acknowledge | Set then clear |

For the earlier diagnostic, run `python3 -B macOS/Tests/accuracy.py cop0hazard --isolated --baseline macOS/Tests/nemu-isolated-cop0hazard.json`. The build applies the [Count cleanup patch](nemu-count-hazards.patch) to a disposable copy of the pinned guest. It checks whether IP7 was already pending on entry. After restoring Count, it acknowledges only a newly observed timer request by writing the same Compare value. All assertions and the timed assembly stay unchanged. This diagnostic passes 5/5. Keep it separate from the unmodified regression images and their fingerprints.

## Cache, RDRAM and clocks

| Question | Starting evidence | Smallest useful check |
| --- | --- | --- |
| Can CPU stores be observed by DMA and vice versa? | [D-cache instructions](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/cop0/dcache_cache.rs), [RDK cache tests](https://github.com/n64brew/realitydevkit/blob/db6698d2dcf744353053bdfde152761b6e0e3275/tests/test_cache.c), [SDK invalidation](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/n64man/os/osInvalDCache.htm) | Write via a cached alias, inspect an uncached alias, write back, DMA new bytes, invalidate and reread. Vary partial line endpoints. |
| Does code fetch see modified instructions? | [I-cache guest test](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/cop0/icache_functional.rs), [Cartello cache](../../src/device/cache.rs) | Modify a generated instruction through the data path. Distinguish writeback from instruction-cache invalidation. |
| Are loads, stores and SP transfers assigned plausible guest costs? | [Systembench](https://github.com/rasky/n64-systembench/blob/845635c68c759c92595edaf5369e76332ebb321d/src/main.c), [assembly timing](https://github.com/pdrome/n64-asm-timing), [SysAD](https://n64brew.dev/wiki/SysAD_Interface) | Preserve instruction ordering, counter units, alignment and cache conditions. Measure loop overhead. Cross-check the assumptions in [memory](../../src/device/memory.rs) and [SP DMA](../../src/device/rsp_interface.rs). |
| Is a failure a memory alias or a bus timing issue? | [RDRAM](https://n64brew.dev/wiki/RDRAM), [RI](https://n64brew.dev/wiki/RDRAM_Interface), [n64memtest](https://github.com/rasky/n64memtest), [RDRAM code](../../src/device/rdram.rs) and [RI code](../../src/device/ri.rs) | Use bounded synthetic patterns under base and expanded RAM. Compare contents before adding contention. A memory stress utility cannot establish precise bus latency. |
| Does Count/Compare fire and clear in the expected order? | [CP0 Compare test](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/cop0/compare.rs), [event scheduler](../../src/device/events.rs), [MI](../../src/device/mi.rs) | Set an imminent compare, record the interrupt source, acknowledge it, then repeat across wrap. Separate the CPU timer from RCP interrupt lines. |

For PI, the three original failure counts were 12 misaligned, 12 crossing a page and 37 ending at a page. See the [hardware capture analysis](pi-dma.md). For CPU edge cases use [VR4300 implementation notes](https://n64brew.dev/wiki/VR4300) to design targeted checks for loads, multiplication and sign extension. For unusual nested delay slots distinguish observed silicon behavior from portable MIPS rules.

Guest ticks, RCP work, VI fields, application frames and host milliseconds are separate quantities. A faster Apple silicon implementation must preserve the guest ordering established above. Use [the candidate-only runner](../../macOS/Tests/compare_runs.py) only after correctness checks.
