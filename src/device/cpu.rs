//! VR4300 instruction boundaries. All fetch paths feed one issue stage.
//! Faults during fetch never issue. Device events run after retirement.

mod decode;

use crate::{device, savestates, ui};
pub use decode::{decode_opcode, map_instructions};

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum State {
    Step,
    Take,
    NotTaken,
    DelaySlotTaken,
    DelaySlotNotTaken,
    Discard,
    Exception,
    // jr/jalr to a misaligned target: the address error is raised after the delay slot
    TakeAddressError,
    DelaySlotAddressError,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct BranchState {
    // Only a nested branch can have a non-sequential delay slot. Legacy
    // snapshots have no recorded origin and fall back to the usual PC - 4.
    #[serde(skip)]
    pub origin: Option<u64>,
    pub state: State,
    pub pc: u64,
}

// Only the next issued instruction can stall. GPRs use indices 1..31,
// FPRs 32..63. Zero represents no dependency, including writes to r0.
#[derive(Clone, Copy, Default)]
pub struct Interlock(u8);

// Decode register comparisons with the opcode. These three host-only bytes
// per cached word are rebuilt on load, just like the instruction handler.
#[derive(Clone, Copy, Default)]
pub(super) struct Dependencies {
    inputs: [u8; 2],
    output: Interlock,
}

impl Dependencies {
    #[inline]
    pub(super) fn decode(opcode: u32) -> Self {
        use device::cpu_instructions::{rs, rt};
        let op = opcode >> 26;
        let rs = rs(opcode) as u8;
        let rt = rt(opcode) as u8;
        let fs = device::fpu_instructions::fs(opcode) as u8;
        const FP: u8 = 32;

        // The integer interlock checks encoded rs and rt even for an
        // immediate destination or a REGIMM selector. Unary COP1 checks ft.
        let inputs = match op {
            2 | 3 => [0, 0],
            17 if rs <= 1 => [rt, FP + fs],
            17 if rs >= 16 => [FP + fs, FP + rt],
            17 | 18 if rs < 8 => [rt, 0],
            17 | 18 => [0, 0],
            49 | 53 => [rs, 0],
            57 | 61 => [rs, FP + rt],
            _ => [rs, rt],
        };
        let output = match op {
            26 | 27 | 32..=39 | 48 | 52 | 55 => rt,
            16 if rs <= 1 => rt,
            49 | 53 => FP + rt,
            17 if rs >= 16 && opcode & 63 < 48 => FP + ((opcode >> 6) & 31) as u8,
            _ => 0,
        };
        Self {
            inputs,
            output: Interlock(output),
        }
    }

    #[inline]
    fn stalls(self, previous: Interlock) -> bool {
        let reg = previous.0;
        (reg != 0) & ((reg == self.inputs[0]) | (reg == self.inputs[1]))
    }
}

// Fits in two arm64 registers. The cache keeps these columns separate so
// raw guest words remain available for CACHE operations and disk states.
#[derive(Clone, Copy)]
pub(super) struct Instruction {
    pub word: u32,
    pub handler: fn(&mut device::Device, u32),
    pub dependencies: Dependencies,
}

impl Instruction {
    #[inline]
    pub(super) fn decode(d: &device::Device, word: u32) -> Self {
        Self {
            word,
            handler: decode_opcode(d, word),
            dependencies: Dependencies::decode(word),
        }
    }

    #[inline]
    pub(super) fn issue(self, d: &mut device::Device) -> bool {
        let stall = self.dependencies.stalls(d.cpu.interlock);
        device::cop0::add_cycles(d, u64::from(stall));
        d.cpu.fetch.issued = d.cpu.fetch.issued.wrapping_add(1);
        d.cpu.interlock = self.dependencies.output;
        #[cfg(cartello_native)]
        let start =
            (d.native.edges.mask & 1 != 0).then(|| crate::native::edges::execution_clock(d));
        #[cfg(cartello_native)]
        let translated = crate::native::specialized(d, self.word);
        #[cfg(not(cartello_native))]
        let translated = false;
        if !translated {
            (self.handler)(d, self.word);
        }
        #[cfg(cartello_native)]
        if let Some(start) = start {
            crate::native::edges::account(d, self.word, start);
        }
        // A load into r0 must still access the bus or raise its fault.
        // Discard the value before any event can observe or save it.
        d.cpu.gpr[0] = 0;
        device::cop0::retire(&mut d.cpu.cop0);
        translated
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Cpu {
    #[serde(skip)]
    pub interlock: Interlock,
    #[serde(skip)]
    pub(crate) fetch: device::cache::Fetch,
    pub cop0: device::cop0::Cop0,
    pub cop1: device::cop1::Cop1,
    pub cop2: device::cop2::Cop2,
    pub branch_state: BranchState,
    pub gpr: [u64; 32],
    pub pc: u64,
    pub pc_phys: u64,
    pub lo: u64,
    pub hi: u64,
    pub running: bool,
    pub llbit: bool,
    pub overclock: bool,
    pub clock_rate: u64,
    #[serde(skip, default = "savestates::default_instructions")]
    pub instrs: [fn(&mut device::Device, u32); 64],
    #[serde(skip, default = "savestates::default_instructions")]
    pub special_instrs: [fn(&mut device::Device, u32); 64],
    #[serde(skip, default = "savestates::default_instructions")]
    pub regimm_instrs: [fn(&mut device::Device, u32); 32],
    pub events: [device::events::Event; device::events::EVENT_TYPE_COUNT],
    pub next_event_count: u64,
    pub next_event: usize,
}

pub fn init(device: &mut device::Device) {
    device.cpu.clock_rate = if !device.cpu.overclock {
        93750000
    } else {
        ui::video::onscreen_message(
            "Overclocking enabled, setting clock rate to 125 MHz",
            ui::video::MESSAGE_LENGTH_MESSAGE_SHORT,
        );
        125000000
    };

    map_instructions(device);

    device::cop0::init(device);
    device::cop1::init(device);
    device::cop2::init(device);
}

pub fn in_delay_slot(device: &device::Device) -> bool {
    matches!(
        device.cpu.branch_state.state,
        State::DelaySlotTaken | State::DelaySlotNotTaken | State::DelaySlotAddressError
    )
}

pub fn in_delay_slot_taken(device: &device::Device) -> bool {
    matches!(
        device.cpu.branch_state.state,
        State::DelaySlotTaken | State::DelaySlotAddressError
    )
}

// The next instruction is already selected when a branch executes. An
// inner branch consumes the outer target as its delay slot and link base.
#[inline]
pub fn next_pc(device: &device::Device) -> u64 {
    if in_delay_slot_taken(device) {
        device.cpu.branch_state.pc
    } else {
        device.cpu.pc.wrapping_add(4)
    }
}

#[inline]
fn advance(device: &mut device::Device, next: u64) {
    let cpu = &mut device.cpu;
    let branch = &mut cpu.branch_state;
    match branch.state {
        State::Step | State::DelaySlotTaken | State::DelaySlotNotTaken => {
            cpu.pc = next;
            branch.state = State::Step;
        }
        State::Take | State::NotTaken | State::TakeAddressError => {
            branch.origin = Some(cpu.pc);
            cpu.pc = next;
            branch.state = match branch.state {
                State::Take => State::DelaySlotTaken,
                State::NotTaken => State::DelaySlotNotTaken,
                _ => State::DelaySlotAddressError,
            };
        }
        State::Discard => {
            #[cfg(cartello_native)]
            if device.native.edges.mask & 1 != 0 {
                device.native.edges.annulled += 1;
            }
            // Branch-likely consumes the annulled slot without executing it.
            cpu.cop0.regs[device::cop0::COP0_COUNT_REG] += 1;
            cpu.pc = next.wrapping_add(4);
            branch.state = State::Step;
        }
        State::Exception => branch.state = State::Step,
        State::DelaySlotAddressError => {
            cpu.pc = next;
            branch.state = State::Step;
            device::exceptions::address_error_exception(device, next);
            device.cpu.branch_state.state = State::Step;
        }
    }
}

#[inline]
fn fetch(d: &mut device::Device) -> Option<(Instruction, bool)> {
    use device::memory::{self, AccessSize, AccessType};
    let (physical, cached, fault) = memory::translate_aligned::<4>(d, d.cpu.pc, AccessType::Fetch);
    d.cpu.pc_phys = physical & memory::BUS_MASK;
    if fault {
        // Translation already installed the exception PC. There is no
        // instruction to retire and no sequential PC to suppress.
        d.cpu.branch_state.state = State::Step;
        return None;
    }
    let address = d.cpu.pc_phys;
    let instruction = if let Some(va) = cached {
        device::cache::icache_fetch(d, va, address)
    } else {
        memory::drain_writes(d);
        let word = d.memory.memory_map_read[(address >> 16) as usize](d, address, AccessSize::Word);
        Instruction::decode(d, word)
    };
    // With reverse-endian fetches sequential guest PCs can visit the
    // backing words out of order. Uncached aliases must never look ahead.
    Some((
        instruction,
        cached.is_some() && (d.cpu.pc ^ address) & 31 == 0,
    ))
}

#[inline]
pub(crate) fn step(d: &mut device::Device) {
    #[cfg(cartello_native)]
    crate::native::signal::sync(d);
    let next = next_pc(d);
    let Some((first, cached)) = fetch(d) else {
        return;
    };
    #[cfg(not(cartello_native))]
    {
        let _ = cached;
        first.issue(d);
        advance(d, next);
        device::cop0::add_cycles(d, 1);
        if d.cpu.cop0.regs[device::cop0::COP0_COUNT_REG] > d.cpu.next_event_count {
            device::events::trigger_event(d);
        }
    }
    #[cfg(cartello_native)]
    chained(d, first, cached, next);
}

// Each iteration is a separately guarded issue unit. No prediction can
// initiate a bus transaction, consume a prefetched word or enter an IRQ.
#[cfg(cartello_native)]
#[inline]
fn chained(d: &mut device::Device, mut instruction: Instruction, contiguous: bool, mut next: u64) {
    use device::cop0::{COP0_COUNT_REG, add_cycles, retire};
    let mut cursor = 0;
    for depth in 1..=32 {
        let stall = u64::from(instruction.dependencies.stalls(d.cpu.interlock));
        let now = d.cpu.cop0.regs[COP0_COUNT_REG];
        let budget = if d.cpu.branch_state.state == State::Step && stall == 0 {
            d.cpu.next_event_count.saturating_sub(now).clamp(1, 8) as usize
        } else {
            1
        };
        let budget = if d.native.edges.mask & 1 != 0 {
            crate::native::edges::instruction(d, stall, budget)
        } else {
            budget
        };
        let translated = if let Some(block) =
            crate::native::dispatch(d, instruction.word, budget, contiguous, &mut cursor)
        {
            let extra = block.count as u64 - 1;
            add_cycles(d, stall + extra);
            d.cpu.fetch.issued = d.cpu.fetch.issued.wrapping_add(block.count as u64);
            d.cpu.interlock = Interlock::default();
            d.cpu.gpr[0] = 0;
            for _ in 0..extra {
                retire(&mut d.cpu.cop0);
            }
            d.cpu.pc_phys += extra * 4;
            d.cpu.pc = d.cpu.pc.wrapping_add(extra * 4);
            next = next.wrapping_add(extra * 4);
            block.finish(d, next);
            retire(&mut d.cpu.cop0);
            true
        } else {
            crate::native::edges::call(d, instruction.word);
            instruction.issue(d)
        };
        let fault = matches!(
            d.cpu.branch_state.state,
            State::Exception | State::TakeAddressError | State::DelaySlotAddressError
        );
        advance(d, next);
        add_cycles(d, 1);
        let end = d.cpu.cop0.regs[COP0_COUNT_REG];
        if d.native.bus.has_cpu_work() {
            crate::native::bus::observe(d);
        }
        if end > d.cpu.next_event_count {
            device::events::trigger_event(d);
            return;
        }
        if !translated
            || !contiguous
            || fault
            || end == d.cpu.next_event_count
            || depth == 32
            || !d.cpu.running
            || d.native.checkpoint
        {
            return;
        }
        let Some(pa) = device::memory::resident_instruction(d, d.cpu.pc) else {
            return;
        };
        next = next_pc(d);
        d.cpu.pc_phys = pa;
        instruction = device::cache::icache_fetch(d, d.cpu.pc, pa);
        d.native.chain_steps += 1;
        d.native.max_chain = d.native.max_chain.max(depth + 1);
    }
}

pub fn run(device: &mut device::Device) {
    device.cpu.gpr[0] = 0;
    device.cpu.running = true;
    while device.cpu.running {
        step(device);
        #[cfg(cartello_native)]
        if device.native.checkpoint && crate::savestates::can_save(device) {
            crate::native::checkpoint(device);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use device::{cop0::*, cpu_instructions as op};

    fn branch_step(d: &mut device::Device, instruction: fn(&mut device::Device, u32), opcode: u32) {
        let next = next_pc(d);
        instruction(d, opcode);
        advance(d, next);
    }

    #[test]
    fn interrupt_enters_the_vector_once_even_before_a_delay_slot() {
        use device::events::{EVENT_TYPE_INT, create_event};
        const BASE: u64 = 0xffff_ffff_8000_0000;
        const IP0: u64 = 1 << 8;
        for (word, epc, bd) in [
            (0x2402_0001, BASE + 4, 0),         // addiu r2,r0,1
            (0x1000_0004, BASE, COP0_CAUSE_BD), // beq r0,r0,+4
            (0x1400_0004, BASE, COP0_CAUSE_BD), // bne r0,r0,+4
        ] {
            let mut d = device::Device::new(false);
            super::init(&mut d);
            device::cache::init(&mut d);
            d.cpu.pc = BASE;
            d.cpu.cop0.regs[COP0_STATUS_REG] = COP0_STATUS_IE | IP0;
            d.cpu.cop0.regs[COP0_CAUSE_REG] = IP0;
            for (offset, opcode) in [(0, word), (0x180, 0x2421_0001)] {
                // The first instruction at the vector is ADDIU r1,r1,1.
                let line = offset / 32;
                d.memory.icache[line].valid = true;
                d.memory.icache[line].words[0] = opcode;
                device::cache::decode_word(&mut d, line, 0);
            }
            d.memory.icache[0x180 / 32].instruction[1] = |d, _| d.cpu.running = false;
            create_event(&mut d, EVENT_TYPE_INT, 0);
            super::run(&mut d);
            let regs = &d.cpu.cop0.regs;
            assert_eq!(regs[COP0_EPC_REG], epc);
            assert_eq!(regs[COP0_CAUSE_REG], bd | IP0);
            assert_eq!(d.cpu.gpr[1], 1, "first vector instruction ran twice");
            assert_eq!(d.cpu.pc, BASE + 0x188);
            assert_eq!(regs[COP0_COUNT_REG], 5); // three issues and interrupt entry
            assert_eq!(regs[COP0_RANDOM_REG], 28);
        }
    }

    #[test]
    fn self_branch_executes_the_cached_slot_even_if_ram_holds_a_nop() {
        let mut d = device::Device::new(false);
        super::init(&mut d);
        device::memory::init(&mut d);
        device::cache::init(&mut d);
        device::rdram::init(&mut d).unwrap();
        let start = 0xffff_ffff_8000_0000;
        d.cpu.pc = start;
        let line = &mut d.memory.icache[0];
        line.valid = true;
        line.words[0] = 0x1000_ffff; // beq r0,r0,.
        line.words[1] = 0x2421_0001; // addiu r1,r1,1
        device::cache::decode_line(&mut d, 0);
        device::events::create_event(&mut d, device::events::EVENT_TYPE_COMPARE, 6);
        for _ in 0..6 {
            step(&mut d);
        }
        assert_eq!(d.cpu.gpr[1], 3);
        assert_eq!(d.cpu.pc, start);
        assert_eq!(d.cpu.cop0.regs[COP0_COUNT_REG], 6);
        assert_eq!(d.cpu.cop0.regs[COP0_RANDOM_REG], 25);
        assert_eq!(d.cpu.cop0.regs[COP0_CAUSE_REG], 0);
        step(&mut d);
        assert_eq!(d.cpu.cop0.regs[COP0_CAUSE_REG], COP0_CAUSE_IP7);
    }

    // An OR into r0 behaves like a NOP but never matches the idle loop, so
    // the second machine runs every round.
    #[cfg(not(cartello_native))]
    #[test]
    fn idle_rounds_match_a_loop_that_runs_every_instruction() {
        use device::events::{EVENT_TYPE_INT, create_event};
        const DIRECT: u64 = 0xffff_ffff_8000_0000;
        const IP0: u64 = 1 << 8;
        let machine = |start: u64, branch: u32, slot: u32, wait: u64, wired: u64, irq: bool| {
            let mut d = device::Device::new(false);
            super::init(&mut d);
            device::memory::init(&mut d);
            device::cache::init(&mut d);
            device::rdram::init(&mut d).unwrap();
            if start < DIRECT {
                d.cpu.cop0.regs[COP0_ENTRYHI_REG] = start & !0x1fff;
                d.cpu.cop0.regs[COP0_ENTRYLO0_REG] = (3 << 3) | 7;
                d.cpu.cop0.regs[COP0_ENTRYLO1_REG] = (3 << 3) | 7;
                device::tlb::write(&mut d, 4);
            }
            let page = start & 0x1fff;
            device::rdram::write_mem(&mut d, page, 0x8c02_0000, !0); // lw r2,0(r0) stalls the branch
            device::rdram::write_mem(&mut d, page + 4, branch, !0);
            device::rdram::write_mem(&mut d, page + 8, 0x0000_0025, !0);
            d.memory.icache[0x180 / 32].valid = true;
            d.memory.icache[0x180 / 32].words = [0x2421_0001; 8]; // addiu r1,r1,1
            device::cache::decode_line(&mut d, 0x180 / 32);
            let regs = &mut d.cpu.cop0.regs;
            regs[COP0_STATUS_REG] = if irq { COP0_STATUS_IE | IP0 } else { 0 };
            regs[COP0_CAUSE_REG] = IP0;
            regs[6] = wired;
            d.cpu.pc = start;
            // Enter with a real load, then schedule from a warm loop.
            d.cpu.instrs[35] = |d, opcode| d.cpu.gpr[(opcode >> 16) as usize & 31] = 0;
            for _ in 0..4 {
                step(&mut d);
            }
            let line = device::cache::icache_line(start + 8);
            let word = ((start as usize + 8) >> 2) & 7;
            d.memory.icache[line].words[word] = slot;
            device::cache::decode_word(&mut d, line, word);
            create_event(&mut d, EVENT_TYPE_INT, wait);
            d.cpu.cop0.wired_delay = (wired % 3) as _;
            d
        };
        let state = |d: &device::Device| {
            let branch = &d.cpu.branch_state;
            (
                (d.cpu.pc, d.cpu.pc_phys, d.cpu.gpr, d.cpu.cop0.regs),
                (branch.origin, branch.pc, branch.state.clone() as u8),
                (
                    d.cpu.cop0.wired_delay,
                    d.cpu.fetch.issued,
                    d.cpu.next_event_count,
                ),
            )
        };
        for start in [DIRECT + 0x1000, DIRECT + 0x1018, 0x0040_0000] {
            let jump = |op: u32| (op << 26) | ((start as u32 + 4) & 0x0fff_ffff) >> 2;
            for branch in [
                0x1000_ffff,
                0x5000_ffff,
                0x0411_ffff,
                0x0401_ffff,
                jump(2),
                jump(3),
            ] {
                for wait in [0, 1, 2, 3, 4, 7, 100, 101, 5000, 5001] {
                    for wired in [0, 5, 31, 40] {
                        for irq in [false, true] {
                            let mut fast = machine(start, branch, 0, wait, wired, irq);
                            let mut slow = machine(start, branch, 0x0000_0025, wait, wired, irq);
                            let name = format!("{start:x} {branch:x} {wait} {wired} {irq}");
                            assert_eq!(state(&fast), state(&slow), "{name}");
                            let deadline = fast.cpu.next_event_count;
                            // Stop at the event. The idle loop would go on to the timer.
                            let mut steps = 0;
                            while fast.cpu.cop0.regs[COP0_COUNT_REG] <= deadline {
                                step(&mut fast);
                                steps += 1;
                            }
                            assert!(steps <= 6, "{name} took {steps}");
                            while slow.cpu.cop0.regs[COP0_COUNT_REG]
                                < fast.cpu.cop0.regs[COP0_COUNT_REG]
                            {
                                step(&mut slow);
                            }
                            assert_eq!(state(&fast), state(&slow), "{name}");
                        }
                    }
                }
            }
        }
    }

    // These start with an empty cache, or only look like an idle loop.
    #[cfg(not(cartello_native))]
    #[test]
    fn cold_loops_and_lookalikes_keep_exact_timing() {
        use device::events::{EVENT_TYPE_INT, create_event};
        const DIRECT: u64 = 0xffff_ffff_8000_1000;
        const SLOT: u32 = !0;
        let machine = |start: u64, link: u64, code: &[u32], slot: u32, wait: u64| {
            let mut d = device::Device::new(false);
            super::init(&mut d);
            device::memory::init(&mut d);
            device::cache::init(&mut d);
            device::rdram::init(&mut d).unwrap();
            d.cpu.cop0.regs[COP0_STATUS_REG] = 0;
            d.cpu.gpr[31] = link;
            for (i, &word) in code.iter().enumerate() {
                let word = if word == SLOT { slot } else { word };
                device::rdram::write_mem(&mut d, (start & 0x1fff_ffff) + 4 * i as u64, word, !0);
            }
            d.cpu.pc = start;
            create_event(&mut d, EVENT_TYPE_INT, wait);
            d
        };
        let jump = |pc: u64| (2 << 26) | (pc as u32 & 0x0fff_ffff) >> 2;
        let cases: [(&str, u64, u64, Vec<u32>); 7] = [
            (
                "stalled entry",
                DIRECT,
                0,
                vec![0x8c02_0000, 0x1040_ffff, SLOT],
            ),
            (
                "slot on a cold line",
                DIRECT + 0x18,
                0,
                vec![0x8c02_0000, 0x1000_ffff, SLOT],
            ),
            (
                "uncached",
                0xffff_ffff_a000_1000,
                0,
                vec![0x1000_ffff, SLOT],
            ),
            ("bgezal r31", DIRECT, 0, vec![0x07f1_ffff, SLOT]),
            ("bltzal r31", DIRECT, 1 << 63, vec![0x07f0_ffff, SLOT, 0, 0]),
            ("bgezall r31", DIRECT, 0, vec![0x07f3_ffff, SLOT]),
            // The inner branch returns to itself relative to the outer target.
            (
                "delay slot",
                DIRECT,
                0,
                vec![jump(DIRECT + 16), 0x1000_fffd, SLOT, 0, SLOT],
            ),
        ];
        for (name, start, link, code) in &cases {
            for wait in [1, 40, 41, 90, 700, 701] {
                let mut fast = machine(*start, *link, code, 0, wait);
                let mut slow = machine(*start, *link, code, 0x0000_0025, wait);
                for d in [&mut fast, &mut slow] {
                    d.cpu.instrs[35] = |d, opcode| d.cpu.gpr[(opcode >> 16) as usize & 31] = 0;
                }
                let deadline = fast.cpu.next_event_count;
                while fast.cpu.cop0.regs[COP0_COUNT_REG] <= deadline {
                    step(&mut fast);
                }
                while slow.cpu.cop0.regs[COP0_COUNT_REG] < fast.cpu.cop0.regs[COP0_COUNT_REG] {
                    step(&mut slow);
                }
                let state = |d: &device::Device| {
                    let branch = &d.cpu.branch_state;
                    (
                        (d.cpu.pc, d.cpu.gpr, d.cpu.cop0.regs, d.cpu.fetch.issued),
                        (branch.origin, branch.pc, branch.state.clone() as u8),
                    )
                };
                assert_eq!(state(&fast), state(&slow), "{name} {wait}");
            }
        }
    }

    #[test]
    fn self_branch_at_page_end_can_fault_on_the_delay_slot() {
        let mut d = device::Device::new(false);
        super::init(&mut d);
        device::memory::init(&mut d);
        device::cache::init(&mut d);
        device::rdram::init(&mut d).unwrap();
        d.cpu.cop0.regs[COP0_STATUS_REG] = 0;
        d.cpu.cop0.regs[COP0_ENTRYHI_REG] = 0x0040_0001;
        d.cpu.cop0.regs[COP0_ENTRYLO0_REG] = (3 << 3) | 2;
        device::tlb::write(&mut d, 4);
        d.cpu.pc = 0x0040_0ffc;
        device::rdram::write_mem(&mut d, 0xffc, 0x1000_ffff, !0);
        step(&mut d);
        assert!(in_delay_slot_taken(&d));
        assert_eq!(d.cpu.cop0.regs[COP0_COUNT_REG], 49);
        step(&mut d);
        let regs = &d.cpu.cop0.regs;
        assert_eq!(
            regs[COP0_CAUSE_REG],
            COP0_CAUSE_BD | COP0_CAUSE_EXCCODE_TLBL
        );
        assert_eq!(regs[COP0_EPC_REG], 0x0040_0ffc);
        assert_eq!(regs[COP0_BADVADDR_REG], 0x0040_1000);
        assert_eq!(regs[COP0_RANDOM_REG], 30);
        assert_eq!(d.cpu.pc, 0xffff_ffff_8000_0180);
        assert!(matches!(d.cpu.branch_state.state, State::Step));
    }

    #[test]
    fn zero_register_discards_writeback_but_the_load_still_accesses_memory() {
        let mut d = device::Device::new(false);
        super::init(&mut d);
        device::memory::init(&mut d);
        device::cache::init(&mut d);
        device::rdram::init(&mut d).unwrap();
        d.cpu.pc = 0xffff_ffff_8000_0000;
        d.cpu.gpr[1] = d.cpu.pc + 0x200;
        device::rdram::write_mem(&mut d, 0x200, 0x7654_3210, !0);
        d.memory.icache[0].valid = true;
        d.memory.icache[0].words[0] = 0x8c20_0000; // lw r0,0(r1)
        d.memory.icache[0].words[1] = 0x8c20_0001; // lw r0,1(r1)
        device::cache::decode_line(&mut d, 0);
        step(&mut d);
        assert_eq!(d.cpu.gpr[0], 0);
        assert_eq!(d.memory.dcache[0x20].words[0], 0x7654_3210);
        assert_eq!(d.cpu.cop0.regs[COP0_COUNT_REG], 42);
        step(&mut d);
        assert_eq!(d.cpu.gpr[0], 0);
        assert_eq!(d.cpu.cop0.regs[COP0_CAUSE_REG], COP0_CAUSE_EXCCODE_ADEL);
        assert_eq!(d.cpu.cop0.regs[COP0_BADVADDR_REG], d.cpu.gpr[1] + 1);
    }

    #[test]
    fn nested_branch_link_annul_and_exception_origin() {
        let mut d = device::Device::new(false);
        d.cpu.pc = 0x1000;
        branch_step(&mut d, op::j, 0x2000 >> 2);
        branch_step(&mut d, op::jal, 0x3000 >> 2);
        assert_eq!((d.cpu.pc, d.cpu.gpr[31]), (0x2000, 0x2004));
        assert_eq!(next_pc(&d), 0x3000);
        d.ui.savestate.save_state = true;
        savestates::process_savestates(&mut d);
        assert!(d.ui.savestate.save_state);
        device::exceptions::syscall_exception(&mut d);
        assert_eq!(d.cpu.cop0.regs[COP0_EPC_REG], 0x1004);
        assert_ne!(d.cpu.cop0.regs[COP0_CAUSE_REG] & COP0_CAUSE_BD, 0);

        d.cpu.branch_state.state = State::Step;
        d.cpu.pc = 0x1000;
        branch_step(&mut d, op::j, 0x2000 >> 2);
        branch_step(&mut d, op::bnel, 8);
        assert_eq!(d.cpu.pc, 0x2004);
        assert!(!in_delay_slot(&d));
    }

    #[test]
    fn interlocks_only_cover_the_next_instruction_and_the_right_register_file() {
        let mut d = device::Device::new(false);
        let lw = (35 << 26) | (2 << 16);
        let addiu = (9 << 26) | (2 << 21);
        let lwc1 = (49 << 26) | (2 << 16);
        let sqrt_s = (17 << 26) | (16 << 21) | (2 << 16) | 4;
        for (producer, consumer, clocks) in [
            (lw, addiu, 1),
            (lw, sqrt_s, 0),
            (lwc1, addiu, 0),
            (lwc1, sqrt_s, 1),
            (35 << 26, 0, 0),                   // LW into r0
            ((16 << 26) | (2 << 16), addiu, 1), // MFC0
            ((17 << 26) | (2 << 16), addiu, 0), // MFC1
        ] {
            d.cpu.cop0.regs[COP0_COUNT_REG] = 0;
            for word in [producer, consumer, 0, producer, 0, consumer, 0] {
                Instruction {
                    handler: |_, _| {},
                    ..Instruction::decode(&d, word)
                }
                .issue(&mut d);
            }
            assert_eq!(d.cpu.cop0.regs[COP0_COUNT_REG], clocks);
        }
    }

    #[test]
    fn cached_register_inputs_match_the_integer_and_cop1_matrices() {
        // Exercise every primary opcode, rs selector and producer register.
        // Rotate the three source fields independently to catch aliasing.
        let mut d = device::Device::new(false);
        for op in 0..64 {
            for rs in 0..32 {
                for rt in 0..32 {
                    let fs = (rt + rs + 1) % 32;
                    let word = op << 26 | rs << 21 | rt << 16 | fs << 11;
                    d.memory.icache[0].words[0] = word;
                    device::cache::decode_word(&mut d, 0, 0);
                    let deps = d.memory.icache[0].dependencies[0];
                    for r in 0..32 {
                        let integer = r != 0
                            && match op {
                                2 | 3 => false,
                                17 | 18 => rs < 8 && rt == r,
                                49 | 53 | 57 | 61 => rs == r,
                                _ => rs == r || rt == r,
                            };
                        let float = match op {
                            17 => ((rs <= 1 || rs >= 16) && fs == r) || (rs >= 16 && rt == r),
                            57 | 61 => rt == r,
                            _ => false,
                        };
                        let lw = Dependencies::decode(35 << 26 | r << 16);
                        let lwc1 = Dependencies::decode(49 << 26 | r << 16);
                        assert_eq!(deps.stalls(lw.output), integer, "{word:#x} r{r}");
                        assert_eq!(deps.stalls(lwc1.output), float, "{word:#x} f{r}");
                    }
                }
            }
        }
    }

    #[test]
    fn cached_wide_instruction_rechecks_mode_before_writing() {
        let mut d = device::Device::new(false);
        super::map_instructions(&mut d);
        let opcode = (25 << 26) | (1 << 16) | 42; // DADDIU r1, r0, 42
        let instruction = decode_opcode(&d, opcode);
        d.cpu.cop0.regs[COP0_STATUS_REG] = 0x10;
        instruction(&mut d, opcode);
        assert_eq!(d.cpu.gpr[1], 0);
        assert_eq!(d.cpu.cop0.regs[COP0_CAUSE_REG], COP0_CAUSE_EXCCODE_RI);
        instruction(&mut d, opcode); // EXL overrides KSU.
        assert_eq!(d.cpu.gpr[1], 42);
    }
}

#[cfg(test)]
mod bench;
