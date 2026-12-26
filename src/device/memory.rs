use crate::{device, savestates};

const MM_RDRAM_DRAM: usize = 0x00000000;
pub(super) const MM_RDRAM_REGS: usize = 0x03f00000;
const MM_RSP_MEM: usize = 0x04000000;
const MM_RSP_REGS: usize = 0x04040000;
const MM_RSP_REGS_PC: usize = 0x04080000;
const MM_DPC_REGS: usize = 0x04100000;
const MM_DPS_REGS: usize = 0x04200000;
const MM_MI_REGS: usize = 0x04300000;
const MM_VI_REGS: usize = 0x04400000;
const MM_AI_REGS: usize = 0x04500000;
const MM_PI_REGS: usize = 0x04600000;
const MM_RI_REGS: usize = 0x04700000;
const MM_SI_REGS: usize = 0x04800000;
const MM_DOM2_ADDR1: usize = 0x05000000;
pub const MM_DOM2_ADDR2: usize = 0x08000000;
pub const MM_CART_ROM: usize = 0x10000000;
pub const MM_PIF_MEM: usize = 0x1fc00000;
//const MM_DOM1_ADDR3: usize = 0x1fd00000;
const MM_IS_VIEWER: usize = 0x13ff0000;
pub const MM_SC64_BUFFER: usize = 0x1ffe0000;
const MM_SC64_REGS: usize = 0x1fff0000;

#[derive(Clone, Copy, PartialEq)]
pub enum AccessType {
    Fetch,
    Write,
    Read,
}

#[derive(Copy, Clone, Default)]
pub enum AccessSize {
    #[default]
    None = 0,
    Word = 4,
    Dword = 8,
    Dcache = 16,
    Icache = 32,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Memory {
    #[serde(skip)]
    pub(super) writes: WriteBuffer,
    #[serde(skip, default = "savestates::default_memory_read")]
    pub memory_map_read: [fn(&mut device::Device, u64, AccessSize) -> u32; 0x2000],
    #[serde(skip, default = "savestates::default_memory_write")]
    pub memory_map_write: [fn(&mut device::Device, u64, u32, u32); 0x2000],
    #[serde(with = "serde_big_array::BigArray")]
    pub icache: [device::cache::ICache; 512],
    #[serde(with = "serde_big_array::BigArray")]
    pub dcache: [device::cache::DCache; 512],
}

pub fn masked_write_32(dst: &mut u32, value: u32, mask: u32) {
    *dst = (*dst & !mask) | (value & mask);
}

pub fn masked_write_64(dst: &mut u64, value: u64, mask: u64) {
    *dst = (*dst & !mask) | (value & mask);
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Kernel,
    Supervisor,
    User,
}

fn mode(status: u64) -> Mode {
    if status & (device::cop0::COP0_STATUS_EXL | device::cop0::COP0_STATUS_ERL) != 0 {
        return Mode::Kernel;
    }
    match (status >> 3) & 3 {
        0 => Mode::Kernel,
        1 => Mode::Supervisor,
        _ => Mode::User,
    }
}

pub fn extended_addressing(status: u64) -> bool {
    let bit = match mode(status) {
        Mode::Kernel => 7,     // KX
        Mode::Supervisor => 6, // SX
        Mode::User => 5,       // UX
    };
    status & (1 << bit) != 0
}

// In 32-bit user mode only bits 61:40 of the upper word survive in
// BadVAddr. These bits participate in neither VPN2 nor the region field.
pub fn fault_address(status: u64, address: u64) -> u64 {
    if mode(status) == Mode::User && !extended_addressing(status) {
        address & 0x3fff_ff00_ffff_ffff
    } else {
        address
    }
}

#[inline(always)]
pub fn translate_aligned<const WIDTH: u64>(
    device: &mut device::Device,
    address: u64,
    access: AccessType,
) -> (u64, Option<u64>, bool) {
    if address & (WIDTH - 1) != 0 {
        device::exceptions::address_error(device, address, access);
        return (0, None, true);
    }
    let (mut physical, cached, error) = translate_address(device, address, access);
    let status = device.cpu.cop0.regs[device::cop0::COP0_STATUS_REG];
    // Status.RE selects the opposite lane within each 8-byte bus word.
    // Keep the original virtual address for faults, tags and cache indexing.
    if !error {
        physical ^= reverse_lanes(status, WIDTH);
    }
    (physical, cached, error)
}

pub fn wide_allowed(status: u64) -> bool {
    mode(status) == Mode::Kernel || extended_addressing(status)
}

#[inline(always)]
pub fn translate_address(
    device: &mut device::Device,
    address: u64,
    access_type: AccessType,
) -> (u64, Option<u64>, bool) {
    let status = device.cpu.cop0.regs[device::cop0::COP0_STATUS_REG];
    match route(status, address) {
        Route::Direct(physical, cached) => (physical, cached.then_some(address), false),
        Route::Mapped(va) => {
            let (physical, cached, error) =
                device::tlb::get_physical_address(device, va, access_type);
            (physical, cached.then_some(va), error)
        }
        Route::Invalid => {
            device::exceptions::address_error(device, address, access_type);
            (0, None, true)
        }
    }
}

enum Route {
    Direct(u64, bool),
    Mapped(u64),
    Invalid,
}

#[inline(always)]
fn route(status: u64, address: u64) -> Route {
    // The common sign-extended kernel segments bypass the TLB in either mode.
    if address >> 30 == 0xffff_ffff_8000_0000u64 >> 30 && mode(status) == Mode::Kernel {
        return Route::Direct(address & BUS_MASK, address & 0x2000_0000 == 0);
    }
    segment(status, address)
}

fn segment(status: u64, address: u64) -> Route {
    let privilege = mode(status);
    let kernel = privilege == Mode::Kernel;
    let extended = extended_addressing(status);
    let mapped = if extended {
        match address {
            0..=0x0000_00ff_ffff_ffff => true,
            0x4000_0000_0000_0000..=0x4000_00ff_ffff_ffff => privilege != Mode::User,
            0x8000_0000_0000_0000..=0xbfff_ffff_ffff_ffff
                if kernel && address & 0x07ff_ffff_0000_0000 == 0 =>
            {
                let cca = (address >> 59) & 7;
                return Route::Direct(address & 0xffff_ffff, cca != 2);
            }
            0xc000_0000_0000_0000..=0xc000_00ff_7fff_ffff => kernel,
            0xffff_ffff_c000_0000..=0xffff_ffff_dfff_ffff => privilege != Mode::User,
            0xffff_ffff_e000_0000.. => kernel,
            _ => false,
        }
    } else {
        address as u32 <= 0x7fff_ffff
            || (privilege != Mode::User
                && (0xffff_ffff_c000_0000..=0xffff_ffff_dfff_ffff).contains(&address))
            || (kernel && address >= 0xffff_ffff_e000_0000)
    };
    if mapped {
        Route::Mapped(fault_address(status, address))
    } else {
        Route::Invalid
    }
}

#[inline]
fn reverse_lanes(status: u64, width: u64) -> u64 {
    if status & (1 << 25) != 0 && mode(status) == Mode::User {
        8 - width
    } else {
        0
    }
}

// A chain may enter a different virtual page only through a warm fetch
// translation. Never walk the TLB, fill a line or consume prefetch state.
#[cfg(any(test, cartello_native))]
#[inline]
pub(super) fn resident_instruction(d: &device::Device, pc: u64) -> Option<u64> {
    let status = d.cpu.cop0.regs[device::cop0::COP0_STATUS_REG];
    if pc & 3 != 0 || reverse_lanes(status, 4) != 0 {
        return None;
    }
    let pa = match route(status, pc) {
        Route::Direct(pa, true) => pa,
        Route::Mapped(va) => {
            let (pa, true) = device::tlb::lookup(d, va, AccessType::Fetch)? else {
                return None;
            };
            pa
        }
        _ => return None,
    } & BUS_MASK;
    device::cache::icache_hit(d, device::cache::icache_line(pc), pa).then_some(pa)
}

// A side-effect-free guard for a single naturally aligned cache access.
// Failure must return to normal issue with the original operands untouched.
// The physical address retains the pre-bus bits required by LLAddr.
#[cfg(any(test, cartello_native))]
#[inline]
pub fn resident_data(
    device: &device::Device,
    address: u64,
    width: u64,
    access: AccessType,
) -> Option<(usize, u64, bool)> {
    if !matches!(width, 1 | 2 | 4 | 8) || address & (width - 1) != 0 || access == AccessType::Fetch
    {
        return None;
    }
    let status = device.cpu.cop0.regs[device::cop0::COP0_STATUS_REG];
    let (physical, mapped) = match route(status, address) {
        Route::Direct(pa, true) => (pa, false),
        Route::Mapped(va) => {
            let (pa, true) = device::tlb::lookup(device, va, access)? else {
                return None;
            };
            (pa, true)
        }
        _ => return None,
    };
    let physical = physical ^ reverse_lanes(status, width);
    let bus = physical & BUS_MASK;
    let index = device::cache::dcache_line(address);
    #[cfg(cartello_native)]
    if device.native.bus.locked(index) {
        return None;
    }
    (bus < u64::from(device.rdram.size) && device::cache::dcache_hit(device, index, bus))
        .then_some((index, physical, mapped))
}

// LLAddr observes the translated CPU address before the 29-bit RCP bus.
pub const BUS_MASK: u64 = 0x1fff_ffff;

// VR4300 section 4.9. One entry accepts up to a doubleword. RDRAM
// contents are committed immediately for DMA and state compatibility.
// Only the bus occupancy is queued, oldest completion first.
#[derive(Clone, Default)]
pub(super) struct WriteBuffer {
    ready: [u64; 4],
}

impl WriteBuffer {
    #[inline]
    fn enqueue(&mut self, count: &mut u64, duration: u64) {
        *count = (*count).max(self.ready[0]);
        let end = self.ready[3].max(*count) + duration;
        self.ready.rotate_left(1);
        self.ready[3] = end;
    }

    pub(super) fn rebase(&mut self, old: u64, new: u64) {
        for end in &mut self.ready {
            *end = new + end.saturating_sub(old);
        }
    }
}

#[inline]
pub(super) fn drain_writes(device: &mut device::Device) {
    #[cfg(cartello_native)]
    crate::native::bus::drain(device);
    let count = &mut device.cpu.cop0.regs[device::cop0::COP0_COUNT_REG];
    *count = (*count).max(device.memory.writes.ready[3]);
}

fn buffer_store(device: &mut device::Device, address: u64, beats: u64) {
    #[cfg(cartello_native)]
    crate::native::bus::drain(device);
    device::cache::before_write(device, address, true);
    device.memory.writes.enqueue(
        &mut device.cpu.cop0.regs[device::cop0::COP0_COUNT_REG],
        write_cycles(address) * beats,
    );
}

// Uncached CPU write costs (n64-systembench: RDRAM U32W, RCP I/O W)
pub(super) fn write_cycles(phys_address: u64) -> u64 {
    match phys_address as usize {
        MM_RDRAM_DRAM..MM_RDRAM_REGS => 12,
        MM_RSP_MEM..MM_DOM2_ADDR1 => 7,
        _ => 0,
    }
}

// Uncached PI reads start on a halfword boundary, but the CPU still
// extracts the addressed lane of the returned word. Byte offsets 2/3
// therefore sample the first halfword of the following cartridge word.
pub fn subword_address(device: &device::Device, physical: u64, cached: Option<u64>) -> u64 {
    let addr = (physical & BUS_MASK) as usize;
    if cached.is_none()
        // Never round the end of the cart window into the PIF.
        && (MM_CART_ROM..MM_PIF_MEM - 2).contains(&addr)
        && (!(MM_IS_VIEWER..MM_IS_VIEWER + 0x10000).contains(&addr)
            || device.cart.rom.len() > MM_IS_VIEWER - MM_CART_ROM)
    {
        physical + (physical & 2)
    } else {
        physical
    }
}

pub fn data_read(
    device: &mut device::Device,
    phys_address: u64,
    access_size: AccessSize,
    cached: Option<u64>,
) -> u32 {
    let phys_address = phys_address & BUS_MASK;
    if let Some(virt_address) = cached {
        device::cache::dcache_read(device, virt_address, phys_address)
    } else {
        drain_writes(device);
        device.memory.memory_map_read[(phys_address >> 16) as usize](
            device,
            phys_address,
            access_size,
        )
    }
}

#[cfg(cartello_native)]
fn postable(d: &device::Device, address: u64, bytes: usize) -> bool {
    address < MM_RDRAM_REGS as u64
        && (address as usize & device::rdram::RDRAM_MASK) + bytes <= d.rdram.mem.len()
        && d.mi.regs[device::mi::MI_INIT_MODE_REG] & device::mi::MI_INIT_MODE == 0
}

pub fn data_write(
    device: &mut device::Device,
    phys_address: u64,
    value: u32,
    mask: u32,
    cached: Option<u64>,
) {
    let phys_address = phys_address & BUS_MASK;
    if let Some(virt_address) = cached {
        device::cache::dcache_write(device, virt_address, phys_address, value, mask)
    } else {
        if phys_address < MM_RDRAM_REGS as u64 {
            #[cfg(cartello_native)]
            if postable(device, phys_address, 4) {
                return crate::native::bus::post(
                    device,
                    phys_address,
                    value as u64,
                    mask as u64,
                    false,
                    write_cycles(phys_address),
                );
            }
            buffer_store(device, phys_address, 1);
        } else {
            // MMIO writes can start DMA. Preserve device ordering.
            drain_writes(device);
            device::cop0::add_cycles(device, write_cycles(phys_address));
        }
        device.memory.memory_map_write[(phys_address >> 16) as usize](
            device,
            phys_address,
            value,
            mask,
        )
    }
}

pub fn write_doubleword(
    device: &mut device::Device,
    physical: u64,
    value: u64,
    cached: Option<u64>,
) {
    // On an aligned CPU doubleword store to SP memory only the first beat lands.
    let address = physical & BUS_MASK;
    if cached.is_none() && (MM_RSP_MEM..MM_RSP_REGS).contains(&(address as usize)) {
        return data_write(device, address, (value >> 32) as u32, u32::MAX, None);
    }
    write_doubleword_masked(device, address, value, u64::MAX, cached)
}

pub fn write_doubleword_masked(
    device: &mut device::Device,
    physical: u64,
    value: u64,
    mask: u64,
    cached: Option<u64>,
) {
    let address = physical & BUS_MASK;
    if cached.is_none() && address < MM_RDRAM_REGS as u64 {
        // One store, even though the RCP accepts two 32-bit beats.
        #[cfg(cartello_native)]
        if postable(device, address, 8) {
            return crate::native::bus::post(
                device,
                address,
                value,
                mask,
                true,
                2 * write_cycles(address),
            );
        }
        buffer_store(device, address, 2);
        let write = device.memory.memory_map_write[(address >> 16) as usize];
        write(device, address, (value >> 32) as u32, (mask >> 32) as u32);
        write(device, address + 4, value as u32, mask as u32);
        return;
    }
    data_write(
        device,
        address,
        (value >> 32) as u32,
        (mask >> 32) as u32,
        cached,
    );
    data_write(device, address + 4, value as u32, mask as u32, cached);
}

pub fn init(device: &mut device::Device) {
    for i in 0..0x2000 {
        if (MM_RDRAM_DRAM >> 16..=(MM_RDRAM_DRAM + 0x03EFFFFF) >> 16).contains(&i) {
            device.memory.memory_map_read[i] = device::rdram::read_mem;
            device.memory.memory_map_write[i] = device::rdram::write_mem;
        } else if (MM_RDRAM_REGS >> 16..=(MM_RDRAM_REGS + 0xFFFFF) >> 16).contains(&i) {
            device.memory.memory_map_read[i] = device::rdram::read_regs;
            device.memory.memory_map_write[i] = device::rdram::write_regs;
        } else if (MM_RSP_MEM >> 16..=(MM_RSP_MEM + 0x3FFFF) >> 16).contains(&i) {
            device.memory.memory_map_read[i] = device::rsp_interface::read_mem;
            device.memory.memory_map_write[i] = device::rsp_interface::write_mem;
        } else if i >= MM_RSP_REGS >> 16 && i <= (MM_RSP_REGS + 0xFFFF) >> 16 {
            device.memory.memory_map_read[i] = device::rsp_interface::read_regs;
            device.memory.memory_map_write[i] = device::rsp_interface::write_regs;
        } else if i >= MM_RSP_REGS_PC >> 16 && i <= (MM_RSP_REGS_PC + 0xFFFF) >> 16 {
            device.memory.memory_map_read[i] = device::rsp_interface::read_regs2;
            device.memory.memory_map_write[i] = device::rsp_interface::write_regs2;
        } else if i >= MM_DPC_REGS >> 16 && i <= (MM_DPC_REGS + 0xFFFF) >> 16 {
            device.memory.memory_map_read[i] = device::rdp::read_regs_dpc;
            device.memory.memory_map_write[i] = device::rdp::write_regs_dpc;
        } else if i >= MM_DPS_REGS >> 16 && i <= (MM_DPS_REGS + 0xFFFF) >> 16 {
            device.memory.memory_map_read[i] = device::rdp::read_regs_dps;
            device.memory.memory_map_write[i] = device::rdp::write_regs_dps;
        } else if i >= MM_MI_REGS >> 16 && i <= (MM_MI_REGS + 0xFFFF) >> 16 {
            device.memory.memory_map_read[i] = device::mi::read_regs;
            device.memory.memory_map_write[i] = device::mi::write_regs;
        } else if i >= MM_VI_REGS >> 16 && i <= (MM_VI_REGS + 0xFFFF) >> 16 {
            device.memory.memory_map_read[i] = device::vi::read_regs;
            device.memory.memory_map_write[i] = device::vi::write_regs;
        } else if i >= MM_AI_REGS >> 16 && i <= (MM_AI_REGS + 0xFFFF) >> 16 {
            device.memory.memory_map_read[i] = device::ai::read_regs;
            device.memory.memory_map_write[i] = device::ai::write_regs;
        } else if i >= MM_PI_REGS >> 16 && i <= (MM_PI_REGS + 0xFFFF) >> 16 {
            device.memory.memory_map_read[i] = device::pi::read_regs;
            device.memory.memory_map_write[i] = device::pi::write_regs;
        } else if i >= MM_RI_REGS >> 16 && i <= (MM_RI_REGS + 0xFFFF) >> 16 {
            device.memory.memory_map_read[i] = device::ri::read_regs;
            device.memory.memory_map_write[i] = device::ri::write_regs;
        } else if i >= MM_SI_REGS >> 16 && i <= (MM_SI_REGS + 0xFFFF) >> 16 {
            device.memory.memory_map_read[i] = device::si::read_regs;
            device.memory.memory_map_write[i] = device::si::write_regs;
        } else if (MM_DOM2_ADDR2 >> 16..=(MM_DOM2_ADDR2 + 0xFFFFF) >> 16).contains(&i) {
            device.memory.memory_map_read[i] = device::cart::sram::read_mem;
            device.memory.memory_map_write[i] = device::cart::sram::write_mem;
        } else if device.cart.rom.len() <= MM_IS_VIEWER - MM_CART_ROM
            && i >= MM_IS_VIEWER >> 16
            && i <= (MM_IS_VIEWER + 0xFFFF) >> 16
        {
            device.memory.memory_map_read[i] = device::is_viewer::read_mem;
            device.memory.memory_map_write[i] = device::is_viewer::write_mem;
        } else if (MM_CART_ROM >> 16..=(MM_CART_ROM + 0x0FBFFFFF) >> 16).contains(&i) {
            device.memory.memory_map_read[i] = device::cart::rom::read_mem;
            device.memory.memory_map_write[i] = device::cart::rom::write_mem;
        } else if i >= MM_PIF_MEM >> 16 && i <= (MM_PIF_MEM + 0xFFFF) >> 16 {
            device.memory.memory_map_read[i] = device::pif::read_mem;
            device.memory.memory_map_write[i] = device::pif::write_mem;
        } else if i >= MM_SC64_BUFFER >> 16 && i <= (MM_SC64_BUFFER + 0xFFFF) >> 16 {
            device.memory.memory_map_read[i] = device::cart::sc64::read_mem;
            device.memory.memory_map_write[i] = device::cart::sc64::write_mem;
        } else if i >= MM_SC64_REGS >> 16 && i <= (MM_SC64_REGS + 0xFFFF) >> 16 {
            device.memory.memory_map_read[i] = device::cart::sc64::read_regs;
            device.memory.memory_map_write[i] = device::cart::sc64::write_regs;
        }
    }
}

#[test]
fn buffered_doubleword_uses_one_slot_and_survives_count_rebase() {
    use device::cop0::COP0_COUNT_REG;
    let mut d = device::Device::new(false);
    device::rdram::init(&mut d).unwrap();
    init(&mut d);
    let start = d.cpu.cop0.regs[COP0_COUNT_REG];
    write_doubleword(&mut d, 0x100, 0x11223344_55667788, None);
    for i in 0..3 {
        data_write(&mut d, 0x200 + 4 * i, 1, u32::MAX, None);
    }
    assert_eq!(d.cpu.cop0.regs[COP0_COUNT_REG], start);
    assert_eq!(device::rdram::peek_word(&d, 0x104), 0x55667788);
    data_write(&mut d, 0x300, 2, u32::MAX, None);
    assert_eq!(d.cpu.cop0.regs[COP0_COUNT_REG], start + 24);
    d.memory.writes.rebase(start + 24, 10);
    d.cpu.cop0.regs[COP0_COUNT_REG] = 10;
    drain_writes(&mut d);
    assert_eq!(d.cpu.cop0.regs[COP0_COUNT_REG], 10 + 4 * 12);
    drain_writes(&mut d);
    assert_eq!(d.cpu.cop0.regs[COP0_COUNT_REG], 10 + 4 * 12);
}

#[test]
fn cached_kernel_physical_address() {
    assert!(!extended_addressing(0));
    assert!(!extended_addressing(0x88)); // Supervisor
    assert!(!extended_addressing(0x90)); // User
    assert!(extended_addressing(0x90 | device::cop0::COP0_STATUS_EXL));
    assert!(extended_addressing(0x88 | device::cop0::COP0_STATUS_ERL));
    let mut dev = device::Device::new(false);
    dev.cpu.cop0.regs[device::cop0::COP0_STATUS_REG] |= 0x80;
    let addr = 0x9800_0000_0012_3450;
    for op in [AccessType::Read, AccessType::Write] {
        assert_eq!(
            translate_address(&mut dev, addr, op),
            (0x12_3450, Some(addr), false)
        );
    }
}

#[test]
fn alignment_precedes_translation_and_reverse_lanes() {
    use device::cop0::*;
    let mut d = device::Device::new(false);
    d.cpu.cop0.regs[COP0_STATUS_REG] = (1 << 25) | 0x10;
    let raw = 0x1234_5678_0000_2001;
    assert!(translate_aligned::<4>(&mut d, raw, AccessType::Write).2);
    let regs = &d.cpu.cop0.regs;
    assert_eq!(regs[COP0_CAUSE_REG], COP0_CAUSE_EXCCODE_ADES);
    assert_eq!(regs[COP0_BADVADDR_REG], 0x1234_5600_0000_2001);
    assert_eq!(regs[COP0_ENTRYHI_REG], 0x2000);
    d.cpu.cop0.regs[COP0_STATUS_REG] = (1 << 25) | 0x10;
    assert!(translate_aligned::<1>(&mut d, 0x2001, AccessType::Read).2);
    assert_eq!(d.cpu.cop0.regs[COP0_BADVADDR_REG], 0x2001);
}

#[test]
fn bus_widths_preserve_neighboring_words_and_register_mirrors() {
    let mut d = device::Device::new(false);
    device::rdram::init(&mut d).unwrap();
    init(&mut d);
    let sp = MM_RSP_MEM as u64;
    data_write(&mut d, sp + 4, 0x1234_5678, u32::MAX, None);
    write_doubleword(&mut d, sp, 0xabcd_ef01_9876_5432, None);
    assert_eq!(data_read(&mut d, sp, AccessSize::Word, None), 0xabcd_ef01);
    assert_eq!(
        data_read(&mut d, sp + 4, AccessSize::Word, None),
        0x1234_5678
    );
    let pif = MM_PIF_MEM as u64 + 0x7c0;
    d.pif.ram[..8].fill(0xff);
    data_write(&mut d, pif, 0x5678_0000, 0xff_0000, None);
    assert_eq!(d.pif.ram[..8], [0x56, 0x78, 0, 0, 0xff, 0xff, 0xff, 0xff]);
    let bank = MM_RDRAM_REGS as u64;
    for offset in (0..512).step_by(64) {
        assert_eq!(
            data_read(&mut d, bank + offset, AccessSize::Word, None),
            0xb419_0010
        );
    }
    for offset in [0x28, 0x3c, 0x200, 0x3fc] {
        data_write(&mut d, bank + offset, 1, u32::MAX, None);
        assert_eq!(data_read(&mut d, bank + offset, AccessSize::Word, None), 0);
    }
}
