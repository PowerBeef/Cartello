use crate::{device, savestates};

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
pub(super) struct Fetch {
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

pub(super) fn next_opcode(device: &device::Device) -> Option<u32> {
    let pc = device::cpu::next_pc(device);
    let (address, cached) = fetch_address(device, pc)?;
    let index = icache_line(pc);
    if cached && icache_hit(device, index, address) {
        return Some(device.memory.icache[index].words[((address >> 2) & 7) as usize]);
    }
    (address < device::memory::MM_RDRAM_REGS as u64)
        .then(|| device::rdram::read_mem_fast(device, address, device::memory::AccessSize::Word))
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

pub(super) fn before_write(device: &mut device::Device, address: u64, buffered: bool) {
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
    device.cpu.fetch.line = Some(PendingLine {
        address: line,
        expires: fetch.issued.wrapping_add(u64::from(buffered)),
        words: std::array::from_fn(|i| {
            device::rdram::read_mem_fast(
                device,
                line + 4 * i as u64,
                device::memory::AccessSize::Word,
            )
        }),
    });
}

pub fn icache_hit(device: &device::Device, line_index: usize, phys_address: u64) -> bool {
    device.memory.icache[line_index].valid
        && (device.memory.icache[line_index].tag & 0x1ffffffc) == (phys_address & !0xFFF) as u32
}

pub fn icache_writeback(device: &mut device::Device, line_index: usize) {
    device::memory::drain_writes(device);
    device::cop0::add_cycles(device, device::rdram::rdram_calculate_cycles(32));

    let cache_address = ((device.memory.icache[line_index].tag
        | (device.memory.icache[line_index].index) as u32)
        & 0x1ffffffc) as u64;
    for i in 0..8 {
        device.memory.memory_map_write[(cache_address >> 16) as usize](
            device,
            cache_address | (i * 4),
            device.memory.icache[line_index].words[i as usize],
            0xFFFFFFFF,
        );
    }
}

pub(crate) fn decode_word(device: &mut device::Device, index: usize, slot: usize) {
    let word = device.memory.icache[index].words[slot];
    device.memory.icache[index].instruction[slot] = device::cpu::decode_opcode(device, word);
    device.memory.icache[index].dependencies[slot] = device::cpu::Dependencies::decode(word);
}

pub fn icache_fill(
    device: &mut device::Device,
    line_index: usize,
    phys_address: u64,
    prefetched: Option<[u32; 8]>,
) {
    device::memory::drain_writes(device);
    device::cop0::add_cycles(device, 8);

    device.memory.icache[line_index].valid = true;
    device.memory.icache[line_index].tag = (phys_address & !0xFFF) as u32;
    let cache_address = ((device.memory.icache[line_index].tag
        | (device.memory.icache[line_index].index) as u32)
        & 0x1ffffffc) as u64;
    for i in 0..8 {
        let word = device.memory.memory_map_read[(cache_address >> 16) as usize](
            device,
            cache_address | (i * 4),
            device::memory::AccessSize::Icache,
        );

        let word = prefetched.as_ref().map_or(word, |words| words[i as usize]);
        device.memory.icache[line_index].words[i as usize] = word;
        decode_word(device, line_index, i as usize);
    }
}

pub fn icache_line(virt_address: u64) -> usize {
    ((virt_address >> 5) & 0x1FF) as usize
}

pub fn dcache_line(virt_address: u64) -> usize {
    ((virt_address >> 4) & 0x1FF) as usize
}

pub fn icache_fetch(device: &mut device::Device, virt_address: u64, phys_address: u64) {
    let line_index = icache_line(virt_address);
    if !icache_hit(device, line_index, phys_address) {
        let fetch = &mut device.cpu.fetch;
        if let Some((issued, pc, word)) = fetch.word.take()
            && issued == fetch.issued
            && pc == virt_address
        {
            return device::cpu::issue(device, word, device::cpu::decode_opcode(device, word));
        }
        let pending = fetch
            .line
            .take()
            .filter(|line| line.address == phys_address & !31 && line.expires >= fetch.issued)
            .map(|line| line.words);
        icache_fill(device, line_index, phys_address, pending)
    }
    let item = ((phys_address >> 2) & 7) as usize;
    let line = &device.memory.icache[line_index];
    device::cpu::issue_decoded(
        device,
        line.words[item],
        line.instruction[item],
        line.dependencies[item],
    );
}

pub fn dcache_hit(device: &device::Device, line_index: usize, phys_address: u64) -> bool {
    device.memory.dcache[line_index].valid
        && (device.memory.dcache[line_index].tag & 0x1ffffffc) == (phys_address & !0xFFF) as u32
}

pub fn dcache_writeback(device: &mut device::Device, line_index: usize) {
    device::memory::drain_writes(device);
    device::cop0::add_cycles(device, device::rdram::rdram_calculate_cycles(16));

    let cache_address = ((device.memory.dcache[line_index].tag
        | (device.memory.dcache[line_index].index) as u32)
        & 0x1ffffffc) as u64;

    before_write(device, cache_address, false);
    for i in 0..4 {
        device.memory.memory_map_write[(cache_address >> 16) as usize](
            device,
            cache_address | (i * 4),
            device.memory.dcache[line_index].words[i as usize],
            0xFFFFFFFF,
        );
    }
}

fn dcache_fill(device: &mut device::Device, line_index: usize, phys_address: u64) {
    device::memory::drain_writes(device);
    device.memory.dcache[line_index].valid = true;
    device.memory.dcache[line_index].dirty = false;

    device.memory.dcache[line_index].tag = (phys_address & !0xFFF) as u32;
    let cache_address = ((device.memory.dcache[line_index].tag
        | (device.memory.dcache[line_index].index) as u32)
        & 0x1ffffffc) as u64;

    for i in 0..4 {
        device.memory.dcache[line_index].words[i as usize] = device.memory.memory_map_read
            [(cache_address >> 16) as usize](
            device,
            cache_address | (i * 4),
            device::memory::AccessSize::Dcache,
        );
    }
}

pub fn dcache_read(device: &mut device::Device, virt_address: u64, phys_address: u64) -> u32 {
    let line_index = dcache_line(virt_address);
    if !dcache_hit(device, line_index, phys_address) {
        if device.memory.dcache[line_index].valid && device.memory.dcache[line_index].dirty {
            dcache_writeback(device, line_index)
        }
        dcache_fill(device, line_index, phys_address)
    }
    device.memory.dcache[line_index].words[((phys_address >> 2) & 3) as usize]
}

pub fn dcache_write(
    device: &mut device::Device,
    virt_address: u64,
    phys_address: u64,
    value: u32,
    mask: u32,
) {
    let line_index = dcache_line(virt_address);
    if !dcache_hit(device, line_index, phys_address) {
        if device.memory.dcache[line_index].valid && device.memory.dcache[line_index].dirty {
            dcache_writeback(device, line_index)
        }
        dcache_fill(device, line_index, phys_address)
    }
    device::memory::masked_write_32(
        &mut device.memory.dcache[line_index].words[((phys_address >> 2) & 3) as usize],
        value,
        mask,
    );
    device.memory.dcache[line_index].dirty = true;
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
    assert_eq!(
        device::rdram::read_mem_fast(&d, 32, device::memory::AccessSize::Word),
        replacement
    );
    device::cpu::issue(&mut d, 0, |_, _| {});
    d.cpu.pc = target;
    d.cpu.pc_phys = 32;
    icache_fetch(&mut d, target, 32);
    assert_eq!(d.cpu.gpr[1], 0);
    assert_eq!(d.memory.icache[1].words[0], 0);
    d.cpu.pc = base;
    d.cpu.pc_phys = 0;
    invalidate(&mut d, 1);
    icache_fetch(&mut d, target, 32);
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
