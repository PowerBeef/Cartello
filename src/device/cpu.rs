use crate::{device, savestates, ui};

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

// Only the immediately following instruction can stall on a register
// result. No guest data is buffered here. See nemu64-test's CPU and COP1
// register dependency matrices for the encoded fields checked at issue.
#[derive(Clone, Copy, Default)]
pub enum Interlock {
    #[default]
    None,
    Integer(u32),
    Float(u32),
}

impl Interlock {
    #[inline]
    fn producer(opcode: u32) -> Self {
        use device::cpu_instructions::{rs, rt};
        let op = opcode >> 26;
        match op {
            // Integer loads, LL/LLD and transfers from COP0.
            26 | 27 | 32..=39 | 48 | 52 | 55 => Self::integer(rt(opcode)),
            16 if rs(opcode) <= 1 => Self::integer(rt(opcode)),
            // LWC1/LDC1 and computational operations, excluding compares.
            49 | 53 => Self::Float(rt(opcode)),
            17 if rs(opcode) >= 16 && opcode & 63 < 48 => Self::Float((opcode >> 6) & 31),
            _ => Self::None,
        }
    }

    fn integer(reg: u32) -> Self {
        if reg == 0 {
            Self::None
        } else {
            Self::Integer(reg)
        }
    }

    #[inline]
    fn stalls(self, opcode: u32) -> bool {
        use device::cpu_instructions::{rs, rt};
        let op = opcode >> 26;
        match self {
            Self::None => false,
            // The interlock compares encoded rs and rt even for an immediate
            // destination or a REGIMM selector. J/JAL have no register fields.
            Self::Integer(reg) => match op {
                2 | 3 => false,
                17 | 18 => rs(opcode) < 8 && rt(opcode) == reg,
                49 | 53 | 57 | 61 => rs(opcode) == reg,
                _ => rs(opcode) == reg || rt(opcode) == reg,
            },
            Self::Float(reg) => match op {
                // Unary COP1 operations still check the encoded ft field.
                17 if rs(opcode) >= 16 => {
                    device::fpu_instructions::fs(opcode) == reg || rt(opcode) == reg
                }
                17 if rs(opcode) <= 1 => device::fpu_instructions::fs(opcode) == reg,
                57 | 61 => rt(opcode) == reg,
                _ => false,
            },
        }
    }
}

#[inline]
pub fn issue(device: &mut device::Device, opcode: u32, instruction: fn(&mut device::Device, u32)) {
    if device.cpu.interlock.stalls(opcode) {
        device::cop0::add_cycles(device, 1);
    }
    device.cpu.fetch.issued = device.cpu.fetch.issued.wrapping_add(1);
    device.cpu.interlock = Interlock::producer(opcode);
    instruction(device, opcode);
    device::cop0::retire(&mut device.cpu.cop0);
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Cpu {
    #[serde(skip)]
    pub interlock: Interlock,
    #[serde(skip)]
    pub(super) fetch: device::cache::Fetch,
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

pub fn decode_opcode(device: &device::Device, opcode: u32) -> fn(&mut device::Device, u32) {
    match opcode >> 26 {
        0 => device.cpu.special_instrs[(opcode & 0x3F) as usize], // SPECIAL
        1 => device.cpu.regimm_instrs[((opcode >> 16) & 0x1F) as usize], // REGIMM
        16 => device::cop0::execute,
        17 => device.cpu.cop1.instrs[((opcode >> 21) & 0x1F) as usize], // COP1
        18 => device.cpu.cop2.instrs[((opcode >> 21) & 0x1F) as usize], // COP2
        _ => device.cpu.instrs[(opcode >> 26) as usize],
    }
}

pub fn map_instructions(device: &mut device::Device) {
    // A cached instruction can be executed on either side of ERET. Check
    // the active width on execution, including for an unsuccessful SCD.
    macro_rules! wide {
        ($op:ident) => {
            |device, opcode| {
                if device::memory::wide_allowed(device.cpu.cop0.regs[device::cop0::COP0_STATUS_REG])
                {
                    device::cpu_instructions::$op(device, opcode)
                } else {
                    device::cop0::reserved(device, opcode)
                }
            }
        };
    }
    device.cpu.instrs = [
        device::cop0::reserved,          // SPECIAL
        device::cop0::reserved,          // REGIMM
        device::cpu_instructions::j,     // 2
        device::cpu_instructions::jal,   // 3
        device::cpu_instructions::beq,   // 4
        device::cpu_instructions::bne,   // 5
        device::cpu_instructions::blez,  // 6
        device::cpu_instructions::bgtz,  // 7
        device::cpu_instructions::addi,  // 8
        device::cpu_instructions::addiu, // 9
        device::cpu_instructions::slti,  // 10
        device::cpu_instructions::sltiu, // 11
        device::cpu_instructions::andi,  // 12
        device::cpu_instructions::ori,   // 13
        device::cpu_instructions::xori,  // 14
        device::cpu_instructions::lui,   // 15
        device::cop0::reserved,          // COP0
        device::cop0::reserved,          // COP1
        device::cop0::reserved,          // COP2
        device::cop0::reserved,          // 19
        device::cpu_instructions::beql,  // 20
        device::cpu_instructions::bnel,  // 21
        device::cpu_instructions::blezl, // 22
        device::cpu_instructions::bgtzl, // 23
        wide!(daddi),                    // 24
        wide!(daddiu),                   // 25
        wide!(ldl),                      // 26
        wide!(ldr),                      // 27
        device::cop0::reserved,          // 28
        device::cop0::reserved,          // 29
        device::cop0::reserved,          // 30
        device::cop0::reserved,          // 31
        device::cpu_instructions::lb,    // 32
        device::cpu_instructions::lh,    // 33
        device::cpu_instructions::lwl,   // 34
        device::cpu_instructions::lw,    // 35
        device::cpu_instructions::lbu,   // 36
        device::cpu_instructions::lhu,   // 37
        device::cpu_instructions::lwr,   // 38
        wide!(lwu),                      // 39
        device::cpu_instructions::sb,    // 40
        device::cpu_instructions::sh,    // 41
        device::cpu_instructions::swl,   // 42
        device::cpu_instructions::sw,    // 43
        wide!(sdl),                      // 44
        wide!(sdr),                      // 45
        device::cpu_instructions::swr,   // 46
        device::cpu_instructions::cache, // 47
        device::cpu_instructions::ll,    // 48
        device::cop1::lwc1,              // 49
        device::cop0::reserved,          // 50
        device::cop0::reserved,          // 51
        wide!(lld),                      // 52
        device::cop1::ldc1,              // 53
        device::cop0::reserved,          // 54
        wide!(ld),                       // 55
        device::cpu_instructions::sc,    // 56
        device::cop1::swc1,              // 57
        device::cop0::reserved,          // 58
        device::cop0::reserved,          // 59
        wide!(scd),                      // 60
        device::cop1::sdc1,              // 61
        device::cop0::reserved,          // 62
        wide!(sd),                       // 63
    ];
    device.cpu.special_instrs = [
        device::cpu_instructions::sll,   // 0
        device::cop0::reserved,          // 1
        device::cpu_instructions::srl,   // 2
        device::cpu_instructions::sra,   // 3
        device::cpu_instructions::sllv,  // 4
        device::cop0::reserved,          // 5
        device::cpu_instructions::srlv,  // 6
        device::cpu_instructions::srav,  // 7
        device::cpu_instructions::jr,    // 8
        device::cpu_instructions::jalr,  // 9
        device::cop0::reserved,          // 10
        device::cop0::reserved,          // 11
        device::cop0::syscall,           // 12
        device::cop0::break_,            // 13
        device::cop0::reserved,          // 14
        device::cpu_instructions::sync,  // 15
        device::cpu_instructions::mfhi,  // 16
        device::cpu_instructions::mthi,  // 17
        device::cpu_instructions::mflo,  // 18
        device::cpu_instructions::mtlo,  // 19
        wide!(dsllv),                    // 20
        device::cop0::reserved,          // 21
        wide!(dsrlv),                    // 22
        wide!(dsrav),                    // 23
        device::cpu_instructions::mult,  // 24
        device::cpu_instructions::multu, // 25
        device::cpu_instructions::div,   // 26
        device::cpu_instructions::divu,  // 27
        wide!(dmult),                    // 28
        wide!(dmultu),                   // 29
        wide!(ddiv),                     // 30
        wide!(ddivu),                    // 31
        device::cpu_instructions::add,   // 32
        device::cpu_instructions::addu,  // 33
        device::cpu_instructions::sub,   // 34
        device::cpu_instructions::subu,  // 35
        device::cpu_instructions::and,   // 36
        device::cpu_instructions::or,    // 37
        device::cpu_instructions::xor,   // 38
        device::cpu_instructions::nor,   // 39
        device::cop0::reserved,          // 40
        device::cop0::reserved,          // 41
        device::cpu_instructions::slt,   // 42
        device::cpu_instructions::sltu,  // 43
        wide!(dadd),                     // 44
        wide!(daddu),                    // 45
        wide!(dsub),                     // 46
        wide!(dsubu),                    // 47
        device::cpu_instructions::tge,   // 48
        device::cpu_instructions::tgeu,  // 49
        device::cpu_instructions::tlt,   // 50
        device::cpu_instructions::tltu,  // 51
        device::cpu_instructions::teq,   // 52
        device::cop0::reserved,          // 53
        device::cpu_instructions::tne,   // 54
        device::cop0::reserved,          // 55
        wide!(dsll),                     // 56
        device::cop0::reserved,          // 57
        wide!(dsrl),                     // 58
        wide!(dsra),                     // 59
        wide!(dsll32),                   // 60
        device::cop0::reserved,          // 61
        wide!(dsrl32),                   // 62
        wide!(dsra32),                   // 63
    ];
    device.cpu.regimm_instrs = [
        device::cpu_instructions::bltz,    // 0
        device::cpu_instructions::bgez,    // 1
        device::cpu_instructions::bltzl,   // 2
        device::cpu_instructions::bgezl,   // 3
        device::cop0::reserved,            // 4
        device::cop0::reserved,            // 5
        device::cop0::reserved,            // 6
        device::cop0::reserved,            // 7
        device::cpu_instructions::tgei,    // 8
        device::cpu_instructions::tgeiu,   // 9
        device::cpu_instructions::tlti,    // 10
        device::cpu_instructions::tltiu,   // 11
        device::cpu_instructions::teqi,    // 12
        device::cop0::reserved,            // 13
        device::cpu_instructions::tnei,    // 14
        device::cop0::reserved,            // 15
        device::cpu_instructions::bltzal,  // 16
        device::cpu_instructions::bgezal,  // 17
        device::cpu_instructions::bltzall, // 18
        device::cpu_instructions::bgezall, // 19
        device::cop0::reserved,            // 20
        device::cop0::reserved,            // 21
        device::cop0::reserved,            // 22
        device::cop0::reserved,            // 23
        device::cop0::reserved,            // 24
        device::cop0::reserved,            // 25
        device::cop0::reserved,            // 26
        device::cop0::reserved,            // 27
        device::cop0::reserved,            // 28
        device::cop0::reserved,            // 29
        device::cop0::reserved,            // 30
        device::cop0::reserved,            // 31
    ];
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

pub fn run(device: &mut device::Device) {
    device.cpu.running = true;
    while device.cpu.running {
        device.cpu.gpr[0] = 0; // gpr 0 is read only
        let (cached, err);
        (device.cpu.pc_phys, cached, err) = device::memory::translate_aligned::<4>(
            device,
            device.cpu.pc,
            device::memory::AccessType::Read,
        );
        if err {
            // The failed fetch already selected the handler. Consume the
            // exception state here so its first instruction runs only once.
            device.cpu.branch_state.state = State::Step;
            continue;
        }
        device.cpu.pc_phys &= device::memory::BUS_MASK;

        let next = next_pc(device);
        if let Some(virt_address) = cached {
            device::cache::icache_fetch(device, virt_address, device.cpu.pc_phys)
        } else {
            device::memory::drain_writes(device);
            let opcode = device.memory.memory_map_read[(device.cpu.pc_phys >> 16) as usize](
                device,
                device.cpu.pc_phys,
                device::memory::AccessSize::Word,
            );
            issue(device, opcode, decode_opcode(device, opcode));
        }

        advance(device, next);
        device::cop0::add_cycles(device, 1);
        if device.cpu.cop0.regs[device::cop0::COP0_COUNT_REG] > device.cpu.next_event_count {
            device::events::trigger_event(device)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use device::{cop0::*, cpu_instructions as op};

    fn step(d: &mut device::Device, instruction: fn(&mut device::Device, u32), opcode: u32) {
        let next = next_pc(d);
        instruction(d, opcode);
        advance(d, next);
    }

    #[test]
    fn nested_branch_link_annul_and_exception_origin() {
        let mut d = device::Device::new(false);
        d.cpu.pc = 0x1000;
        step(&mut d, op::j, 0x2000 >> 2);
        step(&mut d, op::jal, 0x3000 >> 2);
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
        step(&mut d, op::j, 0x2000 >> 2);
        step(&mut d, op::bnel, 8);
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
                issue(&mut d, word, |_, _| {});
            }
            assert_eq!(d.cpu.cop0.regs[COP0_COUNT_REG], clocks);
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
