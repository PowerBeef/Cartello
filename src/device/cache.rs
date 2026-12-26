use crate::{device, device::cpu::Instruction, savestates};

#[derive(Copy, Clone, serde::Serialize, serde::Deserialize)]
pub struct ICache {
    pub valid: bool,
    pub tag: u32,
    pub index: u16,
    pub words: [u32; 8],
    #[serde(skip, default = "savestates::default_instructions")]
    pub instruction: [fn(&mut device::Device, u32); 8],
    #[serde(skip)]
    pub(super) dependencies: [device::cpu::Dependencies; 8],
}

#[derive(Copy, Clone, serde::Serialize, serde::Deserialize)]
pub struct DCache {
    pub valid: bool,
    pub dirty: bool,
    pub tag: u32,
    pub index: u16,
    pub words: [u32; 4],
}

// Keep instruction bytes already in flight when a store reaches the bus.
// Ordinary stores don't copy any data. The two-cycle window is measured
// in issued instructions, independent of Count writes and bus wait states.
#[derive(Clone, Default)]
pub(crate) struct Fetch {
    pub issued: u64,
    line: Option<PendingLine>,
    word: Option<(u64, u64, u32)>,
}

#[derive(Clone)]
struct PendingLine {
    address: u64,
    expires: u64,
    words: [u32; 8],
}

// Peek without a TLB walk, an exception or a read from a device register.
// Outside the direct segments only reuse the current page translation.
fn fetch_address(device: &device::Device, pc: u64) -> Option<(u64, bool)> {
    if pc & 3 != 0 {
        return None;
    }
    if pc >> 30 == 0xffff_ffff_8000_0000u64 >> 30 {
        return Some((pc & device::memory::BUS_MASK, pc & 0x2000_0000 == 0));
    }
    if pc >> 12 == device.cpu.pc >> 12 {
        let physical = device.cpu.pc_phys ^ (pc ^ device.cpu.pc);
        return Some((
            physical,
            icache_hit(device, icache_line(device.cpu.pc), device.cpu.pc_phys),
        ));
    }
    None
}

pub(crate) fn next_opcode(device: &mut device::Device) -> Option<u32> {
    let pc = device::cpu::next_pc(device);
    let (address, cached) = fetch_address(device, pc)?;
    let index = icache_line(pc);
    if cached && icache_hit(device, index, address) {
        return Some(device.memory.icache[index].words[((address >> 2) & 7) as usize]);
    }
    if address >= device::memory::MM_RDRAM_REGS as u64 {
        return None;
    }
    #[cfg(cartello_native)]
    crate::native::access(device, address as usize & device::rdram::RDRAM_MASK, 4);
    Some(device::rdram::peek_word(device, address))
}

pub(super) fn invalidate(device: &mut device::Device, index: usize) {
    // CACHE can invalidate the executing line after its next instruction
    // has reached decode. That one word survives, the line stays invalid.
    let pc = device::cpu::next_pc(device);
    if icache_line(pc) == index
        && device.cpu.pc >> 5 == pc >> 5
        && icache_hit(device, index, device.cpu.pc_phys)
        && let Some(word) = next_opcode(device)
    {
        device.cpu.fetch.word = Some((device.cpu.fetch.issued, pc, word));
    }
    device.memory.icache[index].valid = false;
}

pub(crate) fn before_write(device: &mut device::Device, address: u64, buffered: bool) {
    if address >= device::memory::MM_RDRAM_REGS as u64 {
        return;
    }
    let line = address & !31;
    let next = device::cpu::next_pc(device);
    // Buffered stores overlap two fetches. A D-cache writeback overlaps
    // only the next one. Check a second address only at a line boundary.
    let mut pc = next;
    if buffered && next & 31 == 28 && line & 0xfff != next & 0xfe0 {
        pc = next.wrapping_add(4);
    }
    if line & 0xfff != pc & 0xfe0 {
        return;
    }
    let Some((physical, true)) = fetch_address(device, pc) else {
        return;
    };
    if physical & !31 != line || icache_hit(device, icache_line(pc), physical) {
        return;
    }
    let fetch = &device.cpu.fetch;
    if fetch
        .line
        .as_ref()
        .is_some_and(|pending| pending.address == line && pending.expires >= fetch.issued)
    {
        return;
    }
    let expires = fetch.issued.wrapping_add(u64::from(buffered));
    #[cfg(cartello_native)]
    {
        // A writeback has already charged its full latency. Capture the
        // overlapping fetch before its first word, never after the last.
        let start = line as usize & device::rdram::RDRAM_MASK;
        if buffered {
            crate::native::access(device, start, 32);
        } else {
            let end = device.cpu.cop0.regs[device::cop0::COP0_COUNT_REG];
            crate::native::bus::observe_at(device, device::bus::sysad::<4>(end)[0]);
            crate::native::fence(device, start, 32);
        }
    }
    let words = device::rdram::peek_line::<8>(device, line).unwrap_or_default();
    #[cfg(cartello_native)]
    let words = device
        .native
        .bus
        .forward(line as usize & device::rdram::RDRAM_MASK, words);
    device.cpu.fetch.line = Some(PendingLine {
        address: line,
        expires,
        words,
    });
}

pub fn icache_hit(device: &device::Device, line_index: usize, phys_address: u64) -> bool {
    device.memory.icache[line_index].valid
        && (device.memory.icache[line_index].tag & 0x1ffffffc) == (phys_address & !0xFFF) as u32
}

// The virtual index chooses the slot. Only the low 12 address bits
// survive translation unchanged, including for virtual aliases.
#[inline]
fn bus_address(tag: u32, index: u16) -> u64 {
    u64::from((tag | u32::from(index)) & 0x1fff_fffc)
}

#[inline]
fn refill<const WORDS: usize>(
    device: &mut device::Device,
    address: u64,
    requested: u64,
) -> [u32; WORDS] {
    use device::memory::AccessSize;
    let size = match WORDS {
        4 => AccessSize::Dcache,
        8 => AccessSize::Icache,
        _ => unreachable!(),
    };
    if let Some(words) = device::rdram::read_line(device, address, size, requested) {
        return words;
    }
    // Preserve read order for register handlers with side effects.
    #[cfg(cartello_native)]
    let order = device::bus::refill_order::<WORDS>(requested);
    #[cfg(not(cartello_native))]
    let order = std::array::from_fn::<_, WORDS, _>(|i| i);
    let mut words = [0; WORDS];
    for i in order {
        words[i] = device.memory.memory_map_read[(address >> 16) as usize](
            device,
            address | (i as u64 * 4),
            size,
        );
    }
    words
}

#[inline]
fn writeback<const WORDS: usize>(device: &mut device::Device, address: u64, words: [u32; WORDS]) {
    if !device::rdram::write_line(device, address, words) {
        for (i, word) in words.into_iter().enumerate() {
            device.memory.memory_map_write[(address >> 16) as usize](
                device,
                address | (i as u64 * 4),
                word,
                u32::MAX,
            );
        }
    }
}

pub fn icache_writeback(device: &mut device::Device, line_index: usize) {
    device::memory::drain_writes(device);
    device::cop0::add_cycles(device, device::rdram::rdram_calculate_cycles(32));
    let line = &device.memory.icache[line_index];
    writeback(device, bus_address(line.tag, line.index), line.words);
}

pub(crate) fn decode_word(device: &mut device::Device, index: usize, slot: usize) {
    let decoded = Instruction::decode(device, device.memory.icache[index].words[slot]);
    let line = &mut device.memory.icache[index];
    line.instruction[slot] = decoded.handler;
    line.dependencies[slot] = decoded.dependencies;
}

pub fn icache_fill(
    device: &mut device::Device,
    line_index: usize,
    phys_address: u64,
    prefetched: Option<[u32; 8]>,
) {
    device::memory::drain_writes(device);
    device::cop0::add_cycles(device, 8);

    let line = &mut device.memory.icache[line_index];
    line.valid = true;
    line.tag = (phys_address & !0xfff) as u32;
    let address = bus_address(line.tag, line.index);
    // Even when the pipeline retained the old words, the bus transaction
    // and its timing still happen.
    let fetched = refill(device, address, phys_address);
    device.memory.icache[line_index].words = prefetched.unwrap_or(fetched);
    decode_line(device, line_index);
}

pub(crate) fn decode_line(device: &mut device::Device, index: usize) {
    for slot in 0..8 {
        decode_word(device, index, slot);
    }
}

pub fn icache_line(virt_address: u64) -> usize {
    ((virt_address >> 5) & 0x1FF) as usize
}

pub fn dcache_line(virt_address: u64) -> usize {
    ((virt_address >> 4) & 0x1FF) as usize
}

#[inline]
pub(super) fn icache_fetch(
    device: &mut device::Device,
    virt_address: u64,
    phys_address: u64,
) -> Instruction {
    let line_index = icache_line(virt_address);
    if !icache_hit(device, line_index, phys_address) {
        let fetch = &mut device.cpu.fetch;
        if let Some((issued, pc, word)) = fetch.word.take()
            && issued == fetch.issued
            && pc == virt_address
        {
            return Instruction::decode(device, word);
        }
        let pending = fetch
            .line
            .take()
            .filter(|line| line.address == phys_address & !31 && line.expires >= fetch.issued)
            .map(|line| line.words);
        #[cfg(cartello_native)]
        let before = device.cpu.cop0.regs[device::cop0::COP0_COUNT_REG];
        icache_fill(device, line_index, phys_address, pending);
        #[cfg(cartello_native)]
        if device.native.edges.mask & 1 != 0 {
            device.native.edges.instruction_misses += 1;
            device.native.edges.fetch_cycles +=
                device.cpu.cop0.regs[device::cop0::COP0_COUNT_REG].wrapping_sub(before);
        }
    }
    let item = ((phys_address >> 2) & 7) as usize;
    let line = &device.memory.icache[line_index];
    Instruction {
        word: line.words[item],
        handler: line.instruction[item],
        dependencies: line.dependencies[item],
    }
}

pub fn dcache_hit(device: &device::Device, line_index: usize, phys_address: u64) -> bool {
    device.memory.dcache[line_index].valid
        && (device.memory.dcache[line_index].tag & 0x1ffffffc) == (phys_address & !0xFFF) as u32
}

pub fn dcache_writeback(device: &mut device::Device, line_index: usize) {
    device::memory::drain_writes(device);
    device::cop0::add_cycles(device, device::rdram::rdram_calculate_cycles(16));

    let line = &device.memory.dcache[line_index];
    let address = bus_address(line.tag, line.index);
    let words = line.words;
    before_write(device, address, false);
    writeback(device, address, words);
}

fn dcache_fill(device: &mut device::Device, line_index: usize, phys_address: u64) {
    device::memory::drain_writes(device);
    let line = &mut device.memory.dcache[line_index];
    line.valid = true;
    line.dirty = false;
    line.tag = (phys_address & !0xfff) as u32;
    let address = bus_address(line.tag, line.index);
    #[cfg(cartello_native)]
    if let Some((start, latency)) = device::rdram::data_burst(device, address) {
        crate::native::bus::restart(device, line_index, start, phys_address, latency);
        return;
    }
    device.memory.dcache[line_index].words = refill(device, address, phys_address);
}

#[inline]
fn ensure_line(
    device: &mut device::Device,
    virt_address: u64,
    phys_address: u64,
    _write: bool,
) -> usize {
    let line_index = dcache_line(virt_address);
    #[cfg(cartello_native)]
    crate::native::bus::data_port(device);
    // The port interlock has its own counter and must not be included
    // a second time in the observed miss/refill duration.
    #[cfg(cartello_native)]
    let before = device.cpu.cop0.regs[device::cop0::COP0_COUNT_REG];
    #[cfg(cartello_native)]
    crate::native::bus::lock_line(device, line_index, phys_address);
    if !dcache_hit(device, line_index, phys_address) {
        #[cfg(cartello_native)]
        if device.native.edges.mask & 1 != 0 {
            device.native.edges.misses += 1;
            device.native.edges.writebacks += u64::from(
                device.memory.dcache[line_index].valid && device.memory.dcache[line_index].dirty,
            );
        }
        if device.memory.dcache[line_index].valid && device.memory.dcache[line_index].dirty {
            dcache_writeback(device, line_index)
        }
        dcache_fill(device, line_index, phys_address);
        #[cfg(cartello_native)]
        if _write {
            crate::native::bus::drain_refill(device);
        }
    } else {
        #[cfg(cartello_native)]
        if device.native.edges.mask & 1 != 0 {
            device.native.edges.hits += 1;
            device.native.edges.read_hits += u64::from(!_write);
        }
    }
    #[cfg(cartello_native)]
    if device.native.edges.mask & 1 != 0 {
        device.native.edges.data_cycles +=
            device.cpu.cop0.regs[device::cop0::COP0_COUNT_REG].wrapping_sub(before);
    }
    line_index
}

pub fn dcache_read(device: &mut device::Device, virt_address: u64, phys_address: u64) -> u32 {
    let line_index = ensure_line(device, virt_address, phys_address, false);
    device.memory.dcache[line_index].words[((phys_address >> 2) & 3) as usize]
}

pub fn dcache_write(
    device: &mut device::Device,
    virt_address: u64,
    phys_address: u64,
    value: u32,
    mask: u32,
) {
    let line_index = ensure_line(device, virt_address, phys_address, true);
    device::memory::masked_write_32(
        &mut device.memory.dcache[line_index].words[((phys_address >> 2) & 3) as usize],
        value,
        mask,
    );
    device.memory.dcache[line_index].dirty = true;
    #[cfg(cartello_native)]
    crate::native::bus::cached_store(device);
}

#[test]
fn buffered_store_can_overlap_next_line_without_delaying_data_visibility() {
    let mut d = device::Device::new(false);
    device::cpu::init(&mut d);
    device::rdram::init(&mut d).unwrap();
    device::memory::init(&mut d);
    init(&mut d);
    let base = 0xffff_ffff_8000_0000;
    let target = base + 32;
    let replacement = 0x2401_0001; // ADDIU r1,r0,1
    d.cpu.pc = base + 24;
    d.cpu.pc_phys = 24;
    device::memory::data_write(&mut d, 32, replacement, u32::MAX, None);
    assert_eq!(device::rdram::peek_word(&d, 32), replacement);
    Instruction::decode(&d, 0).issue(&mut d);
    d.cpu.pc = target;
    d.cpu.pc_phys = 32;
    icache_fetch(&mut d, target, 32).issue(&mut d);
    assert_eq!(d.cpu.gpr[1], 0);
    assert_eq!(d.memory.icache[1].words[0], 0);
    d.cpu.pc = base;
    d.cpu.pc_phys = 0;
    invalidate(&mut d, 1);
    icache_fetch(&mut d, target, 32).issue(&mut d);
    assert_eq!(d.cpu.gpr[1], 1);
}

pub fn init(device: &mut device::Device) {
    for (pos, i) in device.memory.icache.iter_mut().enumerate() {
        i.index = (pos << 5) as u16 & 0xFE0
    }
    for (pos, i) in device.memory.dcache.iter_mut().enumerate() {
        i.index = (pos << 4) as u16 & 0xFF0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use device::{cop0::COP0_COUNT_REG, memory, mi, rdram};

    fn check_refill<const WORDS: usize>(d: &mut device::Device, address: u64) {
        let kind = if WORDS == 4 {
            memory::AccessSize::Dcache
        } else {
            memory::AccessSize::Icache
        };
        let start = d.cpu.cop0.regs[COP0_COUNT_REG];
        let expected: [u32; WORDS] =
            std::array::from_fn(|i| rdram::read_mem(d, address + i as u64 * 4, kind));
        let clocks = d.cpu.cop0.regs[COP0_COUNT_REG] - start;
        let before = d.cpu.cop0.regs[COP0_COUNT_REG];
        assert_eq!(refill::<WORDS>(d, address, address), expected);
        assert_eq!(d.cpu.cop0.regs[COP0_COUNT_REG] - before, clocks);
    }

    #[test]
    fn line_transfers_match_bus_beats_across_mirrors_and_scanout() {
        let mut d = device::Device::new(false);
        memory::init(&mut d);
        for size in [0x400000, 0x800000] {
            d.rdram.size = size;
            rdram::init(&mut d).unwrap();
            let end = u64::from(size);
            for address in [
                0,
                32,
                0xfe0,
                end - 32,
                end,
                0x100_0000,
                0x200_0000 + end - 32,
            ] {
                let words: [u32; 8] = std::array::from_fn(|i| 0x0102_0304 * (i as u32 + 1));
                writeback(&mut d, address, words);
                for (i, &word) in words.iter().enumerate() {
                    let actual = rdram::peek_word(&d, address + i as u64 * 4);
                    assert_eq!(actual, if address == end { 0 } else { word });
                }
                for status in [0, 2, 3] {
                    d.vi.regs[0] = status;
                    check_refill::<4>(&mut d, address);
                    check_refill::<4>(&mut d, address + 16);
                    check_refill::<8>(&mut d, address);
                }
            }
        }
    }

    #[test]
    fn mapped_devices_and_mi_repeat_see_each_bus_beat_in_order() {
        fn read(d: &mut device::Device, addr: u64, size: memory::AccessSize) -> u32 {
            assert!(matches!(size, memory::AccessSize::Icache));
            assert_eq!(addr, d.cpu.hi);
            d.cpu.hi += 4;
            addr as u32
        }
        fn write(d: &mut device::Device, addr: u64, word: u32, mask: u32) {
            assert_eq!((addr, word, mask), (d.cpu.lo, d.cpu.lo as u32, u32::MAX));
            d.cpu.lo += 4;
        }
        let mut d = device::Device::new(false);
        rdram::init(&mut d).unwrap();
        let mmio = memory::MM_RDRAM_REGS as u64;
        d.cpu.hi = mmio;
        d.memory.memory_map_read[(mmio >> 16) as usize] = read;
        let words: [u32; 8] = refill(&mut d, mmio, mmio);
        assert_eq!(d.cpu.hi, mmio + 32);
        d.cpu.lo = mmio;
        d.memory.memory_map_write[(mmio >> 16) as usize] = write;
        writeback(&mut d, mmio, words);
        assert_eq!(d.cpu.lo, mmio + 32);

        d.cpu.lo = 0;
        d.mi.regs[mi::MI_INIT_MODE_REG] = mi::MI_INIT_MODE;
        d.memory.memory_map_write[0] = write;
        writeback(&mut d, 0, [0, 4, 8, 12]);
        assert_eq!(d.cpu.lo, 16);
    }

    #[test]
    fn dirty_eviction_drains_pending_writes_and_preserves_adjacent_words() {
        let mut d = device::Device::new(false);
        memory::init(&mut d);
        init(&mut d);
        rdram::init(&mut d).unwrap();
        memory::data_write(&mut d, 0x1c, 0x0123_4567, u32::MAX, None);
        memory::data_write(&mut d, 0x30, 0x89ab_cdef, u32::MAX, None);
        let alias = 0x4000_2020;
        for i in 0..4 {
            dcache_write(
                &mut d,
                alias + i * 4,
                0x20 + i * 4,
                0x7788_9900 | i as u32,
                u32::MAX,
            );
        }
        let count = |d: &device::Device| d.cpu.cop0.regs[COP0_COUNT_REG];
        assert_eq!(count(&d), 24 + 41); // two pending words and the first refill
        assert_eq!(dcache_read(&mut d, alias, 0x2020), 0);
        assert_eq!(count(&d), 24 + 41 + rdram::rdram_calculate_cycles(16) + 41);
        for (i, word) in [
            0x0123_4567,
            0x7788_9900,
            0x7788_9901,
            0x7788_9902,
            0x7788_9903,
            0x89ab_cdef,
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(rdram::peek_word(&d, 0x1c + i as u64 * 4), word);
        }
    }
}
