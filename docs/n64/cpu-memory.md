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

The [CPU decoder](../../src/device/cpu.rs) defers the [COP0 access check](../../src/device/cop0.rs) until execution. A cached instruction may run under a new privilege level after ERET. Without that check a user-mode MFC0 could fall through into unrelated memory, which surfaced as an exception storm during the comparison work.

[Row-by-row guest tests](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/cop1/mod.rs) and [randomized cases](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/cop1/randomized.rs) check the arithmetic path. Guest causes are replaced per operation. Disabled exceptions accrue sticky flags. A trap preserves the destination. MOV preserves raw data and FCSR. Scalar arithmetic uses a scoped Apple silicon FPCR and FPSR around the native instruction. The core handles console-specific NaN encodings, tiny inputs and results, and conversion limits separately. State restoration uses the saved guest FCSR without changing the thread's floating-point control register.

The public helper ran twice with zero base failures. This covers the pinned guest assertions. It leaves other programs, cycle counts, and gameplay performance open.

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

- Probe and translation compare the region and masked VPN2. A global entry ignores the ASID. The read and write caches key on the entire virtual page and ASID and are cleared on TLB writes. The serialized page maps remain for older readers. Current builds resolve cache misses from the 32 entries.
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

**Memory estimates.** The [write buffer](../../src/device/memory.rs) tracks four completion times. An uncached RDRAM doubleword takes one entry and two bus beats. RAM changes immediately so DMA and saved memory see the bytes. A full buffer stalls the next store. SYNC, uncached reads, MMIO writes and cache transfers wait for completion. The [refill model](../../src/device/rdram.rs) charges five extra clocks once per 16-byte data line and one more during VI scanout. Uncached word reads in the active 1 MiB VI bank add three clocks. These values approximate the aggregate [cache measurements](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/timing/cache.rs). Row selection, refresh and exact arbitration remain open. Measure host speed and gameplay separately.

**Instruction visibility.** The [cycle guest](../../macOS/Tests/nemu-cycle.json) improved from 0/9 to **9/9**. [Self-modifying code](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/cache/icache.rs) can execute a word already decoded before invalidation. [Instruction fetch](../../src/device/cache.rs) retains the old line when a buffered write overlaps either of the next two fetches, or a data-cache writeback overlaps the next fetch. CTC1 traps sample the following coprocessor selector for Cause.CE. Lookahead covers the direct kernel segments and the current mapped page, without speculative MMIO or TLB exceptions. This is limited coverage of the pipeline.

**States.** Pending register dependencies, forwarding, prefetched bytes and write deadlines are transient. Cloning the running device retains them. Disk loads start with empty transient state so the existing serialized layout remains readable in both directions. An immediate instruction-level replay across a disk restore can differ within that short window.

### CP0 hazards and timer state

The [pinned guest](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/Cargo.toml) enables the base tests by default. Adding `--features cop0hazard` passes **5/5 hazards and 4,689/4,689 base cases**. The [combined fingerprint](../../macOS/Tests/nemu-base-cop0hazard.json) records the image, ordered names and section counts. The previous player produced the same result. The difference comes from test setup.

| Configuration | Timer state before the software interrupt | Result |
| --- | --- | --- |
| Upstream base plus hazards | The [test order](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/testlist.rs) puts the [Compare tests](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/cop0/compare.rs) after Count wrap. They write Compare and clear IP7. | 5/5 |
| Original standalone hazards | Compare stays at zero. Count wraps and IP7 stays pending after Count is restored. | 3/5 |
| Standalone diagnostic with a Compare acknowledgment | Rewriting Compare to its existing value clears IP7 before the next test. | 5/5 |

The [Count forwarding test](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/cop0/mod.rs) writes values up to `0xffffffff`. A diagnostic trace showed Cause bit 15 still set after restoring Count. The [VR4300 timer](https://n64dev.org/p/U10504EJ7V0UMJ1.pdf#page=354) sets IP7 on equality. A [Compare write](https://n64dev.org/p/U10504EJ7V0UMJ1.pdf#page=165) acknowledges it. Only IP0 and IP1 are software-writable in [Cause](https://n64dev.org/p/U10504EJ7V0UMJ1.pdf#page=171). Masking the timer blocks delivery while leaving the pending bit visible.

The [software interrupt tests](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/exception_instructions/mod.rs) check the entire Cause register. In the standalone guest, `SoftwareInterrupt1 (enabled, hazard)` and `SoftwareInterrupt12 (enable and disable after one nop)` read `0x8100` instead of `0x0100`. Both exact EPC checks pass when the timer is acknowledged. The [native regression](../../src/device/cop0.rs) executes both timer states and checks immediate cancellation and delivery after a NOP. The base-plus-hazards and original standalone images use unmodified upstream sources. These are emulator results. A physical console capture of Cause across the Count restore would independently verify the sequence.

Run `python3 -B macOS/Tools/setup.py cop0hazard`, then `python3 -B macOS/Tests/accuracy.py cop0hazard --isolated --baseline macOS/Tests/nemu-isolated-cop0hazard.json`. The build applies the [Count cleanup patch](nemu-count-hazards.patch) to a disposable copy of the pinned guest. It checks whether IP7 was already pending on entry. After restoring Count, it acknowledges only a newly observed timer request by writing the same Compare value. All assertions and the timed assembly stay unchanged. This diagnostic passes 5/5. Keep it separate from the unmodified regression images and their fingerprints.

## Cache, RDRAM and clocks

| Question | Starting evidence | Smallest useful check |
| --- | --- | --- |
| Can CPU stores be observed by DMA and vice versa? | [D-cache instructions](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/cop0/dcache_cache.rs), [RDK cache tests](https://github.com/n64brew/realitydevkit/blob/db6698d2dcf744353053bdfde152761b6e0e3275/tests/test_cache.c), [SDK invalidation](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/n64man/os/osInvalDCache.htm) | Write via a cached alias, inspect an uncached alias, write back, DMA new bytes, invalidate and reread. Vary partial line endpoints. |
| Does code fetch see modified instructions? | [I-cache guest test](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/cop0/icache_functional.rs), [Cartello cache](../../src/device/cache.rs) | Modify a generated instruction through the data path. Distinguish writeback from instruction-cache invalidation. |
| Are loads, stores and SP transfers assigned plausible guest costs? | [Systembench](https://github.com/rasky/n64-systembench/blob/845635c68c759c92595edaf5369e76332ebb321d/src/main.c), [assembly timing](https://github.com/pdrome/n64-asm-timing), [SysAD](https://n64brew.dev/wiki/SysAD_Interface) | Preserve instruction ordering, counter units, alignment and cache conditions. Measure loop overhead. Cross-check the assumptions in [memory](../../src/device/memory.rs) and [SP DMA](../../src/device/rsp_interface.rs). |
| Is a failure a memory alias or a bus timing issue? | [RDRAM](https://n64brew.dev/wiki/RDRAM), [RI](https://n64brew.dev/wiki/RDRAM_Interface), [n64memtest](https://github.com/rasky/n64memtest), [RDRAM code](../../src/device/rdram.rs) and [RI code](../../src/device/ri.rs) | Use bounded synthetic patterns under base and expanded RAM. Compare contents before adding contention. A memory stress utility cannot establish precise bus latency. |
| Does Count/Compare fire and clear in the expected order? | [CP0 Compare test](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/cop0/compare.rs), [event scheduler](../../src/device/events.rs), [MI](../../src/device/mi.rs) | Set an imminent compare, record the interrupt source, acknowledge it, then repeat across wrap. Separate the CPU timer from RCP interrupt lines. |

For PI, the three original failure counts were 12 misaligned, 12 crossing a page and 37 ending at a page. See the [hardware capture analysis](pi-dma.md). For CPU edge cases use [VR4300 implementation notes](https://n64brew.dev/wiki/VR4300) to design targeted checks for loads, multiplication and sign extension. For unusual nested delay slots distinguish observed silicon behavior from portable MIPS rules.

Guest ticks, RCP work, VI fields, application frames and host milliseconds are separate quantities. A faster Apple silicon implementation must preserve the guest ordering established above. Use [the paired runner](../../macOS/Tests/compare_runs.py) only after correctness checks.
