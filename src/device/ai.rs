use crate::{device, ui};

const AI_DRAM_ADDR_REG: usize = 0;
const AI_LEN_REG: usize = 1;
#[cfg(cartello_native)]
const AI_CONTROL_REG: usize = 2;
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

fn get_remaining_dma_length(device: &mut device::Device) -> u64 {
    #[cfg(cartello_native)]
    if device.native.lines.is_some() && device.ai.regs[AI_CONTROL_REG] & 1 == 0 {
        return device.ai.last_read;
    }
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
    // A read of AI_LEN or a field drain must not consume a sample
    // that is still waiting for an RI grant. Keep the DAC clock as the
    // other lower bound. No guest cycles are charged to the host mixer.
    #[cfg(cartello_native)]
    let dma_length = {
        crate::native::bus::retire_requests(device);
        if let Some(bytes) = device
            .native
            .dac
            .remaining(device.cpu.cop0.regs[device::cop0::COP0_COUNT_REG])
        {
            return bytes
                .max(device.native.bus.traffic.audio_bytes())
                .min(device.ai.last_read);
        }
        dma_length
            .max(device.native.bus.traffic.audio_bytes())
            .min(device.ai.fifo[0].length)
    };
    dma_length & !7
}

fn get_dma_duration(device: &device::Device) -> u64 {
    let bytes_per_sample = 4; /* XXX: assume 16bit stereo - should depends on bitrate instead */
    let length = (device.ai.regs[AI_LEN_REG] & !7) as u64;

    (length * device.cpu.clock_rate) / (bytes_per_sample * device.ai.freq)
}

fn do_dma(device: &mut device::Device) {
    device.ai.last_read = device.ai.fifo[0].length;
    #[cfg(cartello_native)]
    if device.native.lines.is_some() {
        device.native.bus.audio.clear();
    }

    // Empty descriptors raise the FIFO interrupt but never read a word.
    // Only an actual sample can consume or produce the 8 KiB carry.
    #[cfg(cartello_native)]
    if device.native.lines.is_some() && device.ai.last_read == 0 {
        clock_dma(device);
        device::mi::set_rcp_interrupt(device, device::mi::MI_INTR_AI);
        return;
    }
    if device.ai.delayed_carry {
        device.ai.fifo[0].address += 0x2000;
        #[cfg(cartello_native)]
        if device.native.lines.is_some() {
            device.ai.fifo[0].address &= 0xffffff;
        }
    }

    device.ai.delayed_carry =
        ((device.ai.fifo[0].address + device.ai.fifo[0].length) & 0x1FFF) == 0;

    #[cfg(cartello_native)]
    if device.native.lines.is_some() {
        clock_dma(device);
        device::mi::set_rcp_interrupt(device, device::mi::MI_INTR_AI);
        return;
    }
    device::events::create_event(
        device,
        device::events::EVENT_TYPE_AI,
        device.ai.fifo[0].duration,
    );
    #[cfg(cartello_native)]
    reserve_audio(device);
    device::mi::set_rcp_interrupt(device, device::mi::MI_INTR_AI);
}

// The line-timed worker owns a transient oscillator. This state never
// enters the legacy DMA record or a v1 save.
#[cfg(cartello_native)]
fn clock_dma(d: &mut device::Device) {
    let now = d.cpu.cop0.regs[device::cop0::COP0_COUNT_REG];
    let remaining = d.ai.last_read;
    if d.ai.regs[AI_CONTROL_REG] & 1 == 0 && remaining != 0 {
        device::events::remove_event(d, device::events::EVENT_TYPE_AI);
        d.native.dac.stop();
        crate::native::bus::audio_window(d, 0);
        return;
    }
    let end = d.native.dac.schedule(now, remaining);
    device::events::create_event_at(d, device::events::EVENT_TYPE_AI, end);
    crate::native::bus::audio_window(d, remaining);
}

#[cfg(cartello_native)]
pub(crate) fn reserve_audio(d: &mut device::Device) {
    use crate::native::bus::{Client, request};
    if let Some(event) = device::events::get_event(d, device::events::EVENT_TYPE_AI) {
        let a = d.ai.fifo[0];
        request(d, Client::Audio, event.count, a.duration, a.length);
        d.native
            .bus
            .traffic
            .track_reads(Client::Audio, a.address as usize);
    }
}

fn play_consumed_samples(device: &mut device::Device, remaining: u64) {
    if remaining < device.ai.last_read {
        let diff = device.ai.fifo[0].length - device.ai.last_read;

        #[cfg(cartello_native)]
        if device.native.lines.is_some() {
            let start = diff as usize;
            let end = (device.ai.fifo[0].length - remaining) as usize;
            let samples = std::mem::take(&mut device.native.bus.audio);
            let chunk = &samples[start..end];
            #[cfg(cartello_profile)]
            if let Some(trace) = device.ui.video.behavior.as_mut() {
                trace.sample(chunk, 0, chunk.len());
            }
            crate::native::edges::pcm(device, (device.ai.fifo[0].address + diff) as usize, chunk);
            ui::audio::play_buffer(device, chunk);
            device.native.bus.audio = samples;
            device.ai.last_read = remaining;
            return;
        }
        #[cfg(cartello_native)]
        crate::native::access(
            device,
            (device.ai.fifo[0].address + diff) as usize,
            (device.ai.last_read - remaining) as usize,
        );
        #[cfg(cartello_profile)]
        if let Some(trace) = device.ui.video.behavior.as_mut() {
            trace.sample(
                &device.rdram.mem,
                (device.ai.fifo[0].address + diff) as usize,
                (device.ai.last_read - remaining) as usize,
            );
        }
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
    #[cfg(cartello_native)]
    crate::native::edges::event(
        device,
        4,
        "AI",
        device.ai.regs[AI_DRAM_ADDR_REG],
        device.ai.regs[AI_LEN_REG] & !7,
        u32::from(device.ai.regs[AI_STATUS_REG] & AI_STATUS_BUSY != 0),
    );
    #[cfg(cartello_native)]
    crate::native::edges::audio_snapshot(
        device,
        "AQUEUE",
        device.ai.regs[AI_DRAM_ADDR_REG],
        device.ai.regs[AI_LEN_REG] & !7,
    );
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
        // The carry belongs to the next sample address, even across an
        // idle interval in the running DAC.
        #[cfg(cartello_native)]
        if device.native.lines.is_some() {
            return;
        }
        device.ai.delayed_carry = false;
    }
}

pub fn read_regs(
    device: &mut device::Device,
    address: u64,
    _access_size: device::memory::AccessSize,
) -> u32 {
    let reg = (address & 0xFFFF) >> 2;
    // The length counter is mirrored throughout the AI register block.
    #[cfg(cartello_native)]
    let reg = if device.native.lines.is_some() && reg != AI_STATUS_REG as u64 {
        AI_LEN_REG as u64
    } else {
        reg
    };
    let return_value = match reg as usize {
        AI_LEN_REG => {
            let value = get_remaining_dma_length(device);
            play_consumed_samples(device, value);
            #[cfg(cartello_native)]
            if address & 0x1f == 4 {
                let status = device.ai.regs[AI_STATUS_REG];
                let count = u32::from(status & AI_STATUS_BUSY != 0)
                    + u32::from(status & AI_STATUS_FULL != 0);
                crate::native::edges::event(
                    device,
                    4,
                    "AL",
                    value as u32,
                    count,
                    device.cpu.pc as u32,
                );
            }
            value as u32
        }
        #[cfg(cartello_native)]
        AI_STATUS_REG if device.native.lines.is_some() => {
            let status = device.ai.regs[AI_STATUS_REG];
            status | (status >> 31) | 0x01100000 | ((device.ai.regs[AI_CONTROL_REG] & 1) << 25)
        }
        _ => device.ai.regs[reg as usize],
    };
    device::cop0::add_cycles(device, 20);
    return_value
}

pub fn write_regs(device: &mut device::Device, address: u64, value: u32, mask: u32) {
    let reg = (address & 0xFFFF) >> 2;
    #[cfg(cartello_native)]
    let raw = value;
    #[cfg(cartello_native)]
    let value = if device.native.lines.is_some() {
        match reg as usize {
            AI_DRAM_ADDR_REG => value & 0xfffff8,
            AI_LEN_REG => value & 0x3fff8,
            AI_DACRATE_REG => value & 0x3fff,
            _ => value,
        }
    } else {
        value
    };
    #[cfg(cartello_native)]
    if device.native.lines.is_some()
        && reg <= 1
        && device.ai.regs[AI_STATUS_REG] & AI_STATUS_FULL != 0
    {
        return;
    }
    match reg as usize {
        #[cfg(cartello_native)]
        AI_CONTROL_REG if device.native.lines.is_some() => {
            let enabled = device.ai.regs[AI_CONTROL_REG] & 1;
            drain_played(device);
            device::memory::masked_write_32(&mut device.ai.regs[AI_CONTROL_REG], value, mask);
            if enabled != device.ai.regs[AI_CONTROL_REG] & 1
                && device.ai.regs[AI_STATUS_REG] & AI_STATUS_BUSY != 0
            {
                clock_dma(device);
            }
        }
        AI_LEN_REG => {
            device::memory::masked_write_32(&mut device.ai.regs[reg as usize], value, mask);
            let enqueue = device.ai.regs[reg as usize] != 0;
            // A zero-length descriptor still takes a slot until a DAC edge.
            #[cfg(cartello_native)]
            let enqueue = enqueue || device.native.lines.is_some();
            if enqueue {
                if device.ai.regs[AI_STATUS_REG] & AI_STATUS_BUSY != 0 {
                    let remaining = get_remaining_dma_length(device);
                    play_consumed_samples(device, remaining);
                }
                fifo_push(device)
            }
        }
        AI_STATUS_REG => device::mi::clear_rcp_interrupt(device, device::mi::MI_INTR_AI),
        AI_DACRATE_REG => {
            let mut divider = device.ai.regs[reg as usize];
            device::memory::masked_write_32(&mut divider, value, mask);
            let frequency = device.vi.clock / (1 + u64::from(divider & 0x3fff));
            let changed = device.ai.regs[reg as usize] != divider || device.ai.freq != frequency;
            if changed {
                drain_played(device);
                ui::audio::flush(device);
                device.ai.freq = frequency;
                #[cfg(cartello_native)]
                if device.native.lines.is_some() {
                    device.native.dac.divider(
                        device.cpu.cop0.regs[device::cop0::COP0_COUNT_REG],
                        device.vi.clock,
                        divider,
                    );
                    if device.ai.regs[AI_STATUS_REG] & AI_STATUS_BUSY != 0 {
                        clock_dma(device);
                    }
                }
                ui::audio::update_freq(device);
            }
            device::memory::masked_write_32(&mut device.ai.regs[reg as usize], value, mask)
        }
        _ => device::memory::masked_write_32(&mut device.ai.regs[reg as usize], value, mask),
    }
    #[cfg(cartello_native)]
    if matches!(reg, 2 | 4) {
        crate::native::edges::event(
            device,
            4,
            "AR",
            reg as u32,
            raw,
            device.native.dac.period() as u32,
        );
    }
}

pub fn dma_event(device: &mut device::Device) {
    #[cfg(cartello_native)]
    if !crate::native::bus::complete_io(
        device,
        crate::native::bus::Client::Audio,
        device::events::EVENT_TYPE_AI,
    ) {
        return;
    }
    play_consumed_samples(device, 0);
    #[cfg(cartello_native)]
    device.native.dac.stop();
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
