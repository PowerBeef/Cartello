//! One signal-processor clock per scheduler callback. Keep a half CPU
//! clock of residue so alternating 1/2-clock gaps cannot drift.
use crate::device::{
    Device,
    bus::CPU,
    cop0::COP0_COUNT_REG,
    events::{self, EVENT_TYPE_SP},
    rsp_cpu::{self, pipeline::Pipeline},
    rsp_interface as sp,
};

#[derive(Default)]
pub struct Signal {
    pub active: bool,
    pub pipeline: Pipeline,
    early: u64,
    pub edge: u64,
    pub slots: u64,
    pub dual: u64,
    pub idle: u64,
    pub overlap: u64,
    pub local: u64,
}

impl Signal {
    pub fn stop(&mut self) {
        self.active = false;
        self.early = 0;
        self.pipeline = Pipeline::default();
    }
}

pub fn time(d: &Device) -> u64 {
    if d.rsp.cpu.running {
        d.native.signal.edge.div_ceil(CPU)
    } else {
        d.cpu.cop0.regs[COP0_COUNT_REG]
    }
}

fn schedule(d: &mut Device, start: u64) {
    let next = start + if d.cpu.overclock { 4 } else { 3 };
    let end = next.div_ceil(CPU);
    d.native.signal.early = end * CPU - next;
    events::create_event_at(d, EVENT_TYPE_SP, end);
}

pub fn start(d: &mut Device) {
    d.native.signal.stop();
    d.native.signal.active = true;
    d.rsp.cpu.cycle_counter = 0;
    d.rsp.cpu.running = false;
    d.rsp.cpu.broken = false;
    d.rsp.run_after_dma = false;
    schedule(d, d.cpu.cop0.regs[COP0_COUNT_REG] * CPU);
}

// A CPU register transaction may cover multiple RCP cycles. Only retire
// an SP clock if it is the next event. IRQ delivery remains a CPU boundary.
#[inline]
pub fn sync(d: &mut Device) {
    sync_until(d, d.cpu.cop0.regs[COP0_COUNT_REG] * CPU);
}

#[inline]
pub fn sync_until(d: &mut Device, ticks: u64) {
    if d.native.signal.active && !d.rsp.cpu.running && !d.cpu.cop0.is_event {
        while d.native.signal.active
            && d.cpu.next_event == EVENT_TYPE_SP
            && d.cpu.events[EVENT_TYPE_SP].enabled
            && (d.cpu.next_event_count * CPU).saturating_sub(d.native.signal.early) <= ticks
        {
            events::remove_event(d, EVENT_TYPE_SP);
            sp::rsp_event(d);
        }
    }
}

fn blocked(d: &Device, word: u32) -> bool {
    let Some(dma) = d.native.bus.active else {
        return false;
    };
    if dma.imem() {
        return true;
    }
    match word >> 26 {
        // A scalar operation can use a gap when its exact byte range
        // is independent of every outstanding local beat. Vector loads
        // and stores still wait for the entire transfer.
        op @ (32 | 33 | 35 | 36 | 37 | 40 | 41 | 43) => {
            let reg = ((word >> 21) & 31) as usize;
            let start = d.rsp.cpu.gpr[reg].wrapping_add_signed(word as i16 as i32);
            let bytes = match op & 3 {
                0 => 1,
                1 => 2,
                _ => 4,
            };
            dma.touches(start, bytes) || super::bus::sp_slot(d, d.native.signal.edge)
        }
        50 | 58 => true,
        16 => {
            word >> 21 == 0x204
                && matches!((word >> 11) & 31, 2 | 3)
                && d.rsp.regs[sp::SP_DMA_FULL_REG] != 0
        }
        _ => false,
    }
}

pub fn tick(d: &mut Device) -> bool {
    let edge = (d.cpu.events[EVENT_TYPE_SP].count * CPU).saturating_sub(d.native.signal.early);
    d.native.signal.edge = edge;
    d.native.signal.slots += 1;
    d.rsp.cpu.running = true;
    super::bus::observe_at(d, edge);
    d.rsp.cpu.sync_point = false;
    let pc = d.rsp.regs2[sp::SP_PC_REG] & 0xffc;
    let ins = d.rsp.cpu.instructions[(pc / 4) as usize];
    let next = d.rsp.cpu.instructions[(((pc + 4) & 0xffc) / 4) as usize];
    let single = d.rsp.regs[sp::SP_STATUS_REG] & sp::SP_STATUS_SSTEP != 0;
    let delay = rsp_cpu::in_delay_slot(d);
    let branch = matches!(ins.opcode >> 26, 1..=7)
        || (ins.opcode >> 26 == 0 && matches!(ins.opcode & 63, 8 | 9));
    let pair = (!single && !branch && !delay).then_some(next.opcode);
    let available = [
        !blocked(d, ins.opcode),
        !pair.is_some_and(|word| blocked(d, word)),
    ];
    let count = d
        .native
        .signal
        .pipeline
        .tick(ins.opcode, pair, pc, delay, available);
    if count == 0 {
        d.native.signal.idle += 1;
    } else {
        if d.native.bus.active.is_some() {
            d.native.signal.overlap += 1;
            if matches!(ins.opcode >> 26, 32..=43)
                || count == 2 && matches!(next.opcode >> 26, 32..=43)
            {
                d.native.signal.local += 1;
            }
        }
        rsp_cpu::issue(d, ins);
        if count == 2 {
            d.native.signal.dual += 1;
            rsp_cpu::issue(d, next);
        }
        d.rsp.regs2[sp::SP_PC_REG] &= 0xffc;
        d.rsp.cpu.gpr[0] = 0;
        d.native.sp_instructions += count as u64;
    }
    d.rsp.cpu.running = false;
    // An interlock consumes a clock without satisfying a single step.
    if d.rsp.cpu.broken || (single && count != 0) {
        d.native.signal.stop();
        false
    } else {
        schedule(d, edge);
        true
    }
}
