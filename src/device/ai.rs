use crate::{device, ui};

const AI_DRAM_ADDR_REG: usize = 0;
const AI_LEN_REG: usize = 1;
// const AI_CONTROL_REG: usize = 2;
pub const AI_STATUS_REG: usize = 3;
const AI_DACRATE_REG: usize = 4;
// const AI_BITRATE_REG: usize = 5;
pub const AI_REGS_COUNT: usize = 6;

pub const AI_STATUS_BUSY: u32 = 0x40000000;
const AI_STATUS_FULL: u32 = 0x80000000;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Ai {
    pub regs: [u32; AI_REGS_COUNT],
    pub fifo: [AiDma; 2],
    pub last_read: u64,
    pub delayed_carry: bool,
    pub freq: u64,
}

#[derive(Copy, Clone, serde::Serialize, serde::Deserialize)]
pub struct AiDma {
    pub address: u64,
    pub length: u64,
    pub duration: u64,
}

fn get_remaining_dma_length(device: &device::Device) -> u64 {
    if device.ai.fifo[0].duration == 0 {
        return 0;
    }

    let next_ai_event = device::events::get_event(device, device::events::EVENT_TYPE_AI);
    if next_ai_event.is_none() {
        return 0;
    }

    let remaining_dma_duration = next_ai_event
        .unwrap()
        .count
        .saturating_sub(device.cpu.cop0.regs[device::cop0::COP0_COUNT_REG]);

    let dma_length = remaining_dma_duration * device.ai.fifo[0].length / device.ai.fifo[0].duration;
    dma_length & !7
}

fn get_dma_duration(device: &device::Device) -> u64 {
    let bytes_per_sample = 4; /* XXX: assume 16bit stereo - should depends on bitrate instead */
    let length = (device.ai.regs[AI_LEN_REG] & !7) as u64;

    (length * device.cpu.clock_rate) / (bytes_per_sample * device.ai.freq)
}

fn do_dma(device: &mut device::Device) {
    device.ai.last_read = device.ai.fifo[0].length;

    if device.ai.delayed_carry {
        device.ai.fifo[0].address += 0x2000;
    }

    device.ai.delayed_carry =
        ((device.ai.fifo[0].address + device.ai.fifo[0].length) & 0x1FFF) == 0;

    /* schedule end of dma event */
    device::events::create_event(
        device,
        device::events::EVENT_TYPE_AI,
        device.ai.fifo[0].duration,
    );
    device::mi::set_rcp_interrupt(device, device::mi::MI_INTR_AI);
}

fn play_consumed_samples(device: &mut device::Device, remaining: u64) {
    if remaining < device.ai.last_read {
        let diff = device.ai.fifo[0].length - device.ai.last_read;

        ui::audio::play_audio(
            device,
            (device.ai.fifo[0].address + diff) as usize,
            device.ai.last_read - remaining,
        );

        device.ai.last_read = remaining;
    }
}

// A DMA can span several fields without the guest reading AI_LEN. Drain
// only the part already played, using the same cursor as reads and completion.
// This neither advances the FIFO nor changes the scheduled AI interrupt.
fn drain_played(device: &mut device::Device) {
    if !device.online() && device.ai.regs[AI_STATUS_REG] & AI_STATUS_BUSY != 0 {
        let remaining = get_remaining_dma_length(device);
        play_consumed_samples(device, remaining);
    }
}

pub fn finish_field(device: &mut device::Device) {
    drain_played(device);
    ui::audio::finish_field(device);
}

fn fifo_push(device: &mut device::Device) {
    let duration = get_dma_duration(device);

    if (device.ai.regs[AI_STATUS_REG] & AI_STATUS_BUSY) != 0 {
        device.ai.fifo[1].address =
            device.ai.regs[AI_DRAM_ADDR_REG] as u64 & device::rdram::RDRAM_MASK as u64;
        device.ai.fifo[1].length = (device.ai.regs[AI_LEN_REG] & !7) as u64;
        device.ai.fifo[1].duration = duration;
        device.ai.regs[AI_STATUS_REG] |= AI_STATUS_FULL;
    } else {
        device.ai.fifo[0].address =
            device.ai.regs[AI_DRAM_ADDR_REG] as u64 & device::rdram::RDRAM_MASK as u64;
        device.ai.fifo[0].length = (device.ai.regs[AI_LEN_REG] & !7) as u64;
        device.ai.fifo[0].duration = duration;
        device.ai.regs[AI_STATUS_REG] |= AI_STATUS_BUSY;

        do_dma(device);
    }
}

fn fifo_pop(device: &mut device::Device) {
    if device.ai.regs[AI_STATUS_REG] & AI_STATUS_FULL != 0 {
        device.ai.fifo[0].address = device.ai.fifo[1].address;
        device.ai.fifo[0].length = device.ai.fifo[1].length;
        device.ai.fifo[0].duration = device.ai.fifo[1].duration;
        device.ai.regs[AI_STATUS_REG] &= !AI_STATUS_FULL;

        do_dma(device);
    } else {
        device.ai.regs[AI_STATUS_REG] &= !AI_STATUS_BUSY;
        device.ai.delayed_carry = false;
    }
}

pub fn read_regs(
    device: &mut device::Device,
    address: u64,
    _access_size: device::memory::AccessSize,
) -> u32 {
    let reg = (address & 0xFFFF) >> 2;
    let return_value = match reg as usize {
        AI_LEN_REG => {
            let value = get_remaining_dma_length(device);
            play_consumed_samples(device, value);
            value as u32
        }
        _ => device.ai.regs[reg as usize],
    };
    device::cop0::add_cycles(device, 20);
    return_value
}

pub fn write_regs(device: &mut device::Device, address: u64, value: u32, mask: u32) {
    let reg = (address & 0xFFFF) >> 2;
    match reg as usize {
        AI_LEN_REG => {
            device::memory::masked_write_32(&mut device.ai.regs[reg as usize], value, mask);
            if device.ai.regs[reg as usize] != 0 {
                if device.ai.regs[AI_STATUS_REG] & AI_STATUS_BUSY != 0 {
                    let remaining = get_remaining_dma_length(device);
                    play_consumed_samples(device, remaining);
                }
                fifo_push(device)
            }
        }
        AI_STATUS_REG => device::mi::clear_rcp_interrupt(device, device::mi::MI_INTR_AI),
        AI_DACRATE_REG => {
            if device.ai.regs[reg as usize] != value & mask {
                drain_played(device);
                ui::audio::flush(device);
                device.ai.freq = device.vi.clock / (1 + (value & mask)) as u64;
                ui::audio::update_freq(device);
            }
            device::memory::masked_write_32(&mut device.ai.regs[reg as usize], value, mask)
        }
        _ => device::memory::masked_write_32(&mut device.ai.regs[reg as usize], value, mask),
    }
}

pub fn dma_event(device: &mut device::Device) {
    play_consumed_samples(device, 0);

    fifo_pop(device);
}

#[test]
fn field_drain_shares_the_read_cursor_and_preserves_ai_timing() {
    use device::cop0::COP0_COUNT_REG;
    use device::events::{EVENT_TYPE_AI, create_event_at};
    let mut d = device::Device::new(false);
    d.ui.speed_limiter.enabled = true;
    d.ai.regs[AI_STATUS_REG] = AI_STATUS_BUSY;
    d.ai.fifo[0] = AiDma {
        address: 0,
        length: 320,
        duration: 800,
    };
    d.ai.last_read = 320;
    d.cpu.cop0.regs[COP0_COUNT_REG] = 200;
    create_event_at(&mut d, EVENT_TYPE_AI, 800);
    let before = d.cpu.events[EVENT_TYPE_AI];
    finish_field(&mut d);
    assert_eq!(d.ai.last_read, 240);
    assert_eq!(d.cpu.cop0.regs[COP0_COUNT_REG], 200);
    assert_eq!(read_regs(&mut d, 4, device::memory::AccessSize::Word), 240);
    assert_eq!(d.ai.last_read, 240);
    d.ui.speed_limiter.enabled = false;
    d.cpu.cop0.regs[COP0_COUNT_REG] = 411;
    finish_field(&mut d);
    assert_eq!(d.ai.last_read, 152);
    finish_field(&mut d);
    assert_eq!(d.ai.last_read, 152);
    assert!(d.cpu.events[EVENT_TYPE_AI] == before);
    assert_eq!(d.ai.regs[AI_STATUS_REG], AI_STATUS_BUSY);
    dma_event(&mut d);
    assert_eq!(d.ai.last_read, 0);
    assert_eq!(d.ai.regs[AI_STATUS_REG], 0);
}
