use crate::{device, ui};

#[cfg(cartello_native)]
pub(crate) mod counters;

pub const DPC_START_REG: usize = 0;
pub const DPC_END_REG: usize = 1;
pub const DPC_CURRENT_REG: usize = 2;
pub const DPC_STATUS_REG: usize = 3;
const DPC_CLOCK_REG: usize = 4;
const DPC_BUFBUSY_REG: usize = 5;
const DPC_PIPEBUSY_REG: usize = 6;
const DPC_TMEM_REG: usize = 7;
pub const DPC_REGS_COUNT: usize = 8;

//const DPS_TBIST_REG: usize = 0;
//const DPS_TEST_MODE_REG: usize = 1;
//const DPS_BUFTEST_ADDR_REG: usize = 2;
//const DPS_BUFTEST_DATA_REG: usize = 3;
pub const DPS_REGS_COUNT: usize = 4;

/* DPC status - read */
const DPC_STATUS_XBUS_DMEM_DMA: u32 = 1 << 0;
const DPC_STATUS_FREEZE: u32 = 1 << 1;
const DPC_STATUS_FLUSH: u32 = 1 << 2;
const DPC_STATUS_START_GCLK: u32 = 1 << 3;
const DPC_STATUS_TMEM_BUSY: u32 = 1 << 4;
const DPC_STATUS_PIPE_BUSY: u32 = 1 << 5;
const DPC_STATUS_CMD_BUSY: u32 = 1 << 6;
const DPC_STATUS_CBUF_READY: u32 = 1 << 7;
//const DPC_STATUS_DMA_BUSY: u32 = 1 << 8;
//const DPC_STATUS_END_VALID: u32 = 1 << 9;
const DPC_STATUS_START_VALID: u32 = 1 << 10;
/* DPC status - write */
const DPC_CLR_XBUS_DMEM_DMA: u32 = 1 << 0;
const DPC_SET_XBUS_DMEM_DMA: u32 = 1 << 1;
const DPC_CLR_FREEZE: u32 = 1 << 2;
const DPC_SET_FREEZE: u32 = 1 << 3;
const DPC_CLR_FLUSH: u32 = 1 << 4;
const DPC_SET_FLUSH: u32 = 1 << 5;
const DPC_CLR_TMEM_CTR: u32 = 1 << 6;
const DPC_CLR_PIPE_CTR: u32 = 1 << 7;
const DPC_CLR_CMD_CTR: u32 = 1 << 8;
const DPC_CLR_CLOCK_CTR: u32 = 1 << 9;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Rdp {
    pub regs_dpc: [u32; DPC_REGS_COUNT],
    pub regs_dps: [u32; DPS_REGS_COUNT],
    pub wait_frozen: bool,
    pub last_status_value: u32,
}

// DPC_CLOCK runs continuously, even when idle or frozen. Keep an offset
// in the existing register slot so COUNT writes cannot reset the clock.
// Units are thirds of an RCP tick (halves with the CPU overclocked).
// Three CPU cycles are two RCP ticks at the standard clock rate.
const CLOCK_PERIOD: u64 = 1 << 24;

fn clock_phase(device: &device::Device, count: u64) -> u64 {
    let (rcp, cpu) = device::rsp_cpu::clock_ratio(device);
    #[cfg(cartello_native)]
    if device.rsp.cpu.running {
        let phase = device.native.signal.edge * rcp / 2;
        return (phase + device.rdp.regs_dpc[DPC_CLOCK_REG] as u64) % (CLOCK_PERIOD * cpu);
    }
    let burst = if device.rsp.cpu.running {
        device.rsp.cpu.cycle_counter
    } else {
        0
    };
    let offset = device.rdp.regs_dpc[DPC_CLOCK_REG] as u64;
    (count * rcp + burst * cpu + offset) % (CLOCK_PERIOD * cpu)
}

fn clock(device: &device::Device) -> u32 {
    let count = device.cpu.cop0.regs[device::cop0::COP0_COUNT_REG];
    (clock_phase(device, count) / device::rsp_cpu::clock_ratio(device).1) as u32
}

fn set_clock_phase(device: &mut device::Device, count: u64, phase: u64) {
    let period = CLOCK_PERIOD * device::rsp_cpu::clock_ratio(device).1;
    device.rdp.regs_dpc[DPC_CLOCK_REG] = 0;
    let base = clock_phase(device, count);
    device.rdp.regs_dpc[DPC_CLOCK_REG] = ((phase + period - base) % period) as u32;
}

pub fn rebase_clock(device: &mut device::Device, new_count: u64) {
    let phase = clock_phase(device, device.cpu.cop0.regs[device::cop0::COP0_COUNT_REG]);
    set_clock_phase(device, new_count, phase);
    #[cfg(cartello_native)]
    device.native.rebase(
        device.cpu.cop0.regs[device::cop0::COP0_COUNT_REG],
        new_count,
    );
}

pub fn read_regs_dpc(
    device: &mut device::Device,
    address: u64,
    _access_size: device::memory::AccessSize,
) -> u32 {
    if !device.rsp.cpu.running {
        device::cop0::add_cycles(device, 20);
    }
    #[cfg(cartello_native)]
    crate::native::signal::sync(device);
    let reg = (address & 0xFFFF) >> 2;
    #[cfg(cartello_native)]
    if matches!(
        reg as usize,
        DPC_STATUS_REG | DPC_BUFBUSY_REG | DPC_PIPEBUSY_REG | DPC_TMEM_REG
    ) {
        counters::sample(device);
    }
    match reg as usize {
        DPC_STATUS_REG => {
            let value =
                device.rdp.regs_dpc[reg as usize] & (DPC_STATUS_PIPE_BUSY | DPC_STATUS_CMD_BUSY);
            if value == device.rdp.last_status_value && value != 0 {
                device.rsp.cpu.sync_point = true;
            }
            device.rdp.last_status_value = value;
            device.rdp.regs_dpc[reg as usize]
        }
        DPC_CLOCK_REG => clock(device),
        DPC_CURRENT_REG => {
            if device.rdp.wait_frozen {
                device.rsp.cpu.sync_point = true;
            }
            device.rdp.regs_dpc[reg as usize]
        }
        _ => device.rdp.regs_dpc[reg as usize],
    }
}

pub fn write_regs_dpc(device: &mut device::Device, address: u64, value: u32, mask: u32) {
    #[cfg(cartello_native)]
    crate::native::signal::sync(device);
    let reg = (address & 0xFFFF) >> 2;
    match reg as usize {
        DPC_CURRENT_REG | DPC_CLOCK_REG | DPC_BUFBUSY_REG | DPC_PIPEBUSY_REG | DPC_TMEM_REG => {}
        DPC_STATUS_REG => update_dpc_status(device, value & mask),
        DPC_START_REG => {
            if (device.rdp.regs_dpc[DPC_STATUS_REG] & DPC_STATUS_START_VALID) == 0 {
                device::memory::masked_write_32(
                    &mut device.rdp.regs_dpc[reg as usize],
                    value & 0xFFFFF8,
                    mask,
                )
            }
            device.rdp.regs_dpc[DPC_STATUS_REG] |= DPC_STATUS_START_VALID
        }
        DPC_END_REG => {
            device::memory::masked_write_32(
                &mut device.rdp.regs_dpc[reg as usize],
                value & 0xFFFFF8,
                mask,
            );
            if (device.rdp.regs_dpc[DPC_STATUS_REG] & DPC_STATUS_START_VALID) != 0 {
                device.rdp.regs_dpc[DPC_CURRENT_REG] = device.rdp.regs_dpc[DPC_START_REG];
                device.rdp.regs_dpc[DPC_STATUS_REG] &= !DPC_STATUS_START_VALID
            }
            if device.rdp.regs_dpc[DPC_STATUS_REG] & DPC_STATUS_FREEZE == 0 {
                run_rdp(device)
            } else {
                device.rdp.wait_frozen = true;
            }
        }
        _ => device::memory::masked_write_32(&mut device.rdp.regs_dpc[reg as usize], value, mask),
    }
}

fn run_rdp(device: &mut device::Device) {
    // The RSP runs a whole burst while COUNT stands still, so commands it
    // submits arrive at COUNT plus its progress through the current burst.
    #[cfg(not(cartello_native))]
    let rsp_cycles = if device.rsp.cpu.running {
        device::rsp_cpu::elapsed_cpu_cycles(device)
    } else {
        0
    };
    #[cfg(not(cartello_native))]
    let now = device.cpu.cop0.regs[device::cop0::COP0_COUNT_REG] + rsp_cycles;
    #[cfg(cartello_native)]
    let now = crate::native::signal::time(device);
    #[cfg(cartello_native)]
    let timer = {
        if device.rdp.regs_dpc[DPC_CURRENT_REG] == device.rdp.regs_dpc[DPC_END_REG] {
            return;
        }
        counters::begin(device);
        crate::native::submit(device, now)
    };
    #[cfg(not(cartello_native))]
    let timer = ui::video::process_rdp_list(now);
    device.rdp.regs_dpc[DPC_STATUS_REG] |= DPC_STATUS_START_GCLK | DPC_STATUS_PIPE_BUSY;
    #[cfg(not(cartello_native))]
    {
        device.rdp.regs_dpc[DPC_PIPEBUSY_REG] = 0xFFFFFF;
    }

    if timer != 0 {
        device.rdp.regs_dpc[DPC_STATUS_REG] |= DPC_STATUS_CMD_BUSY;
        device::events::create_event_at(device, device::events::EVENT_TYPE_DP, now + timer)
    }
}

// keep the RDP's busy_until relative to COUNT when the CPU rewrites COUNT
pub fn translate_busy_until(old_count: u64, new_count: u64) {
    #[cfg(not(cartello_native))]
    ui::video::translate_rdp_busy_until(old_count, new_count)
}

pub fn read_regs_dps(
    device: &mut device::Device,
    address: u64,
    _access_size: device::memory::AccessSize,
) -> u32 {
    device::cop0::add_cycles(device, 20);
    device.rdp.regs_dps[((address & 0xFFFF) >> 2) as usize]
}

pub fn write_regs_dps(device: &mut device::Device, address: u64, value: u32, mask: u32) {
    device::memory::masked_write_32(
        &mut device.rdp.regs_dps[((address & 0xFFFF) >> 2) as usize],
        value,
        mask,
    )
}

fn update_dpc_status(device: &mut device::Device, w: u32) {
    #[cfg(cartello_native)]
    if w & (DPC_CLR_TMEM_CTR | DPC_CLR_PIPE_CTR | DPC_CLR_CMD_CTR) != 0 {
        counters::sample(device);
    }
    /* clear / set xbus_dmem_dma */
    if w & DPC_CLR_XBUS_DMEM_DMA != 0 {
        device.rdp.regs_dpc[DPC_STATUS_REG] &= !DPC_STATUS_XBUS_DMEM_DMA
    }
    if w & DPC_SET_XBUS_DMEM_DMA != 0 {
        device.rdp.regs_dpc[DPC_STATUS_REG] |= DPC_STATUS_XBUS_DMEM_DMA
    }

    /* clear / set freeze */
    if w & DPC_CLR_FREEZE != 0 {
        device.rdp.regs_dpc[DPC_STATUS_REG] &= !DPC_STATUS_FREEZE;
        if device.rdp.wait_frozen {
            run_rdp(device);
            device.rdp.wait_frozen = false;
        }
    }
    if w & DPC_SET_FREEZE != 0 {
        device.rdp.regs_dpc[DPC_STATUS_REG] |= DPC_STATUS_FREEZE;
    }

    /* clear / set flush */
    if w & DPC_CLR_FLUSH != 0 {
        device.rdp.regs_dpc[DPC_STATUS_REG] &= !DPC_STATUS_FLUSH
    }
    if w & DPC_SET_FLUSH != 0 {
        device.rdp.regs_dpc[DPC_STATUS_REG] |= DPC_STATUS_FLUSH
    }

    if w & DPC_CLR_TMEM_CTR != 0 {
        #[cfg(not(cartello_native))]
        {
            device.rdp.regs_dpc[DPC_STATUS_REG] &= !DPC_STATUS_TMEM_BUSY;
        }
        device.rdp.regs_dpc[DPC_TMEM_REG] = 0
    }
    if w & DPC_CLR_PIPE_CTR != 0 {
        #[cfg(not(cartello_native))]
        {
            device.rdp.regs_dpc[DPC_STATUS_REG] &= !DPC_STATUS_PIPE_BUSY;
        }
        device.rdp.regs_dpc[DPC_PIPEBUSY_REG] = 0
    }
    if w & DPC_CLR_CMD_CTR != 0 {
        #[cfg(not(cartello_native))]
        {
            device.rdp.regs_dpc[DPC_STATUS_REG] &= !DPC_STATUS_CMD_BUSY;
        }
        device.rdp.regs_dpc[DPC_BUFBUSY_REG] = 0
    }

    /* clear clock counter */
    if w & DPC_CLR_CLOCK_CTR != 0 {
        set_clock_phase(
            device,
            device.cpu.cop0.regs[device::cop0::COP0_COUNT_REG],
            0,
        );
    }
}

pub fn init(device: &mut device::Device) {
    device.rdp.regs_dpc[DPC_STATUS_REG] |=
        DPC_STATUS_START_GCLK | DPC_STATUS_PIPE_BUSY | DPC_STATUS_CBUF_READY;
    #[cfg(not(cartello_native))]
    {
        device.rdp.regs_dpc[DPC_PIPEBUSY_REG] = 0xFFFFFF;
    }
}

pub fn rdp_interrupt_event(device: &mut device::Device) {
    #[cfg(cartello_native)]
    {
        // An early CPU read can have joined the Metal submission already.
        // FullSync still owes every guest RI transfer before raising MI_DP.
        if !crate::native::bus::complete_io(
            device,
            crate::native::bus::Client::Raster,
            device::events::EVENT_TYPE_DP,
        ) {
            return;
        }
        counters::finish(device);
        crate::native::complete(device);
    }
    device.rdp.regs_dpc[DPC_STATUS_REG] &=
        !(DPC_STATUS_START_GCLK | DPC_STATUS_PIPE_BUSY | DPC_STATUS_CMD_BUSY);

    device::mi::set_rcp_interrupt(device, device::mi::MI_INTR_DP)
}

#[cfg(test)]
mod tests {
    use super::*;
    use device::cop0::COP0_COUNT_REG;

    #[test]
    fn dpc_clock_freeze_wrap_clear_and_count_rewrite() {
        let mut d = device::Device::new(false);
        write_regs_dpc(&mut d, 12, DPC_SET_FREEZE, u32::MAX);
        d.cpu.cop0.regs[COP0_COUNT_REG] = 3 * CLOCK_PERIOD / 2 - 1;
        assert_eq!(clock(&d), 0xff_ffff);
        write_regs_dpc(&mut d, 16, 0, u32::MAX);
        assert_eq!(clock(&d), 0xff_ffff);
        device::cop0::add_cycles(&mut d, 1);
        assert_eq!(clock(&d), 0);
        device::cop0::add_cycles(&mut d, 1);
        rebase_clock(&mut d, 200);
        d.cpu.cop0.regs[COP0_COUNT_REG] = 200;
        assert_eq!(clock(&d), 0);
        device::cop0::add_cycles(&mut d, 1);
        assert_eq!(clock(&d), 1);
        write_regs_dpc(&mut d, 12, DPC_CLR_CLOCK_CTR, u32::MAX);
        assert_eq!(clock(&d), 0);
        device::cop0::add_cycles(&mut d, 3);
        assert_eq!(clock(&d), 2);
    }

    #[test]
    fn dpc_clock_tracks_rsp_burst_and_overclock() {
        let mut d = device::Device::new(false);
        d.cpu.overclock = true;
        d.cpu.cop0.regs[COP0_COUNT_REG] = 100;
        d.rsp.cpu.running = true;
        d.rsp.cpu.cycle_counter = 11;
        assert_eq!(clock(&d), 61);
        write_regs_dpc(&mut d, 12, DPC_CLR_CLOCK_CTR, u32::MAX);
        d.rsp.cpu.cycle_counter += 7;
        assert_eq!(
            read_regs_dpc(&mut d, 16, device::memory::AccessSize::Word),
            7
        );
        let elapsed = device::rsp_cpu::elapsed_cpu_cycles(&d);
        d.rsp.cpu.running = false;
        device::cop0::add_cycles(&mut d, elapsed);
        assert_eq!(clock(&d), 7);
    }
}
