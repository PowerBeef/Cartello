# Hardware interfaces, controllers and persistent data

[Research index](README.md) · [CPU and memory](cpu-memory.md) · [Graphics](rcp.md) · [Software](software.md)

## Start with the physical address

These are **physical base addresses**, abbreviated from the [memory map](https://n64brew.dev/wiki/Memory_map). Resolve CPU address translation first. An address below identifies a starting point, without implying all offsets are backed by registers or every access size behaves alike.

| Base | Interface and reference | Cartello entry point | State worth capturing |
| --- | --- | --- | --- |
| `0x00000000` | [RDRAM](https://n64brew.dev/wiki/RDRAM) | [rdram.rs](../../src/device/rdram.rs) | RAM size, byte order, aliases and last writer |
| `0x04000000` / `0x04001000` | [SP DMEM and IMEM](https://n64brew.dev/wiki/Reality_Signal_Processor) | [rsp_cpu.rs](../../src/device/rsp_cpu.rs) | Selected bank and wrap |
| `0x04040000` | [SP registers](https://n64brew.dev/wiki/Reality_Signal_Processor/Interface) | [rsp_interface.rs](../../src/device/rsp_interface.rs) | DMA active/pending, halt, break, signal bits |
| `0x04100000` / `0x04200000` | [DP command and span interfaces](https://n64brew.dev/wiki/Reality_Display_Processor/Interface) | [rdp.rs](../../src/device/rdp.rs) | List source, progress, stall, pending work |
| `0x04300000` | [MI](https://n64brew.dev/wiki/MIPS_Interface) | [mi.rs](../../src/device/mi.rs) | Pending bits, interrupt mask and CPU cause |
| `0x04400000` | [VI](https://n64brew.dev/wiki/Video_Interface) | [vi.rs](../../src/device/vi.rs) | Origin, width, line, field and interrupt |
| `0x04500000` | [AI](https://n64brew.dev/wiki/Audio_Interface) | [ai.rs](../../src/device/ai.rs) | Queued lengths, addresses and IRQ |
| `0x04600000` | [PI](https://n64brew.dev/wiki/Parallel_Interface) | [pi.rs](../../src/device/pi.rs) | Direction, bus timings, addresses and busy status |
| `0x04700000` | [RI](https://n64brew.dev/wiki/RDRAM_Interface) | [ri.rs](../../src/device/ri.rs) | Configuration, register readback |
| `0x04800000` | [SI](https://n64brew.dev/wiki/Serial_Interface) | [si.rs](../../src/device/si.rs) | Transfer direction, DMA and I/O busy, completion |
| `0x10000000` | [Game Pak ROM window](https://n64brew.dev/wiki/Game_Pak) | [rom.rs](../../src/device/cart/rom.rs) | Cartridge type, address masking, latched data |
| `0x1FC007C0` | [PIF RAM](https://n64brew.dev/wiki/PIF-NUS#RAM-based_communication_protocol) | [pif.rs](../../src/device/pif.rs) | 64-byte command area, channel progress and reply |

For an interrupt, follow device status → MI pending → mask → [CP0](../../src/device/cop0.rs) → [exception handling](../../src/device/exceptions.rs) → guest acknowledgment. Sample before and after masking, then again after acknowledgment. A pending request can survive a mask. Distinguish a missing signal from a guest message that was never delivered. See [event registration](https://github.com/n64decomp/libreultra/blob/1aca5c13ca041cef86f8dc194b727361dad9c09b/src/os/seteventmesg.c) and [receiving a message](https://github.com/n64decomp/libreultra/blob/1aca5c13ca041cef86f8dc194b727361dad9c09b/src/os/recvmesg.c).

## CPU bus accesses

Use these checks when a read after a write returns an unexpected word. They concern CPU transactions. [Cartridge DMA](pi-dma.md) has separate alignment rules.

| Address space | Observed behavior | Regression fixture |
| --- | --- | --- |
| Cartridge | The first shifted word stays latched while IO is busy. A synchronous read consumes it once, even at another address. Uncached byte offsets 2 and 3 sample the next word's upper half. | [Read lanes](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/cart_memory/mod.rs) and [write sequences](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/cart_memory/write.rs) |
| PIF RAM | SB and SH replace the entire word with the shifted register value. Initialize both neighboring words to a different pattern to check the boundary. | [PIF stores](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/pif_memory/mod.rs) |
| SP memory | An uncached SD writes only the upper word. Check that the next word retains its earlier value. | [SP memory](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/sp_memory/mod.rs) |
| RDRAM interface | The guest observes the same 64-byte register bank eight times in the first 512 bytes. Cartello seeds configuration, delay and RAS interval because it skips IPL initialization. | [RDRAM register sweep](https://github.com/thelemmy/nemu64-test/blob/4e5d72c7503639f60bd2d6268d6b09d7ee2f045b/src/tests/rdram/rdram_regs.rs) |

The register sweep describes post-boot reads. It leaves chip-specific initialization and write behavior open. Cartello also tests that consuming a PI latch leaves a pending DMA event scheduled.

## AI queue and the 8 KiB boundary

The [AI notes](https://n64brew.dev/wiki/Audio_Interface#Delayed-carry_hardware_bug) describe two queued buffers and an interrupt when a transfer starts. A buffer ending exactly at an 8 KiB boundary can displace the next address by `0x2000`. The explanation in terms of a delayed carry is a model. The observable is the next source address.

Three views of the same problem are particularly useful. [The SDK contract](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/n64man/os/osAiSetNextBuffer.htm) describes buffer submission. [A reconstructed implementation](https://github.com/n64decomp/libreultra/blob/1aca5c13ca041cef86f8dc194b727361dad9c09b/src/io/aisetnextbuf.c) subtracts `0x2000` on the next submission after such an end address. [Cartello's `do_dma` and `fifo_pop`](../../src/device/ai.rs) apply and clear a carry and raise the MI interrupt. A guest using the workaround can hide a missing hardware effect or expose double compensation.

1. Place distinct test bytes at the second source and at source plus `0x2000`. End the first transfer eight bytes before, exactly at and eight bytes after the boundary.
2. Repeat with a queued second transfer and with a drained queue. Record address, length, busy/full, IRQ assertion and acknowledgment. Compare raw register writes with a guest performing the SDK adjustment.
3. Check address and consumed byte counts before blaming the [Mac audio backend](../../src/ui/audio.rs). Test DAC rate and region separately. Use [the mixer example](https://github.com/n64brew/realitydevkit/tree/db6698d2dcf744353053bdfde152761b6e0e3275/examples/mixertest) for workload structure and [a game audio manager](https://github.com/n64decomp/perfect_dark/blob/169ed48bdcbfb3b568b028bd5bebb27680073514/src/lib/audiomgr.c) for refill policy. Keep test signals synthetic and inspect them as data.

## SI, PIF and Joybus

Start at [`osContStartReadData`](https://ultra64.ca/files/documentation/online-manuals/man-v5-1/n64man/os/osContStartReadData.htm) and [the controller read code](https://github.com/n64decomp/libreultra/blob/1aca5c13ca041cef86f8dc194b727361dad9c09b/src/io/contreaddata.c). Trace the outgoing command in RDRAM, the SI copy to PIF RAM, [Joybus framing](https://n64brew.dev/wiki/Joybus_Protocol), replies, the return copy and SI interrupt. Check the byte conversion at the RDRAM/PIF boundary separately from packet handling. Then compare [native input](../../src/ui/input.rs) with [guest controller state](../../src/device/controller.rs).

| Device | Evidence | Candidate fixture |
| --- | --- | --- |
| [Controller](https://n64brew.dev/wiki/Controller) | [Controller test](https://github.com/Ryzee119/n64_controller_test/blob/5cba2c2493dda9ee7f9aaded29410419d4e7f50e/README.md) and [RDK joypadtest](https://github.com/n64brew/realitydevkit/tree/db6698d2dcf744353053bdfde152761b6e0e3275/examples/joypadtest) | Neutral, signed axes, diagonals, simultaneous buttons, missing device and reconnect on each of four channels. Compare bytes before applying a dead zone. |
| [Controller Pak](https://n64brew.dev/wiki/Controller_Pak) | [Guest example](https://github.com/n64brew/realitydevkit/tree/db6698d2dcf744353053bdfde152761b6e0e3275/examples/cpakdemo), [host utility](https://github.com/n64brew/realitydevkit/blob/db6698d2dcf744353053bdfde152761b6e0e3275/tools/cpaktool/cpaktool.cpp), [mempak.rs](../../src/device/controller/mempak.rs) | The original Pak has 32 KiB. Test raw block access and filesystem allocation separately. Inspect only a disposable, correctly sized per-Pak image. |
| [Rumble Pak](https://n64brew.dev/wiki/Rumble_Pak) | [rumble.rs](../../src/device/controller/rumble.rs) | Accessory identification, on/off requests and disconnect. A host with no motor must still preserve guest replies. |
| [Transfer Pak](https://n64brew.dev/wiki/Transfer_Pak) | [TransferBoy reference](https://github.com/joeldipops/TransferBoy/blob/7c74c645c98fa8df8bd9e43f56e3c6b893cd8e59/docs/TransferPakReference.md), [adapter](../../src/device/controller/transferpak.rs) and [GB cart](../../src/device/controller/gbcart.rs) | Test adapter presence, absent cartridge, power and bank changes with a generated cartridge. Separate adapter windows from cartridge mapper state. |
| [Voice Recognition Unit](https://n64brew.dev/wiki/Voice_Recognition_Unit) | [vru.rs](../../src/device/controller/vru.rs) | Device identity and command sequencing with deterministic dummy input. Protocol notes alone cannot establish recognition fidelity. |
| Cartridge EEPROM | [Probe code](https://github.com/n64decomp/libreultra/blob/1aca5c13ca041cef86f8dc194b727361dad9c09b/src/io/conteepprobe.c) and [filesystem tests](https://github.com/n64brew/realitydevkit/blob/db6698d2dcf744353053bdfde152761b6e0e3275/tests/test_eepromfs.c) | Distinguish presence, capacity, busy replies and block limits from guest filesystem policy. EEPROM travels through Joybus while SRAM and FlashRAM use the cartridge bus. |

## Cartridge identity and compatibility

Use [ROM header](https://n64brew.dev/wiki/ROM_Header) and [metadata](https://n64brew.dev/wiki/ROM_Metadata) as distinct references. The [n64-tools catalog](https://github.com/n64-tools/n64-flashcart-menu-metadata/blob/1ac11a23a686855ab364b145027186f2f3060658/README.md) has 449 `metadata.ini` paths at the pinned revision. Several paths may refer to variants of one game. Each save mapping needs separate verification. It also contains [unsorted material](https://github.com/n64-tools/n64-flashcart-menu-metadata/tree/1ac11a23a686855ab364b145027186f2f3060658/to_sort). The [flashcart menu](https://github.com/n64brew/N64FlashcartMenu) is a separate project. Treat conflicts as questions for synthetic probes. Avoid automatic save-type overrides or importing descriptions and artwork.

- [Storage](../../src/ui/storage.rs) interprets an `ED` header convention as well as game-specific rules. Preserve the existing hash and paths. Test two revisions sharing a short ID and two regional variants. Keep title metadata independent of storage selection. An unknown type or inconsistent header deserves an explicit negative test on disposable data.
- [SummerCart64 register layout](https://github.com/Polprzewodnikowy/SummerCart64/blob/a1e7996d2cbece686820a5c785029c68514f17b0/docs/01_memory_map.md) and [commands](https://github.com/Polprzewodnikowy/SummerCart64/blob/a1e7996d2cbece686820a5c785029c68514f17b0/docs/02_n64_commands.md) map to [Cartello's SC64 handlers](../../src/device/cart/sc64.rs). Separate temporary ROM changes, saved overlays and [SRAM](../../src/device/cart/sram.rs). [64DD](https://n64brew.dev/wiki/64DD) needs separate disk and timing evidence. A flashcart command reference cannot establish drive accuracy.
- Preserve [state serialization](../../src/savestates.rs) and all four members `device`, `saves`, `rdp_state` and `ra_state`. Keep the last member opaque offline. Exercise both directions with [the previous-app fixture](../../macOS/Tests/save_compatibility.py), including pending transfers, and drain writes before close. Keep real saves and traces out of the evidence library.
