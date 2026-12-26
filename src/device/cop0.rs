use crate::{device, savestates};

pub const COP0_INDEX_REG: usize = 0;
pub(super) const COP0_RANDOM_REG: usize = 1;
pub const COP0_ENTRYLO0_REG: usize = 2;
pub const COP0_ENTRYLO1_REG: usize = 3;
pub const COP0_CONTEXT_REG: usize = 4;
pub const COP0_PAGEMASK_REG: usize = 5;
const COP0_WIRED_REG: usize = 6;
//const COP0_UNUSED_7: usize = 7;
pub const COP0_BADVADDR_REG: usize = 8;
pub const COP0_COUNT_REG: usize = 9;
pub const COP0_ENTRYHI_REG: usize = 10;
const COP0_COMPARE_REG: usize = 11;
const COMPARE_WRAP_PERIOD: u64 = 1 << 32;
pub const COP0_STATUS_REG: usize = 12;
pub const COP0_CAUSE_REG: usize = 13;
pub const COP0_EPC_REG: usize = 14;
const COP0_PREVID_REG: usize = 15;
const COP0_CONFIG_REG: usize = 16;
pub const COP0_LLADDR_REG: usize = 17;
//const COP0_WATCHLO_REG: usize = 18;
//const COP0_WATCHHI_REG: usize = 19;
pub const COP0_XCONTEXT_REG: usize = 20;
//const COP0_UNUSED_21: usize = 21;
//const COP0_UNUSED_22: usize = 22;
//const COP0_UNUSED_23: usize = 23;
//const COP0_UNUSED_24: usize = 24;
//const COP0_UNUSED_25: usize = 25;
//const COP0_PARITYERR_REG: usize = 26;
//const COP0_CACHEERR_REG: usize = 27;
pub const COP0_TAGLO_REG: usize = 28;
//const COP0_TAGHI_REG: usize = 29;
pub const COP0_ERROREPC_REG: usize = 30;
//const COP0_UNUSED_31: usize = 31;
pub const COP0_REGS_COUNT: usize = 32;

pub const COP0_STATUS_IE: u64 = 1 << 0;
pub const COP0_STATUS_EXL: u64 = 1 << 1;
pub const COP0_STATUS_ERL: u64 = 1 << 2;
pub const COP0_STATUS_SR: u64 = 1 << 20;
pub const COP0_STATUS_TS: u64 = 1 << 21;
pub const COP0_STATUS_BEV: u64 = 1 << 22;
pub const COP0_STATUS_FR: u64 = 1 << 26;
pub const COP0_STATUS_CU1: u64 = 1 << 29;
pub const COP0_STATUS_CU2: u64 = 1 << 30;

//const COP0_CAUSE_EXCCODE_INTR: u64 = 0 << 2;
pub const COP0_CAUSE_EXCCODE_MOD: u64 = 1 << 2;
pub const COP0_CAUSE_EXCCODE_TLBL: u64 = 2 << 2;
pub const COP0_CAUSE_EXCCODE_TLBS: u64 = 3 << 2;
pub const COP0_CAUSE_EXCCODE_ADEL: u64 = 4 << 2;
pub const COP0_CAUSE_EXCCODE_ADES: u64 = 5 << 2;
pub const COP0_CAUSE_EXCCODE_SYS: u64 = 8 << 2;
pub const COP0_CAUSE_EXCCODE_BP: u64 = 9 << 2;
pub const COP0_CAUSE_EXCCODE_RI: u64 = 10 << 2;
pub const COP0_CAUSE_EXCCODE_CPU: u64 = 11 << 2;
pub const COP0_CAUSE_EXCCODE_OV: u64 = 12 << 2;
pub const COP0_CAUSE_EXCCODE_TR: u64 = 13 << 2;
pub const COP0_CAUSE_EXCCODE_FPE: u64 = 15 << 2;
pub const COP0_CAUSE_IP2: u64 = 1 << 10;
pub const COP0_CAUSE_IP4: u64 = 1 << 12;
pub const COP0_CAUSE_IP7: u64 = 1 << 15;
pub const COP0_CAUSE_BD: u64 = 1 << 31;

pub const COP0_CAUSE_CE1: u64 = 1 << 28;
pub const COP0_CAUSE_CE2: u64 = 1 << 29;

pub const COP0_CAUSE_IP_MASK: u64 = 0b00000000000000001111111100000000;
pub const COP0_CAUSE_EXCCODE_MASK: u64 = 0x1F << 2;
pub const COP0_CONTEXT_BADVPN2_MASK: u64 = 0b00000000011111111111111111110000;
pub const COP0_XCONTEXT_BADVPN2_MASK: u64 = 0b01111111111111111111111111110000;
pub const COP0_XCONTEXT_REGION_MASK: u64 = 0b110000000000000000000000000000000;

const COP0_INDEX_REG_MASK: u64 = 0b10000000000000000000000000111111;
//const COP0_RANDOM_REG_MASK: u64 = 0b00000000000000000000000000111111;
const COP0_ENTRYLO_REG_MASK: u64 =
    0b0000000000000000000000000000000000111111111111111111111111111111;
const COP0_CONTEXT_REG_MASK: u64 =
    0b1111111111111111111111111111111111111111100000000000000000000000;
const COP0_PAGEMASK_REG_MASK: u64 = 0b00000001111111111110000000000000;
const COP0_WIRED_REG_MASK: u64 = 0b00000000000000000000000000111111;
const COP0_ENTRYHI_REG_MASK: u64 =
    0b1100000000000000000000001111111111111111111111111110000011111111;
const COP0_STATUS_REG_MASK: u64 = 0b11111111010101111111111111111111;
const COP0_CAUSE_REG_MASK: u64 = 0b00000000000000000000001100000000;
const COP0_CONFIG_REG_MASK: u64 = 0b00001111000000001000000000001111;
const COP0_LLADDR_REG_MASK: u64 = 0b11111111111111111111111111111111;
const COP0_WATCHLO_REG_MASK: u64 = 0b11111111111111111111111111111011;
const COP0_WATCHHI_REG_MASK: u64 = 0b00000000000000000000000000001111;
const COP0_XCONTEXT_REG_MASK: u64 =
    0b1111111111111111111111111111111000000000000000000000000000000000;
const COP0_PARITYERR_REG_MASK: u64 = 0b00000000000000000000000011111111;
const COP0_TAGLO_REG_MASK: u64 = 0xFFFFFFFF;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Cop0 {
    #[serde(skip)]
    pub wired_delay: u8,
    #[serde(skip)]
    pub count_forward: Option<u64>,
    pub reg_latch: u64,
    pub regs: [u64; COP0_REGS_COUNT],
    pub reg_write_masks: [u64; COP0_REGS_COUNT],
    #[serde(skip, default = "savestates::default_instructions")]
    pub instrs: [fn(&mut device::Device, u32); 32],
    #[serde(skip, default = "savestates::default_instructions")]
    pub instrs2: [fn(&mut device::Device, u32); 64],
    pub tlb_lut_r: device::tlb::LegacyMap,
    pub tlb_lut_w: device::tlb::LegacyMap,
    #[serde(skip)]
    pub translations: device::tlb::Translations,
    pub tlb_entries: [device::tlb::TlbEntry; 32],
    pub is_event: bool,
}

// Cached instructions outlive privilege changes (especially ERET). Check
// access at execution, before a transfer or privileged operation takes effect.
pub fn execute(device: &mut device::Device, opcode: u32) {
    const KSU: u64 = 3 << 3;
    const CU0: u64 = 1 << 28;
    let status = device.cpu.cop0.regs[COP0_STATUS_REG];
    if status & (COP0_STATUS_ERL | COP0_STATUS_EXL | CU0) == 0 && status & KSU != 0 {
        return device::exceptions::cop_unusable_exception(device, 0);
    }
    device.cpu.cop0.instrs[((opcode >> 21) & 0x1f) as usize](device, opcode)
}

#[test]
fn count_forwards_then_wraps_without_clearing_timer_pending() {
    let mut d = device::Device::new(false);
    init(&mut d);
    set_control_registers(&mut d, COP0_COMPARE_REG as u32, 0);
    set_control_registers(&mut d, COP0_COUNT_REG as u32, u32::MAX as u64);
    for expected in [u32::MAX, u32::MAX, u32::MAX, 0] {
        add_cycles(&mut d, 1);
        assert_eq!(
            get_control_registers(&d, COP0_COUNT_REG as u32),
            u64::from(expected)
        );
    }
    assert_eq!(d.cpu.next_event, device::events::EVENT_TYPE_COMPARE);
    assert_eq!(d.cpu.next_event_count, d.cpu.cop0.regs[COP0_COUNT_REG]);
    add_cycles(&mut d, 1);
    device::events::trigger_event(&mut d);
    set_control_registers(&mut d, COP0_COUNT_REG as u32, 10);
    assert_ne!(d.cpu.cop0.regs[COP0_CAUSE_REG] & COP0_CAUSE_IP7, 0);
    set_control_registers(&mut d, COP0_COMPARE_REG as u32, 0);
    assert_eq!(d.cpu.cop0.regs[COP0_CAUSE_REG] & COP0_CAUSE_IP7, 0);
}

#[test]
fn compare_deadline_and_pending_irq_survive_cpu_state_restore() {
    use device::events::{EVENT_TYPE_COMPARE, get_event};
    let mut d = device::Device::new(false);
    init(&mut d);
    let roundtrip = |d: &mut device::Device| {
        let bytes = postcard::to_stdvec(&d.cpu).unwrap();
        d.cpu = postcard::from_bytes(&bytes).unwrap();
    };
    for target in [0, 1, 0x8000_0000, u32::MAX] {
        set_control_registers(&mut d, COP0_COMPARE_REG as u32, u64::from(target));
        let start = target.wrapping_sub(4);
        set_control_registers(&mut d, COP0_COUNT_REG as u32, u64::from(start));
        add_cycles(&mut d, 2);
        roundtrip(&mut d);
        let deadline = (u64::from(start) + 4) << 1;
        assert_eq!(get_event(&d, EVENT_TYPE_COMPARE).unwrap().count, deadline);
        assert_eq!(d.cpu.next_event_count, deadline);
        assert_eq!(d.cpu.cop0.regs[COP0_CAUSE_REG] & COP0_CAUSE_IP7, 0);
        add_cycles(&mut d, 9);
        device::events::trigger_event(&mut d);
        set_control_registers(&mut d, COP0_COUNT_REG as u32, 17);
        add_cycles(&mut d, 2);
        roundtrip(&mut d);
        assert_ne!(d.cpu.cop0.regs[COP0_CAUSE_REG] & COP0_CAUSE_IP7, 0);
        set_control_registers(&mut d, COP0_COMPARE_REG as u32, 17);
        assert_eq!(d.cpu.cop0.regs[COP0_CAUSE_REG] & COP0_CAUSE_IP7, 0);
        assert_eq!(d.cpu.next_event_count, (COMPARE_WRAP_PERIOD + 17) << 1);
    }
}

#[test]
fn wired_resets_random_after_one_more_instruction() {
    let mut d = device::Device::new(false);
    init(&mut d);
    for bound in 0..64 {
        d.cpu.cop0.regs[COP0_WIRED_REG] = 0;
        d.cpu.cop0.regs[COP0_RANDOM_REG] = 8;
        set_control_registers(&mut d, COP0_WIRED_REG as u32, bound);
        retire(&mut d.cpu.cop0);
        add_cycles(&mut d, 58);
        assert_eq!(d.cpu.cop0.regs[COP0_RANDOM_REG], 7);
        retire(&mut d.cpu.cop0);
        assert_eq!(d.cpu.cop0.regs[COP0_RANDOM_REG], 31);
        for _ in 0..((31u64.wrapping_sub(bound)) & 63) {
            retire(&mut d.cpu.cop0);
        }
        assert_eq!(d.cpu.cop0.regs[COP0_RANDOM_REG], bound);
        retire(&mut d.cpu.cop0);
        assert_eq!(d.cpu.cop0.regs[COP0_RANDOM_REG], 31);
    }
}

#[test]
fn bulk_retirement_matches_single_steps() {
    let mut d = device::Device::new(false);
    init(&mut d);
    for wired in 0..64 {
        for random in [0, 1, 31, 32, 63] {
            for delay in 0..3 {
                for count in [0, 1, 2, 255, 256, 257, 300, 1000, 1601] {
                    let regs = &mut d.cpu.cop0.regs;
                    regs[COP0_WIRED_REG] = wired;
                    regs[COP0_RANDOM_REG] = random;
                    d.cpu.cop0.wired_delay = delay;
                    let mut single = d.cpu.cop0.clone();
                    for _ in 0..count {
                        retire(&mut single);
                    }
                    retire_many(&mut d.cpu.cop0, count);
                    assert_eq!(d.cpu.cop0.regs, single.regs);
                    assert_eq!(d.cpu.cop0.wired_delay, single.wired_delay);
                }
            }
        }
    }
}

#[test]
fn software_irq_rechecks_mask_and_preserves_pending_timer() {
    for cancel in [false, true] {
        let mut d = device::Device::new(false);
        init(&mut d);
        d.cpu.cop0.regs[COP0_STATUS_REG] = COP0_STATUS_IE | 0x100;
        d.cpu.cop0.regs[COP0_CAUSE_REG] = COP0_CAUSE_IP7;
        set_control_registers(&mut d, COP0_CAUSE_REG as u32, 0x100);
        assert_eq!(d.cpu.next_event, device::events::EVENT_TYPE_INT);
        assert_eq!(d.cpu.next_event_count, d.cpu.cop0.regs[COP0_COUNT_REG] + 1);
        if cancel {
            set_control_registers(&mut d, COP0_STATUS_REG as u32, COP0_STATUS_IE);
        }
        add_cycles(&mut d, 2);
        d.cpu.pc = 0x1008;
        device::events::trigger_event(&mut d);
        assert_eq!(d.cpu.cop0.regs[COP0_CAUSE_REG], COP0_CAUSE_IP7 | 0x100);
        assert_eq!(
            d.cpu.cop0.regs[COP0_STATUS_REG] & COP0_STATUS_EXL != 0,
            !cancel
        );
        if !cancel {
            assert_eq!(d.cpu.cop0.regs[COP0_EPC_REG], 0x1008);
        }
    }
}

// Reproduce the Count → software interrupt sequence through the real fetch,
// issue and event loop. A masked timer can still be visible in Cause.
#[test]
fn software_irq_after_count_wrap() {
    const BASE: u64 = 0xffff_ffff_8000_0000;
    const IP0: u64 = 1 << 8;
    let mtc0 = |rt: u32, rd: usize| 0x4080_0000 | (rt << 16) | ((rd as u32) << 11);
    let clear = mtc0(0, COP0_CAUSE_REG);
    for acknowledge in [false, true] {
        for cancel_immediately in [false, true] {
            let mut d = device::Device::new(false);
            device::cpu::init(&mut d);
            d.cpu.pc = BASE;
            d.cpu.gpr[1] = u32::MAX as u64;
            d.cpu.gpr[2] = 100;
            d.cpu.gpr[3] = IP0 | COP0_STATUS_IE;
            d.cpu.gpr[4] = IP0;
            let program = [
                mtc0(0, COP0_COMPARE_REG),
                mtc0(1, COP0_COUNT_REG),
                0,
                0,
                0,
                0, // wrap through Compare while interrupts are disabled
                mtc0(2, COP0_COUNT_REG),
                if acknowledge {
                    mtc0(0, COP0_COMPARE_REG)
                } else {
                    0
                },
                mtc0(3, COP0_STATUS_REG),
                mtc0(4, COP0_CAUSE_REG),
                if cancel_immediately { clear } else { 0 },
                clear,
            ];
            for (i, word) in program.into_iter().enumerate() {
                let line = i / 8;
                let slot = i % 8;
                d.memory.icache[line].valid = true;
                d.memory.icache[line].words[slot] = word;
                device::cache::decode_word(&mut d, line, slot);
            }
            // Stop on normal fall-through or entry to the interrupt vector.
            for offset in [program.len() * 4, 0x180] {
                let line = &mut d.memory.icache[offset / 32];
                line.valid = true;
                line.instruction[offset / 4 % 8] = |d, _| d.cpu.running = false;
            }
            device::cpu::run(&mut d);
            let regs = &d.cpu.cop0.regs;
            let timer = if acknowledge { 0 } else { COP0_CAUSE_IP7 };
            if cancel_immediately {
                assert_eq!(regs[COP0_CAUSE_REG], timer);
                assert_eq!(regs[COP0_STATUS_REG], IP0 | COP0_STATUS_IE);
            } else {
                assert_eq!(regs[COP0_CAUSE_REG], timer | IP0);
                assert_eq!(
                    regs[COP0_STATUS_REG],
                    IP0 | COP0_STATUS_IE | COP0_STATUS_EXL
                );
                assert_eq!(regs[COP0_EPC_REG], BASE + 11 * 4);
            }
        }
    }
}

#[test]
fn cached_mfc0_checks_execution_mode() {
    let mut d = device::Device::new(false);
    map_instructions(&mut d);
    let opcode = (16 << 26) | (2 << 16) | (12 << 11);
    let instruction = device::cpu::decode_opcode(&d, opcode);
    for status in [
        0,
        8,
        16,
        16 | (1 << 28),
        8 | COP0_STATUS_EXL,
        16 | COP0_STATUS_ERL,
    ] {
        d.cpu.cop0.regs[COP0_STATUS_REG] = status;
        d.cpu.gpr[2] = 0x1234;
        instruction(&mut d, opcode);
        if matches!(status, 8 | 16) {
            assert_eq!(d.cpu.gpr[2], 0x1234);
            assert_eq!(d.cpu.cop0.regs[COP0_CAUSE_REG], COP0_CAUSE_EXCCODE_CPU);
        } else {
            assert_eq!(d.cpu.gpr[2], status);
        }
    }
}

fn mfc0(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[device::cpu_instructions::rt(opcode) as usize] = device::cpu_instructions::se32(
        (get_control_registers(device, device::cpu_instructions::rd(opcode))) as u32 as i32,
    )
}

fn dmfc0(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[device::cpu_instructions::rt(opcode) as usize] =
        get_control_registers(device, device::cpu_instructions::rd(opcode))
}

fn mtc0(device: &mut device::Device, opcode: u32) {
    // Both transfer widths take two clocks. COUNT writes recalibrate
    // the counter at the end of the transfer.
    add_cycles(device, 1);
    device::cop0::set_control_registers(
        device,
        device::cpu_instructions::rd(opcode),
        // MTC0 transfers the full 64-bit GPR, same as DMTC0
        device.cpu.gpr[device::cpu_instructions::rt(opcode) as usize],
    )
}

fn tlbr(device: &mut device::Device, _opcode: u32) {
    device::tlb::read(device, device.cpu.cop0.regs[COP0_INDEX_REG])
}

fn tlbwi(device: &mut device::Device, _opcode: u32) {
    device::tlb::write(device, device.cpu.cop0.regs[COP0_INDEX_REG])
}

fn tlbwr(device: &mut device::Device, _opcode: u32) {
    let random = device.cpu.cop0.regs[COP0_RANDOM_REG] & 31;
    device::tlb::write(device, random)
}

fn tlbp(device: &mut device::Device, _opcode: u32) {
    device::tlb::probe(device)
}

fn eret(device: &mut device::Device, _opcode: u32) {
    #[cfg(cartello_native)]
    crate::native::edges::event(
        device,
        1,
        "ERET",
        device.cpu.pc as u32,
        device.cpu.cop0.regs[COP0_EPC_REG] as u32,
        0,
    );
    add_cycles(device, 1);
    if device.cpu.cop0.regs[COP0_STATUS_REG] & COP0_STATUS_ERL != 0 {
        device.cpu.pc = device.cpu.cop0.regs[COP0_ERROREPC_REG];
        device.cpu.cop0.regs[COP0_STATUS_REG] &= !COP0_STATUS_ERL
    } else {
        device.cpu.pc = device.cpu.cop0.regs[COP0_EPC_REG];
        device.cpu.cop0.regs[COP0_STATUS_REG] &= !COP0_STATUS_EXL
    }
    device.cpu.branch_state.state = device::cpu::State::Exception;
    device.cpu.llbit = false;
    if device.cpu.pc & 3 != 0 {
        device::exceptions::address_error_exception(device, device.cpu.pc);
        return;
    }
    device::exceptions::check_pending_interrupts(device)
}

fn execute_cp0(device: &mut device::Device, opcode: u32) {
    device.cpu.cop0.instrs2[(opcode & 0x3F) as usize](device, opcode)
}

pub fn syscall(device: &mut device::Device, _opcode: u32) {
    device::exceptions::syscall_exception(device)
}

pub fn break_(device: &mut device::Device, _opcode: u32) {
    device::exceptions::break_exception(device)
}

pub fn reserved(device: &mut device::Device, _opcode: u32) {
    device::exceptions::reserved_exception(device, 0);
}

// Used for EMUX and the COP0 encodings that hardware ignores
fn noop(_device: &mut device::Device, _opcode: u32) {}

fn get_control_registers(device: &device::Device, index: u32) -> u64 {
    match index as usize {
        COP0_COUNT_REG => {
            let count = device.cpu.cop0.regs[COP0_COUNT_REG];
            let forward = device.cpu.cop0.count_forward == Some(count);
            ((count >> 1) + u64::from(forward)) & 0xffff_ffff
        }
        7 | 21 | 22 | 23 | 24 | 25 | 31 => device.cpu.cop0.reg_latch,
        _ => device.cpu.cop0.regs[index as usize],
    }
}

fn set_control_registers(device: &mut device::Device, index: u32, mut data: u64) {
    device.cpu.cop0.reg_latch = data;
    match index as usize {
        COP0_COUNT_REG => {
            // COUNT starts advancing one tick after the transfer. The
            // immediately following MFC0 sees the forwarded write value.
            let written = data as u32;
            #[cfg(cartello_native)]
            crate::native::edges::event(device, 1, "COUNT", written, 0, 0);
            data = u64::from(written.wrapping_sub(1)) << 1;
            device.cpu.cop0.count_forward = Some(data + 1);
            let old_count = device.cpu.cop0.regs[COP0_COUNT_REG];
            #[cfg(cartello_native)]
            {
                crate::native::bus::observe(device);
                device.native.bus.rebase(old_count, data);
            }
            device.memory.writes.rebase(old_count, data);
            device::events::translate_events(device, old_count, data);
            device::rdp::rebase_clock(device, data);
            device::rdp::translate_busy_until(device.cpu.cop0.regs[COP0_COUNT_REG], data);
            device.cpu.cop0.regs[COP0_COUNT_REG] = data;
            // Schedule the next match from the written Count, including
            // wrap through zero. Rewriting Count never acknowledges IP7.
            let compare = device.cpu.cop0.regs[COP0_COMPARE_REG];
            schedule_compare_event(device, compare, (data >> 1) + 1);
            return;
        }
        COP0_WIRED_REG => {
            // The next instruction can still sample the counter advancing
            // against the previous Wired bound. Reset after it retires.
            let cp0 = &mut device.cpu.cop0;
            cp0.regs[COP0_RANDOM_REG] = next_random(cp0);
            cp0.wired_delay = 2;
        }
        COP0_COMPARE_REG => {
            data &= 0xFFFFFFFF;
            let current_count = device.cpu.cop0.regs[COP0_COUNT_REG] >> 1;
            schedule_compare_event(device, data, current_count);
            device.cpu.cop0.regs[COP0_CAUSE_REG] &= !COP0_CAUSE_IP7;
        }
        _ => {}
    }
    device::memory::masked_write_64(
        &mut device.cpu.cop0.regs[index as usize],
        data,
        device.cpu.cop0.reg_write_masks[index as usize],
    );
    device::exceptions::check_after_transfer(device);
}

fn schedule_compare_event(device: &mut device::Device, compare: u64, current_count: u64) {
    let mut diff = (compare as u32).wrapping_sub(current_count as u32) as u64;
    if diff == 0 {
        diff = COMPARE_WRAP_PERIOD;
    }
    device::events::create_event_at(
        device,
        device::events::EVENT_TYPE_COMPARE,
        (current_count + diff) << 1,
    );
}

pub fn compare_event(device: &mut device::Device) {
    // Keep the v1 deadline (including one decoded from a public state).
    // ares v148 recognizes an upward crossing from strictly below the
    // target. Wrap to zero cannot make that edge. This is a native worker
    // comparison policy pending a console measurement. Neither Count nor
    // a skipped edge can acknowledge a previously latched timer.
    let match_edge = !cfg!(cartello_native) || device.cpu.cop0.regs[COP0_COMPARE_REG] as u32 != 0;
    if match_edge {
        device.cpu.cop0.regs[COP0_CAUSE_REG] |= COP0_CAUSE_IP7;
    }

    device::events::create_event_at(
        device,
        device::events::EVENT_TYPE_COMPARE,
        device.cpu.next_event_count + (COMPARE_WRAP_PERIOD << 1),
    );
    if match_edge {
        device::exceptions::check_pending_interrupts(device);
    }
}

// Random advances per instruction, independently of COUNT writes,
// memory wait states and multi-cycle arithmetic. Wired can exceed 31.
// In that case the six-bit decrement wraps through 63 before matching.
#[inline]
fn next_random(cop0: &Cop0) -> u64 {
    let random = cop0.regs[COP0_RANDOM_REG];
    if random == cop0.regs[COP0_WIRED_REG] {
        31
    } else {
        random.wrapping_sub(1) & 63
    }
}

#[inline]
pub fn retire(cop0: &mut Cop0) {
    if cop0.wired_delay == 0 {
        cop0.regs[COP0_RANDOM_REG] = next_random(cop0);
    } else {
        cop0.wired_delay -= 1;
        if cop0.wired_delay == 0 {
            cop0.regs[COP0_RANDOM_REG] = 31;
        }
    }
}

// Same result as calling retire repeatedly. Random soon repeats every 64
// steps or fewer, so only the remainder of the last period needs to run.
pub fn retire_many(cop0: &mut Cop0, mut count: u64) {
    const SETTLED: u64 = 256;
    if count > SETTLED {
        for _ in 0..SETTLED {
            retire(cop0);
        }
        count -= SETTLED;
        let start = cop0.regs[COP0_RANDOM_REG];
        let mut period = 1;
        retire(cop0);
        while cop0.regs[COP0_RANDOM_REG] != start {
            retire(cop0);
            period += 1;
        }
        // Random is back at its start, so the measuring lap changed nothing.
        count %= period;
    }
    for _ in 0..count {
        retire(cop0);
    }
}

pub fn add_cycles(device: &mut device::Device, cycles: u64) {
    device.cpu.cop0.regs[COP0_COUNT_REG] += cycles // COUNT_REG is shifted right 1 bit when read by MFC0
}

pub fn map_instructions(device: &mut device::Device) {
    device.cpu.cop0.instrs = [
        device::cop0::mfc0,        // 0
        device::cop0::dmfc0,       // 1
        device::cop0::noop,        // 2
        device::cop0::reserved,    // 3
        device::cop0::mtc0,        // 4
        device::cop0::mtc0,        // 5 DMTC0
        device::cop0::noop,        // 6
        device::cop0::reserved,    // 7
        device::cop0::noop,        // 8
        device::cop0::reserved,    // 9
        device::cop0::reserved,    // 10
        device::cop0::reserved,    // 11
        device::cop0::reserved,    // 12
        device::cop0::reserved,    // 13
        device::cop0::reserved,    // 14
        device::cop0::reserved,    // 15
        device::cop0::execute_cp0, // 16
        device::cop0::execute_cp0, // 17
        device::cop0::execute_cp0, // 18
        device::cop0::execute_cp0, // 19
        device::cop0::execute_cp0, // 20
        device::cop0::execute_cp0, // 21
        device::cop0::execute_cp0, // 22
        device::cop0::execute_cp0, // 23
        device::cop0::execute_cp0, // 24
        device::cop0::execute_cp0, // 25
        device::cop0::execute_cp0, // 26
        device::cop0::execute_cp0, // 27
        device::cop0::execute_cp0, // 28
        device::cop0::execute_cp0, // 29
        device::cop0::execute_cp0, // 30
        device::cop0::execute_cp0, // 31
    ];

    device.cpu.cop0.instrs2 = [
        device::cop0::noop,     // 0
        device::cop0::tlbr,     // 1
        device::cop0::tlbwi,    // 2
        device::cop0::noop,     // 3
        device::cop0::noop,     // 4
        device::cop0::noop,     // 5
        device::cop0::tlbwr,    // 6
        device::cop0::noop,     // 7
        device::cop0::tlbp,     // 8
        device::cop0::noop,     // 9
        device::cop0::noop,     // 10
        device::cop0::noop,     // 11
        device::cop0::noop,     // 12
        device::cop0::noop,     // 13
        device::cop0::noop,     // 14
        device::cop0::noop,     // 15
        device::cop0::reserved, // 16
        device::cop0::noop,     // 17
        device::cop0::noop,     // 18
        device::cop0::noop,     // 19
        device::cop0::noop,     // 20
        device::cop0::noop,     // 21
        device::cop0::noop,     // 22
        device::cop0::noop,     // 23
        device::cop0::eret,     // 24
        device::cop0::noop,     // 25
        device::cop0::noop,     // 26
        device::cop0::noop,     // 27
        device::cop0::noop,     // 28
        device::cop0::noop,     // 29
        device::cop0::noop,     // 30
        device::cop0::noop,     // 31
        device::cop0::noop,     // 32
        device::cop0::noop,     // 33
        device::cop0::noop,     // 34
        device::cop0::noop,     // 35
        device::cop0::noop,     // 36
        device::cop0::noop,     // 37
        device::cop0::noop,     // 38
        device::cop0::noop,     // 39
        device::cop0::noop,     // 40
        device::cop0::noop,     // 41
        device::cop0::noop,     // 42
        device::cop0::noop,     // 43
        device::cop0::noop,     // 44
        device::cop0::noop,     // 45
        device::cop0::noop,     // 46
        device::cop0::noop,     // 47
        device::cop0::noop,     // 48
        device::cop0::noop,     // 49
        device::cop0::noop,     // 50
        device::cop0::noop,     // 51
        device::cop0::noop,     // 52
        device::cop0::noop,     // 53
        device::cop0::noop,     // 54
        device::cop0::noop,     // 55
        device::cop0::noop,     // 56
        device::cop0::noop,     // 57
        device::cop0::noop,     // 58
        device::cop0::noop,     // 59
        device::cop0::noop,     // 60
        device::cop0::noop,     // 61
        device::cop0::noop,     // 62
        device::cop0::noop,     // 63
    ];
}

pub fn init(device: &mut device::Device) {
    device.cpu.cop0.reg_write_masks = [
        COP0_INDEX_REG_MASK,
        0, // Random, read only
        COP0_ENTRYLO_REG_MASK,
        COP0_ENTRYLO_REG_MASK,
        COP0_CONTEXT_REG_MASK,
        COP0_PAGEMASK_REG_MASK,
        COP0_WIRED_REG_MASK,
        0,               // 7
        0,               // BadVAddr, read only
        u32::MAX as u64, // count
        COP0_ENTRYHI_REG_MASK,
        u32::MAX as u64, // compare
        COP0_STATUS_REG_MASK,
        COP0_CAUSE_REG_MASK,
        u64::MAX, // EPC
        0,        // previd, read only
        COP0_CONFIG_REG_MASK,
        COP0_LLADDR_REG_MASK,
        COP0_WATCHLO_REG_MASK,
        COP0_WATCHHI_REG_MASK,
        COP0_XCONTEXT_REG_MASK,
        0, // 21
        0, // 22
        0, // 23
        0, // 24
        0, // 25
        COP0_PARITYERR_REG_MASK,
        0, // cache error
        COP0_TAGLO_REG_MASK,
        0,        // taghi
        u64::MAX, // ErrorPC
        0,        // 31
    ];

    map_instructions(device);

    // taken from VR4300 manual
    device.cpu.cop0.regs[COP0_RANDOM_REG] = 0b00000000000000000000000000011111;
    device.cpu.cop0.regs[COP0_CONFIG_REG] = 0b01110000000001101110010001100000;
    device.cpu.cop0.regs[COP0_STATUS_REG] = 0b00000000010000000000000000000100;
    device.cpu.cop0.regs[COP0_PREVID_REG] = 0b00000000000000000000101100100010;
    device.cpu.cop0.regs[COP0_EPC_REG] = 0b11111111111111111111111111111111;
    device.cpu.cop0.regs[COP0_ERROREPC_REG] = 0b11111111111111111111111111111111;
    device.cpu.cop0.regs[COP0_BADVADDR_REG] = 0xFFFFFFFF;
    device.cpu.cop0.regs[COP0_CONTEXT_REG] = 0x7FFFF0;

    device::events::create_event(
        device,
        device::events::EVENT_TYPE_COMPARE,
        COMPARE_WRAP_PERIOD << 1,
    )
}
