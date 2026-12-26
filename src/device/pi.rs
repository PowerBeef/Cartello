use crate::device;
use crate::ui;
use rand::Rng;

const PI_DRAM_ADDR_REG: usize = 0;
const PI_CART_ADDR_REG: usize = 1;
const PI_RD_LEN_REG: usize = 2;
const PI_WR_LEN_REG: usize = 3;
pub const PI_STATUS_REG: usize = 4;
const PI_BSD_DOM1_LAT_REG: usize = 5;
const PI_BSD_DOM1_PWD_REG: usize = 6;
const PI_BSD_DOM1_PGS_REG: usize = 7;
const PI_BSD_DOM1_RLS_REG: usize = 8;
const PI_BSD_DOM2_LAT_REG: usize = 9;
const PI_BSD_DOM2_PWD_REG: usize = 10;
const PI_BSD_DOM2_PGS_REG: usize = 11;
const PI_BSD_DOM2_RLS_REG: usize = 12;
//const UNKNOWN_REG: usize = 13; //LibDragon
pub const PI_REGS_COUNT: usize = 14;

/* PI_STATUS - read */
const PI_STATUS_DMA_BUSY: u32 = 1 << 0;
pub const PI_STATUS_IO_BUSY: u32 = 1 << 1;
//const PI_STATUS_ERROR: u32 = 1 << 2;
const PI_STATUS_INTERRUPT: u32 = 1 << 3;

/* PI_STATUS - write */
const PI_STATUS_RESET: u32 = 1 << 0;
const PI_STATUS_CLR_INTR: u32 = 1 << 1;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Pi {
    pub regs: [u32; PI_REGS_COUNT],
}

pub fn read_regs(
    device: &mut device::Device,
    address: u64,
    _access_size: device::memory::AccessSize,
) -> u32 {
    device::cop0::add_cycles(device, 20);
    let reg = (address & 0xFFFF) >> 2;
    #[cfg(cartello_native)]
    if matches!(reg as usize, PI_DRAM_ADDR_REG | PI_CART_ADDR_REG)
        && let Some((dram, cart)) = crate::native::bus::rom_cursor(device)
    {
        return if reg as usize == PI_DRAM_ADDR_REG {
            dram
        } else {
            cart
        };
    }
    match reg as usize {
        PI_RD_LEN_REG => 0x7F,
        PI_WR_LEN_REG => 0x7f - ((device.pi.regs[PI_WR_LEN_REG] >> 24) & 6),
        PI_CART_ADDR_REG => device.pi.regs[reg as usize] & 0xFFFFFFFE,
        PI_DRAM_ADDR_REG => device.pi.regs[reg as usize] & 0xFFFFFE,
        _ => device.pi.regs[reg as usize],
    }
}

fn dma_read(device: &mut device::Device) {
    #[cfg(cartello_native)]
    crate::native::bus::cancel_io(device, crate::native::bus::Client::Cartridge);
    let read = match cart_target(device.pi.regs[PI_CART_ADDR_REG]) {
        CartTarget::Rom => device::cart::rom::dma_read,
        CartTarget::Sc64 => device::cart::sc64::dma_read,
        CartTarget::Save => device::cart::sram::dma_read,
        CartTarget::Unknown => unknown_dma_read,
    };

    let cart_addr = device.pi.regs[PI_CART_ADDR_REG] & !1;
    let dram_addr = device.pi.regs[PI_DRAM_ADDR_REG] & 0xFFFFFE;
    let mut length = (device.pi.regs[PI_RD_LEN_REG] & 0xFFFFFF) + 1;

    #[cfg(cartello_native)]
    crate::native::edges::event(device, 65, "PI_OUT", cart_addr, length, dram_addr);
    /* PI seems to treat the first 128 bytes differently, see https://n64brew.dev/wiki/Peripheral_Interface#Unaligned_DMA_transfer */
    if length >= 0x7f && (length & 1) != 0 {
        length += 1;
    }

    // check RDP before PI reads from RDRAM
    #[cfg(cartello_native)]
    crate::native::access(device, dram_addr as usize, length as usize);
    ui::video::check_rdram_read(dram_addr, length);

    let cycles = read(device, cart_addr, dram_addr, length);

    #[cfg(cartello_native)]
    crate::native::bus::request(
        device,
        crate::native::bus::Client::Cartridge,
        device.cpu.cop0.regs[device::cop0::COP0_COUNT_REG] + cycles,
        cycles,
        u64::from(length),
    );
    device::events::create_event(device, device::events::EVENT_TYPE_PI, cycles);

    /* Update PI_DRAM_ADDR_REG and PI_CART_ADDR_REG */
    device.pi.regs[PI_DRAM_ADDR_REG] = (device.pi.regs[PI_DRAM_ADDR_REG] + length + 7) & !7;
    device.pi.regs[PI_CART_ADDR_REG] = (device.pi.regs[PI_CART_ADDR_REG] + length + 1) & !1;

    device.pi.regs[PI_STATUS_REG] |= PI_STATUS_DMA_BUSY
}

// PI fetches whole halfwords. The first 128-byte buffer starts at the
// low three bits of the destination and cannot cross a 2 KiB RDRAM page.
// Bytes masked out on write still advance the cartridge address.
// See docs/n64/pi-dma.md and the console captures linked there.
fn rom_dma(device: &mut device::Device, cart: u32, dram: u32, size: u32) -> u64 {
    let misalignment = dram & 7;
    let capacity = (128 - misalignment).min(0x800 - (dram & 0x7ff));
    let fetched = (size + 1) & !1;
    let first = size.min(capacity);
    // The last halfword of a full PI buffer is always written in full.
    let first_written =
        (first + u32::from(first + misalignment == 127)).saturating_sub(misalignment);
    let rest = if size > capacity {
        fetched - capacity
    } else {
        0
    };

    // When the transfer starts in the last doubleword of a page, the
    // following buffer also has reduced capacity. Its gap skips no ROM data.
    let second = if capacity < 8 {
        rest.min(128 - misalignment)
    } else {
        rest
    };
    let tail = rest - second;
    let span = if rest == 0 {
        first_written
    } else if tail == 0 {
        capacity + rest
    } else {
        capacity + 128 + tail
    };
    if span != 0 {
        #[cfg(cartello_native)]
        crate::native::access(device, dram as usize, span as usize);
        check_dma_write(dram, span);
    }
    // Keep the common aligned transfer contiguous, including large DMAs.
    if misalignment == 0 {
        device::cart::rom::copy_to_rdram(device, cart, dram, span);
    } else {
        device::cart::rom::copy_to_rdram(device, cart, dram, first_written);
        if rest != 0 {
            device::cart::rom::copy_to_rdram(device, cart + capacity, dram + capacity, second);
        }
        if tail != 0 {
            device::cart::rom::copy_to_rdram(
                device,
                cart + capacity + second,
                dram + capacity + 128,
                tail,
            );
        }
    }
    device.pi.regs[PI_DRAM_ADDR_REG] = (dram + span + 7) & !7;
    device.pi.regs[PI_CART_ADDR_REG] = cart + fetched;
    let adjustment = if size <= 8 && rest == 0 {
        misalignment
    } else {
        0
    };
    // The upper byte is outside the 24-bit length latch. Preserve the low
    // bits for partial writes without extending the serialized PI registers.
    device.pi.regs[PI_WR_LEN_REG] = (adjustment << 24) | (size - 1);
    let ticks = rom_dma_ticks(&device.pi, cart, fetched, capacity);
    let jitter = randomize_interrupt_time(&mut device.rng);
    let (rcp, cpu) = device::rsp_cpu::clock_ratio(device);
    (ticks + jitter) * cpu / rcp
}

// A cartridge page pays the bus address setup once. The independent
// 128-byte PI buffer must drain to DRAM even within the same bus page.
// See docs/n64/pi-dma.md for the timing model and its limits.
fn rom_dma_ticks(pi: &Pi, cart: u32, fetched: u32, capacity: u32) -> u64 {
    let page_size = 4u64 << (pi.regs[PI_BSD_DOM1_PGS_REG] & 15);
    let pages = ((u64::from(cart) & (page_size - 1)) + u64::from(fetched)).div_ceil(page_size);
    let setup = 15 + u64::from(pi.regs[PI_BSD_DOM1_LAT_REG]);
    let halfword =
        2 + u64::from(pi.regs[PI_BSD_DOM1_PWD_REG]) + u64::from(pi.regs[PI_BSD_DOM1_RLS_REG]);

    let first = fetched.min(capacity);
    let rest = fetched - first;
    let buffers = 1 + rest.div_ceil(128);
    let beats = first.div_ceil(8) + rest.div_ceil(8);
    pages * setup + u64::from(fetched / 2) * halfword + u64::from(12 * buffers + beats)
}

fn check_dma_write(address: u32, length: u32) {
    // Unit tests create a headless device without a GPU command processor.
    #[cfg(not(test))]
    ui::video::check_rdram_write(address, length);
    #[cfg(test)]
    let _ = (address, length);
}

fn dma_write(device: &mut device::Device) {
    #[cfg(cartello_native)]
    crate::native::bus::cancel_io(device, crate::native::bus::Client::Cartridge);
    let cart = device.pi.regs[PI_CART_ADDR_REG] & !1;
    let dram = device.pi.regs[PI_DRAM_ADDR_REG] & 0xFFFFFE;
    let size = (device.pi.regs[PI_WR_LEN_REG] & 0xFFFFFF) + 1;
    #[cfg(cartello_native)]
    {
        device.native.pi_requests += 1;
        #[cfg(cartello_native)]
        crate::native::edges::event(device, 65, "PI", cart, size, dram);
        device.native.pi_bytes += u64::from(size);
    }

    // Keep save media and flashcart commands on their original path.
    let peripheral = |device: &mut device::Device,
                      write: fn(&mut device::Device, u32, u32, u32) -> u64| {
        let mut length = size;
        if length >= 0x7f && length & 1 != 0 {
            length += 1;
        }
        if length <= 0x80 {
            length = length.saturating_sub(dram & 7);
        }
        #[cfg(cartello_native)]
        crate::native::access(device, dram as usize, length as usize);
        check_dma_write(dram, length);
        let cycles = write(device, cart, dram, length);
        device.pi.regs[PI_DRAM_ADDR_REG] = (device.pi.regs[PI_DRAM_ADDR_REG] + length + 7) & !7;
        device.pi.regs[PI_CART_ADDR_REG] = (device.pi.regs[PI_CART_ADDR_REG] + length + 1) & !1;
        device.pi.regs[PI_WR_LEN_REG] = size - 1;
        cycles
    };
    let cycles = match cart_target(cart) {
        CartTarget::Rom => rom_dma(device, cart, dram, size),
        CartTarget::Save => peripheral(device, device::cart::sram::dma_write),
        CartTarget::Sc64 => peripheral(device, device::cart::sc64::dma_write),
        CartTarget::Unknown => peripheral(device, unknown_dma_write),
    };
    #[cfg(cartello_native)]
    crate::native::bus::request(
        device,
        crate::native::bus::Client::Cartridge,
        device.cpu.cop0.regs[device::cop0::COP0_COUNT_REG] + cycles,
        cycles,
        (device.native.bus.traffic.rom.grants() * 8).max(u64::from(size)),
    );
    #[cfg(cartello_native)]
    if matches!(cart_target(cart), CartTarget::Rom) {
        device
            .native
            .bus
            .traffic
            .buffer_rom(device::bus::traffic::cartridge::Timing {
                cart,
                fetched: (size + 1) & !1,
                page: 4 << (device.pi.regs[PI_BSD_DOM1_PGS_REG] & 15),
                setup: 15 + device.pi.regs[PI_BSD_DOM1_LAT_REG],
                halfword: 2
                    + device.pi.regs[PI_BSD_DOM1_PWD_REG]
                    + device.pi.regs[PI_BSD_DOM1_RLS_REG],
            });
    }
    device::events::create_event(device, device::events::EVENT_TYPE_PI, cycles);
    device.pi.regs[PI_STATUS_REG] |= PI_STATUS_DMA_BUSY
}

enum CartTarget {
    Rom,
    Sc64,
    Save,
    Unknown,
}

fn cart_target(address: u32) -> CartTarget {
    use device::memory::{MM_CART_ROM, MM_DOM2_ADDR2, MM_PIF_MEM, MM_SC64_BUFFER};
    let address = address as usize;
    if (MM_SC64_BUFFER..MM_SC64_BUFFER + 0x2000).contains(&address) {
        CartTarget::Sc64
    } else if (MM_CART_ROM..MM_PIF_MEM).contains(&address) {
        CartTarget::Rom
    } else if (MM_DOM2_ADDR2..MM_CART_ROM).contains(&address) {
        CartTarget::Save
    } else {
        CartTarget::Unknown
    }
}

pub fn write_regs(device: &mut device::Device, address: u64, value: u32, mask: u32) {
    let reg = (address & 0xFFFF) >> 2;
    match reg as usize {
        PI_RD_LEN_REG => {
            device::memory::masked_write_32(&mut device.pi.regs[reg as usize], value, mask);
            device::pi::dma_read(device)
        }
        PI_WR_LEN_REG => {
            device::memory::masked_write_32(&mut device.pi.regs[reg as usize], value, mask);
            device::pi::dma_write(device)
        }
        PI_STATUS_REG => {
            if value & mask & PI_STATUS_CLR_INTR != 0 {
                device.pi.regs[reg as usize] &= !PI_STATUS_INTERRUPT;
                device::mi::clear_rcp_interrupt(device, device::mi::MI_INTR_PI);
            }
            if value & mask & PI_STATUS_RESET != 0 {
                #[cfg(cartello_native)]
                {
                    if let Some((dram, cart)) = crate::native::bus::rom_cursor(device) {
                        device.pi.regs[PI_DRAM_ADDR_REG] = dram;
                        device.pi.regs[PI_CART_ADDR_REG] = cart;
                    }
                    crate::native::bus::cancel_io(device, crate::native::bus::Client::Cartridge);
                    device::events::remove_event(device, device::events::EVENT_TYPE_PI);
                }
                device.pi.regs[PI_STATUS_REG] = 0
            }
        }
        PI_BSD_DOM1_LAT_REG | PI_BSD_DOM1_PWD_REG | PI_BSD_DOM2_LAT_REG | PI_BSD_DOM2_PWD_REG => {
            device::memory::masked_write_32(&mut device.pi.regs[reg as usize], value & 0xFF, mask)
        }
        PI_BSD_DOM1_PGS_REG | PI_BSD_DOM2_PGS_REG => {
            device::memory::masked_write_32(&mut device.pi.regs[reg as usize], value & 0xF, mask)
        }
        PI_BSD_DOM1_RLS_REG | PI_BSD_DOM2_RLS_REG => {
            device::memory::masked_write_32(&mut device.pi.regs[reg as usize], value & 0x3, mask)
        }
        _ => device::memory::masked_write_32(&mut device.pi.regs[reg as usize], value, mask),
    }
}

fn randomize_interrupt_time(rng: &mut rand::rngs::Xoshiro256PlusPlus) -> u64 {
    rng.next_u64() % 0x10
}

pub fn calculate_cycles(device: &mut device::Device, domain: i32, length: u32) -> u64 {
    let mut cycles: f64 = 0.0;
    let (page_size, latency, pulse_width, release, pages);
    let page_size_base: f64 = 2.0;

    if domain == 1 {
        latency = (device.pi.regs[PI_BSD_DOM1_LAT_REG] + 1) as f64;
        pulse_width = (device.pi.regs[PI_BSD_DOM1_PWD_REG] + 1) as f64;
        release = (device.pi.regs[PI_BSD_DOM1_RLS_REG] + 1) as f64;
        page_size = page_size_base.powf((device.pi.regs[PI_BSD_DOM1_PGS_REG] + 2) as f64);
    } else if domain == 2 {
        latency = (device.pi.regs[PI_BSD_DOM2_LAT_REG] + 1) as f64;
        pulse_width = (device.pi.regs[PI_BSD_DOM2_PWD_REG] + 1) as f64;
        release = (device.pi.regs[PI_BSD_DOM2_RLS_REG] + 1) as f64;
        page_size = page_size_base.powf((device.pi.regs[PI_BSD_DOM2_PGS_REG] + 2) as f64);
    } else {
        panic!("unknown pi dma")
    }
    pages = (length as f64 / page_size).ceil();

    cycles += (14.0 + latency) * pages;
    cycles += (pulse_width + release) * (length as f64 / 2.0);
    cycles += 5.0 * pages;
    cycles += randomize_interrupt_time(&mut device.rng) as f64;
    (cycles * 1.5) as u64 // Converting RCP clock speed to CPU clock speed
}

// A synchronous CPU read consumes the pending PI bus word. The timeout
// shares the PI event slot with DMA, so leave an actual DMA scheduled.
pub fn consume_latch(device: &mut device::Device) -> Option<u32> {
    let status = &mut device.pi.regs[PI_STATUS_REG];
    if *status & PI_STATUS_IO_BUSY == 0 {
        return None;
    }
    *status &= !PI_STATUS_IO_BUSY;
    if *status & PI_STATUS_DMA_BUSY == 0 {
        device::events::remove_event(device, device::events::EVENT_TYPE_PI);
    }
    Some(device.cart.latch)
}

// Single bus words and bulk transfers share a scheduler slot in v1.
// Only completion of a DMA raises MI.PI. Never replace the outstanding
// DMA deadline with the shorter IO timeout.
pub fn start_io(device: &mut device::Device, domain: i32) {
    device.pi.regs[PI_STATUS_REG] |= PI_STATUS_IO_BUSY;
    #[cfg(cartello_native)]
    crate::native::edges::event(
        device,
        65,
        "PIO",
        domain as u32,
        device.pi.regs[PI_STATUS_REG],
        0,
    );
    if device.pi.regs[PI_STATUS_REG] & PI_STATUS_DMA_BUSY == 0 {
        let cycles = calculate_cycles(device, domain, 4);
        device::events::create_event(device, device::events::EVENT_TYPE_PI, cycles);
    }
}

pub fn dma_event(device: &mut device::Device) {
    if device.pi.regs[PI_STATUS_REG] & PI_STATUS_DMA_BUSY == 0 {
        device.pi.regs[PI_STATUS_REG] &= !PI_STATUS_IO_BUSY;
        return;
    }
    #[cfg(cartello_native)]
    if !crate::native::bus::complete_io(
        device,
        crate::native::bus::Client::Cartridge,
        device::events::EVENT_TYPE_PI,
    ) {
        return;
    }
    device.pi.regs[PI_STATUS_REG] &= !(PI_STATUS_DMA_BUSY | PI_STATUS_IO_BUSY);
    device.pi.regs[PI_STATUS_REG] |= PI_STATUS_INTERRUPT;

    device::mi::set_rcp_interrupt(device, device::mi::MI_INTR_PI)
}

fn unknown_dma_read(
    device: &mut device::Device,
    mut _cart_addr: u32,
    mut _dram_addr: u32,
    length: u32,
) -> u64 {
    device::pi::calculate_cycles(device, 1, length)
}

fn unknown_dma_write(
    device: &mut device::Device,
    mut _cart_addr: u32,
    mut dram_addr: u32,
    length: u32,
) -> u64 {
    dram_addr &= device::rdram::RDRAM_MASK as u32;

    for i in 0..length {
        *device
            .rdram
            .mem
            .get_mut((dram_addr + i) as usize ^ device.byte_swap)
            .unwrap_or(&mut 0) = 0;
    }
    device::pi::calculate_cycles(device, 1, length)
}

#[cfg(any(test, cartello_native))]
pub(crate) mod tests {
    use super::*;
    use device::memory::AccessSize;

    const BASE: usize = 0x780;
    const ROM: u32 = device::memory::MM_CART_ROM as u32;

    fn fixture() -> Box<device::Device> {
        let mut d = device::Device::new(false);
        device::rdram::init(&mut d).unwrap();
        d.cart.rom = (0..512).map(|i| i as u8).collect();
        d
    }

    fn write(d: &mut device::Device, reg: usize, value: u32) {
        write_regs(d, reg as u64 * 4, value, u32::MAX);
    }

    #[test]
    fn cartridge_dma_clocks_count_pages_and_buffer_drains_separately() {
        let mut pi = Pi {
            regs: [0; PI_REGS_COUNT],
        };
        pi.regs[PI_BSD_DOM1_LAT_REG..=PI_BSD_DOM1_RLS_REG].copy_from_slice(&[64, 18, 7, 3]);
        let ticks = |offset, len, capacity| rom_dma_ticks(&pi, ROM + offset, len, capacity);
        assert_eq!(ticks(0, 128, 128), 79 + 64 * 23 + 28);
        assert_eq!(ticks(0, 256, 128) - ticks(0, 128, 128), 64 * 23 + 28);
        // A cartridge page crossing and an early RDRAM page end are independent.
        assert_eq!(ticks(2046, 16, 128) - ticks(0, 16, 128), 79);
        assert_eq!(ticks(0, 16, 8) - ticks(0, 16, 128), 12);
        assert_eq!(ticks(0, 1 << 20, 128), 12_449_792);
    }

    #[test]
    fn pio_timeout_does_not_interrupt_or_steal_a_dma_deadline() {
        let mut d = fixture();
        let irq = |d: &device::Device| d.mi.regs[device::mi::MI_INTR_REG] & device::mi::MI_INTR_PI;
        for domain in [1, 2] {
            start_io(&mut d, domain);
            assert_eq!(d.pi.regs[PI_STATUS_REG], PI_STATUS_IO_BUSY);
            device::events::remove_event(&mut d, device::events::EVENT_TYPE_PI);
            dma_event(&mut d);
            assert_eq!(irq(&d), 0);
            assert_eq!(d.pi.regs[PI_STATUS_REG], 0);
        }
        start(&mut d, 0);
        write(&mut d, PI_WR_LEN_REG, 255);
        let deadline = d.cpu.next_event_count;
        start_io(&mut d, 1);
        assert_eq!(d.cpu.next_event_count, deadline);
        device::events::remove_event(&mut d, device::events::EVENT_TYPE_PI);
        dma_event(&mut d);
        assert_ne!(irq(&d), 0);
        assert_eq!(d.pi.regs[PI_STATUS_REG], PI_STATUS_INTERRUPT);
        start_io(&mut d, 2);
        device::events::remove_event(&mut d, device::events::EVENT_TYPE_PI);
        dma_event(&mut d);
        assert_ne!(irq(&d), 0);
        assert_eq!(d.pi.regs[PI_STATUS_REG], PI_STATUS_INTERRUPT);
        write(&mut d, PI_STATUS_REG, PI_STATUS_CLR_INTR);
        assert_eq!(irq(&d), 0);
    }

    #[test]
    fn cartridge_latch_keeps_first_word_until_a_single_read() {
        use device::cart::rom::{read_mem, write_mem};
        let mut d = fixture();
        let addr = ROM as u64;
        write_mem(&mut d, addr, 0x1234_0000, 0xff_0000);
        let deadline = d.cpu.next_event_count;
        write_mem(&mut d, addr + 4, 0xffff_ffff, u32::MAX);
        assert_eq!(d.cpu.next_event_count, deadline);
        assert_eq!(read_mem(&mut d, addr + 8, AccessSize::Word), 0x1234_0000);
        assert_eq!(read_mem(&mut d, addr + 8, AccessSize::Word), 0x0809_0a0b);
        assert_eq!(d.pi.regs[PI_STATUS_REG], 0);
        assert!(device::events::get_event(&d, device::events::EVENT_TYPE_PI).is_none());

        write_mem(&mut d, addr, 1, u32::MAX);
        start(&mut d, 0);
        write(&mut d, PI_WR_LEN_REG, 7);
        assert_eq!(consume_latch(&mut d), Some(1));
        assert_eq!(d.pi.regs[PI_STATUS_REG], PI_STATUS_DMA_BUSY);
        assert!(device::events::get_event(&d, device::events::EVENT_TYPE_PI).is_some());
    }

    fn start(d: &mut device::Device, offset: usize) {
        d.rdram.mem[BASE..BASE + 544].fill(0xaa);
        write(d, PI_DRAM_ADDR_REG, (BASE + offset) as u32);
        write(d, PI_CART_ADDR_REG, ROM);
    }

    fn transfer(d: &mut device::Device, size: u32) -> [u32; 3] {
        write(d, PI_WR_LEN_REG, size - 1);
        assert_eq!(d.pi.regs[PI_STATUS_REG], PI_STATUS_DMA_BUSY);
        assert_eq!(d.cpu.next_event, device::events::EVENT_TYPE_PI);
        d.cpu.cop0.regs[device::cop0::COP0_COUNT_REG] = d.cpu.next_event_count;
        device::events::trigger_event(d);
        assert_eq!(d.pi.regs[PI_STATUS_REG], PI_STATUS_INTERRUPT);
        let intr = device::mi::MI_INTR_REG;
        assert_ne!(d.mi.regs[intr] & device::mi::MI_INTR_PI, 0);
        write(d, PI_STATUS_REG, PI_STATUS_CLR_INTR);
        assert_eq!(d.mi.regs[intr] & device::mi::MI_INTR_PI, 0);
        let mut read = |reg: usize| read_regs(d, reg as u64 * 4, AccessSize::Word);
        [
            read(PI_DRAM_ADDR_REG) - BASE as u32,
            read(PI_CART_ADDR_REG) - ROM,
            read(PI_WR_LEN_REG),
        ]
    }

    fn ram(d: &device::Device) -> [u8; 512] {
        std::array::from_fn(|i| d.rdram.mem[(BASE + i) ^ d.byte_swap])
    }

    #[test]
    fn cartridge_addresses_drive_followup() {
        let mut d = fixture();
        start(&mut d, 6);
        let regs = transfer(&mut d, 8);
        assert_eq!(&ram(&d)[4..10], &[0xaa, 0xaa, 0, 1, 0xaa, 0xaa]);
        assert_eq!(regs, [8, 8, 0x79]);
        assert_eq!(transfer(&mut d, 8), [16, 16, 0x7f]);
        assert_eq!(&ram(&d)[8..17], &[8, 9, 10, 11, 12, 13, 14, 15, 0xaa]);
    }

    #[test]
    fn cartridge_odd_sizes_and_page_gaps() {
        let mut d = fixture();
        start(&mut d, 0);
        assert_eq!(transfer(&mut d, 125), [128, 126, 0x7f]);
        assert_eq!(&ram(&d)[124..126], &[124, 0xaa]);
        start(&mut d, 0);
        assert_eq!(transfer(&mut d, 127), [128, 128, 0x7f]);
        assert_eq!(&ram(&d)[126..129], &[126, 127, 0xaa]);
        start(&mut d, 126);
        assert_eq!(transfer(&mut d, 129), [264, 130, 0x7f]);
        assert_eq!(&ram(&d)[126..130], &[0xaa, 0xaa, 2, 3]);
        assert_eq!(
            &ram(&d)[249..257],
            &[123, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 124]
        );
        assert_eq!(&ram(&d)[261..263], &[129, 0xaa]);
    }

    // Compare the cost of adding 128 bytes to an established transfer.
    // Differencing the recorded minima cancels much of the fixed cost of
    // polling PI_STATUS. This is not an absolute interrupt timing test.
    #[cfg_attr(test, test)]
    #[cfg_attr(test, ignore = "requires the external PI capture directory")]
    pub(crate) fn cartridge_dma_captures_timing() {
        let data = std::path::PathBuf::from(std::env::var_os("CARTELLO_PI_CAPTURE").unwrap());
        let mut pi = Pi {
            regs: [0; PI_REGS_COUNT],
        };
        pi.regs[PI_BSD_DOM1_LAT_REG..=PI_BSD_DOM1_RLS_REG].copy_from_slice(&[64, 18, 7, 3]);
        // The capture lacks an absolute DFS cartridge address. The first
        // alignment shows a setup-sized jump when length exceeds 352.
        // Treat the inferred offset as a hypothesis on the other 63.
        let inferred_cart = ROM + 2048 - 352;
        let mut errors = Vec::new();
        let mut aligned_errors = Vec::new();
        let mut deltas = Vec::new();
        for offset in (2..128).step_by(2) {
            let bytes =
                std::fs::read(data.join(format!("pidma_ram{:x}_rom0.log", BASE + offset))).unwrap();
            assert_eq!(bytes.len(), 383 * 1040);
            let rows = bytes.as_chunks::<1040>().0;
            let minimum = |size: usize| {
                let row = &rows[size - 1];
                let min = u16::from_be_bytes([row[512], row[513]]);
                let max = u16::from_be_bytes([row[514], row[515]]);
                assert!(min > 0 && min <= max);
                i64::from(min)
            };
            let ticks = |cart, size: usize| {
                rom_dma_ticks(&pi, cart, (size as u32 + 1) & !1, (128 - offset) as u32)
            };
            for size in 128..=255 {
                let observed = minimum(size + 128) - minimum(size);
                // Three CPU cycles per two RCP clocks, two per Count tick.
                let predicted =
                    |cart| ((ticks(cart, size + 128) - ticks(cart, size)) * 3 / 4) as i64;
                aligned_errors.push(observed.abs_diff(predicted(ROM)));
                deltas.push(observed);
                errors.push(observed.abs_diff(predicted(inferred_cart)));
            }
        }
        deltas.sort_unstable();
        errors.sort_unstable();
        aligned_errors.sort_unstable();
        let mid = errors.len() / 2;
        let p95 = errors.len() * 95 / 100;
        eprintln!(
            "{} PI deltas, median {} Count ticks, absolute error median {} p95 {}, aligned control median {} p95 {}",
            errors.len(),
            deltas[mid],
            errors[mid],
            errors[p95],
            aligned_errors[mid],
            aligned_errors[p95]
        );
        // Guard the slope against losing a whole buffer drain (21 ticks).
        assert!(errors[mid] < 10 && errors[p95] < 21);
    }

    // Optional local hardware sweep. See docs/n64/pi-dma.md for provenance.
    #[test]
    #[ignore = "requires the external PI capture directory"]
    fn cartridge_dma_captures() {
        compare_transfers(fixture());
    }

    #[cfg(cartello_native)]
    pub(crate) fn native_captures(mib: u32) {
        let mut d = device::Device::new(false);
        d.rdram.size = mib << 20;
        device::rdram::init(&mut d).unwrap();
        d.cart.rom = (0..512).map(|i| i as u8).collect();
        d.pi.regs[PI_BSD_DOM1_LAT_REG..=PI_BSD_DOM1_RLS_REG].copy_from_slice(&[64, 18, 7, 3]);
        compare_transfers(d);
    }

    fn compare_transfers(mut d: Box<device::Device>) {
        let data = std::path::PathBuf::from(std::env::var_os("CARTELLO_PI_CAPTURE").unwrap());
        let mut differences = [0usize; 5];
        let mut mismatches = 0;
        for offset in (0..128).step_by(2) {
            let path = data.join(format!("pidma_ram{:x}_rom0.log", BASE + offset));
            let bytes = std::fs::read(path).unwrap();
            assert_eq!(bytes.len(), 383 * 1040);
            for (i, row) in bytes.as_chunks::<1040>().0.iter().enumerate() {
                start(&mut d, offset);
                let regs = transfer(&mut d, i as u32 + 1);
                let before = ram(&d);
                transfer(&mut d, 8);
                let expected = |p: usize| u32::from_be_bytes(row[p..p + 4].try_into().unwrap());
                let diff = [
                    before != row[..512],
                    regs[0] != expected(516),
                    regs[1] != expected(520),
                    regs[2] != expected(524),
                    ram(&d) != row[528..],
                ];
                if diff.contains(&true) {
                    if mismatches == 0 {
                        eprintln!(
                            "First mismatch at offset {offset}, size {}, registers {regs:?}",
                            i + 1
                        );
                    }
                    mismatches += 1;
                    for (count, bad) in differences.iter_mut().zip(diff) {
                        *count += usize::from(bad);
                    }
                }
            }
        }
        assert_eq!(
            mismatches, 0,
            "24,512 records, differences [RAM, DRAM, CART, LEN, followup] = {differences:?}"
        );
    }
}
