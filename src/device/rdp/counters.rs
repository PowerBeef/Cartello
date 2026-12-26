//! Accounting for the isolated worker. The guest registers are the
//! accumulator storage. A v1 state has no live native submission to resume.
use super::*;
use crate::native::bus::{self, Client};

#[derive(Default)]
pub(crate) struct Meter {
    tick: Option<i128>,
    granted: u64,
    texture_beats: u64,
}

// Independent of DPC_CLOCK resets and COP0 Count writes. Use the RSP's
// actual half-clock edge, not the rounded CPU callback deadline.
fn tick(d: &device::Device) -> i128 {
    let half = if d.rsp.cpu.running {
        d.native.signal.edge
    } else {
        d.cpu.cop0.regs[device::cop0::COP0_COUNT_REG] * 2
    };
    (d.native.epoch * 2 + i128::from(half)).div_euclid(if d.cpu.overclock { 4 } else { 3 })
}

fn charge(reg: &mut u32, ticks: u32) {
    *reg = reg.wrapping_add(ticks) & 0xff_ffff;
}

// PIPE spans the first DMA through FullSync, including gaps between END
// writes. CMD uses the worker's outstanding decoded work window. The
// list decoder cannot yet distinguish internal FIFO bubbles within it.
pub(super) fn sample(d: &mut device::Device) {
    if d.native.meter.tick.is_none() {
        return;
    }
    if d.native.meter.texture_beats != 0 {
        bus::sample_raster(d);
    }
    let now = tick(d);
    let m = &mut d.native.meter;
    let previous = m.tick.unwrap();
    let elapsed = now.max(previous) - previous;
    m.tick = Some(previous + elapsed);
    let regs = &mut d.rdp.regs_dpc;
    charge(&mut regs[DPC_PIPEBUSY_REG], elapsed as u32);
    if regs[DPC_STATUS_REG] & DPC_STATUS_CMD_BUSY != 0 {
        charge(&mut regs[DPC_BUFBUSY_REG], elapsed as u32);
    }
    if m.texture_beats != 0 {
        let total = d.native.bus.traffic.served[Client::Raster as usize];
        let beats = (total - m.granted).min(m.texture_beats);
        charge(&mut regs[DPC_TMEM_REG], beats as u32);
        m.granted = total;
        m.texture_beats -= beats;
        if m.texture_beats == 0 {
            regs[DPC_STATUS_REG] &= !DPC_STATUS_TMEM_BUSY;
        }
    }
}

pub(super) fn begin(d: &mut device::Device) {
    sample(d);
    if d.native.meter.tick.is_none() {
        d.native.meter.tick = Some(tick(d));
    }
}

// Approximate the position of interleaved loads as the first texture-sized
// prefix of the RI stream. Count granted octbytes only, never contention,
// host queue time, or the color/depth traffic of preceding render targets.
pub(crate) fn uploads(d: &mut device::Device, bytes: u64) {
    if bytes > 0 {
        d.native.meter.texture_beats = bytes.div_ceil(8);
        d.native.meter.granted = d.native.bus.traffic.served[Client::Raster as usize];
        d.rdp.regs_dpc[DPC_STATUS_REG] |= DPC_STATUS_TMEM_BUSY;
    }
}

pub(super) fn finish(d: &mut device::Device) {
    sample(d);
    d.native.meter = Meter::default();
    d.rdp.regs_dpc[DPC_STATUS_REG] &= !DPC_STATUS_TMEM_BUSY;
}
