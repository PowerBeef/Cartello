use crate::{device, ui};
use std::ops::{Deref, DerefMut};

const RDRAM_CONFIG_REG: usize = 0;
const RDRAM_DELAY_REG: usize = 2;
const RDRAM_RAS_INTERVAL_REG: usize = 6;
pub const RDRAM_REGS_COUNT: usize = 10;

pub const RDRAM_MASK: usize = 0xFFFFFF;

// Keep the allocator's original Vec layout. Only the aligned window is shared
// with the GPU and serialized. Moving this owner never moves the allocation.
#[derive(Default)]
pub struct Memory {
    bytes: Vec<u8>,
    start: usize,
    len: usize,
}

impl Memory {
    const ALIGN: usize = 64 * 1024;

    fn zeroed(len: usize) -> std::io::Result<Self> {
        let size = len
            .checked_add(Self::ALIGN - 1)
            .ok_or(std::io::ErrorKind::OutOfMemory)?;
        let mut bytes = Vec::<u8>::new();
        bytes
            .try_reserve_exact(size)
            .map_err(std::io::Error::other)?;
        bytes.resize(size, 0);
        let start = bytes.as_ptr().align_offset(Self::ALIGN);
        Ok(Self { bytes, start, len })
    }
}

impl Deref for Memory {
    type Target = [u8];
    #[inline]
    fn deref(&self) -> &[u8] {
        &self.bytes[self.start..self.start + self.len]
    }
}

impl DerefMut for Memory {
    #[inline]
    fn deref_mut(&mut self) -> &mut [u8] {
        &mut self.bytes[self.start..self.start + self.len]
    }
}

impl Clone for Memory {
    fn clone(&self) -> Self {
        // Only live device RAM is imported. Snapshots need no alignment padding.
        Self {
            bytes: self.to_vec(),
            start: 0,
            len: self.len,
        }
    }
    fn clone_from(&mut self, other: &Self) {
        if self.len == other.len {
            self.copy_from_slice(other);
        } else {
            *self = other.clone();
        }
    }
}

impl serde::Serialize for Memory {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.deref().serialize(serializer)
    }
}

impl<'de> serde::Deserialize<'de> for Memory {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut memory = Self::default();
        Self::deserialize_in_place(deserializer, &mut memory)?;
        Ok(memory)
    }

    fn deserialize_in_place<D: serde::Deserializer<'de>>(
        deserializer: D,
        memory: &mut Self,
    ) -> Result<(), D::Error> {
        // Postcard encodes a Vec<u8> as a length followed by contiguous bytes.
        // Only the staging device is deserialized. Live RDRAM remains GPU-aligned.
        let bytes = <&[u8]>::deserialize(deserializer)?;
        if bytes.len() > 8 * 1024 * 1024 {
            return Err(serde::de::Error::custom("Invalid RDRAM length"));
        }
        if memory.len == bytes.len() {
            memory.copy_from_slice(bytes);
        } else {
            memory.bytes.clear();
            memory.bytes.extend_from_slice(bytes);
            memory.start = 0;
            memory.len = bytes.len();
        }
        Ok(())
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Rdram {
    pub mem: Memory,
    pub size: u32,
    pub regs: [[u32; RDRAM_REGS_COUNT]; 4],
}

impl Rdram {
    /// Clone `other` into `self`, reusing `self.mem`'s allocation so it is not reallocated
    /// (and keeps its address, which the RDP holds) when the sizes match.
    pub fn clone_state_from(&mut self, other: &Rdram) {
        // Destructure so adding a field to Rdram forces this to be updated.
        let Rdram { mem, size, regs } = other;
        self.mem.clone_from(mem);
        self.size = *size;
        self.regs = *regs;
    }
}

// Lookahead does not advance guest time. It still needs visibility of
// RDP stores before the CPU can read the shared backing allocation.
#[inline]
pub(super) fn peek_word(device: &device::Device, address: u64) -> u32 {
    let masked_address = address as usize & RDRAM_MASK;
    #[cfg(not(test))]
    ui::video::check_rdram_read(masked_address as u32, 4);
    u32::from_ne_bytes(
        device
            .rdram
            .mem
            .get(masked_address..masked_address + 4)
            .unwrap_or(&[0; 4])
            .try_into()
            .unwrap_or_default(),
    )
}

#[inline]
fn read_cycles(
    device: &device::Device,
    address: u64,
    access_size: device::memory::AccessSize,
) -> u64 {
    // The load sweep constrains first-word latency. Sparse VI grants
    // alone leave the median unchanged. Retain the measured scanout
    // and same-bank costs before testing for a contested data slot.
    // Charge turnaround once on the first beat. These are representative
    // latencies. The native bus applies refresh and dirty row stalls separately.
    match access_size {
        device::memory::AccessSize::Word => {
            let same_bank = device.vi.scanout_bank() == Some(address >> 20);
            rdram_cycles_per_word(4) + if same_bank { 3 } else { 0 }
        }
        device::memory::AccessSize::Dword => rdram_cycles_per_word(8),
        device::memory::AccessSize::Dcache => {
            let turnaround = if address & 15 == 0 {
                5 + u64::from(device.vi.scanout_bank().is_some())
            } else {
                0
            };
            rdram_cycles_per_word(16) + turnaround
        }
        device::memory::AccessSize::Icache => rdram_cycles_per_word(32),
        device::memory::AccessSize::None => unreachable!(),
    }
}

pub fn read_mem(
    device: &mut device::Device,
    address: u64,
    access_size: device::memory::AccessSize,
) -> u32 {
    let latency = read_cycles(device, address, access_size);
    device::cop0::add_cycles(device, latency);
    #[cfg(cartello_native)]
    {
        use crate::native::{bus, fence};
        let end = device.cpu.cop0.regs[device::cop0::COP0_COUNT_REG];
        let when = if matches!(access_size, device::memory::AccessSize::Dword) && address & 4 == 0 {
            device::bus::sysad::<2>(end + latency)[0]
        } else {
            device::bus::sysad::<1>(end)[0]
        };
        if matches!(access_size, device::memory::AccessSize::Dword) && address & 4 != 0 {
            bus::observe_at(device, when);
        } else {
            let wait = bus::acquire(device, when, address as usize, false) - when;
            device::cop0::add_cycles(device, wait.div_ceil(device::bus::CPU));
        }
        fence(device, address as usize & RDRAM_MASK, 4);
    }
    peek_word(device, address)
}

// Only complete, aligned cache lines in installed RAM can use a single
// host transfer. Register space, partial ranges and unpopulated memory
// retain the bus's per-word handlers. The 16 MiB RDRAM mirror is applied
// to the physical address before indexing the 4 or 8 MiB allocation.
#[inline]
fn line_start<const WORDS: usize>(device: &device::Device, address: u64) -> Option<usize> {
    const { assert!(WORDS == 4 || WORDS == 8) };
    let start = address as usize & RDRAM_MASK;
    let bytes = WORDS * 4;
    (address < device::memory::MM_RDRAM_REGS as u64
        && start.is_multiple_of(bytes)
        && start + bytes <= device.rdram.mem.len())
    .then_some(start)
}

#[cfg(cartello_native)]
pub(super) fn data_burst(d: &device::Device, address: u64) -> Option<(usize, u64)> {
    let start = line_start::<4>(d, address)?;
    let cycles =
        read_cycles(d, address, device::memory::AccessSize::Dcache) + 3 * rdram_cycles_per_word(16);
    Some((start, cycles))
}

#[inline]
pub(super) fn read_line<const WORDS: usize>(
    device: &mut device::Device,
    address: u64,
    size: device::memory::AccessSize,
    _requested: u64,
) -> Option<[u32; WORDS]> {
    // Preserve measured whole-line timing, including one D-cache turnaround.
    let cycles = read_cycles(device, address, size)
        + (WORDS as u64 - 1) * rdram_cycles_per_word(WORDS as u64 * 4);
    #[cfg(cartello_native)]
    {
        let start = line_start::<WORDS>(device, address)?;
        device.native.bus.fills += 1;
        crate::native::fence(device, start, WORDS * 4);
        let end = device.cpu.cop0.regs[device::cop0::COP0_COUNT_REG] + cycles;
        let times = device::bus::sysad::<WORDS>(end);
        let mut words = [0; WORDS];
        let mut delay = 0;
        for (when, i) in times
            .into_iter()
            .zip(device::bus::refill_order::<WORDS>(_requested))
        {
            if i & 1 == 0 {
                delay =
                    crate::native::bus::acquire(device, when + delay, start + i * 4, false) - when;
            } else {
                crate::native::bus::observe_at(device, when + delay);
            }
            words[i] = peek_word(device, address + i as u64 * 4);
        }
        device::cop0::add_cycles(device, cycles + delay.div_ceil(device::bus::CPU));
        return Some(words);
    }
    #[cfg(not(cartello_native))]
    {
        let words = peek_line::<WORDS>(device, address)?;
        device::cop0::add_cycles(device, cycles);
        Some(words)
    }
}

#[inline]
pub(super) fn peek_line<const WORDS: usize>(
    device: &device::Device,
    address: u64,
) -> Option<[u32; WORDS]> {
    let start = line_start::<WORDS>(device, address)?;
    #[cfg(not(test))]
    ui::video::check_rdram_read(start as u32, (WORDS * 4) as u32);
    let (words, _) = device.rdram.mem[start..start + WORDS * 4].as_chunks::<4>();
    Some(std::array::from_fn(|i| u32::from_ne_bytes(words[i])))
}

#[inline]
pub(super) fn write_line<const WORDS: usize>(
    device: &mut device::Device,
    address: u64,
    words: [u32; WORDS],
) -> bool {
    let Some(start) = line_start::<WORDS>(device, address) else {
        return false;
    };
    // MI repeat mode consumes the first beat and changes the handler for
    // subsequent beats, so the bus must dispatch each word in that mode.
    if device.mi.regs[device::mi::MI_INIT_MODE_REG] & device::mi::MI_INIT_MODE != 0 {
        return false;
    }
    #[cfg(cartello_native)]
    {
        device.native.bus.writebacks += 1;
        crate::native::fence(device, start, WORDS * 4);
        // The writeback caller has already charged the whole burst.
        let end = device.cpu.cop0.regs[device::cop0::COP0_COUNT_REG];
        let mut delay = 0;
        for (i, when) in device::bus::sysad::<WORDS>(end).into_iter().enumerate() {
            if i & 1 == 0 {
                delay =
                    crate::native::bus::acquire(device, when + delay, start + i * 4, true) - when;
            } else {
                crate::native::bus::observe_at(device, when + delay);
            }
            let at = start + i * 4;
            device.rdram.mem[at..at + 4].copy_from_slice(&words[i].to_ne_bytes());
            crate::native::store_word(device, at, words[i], u32::MAX);
        }
        device::cop0::add_cycles(device, delay.div_ceil(device::bus::CPU));
        return true;
    }
    #[cfg(not(cartello_native))]
    {
        #[cfg(not(test))]
        ui::video::check_rdram_write(start as u32, (WORDS * 4) as u32);
        let (dest, _) = device.rdram.mem[start..start + WORDS * 4].as_chunks_mut::<4>();
        dest.copy_from_slice(&words.map(u32::to_ne_bytes));
        true
    }
}

pub fn write_mem(device: &mut device::Device, address: u64, value: u32, mask: u32) {
    let masked_address = address as usize & RDRAM_MASK;

    #[cfg(cartello_native)]
    crate::native::access(device, masked_address, 4);
    // Headless unit tests have no RDP timeline to synchronize.
    #[cfg(not(test))]
    ui::video::check_rdram_write(masked_address as u32, 4);

    let mut data = u32::from_ne_bytes(
        device
            .rdram
            .mem
            .get(masked_address..masked_address + 4)
            .unwrap_or(&[0; 4])
            .try_into()
            .unwrap_or_default(),
    );
    device::memory::masked_write_32(&mut data, value, mask);
    device
        .rdram
        .mem
        .get_mut(masked_address..masked_address + 4)
        .unwrap_or(&mut [0; 4])
        .copy_from_slice(&data.to_ne_bytes());
    #[cfg(cartello_native)]
    crate::native::store_word(device, masked_address, data, mask);
}

pub fn set_write_handler(
    device: &mut device::Device,
    handler: fn(&mut device::Device, u64, u32, u32),
) {
    for item in device
        .memory
        .memory_map_write
        .iter_mut()
        .take(0x3F00000 >> 16)
    {
        *item = handler;
    }
}

pub fn write_mem_repeat(device: &mut device::Device, address: u64, value: u32, mask: u32) {
    // SB and SH also drive the other lanes of the repeated bus word.
    let lane = mask.leading_zeros() as usize / 8;
    let pair = (u64::from(value) << 32) | u64::from(value);
    repeat(device, address as usize + lane, pair);
}

// MI counts bytes from the enclosing 64-bit beat. Bursts wrap inside
// the original 2 KiB page, even when the last byte crosses its end.
pub(super) fn repeat(device: &mut device::Device, address: usize, pattern: u64) {
    let start = address & RDRAM_MASK;
    let count = (device.mi.regs[device::mi::MI_INIT_MODE_REG] & device::mi::MI_INIT_LENGTH_MASK)
        as usize
        + 1;
    let length = count.saturating_sub(start & 7);
    let first = length.min(2048 - (start & 2047));
    for (base, size) in [(start, first), (start & !2047, length - first)] {
        if size != 0 {
            let aligned = base & !3;
            let end = (base + size).next_multiple_of(4);
            #[cfg(cartello_native)]
            crate::native::access(device, aligned, end - aligned);
            ui::video::check_rdram_write(aligned as u32, (end - aligned) as u32);
            repeat_bytes(&mut device.rdram.mem, base, size, pattern.to_be_bytes());
            #[cfg(cartello_native)]
            crate::native::store_span(device, base, size);
        }
    }
    device.mi.regs[device::mi::MI_INIT_MODE_REG] &= !device::mi::MI_INIT_MODE;
    set_write_handler(device, write_mem);
}

pub fn read_regs(
    device: &mut device::Device,
    address: u64,
    access_size: device::memory::AccessSize,
) -> u32 {
    // register reads use the same RDRAM transfer as memory (n64-systembench: RDRAM U64R)
    device::cop0::add_cycles(
        device,
        match access_size {
            device::memory::AccessSize::Dword => const { rdram_cycles_per_word(8) },
            _ => const { rdram_cycles_per_word(4) },
        },
    );
    register(address).map_or(0, |(chip, reg)| device.rdram.regs[chip][reg])
}

fn register(address: u64) -> Option<(usize, usize)> {
    // Each chip mirrors its 64-byte bank through the first 512 bytes.
    // Reserved slots and the row window read zero and ignore writes.
    let reg = ((address >> 2) & 15) as usize;
    (address & 0x200 == 0 && reg < RDRAM_REGS_COUNT)
        .then_some((((address >> 13) & 3) as usize, reg))
}

pub fn write_regs(device: &mut device::Device, address: u64, value: u32, mask: u32) {
    if let Some((chip, reg)) = register(address) {
        device::memory::masked_write_32(&mut device.rdram.regs[chip][reg], value, mask)
    }
}

pub fn init(device: &mut device::Device) -> std::io::Result<()> {
    device.rdram.mem = Memory::zeroed(device.rdram.size as usize)?;

    #[cfg(feature = "achievements")]
    crate::retroachievements::set_rdram(device.rdram.mem.as_ptr(), device.rdram.size as usize);

    // IPL initialization is skipped. Seed the post-boot values seen in
    // nemu64-test's RDRAM register sweep for both memory configurations.
    for regs in &mut device.rdram.regs {
        regs[RDRAM_CONFIG_REG] = 0xb419_0010;
        regs[RDRAM_DELAY_REG] = 0x2b3b_1a0b;
        regs[RDRAM_RAS_INTERVAL_REG] = 0x101c_0a04;
    }
    // Publish the installed size at both IPL handoff locations.
    device
        .rdram
        .mem
        .get_mut(0x318..0x318 + 4)
        .unwrap_or(&mut [0; 4])
        .copy_from_slice(&device.rdram.size.to_ne_bytes());
    device
        .rdram
        .mem
        .get_mut(0x3f0..0x3f0 + 4)
        .unwrap_or(&mut [0; 4])
        .copy_from_slice(&device.rdram.size.to_ne_bytes());

    #[cfg(cartello_native)]
    {
        device.ri.regs[device::ri::RI_REFRESH_REG] = device::bus::banks::IPL_REFRESH;
    }
    device.ri.regs[device::ri::RI_MODE_REG] = 0x0e;
    device.ri.regs[device::ri::RI_CONFIG_REG] = 0x40;
    Ok(())
}

pub const fn rdram_calculate_cycles(length: u64) -> u64 {
    31 + (length / 3) // https://hcs64.com/dma.html, https://github.com/rasky/n64-systembench
}

const fn rdram_cycles_per_word(access_size: u64) -> u64 {
    rdram_calculate_cycles(access_size) / (access_size / 4)
}

#[test]
fn disk_state_decodes_into_the_spare_without_changing_the_wire_format() {
    let mut original = device::Device::new(false);
    original.rdram.mem = Memory::zeroed(4 * 1024 * 1024).unwrap();
    original.rdram.size = 4 * 1024 * 1024;
    original.rdram.mem[123] = 0xfb;
    let wire = postcard::to_stdvec(&original).unwrap();
    let mut spare = device::Device::new(false);
    use serde::Deserialize;
    device::Device::deserialize_in_place(
        &mut postcard::Deserializer::from_bytes(&wire),
        &mut *spare,
    )
    .unwrap();
    let address = spare.rdram.mem.as_ptr();
    spare.rdram.mem[123] = 0;
    device::Device::deserialize_in_place(
        &mut postcard::Deserializer::from_bytes(&wire),
        &mut *spare,
    )
    .unwrap();
    assert_eq!(spare.rdram.mem.as_ptr(), address);
    assert_eq!(spare.rdram.mem[123], 0xfb);
    assert_eq!(postcard::to_stdvec(&spare).unwrap(), wire);
}

#[test]
fn aligned_memory_preserves_snapshot_layout_and_address() {
    for size in [0x400000, 0x800000] {
        let mut memory = Memory::zeroed(size).unwrap();
        let address = memory.as_ptr();
        assert_eq!(address.align_offset(Memory::ALIGN), 0);
        memory[size - 1] = 17;
        let bytes = postcard::to_stdvec(&memory).unwrap();
        assert_eq!(bytes, postcard::to_stdvec(&memory.to_vec()).unwrap());
        let snapshot: Memory = postcard::from_bytes(&bytes).unwrap();
        memory.fill(0);
        memory.clone_from(&snapshot);
        assert_eq!(memory.as_ptr(), address);
        assert_eq!(memory[size - 1], 17);
    }
}

fn repeat_bytes(mem: &mut [u8], base: usize, length: usize, bytes: [u8; 8]) {
    for index in base..base + length {
        // RDRAM is stored in native-endian u32 words.
        if let Some(dest) = mem.get_mut(index ^ 3) {
            *dest = bytes[index & 7];
        }
    }
}

#[test]
fn partial_repeat_preserves_edges_and_word_order() {
    let mut data = [0xff; 16];
    repeat_bytes(&mut data, 3, 8, 0x0123456789abcdef_u64.to_be_bytes());
    assert_eq!(
        data,
        [
            0x67, 255, 255, 255, 0xef, 0xcd, 0xab, 0x89, 255, 0x45, 0x23, 1, 255, 255, 255, 255
        ]
    );
}
