# Cartridge DMA on a real console

[Research index](README.md) · [CPU and memory](cpu-memory.md) · [I/O](io.md)

**The small case to preserve is an eight-byte read at offset six, followed by another eight-byte read using only the length register.** The original code matched the first two bytes in RAM but advanced to the wrong cartridge address. A test that stops after checking the first buffer will miss this.

## Evidence and scope

[Rasky's PI DMA project](https://github.com/rasky/n64_pi_dma_test/blob/fea460b063f6f3069c67ff8c6c200455f2224db0/README.md) identifies its reference files as console captures. The review checked the [generator](https://github.com/rasky/n64_pi_dma_test/blob/fea460b063f6f3069c67ff8c6c200455f2224db0/pi_dma_test.c), [counter input](https://github.com/rasky/n64_pi_dma_test/blob/fea460b063f6f3069c67ff8c6c200455f2224db0/filesystem/counter.dat) and all [64 capture files](https://github.com/rasky/n64_pi_dma_test/tree/fea460b063f6f3069c67ff8c6c200455f2224db0/data) against the pinned Git tree. Hardware provenance comes from the author. The project does not provide a complete console revision and acquisition history here. The [N64brew transfer model](https://n64brew.dev/wiki/Parallel_Interface#DMA_Transfers) links to the same work. Count them as one evidence family.

The local comparison below models [Cartello at 3bc4a19](https://github.com/PowerBeef/Cartello/tree/3bc4a194c01ea983519c7f0ab5ae23fc9b5d72eb) by reading [PI register handling](../../src/device/pi.rs) and [the ROM copy loop](../../src/device/cart/rom.rs). It assumes ordinary ROM, unmodified source bytes, full register writes, an initially clean buffer and guest byte order. The historical calculation below is independent of the compiled regression described later in this chapter.

## What the files measure

- Start the 512-byte destination window at physical `0x00300780` with every byte set to `AA`. The source starts at the test counter file. For each even offset `0x00…0x7E` issue one PI cartridge-to-RDRAM transfer of length `n` by writing `n − 1` to `PI_WR_LEN`.
- The files span page offsets `0x780…0x7FE`. The distance to the next 2 KiB boundary ranges from 128 down to 2 bytes. The generator loop uses `sz < 384`. **Sizes 1 through 383** agree with the file sizes, even though the [wiki summary](https://n64brew.dev/wiki/Parallel_Interface#DMA_data_dumps) mentions 384.
- Each record is 1,040 bytes. Bytes 0–511 are the first buffer. Bytes 512–515 are two timing values, excluded here. Bytes 516–527 are big-endian destination offset, source offset and length-register readback after the first transfer. Bytes 528–1039 are the buffer after writing only `PI_WR_LEN = 7`. The second transfer reuses the updated addresses.
- The source is two repetitions of byte values 0–255. A byte identical to the sentinel can hide a write. Compare registers as well, and use a second sentinel in new fixtures.

## What differed at 3bc4a19

Across 64 × 383 = **24,512** input pairs, the static model differed in at least one checked field on **18,849** pairs. This is a deliberately concentrated boundary sweep. The result gives no estimate of gameplay impact or of all PI transfers.

| Observable | Pairs with differences |
| --- | ---: |
| First 512-byte buffer | 15,780 |
| RDRAM address after the first transfer | 2,015 |
| Cartridge address after the first transfer | 6,144 |
| Length register after the first transfer | 372 |
| Complete buffer after the second transfer | 18,849 |
| All five checks agree | 5,663 |

The categories overlap. The last buffer includes the first copy. **3,069** records agree on the initial buffer yet differ after the follow-up. No timing comparison was made.

### A minimal counterexample

Use [the 0x786 capture](https://github.com/rasky/n64_pi_dma_test/blob/fea460b063f6f3069c67ff8c6c200455f2224db0/data/pidma_ram786_rom0.log), record 8, at file offset `7 × 1040`. Offsets below are relative to the start of each test buffer or counter file. Numbers in the byte columns are hexadecimal.

| After requesting 8 bytes at offset 6 | Bytes at 6–7 | Next RAM offset | Next source offset | Length readback | Bytes at 8–15 after follow-up |
| --- | --- | ---: | ---: | --- | --- |
| Console capture | `00 01` | 8 | 8 | `0x79` | `08 09 0A 0B 0C 0D 0E 0F` |
| Cartello source model | `00 01` | 8 | 2 | `0x7F` | `02 03 04 05 06 07 08 09` |

In the original `dma_write`, subtracting the low three bits of the destination reduces the transfer length from eight bytes to two. Cartello then advances the cartridge address by those same two bytes. In `read_regs` both length registers return a constant. The evidence suggests tracking source consumption, modified RAM, address progression and readback separately. It does not establish the exact circuitry or justify one correction for both DMA directions.

A second useful pair is [offset 0x7FE](https://github.com/rasky/n64_pi_dma_test/blob/fea460b063f6f3069c67ff8c6c200455f2224db0/data/pidma_ram7fe_rom0.log) with length 8. The two bytes before the page boundary keep their sentinels. The six starting at the boundary become `02 03 04 05 06 07`. [Offset 0x780](https://github.com/rasky/n64_pi_dma_test/blob/fea460b063f6f3069c67ff8c6c200455f2224db0/data/pidma_ram780_rom0.log) with length 8 is the aligned control.

## Reproduce the static review

The following is the complete Python calculation. Supply the root of a separate, unchanged checkout of [revision fea460b](https://github.com/rasky/n64_pi_dma_test/blob/fea460b063f6f3069c67ff8c6c200455f2224db0/README.md) as its only argument. It reads the data files without building or executing code from the source project. It intentionally freezes the Cartello logic at the revision above. For later changes use the actual core.

```python
from collections import Counter
from pathlib import Path
import struct
import sys

root = Path(sys.argv[1])
source = (root / "filesystem/counter.dat").read_bytes()
assert source == bytes(range(256)) * 2

def transfer(buf, dst, src, size):
    n = size + int(size >= 127 and size % 2 == 1)
    if n <= 128:
        n = max(0, n - (dst & 7))
    buf[dst:dst+n] = source[src:src+n]
    return (dst + n + 7) & ~7, (src + n + 1) & ~1

counts = Counter()
for off in range(0, 128, 2):
    raw = (root / f"data/pidma_ram{0x780 + off:x}_rom0.log").read_bytes()
    assert len(raw) == 383 * 1040
    for size in range(1, 384):
        row = raw[(size-1)*1040:size*1040]
        ref_dst, ref_src, ref_len = struct.unpack_from(">III", row, 516)
        buf = bytearray([0xaa] * 512)
        dst, src = transfer(buf, off, 0, size)
        diff = dict(first=buf != row[:512], dram=dst != ref_dst,
                    cart=src != ref_src, length=0x7f != ref_len)
        transfer(buf, dst, src, 8)
        diff["followup"] = buf != row[528:]
        counts.update(diff)
        counts["any"] += any(diff.values())
        counts["rows"] += 1

print(dict(counts))
```

## Compiled core regression

The headless register tests reproduced all 18,849 original mismatches in the compiled core. With the correction, all **24,512** records agree on the initial and final RAM windows and all three readbacks. All 61 previously failing cartridge DMA cases in the pinned guest pass too. This does not certify exact interrupt timing.

The [PI implementation](../../src/device/pi.rs) advances the cartridge by fetched halfwords. It accounts for a masked first block, an extra gap when a transfer starts in the last doubleword of a page and the short-transfer length readback. The RDP conflict check covers the destination span including holes. It runs once per nonempty transfer in the app. Headless tests omit that GPU call. The [ROM copy routine](../../src/device/cart/rom.rs) preserves untouched bytes and continues to honor overlay data. Save media and reverse transfers use their previous copy rules.

In the [isolated native worker](native-bus.md#when-a-dma-becomes-visible), the same address calculations produce spans. A granted beat copies only the bytes available at that point. The CPU can observe the prefix before completion. Reset discards the undelivered suffix and cancels the pending interrupt event. The synthetic boundary check covers reset, the first-buffer gap and a competing video fetch. Separate polling checks sample both live cursors during the first two buffers. In-flight values remain a hypothesis even when the result and relative completion timing agree.

Run `./macOS/build.sh test` for the small synthetic regressions. For the external sweep, set `CARTELLO_PI_CAPTURE` to the absolute path of the pinned project's `data` directory. From the Cartello checkout run the following in a Mac build shell with the usual Cargo cache.

```sh
export SDKROOT="$(xcrun --sdk macosx --show-sdk-path)"
export LIBCLANG_PATH="$(xcode-select -p)/Toolchains/XcodeDefault.xctoolchain/usr/lib"
export CARGO_TARGET_DIR="${TMPDIR%/}/cartello-$(pwd | cksum | cut -d' ' -f1)-xcode"
cargo test --locked --release --lib --no-default-features cartridge_dma_captures -- --ignored
```

To repeat the same sweep against the native worker, leave `CARTELLO_PI_CAPTURE` set and run `python3 -B macOS/Tests/native_pi.py`. The [runner](../../macOS/Tests/native_pi.py) stages a digest-checked copy in a temporary folder, builds the isolated worker and checks both memory sizes. It exercises the [grant and interrupt path](native-bus.md#when-a-dma-becomes-visible) as well as the transfer layout. The timing sweep evaluates the shared incremental cost calculation separately.

The optional test generates the input counter locally and reads the 64 capture files without running external code. It checks the 512-byte windows recorded by the original test. For a handful of long transfers the next write extends past that window. Bytes outside the capture cannot be verified against it.

## ROM transfer clocks

The ROM-to-RDRAM path now charges the configured halfword bus timing and a setup for every cartridge page touched, including a partial first page. The PI buffer drains separately. A full 128-byte buffer costs an estimated 28 RCP clocks. We model shorter drains as 12 clocks plus one per eight-byte beat, allowing the first block to end at a DRAM page boundary. This is an approximation. The [ares timing model](https://github.com/ares-emulator/ares/blob/master/ares/n64/pi/dma.cpp) also separates bus pages from buffer drains. The [N64brew description](https://n64brew.dev/wiki/Parallel_Interface#DMA_Transfers) covers block boundaries. The model retains interrupt jitter and leaves direct reads, SRAM, flash and reverse transfers on their existing paths.

The old extra charge per cartridge page missed most drains during long sequential reads. During a 1 MiB transfer with the standard settings, this changed how many times the RSP polled a semaphore before the CPU released it. One title subsequently overwrote a CPU instruction via ordinary SP DMA. Validate this change from a cold boot. Restoring an earlier state also restores any startup results and RAM contents it already contains.

The command above includes `cartridge_dma_captures_timing`. Add `--nocapture` after `--ignored` to see its summary. The [generator](https://github.com/rasky/n64_pi_dma_test/blob/fea460b063f6f3069c67ff8c6c200455f2224db0/pi_dma_test.c) sets domain 1 to 64, 18, 7 and 3, then records minimum and maximum Count ticks around DMA polling. For lengths 128 through 255, subtract the recorded minimum from the minimum for a transfer 128 bytes longer. This reduces the impact of fixed polling overhead.

The absolute address of the source file is missing. At destination offset zero, the additional time jumps by about 59 ticks when the longer transfer exceeds 352 bytes. That is consistent with one more cartridge page setup. We inferred a page boundary there and tested this hypothesis at the other 63 offsets. These 8,064 pairs had a median observed increment of 1,126 Count ticks. Median absolute model error was 3 ticks and the 95th percentile was 9. Assuming an aligned source instead gave 4 and 62 respectively. The address inference and measurements share one corpus. This checks the incremental cost under those bus settings, with no claim about absolute IRQ deadlines or other cartridges.

## Further investigations

1. Initialize synthetic ROM and RDRAM, bypass cache ambiguity with uncached reads, and exercise the guest-visible PI registers. Start with the aligned, misaligned and page-edge cases above. Check guard bytes before and after the window.
2. Read back both addresses and the length after completion. Acknowledge the PI interrupt, write only the next length and check the entire window again. Record busy and interrupt order separately. These files cannot establish the precise IRQ cycle.
3. Extend over offsets 0, 2, 4, 6 and lengths 1, 7, 8, 119, 121, 122, 126, 127, 128, 129 and 383 near and far from page ends. Keep cases beyond the corpus explicitly separate. Verify the [pinned guest assertions](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/cart_memory/dma.rs) independently.
4. Check CPU visibility and [RDP overlap handling](../../parallel-rdp/interface.cpp) before reducing the range passed to `check_rdram_write`. Preserve the layout of `Pi` and verify old states with DMA pending. Keep flash, SRAM and reverse transfers separate until measured.
5. Compare whole guest failure sets with [the accuracy workflow](../../macOS/Development.md). Keep third-party captures outside the tree. Record any contradictory hardware result with the board, cartridge, bus settings and test revision.
