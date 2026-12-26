use crate::device;
use crate::ui;

pub fn check_pending_interrupts(device: &mut device::Device) {
    check_interrupts(device, 0);
}

// Allow the instruction following a CP0 transfer to withdraw a software
// interrupt. The INT event rechecks both Cause and Status on delivery.
pub fn check_after_transfer(device: &mut device::Device) {
    check_interrupts(device, 1);
}

fn check_interrupts(device: &mut device::Device, delay: u64) {
    // Cause.IP reflects the external line even with IE clear, EXL or ERL
    // set. Status gates delivery of an exception, not observation of IP.
    device::mi::refresh_line(device);
    if (device.cpu.cop0.regs[device::cop0::COP0_STATUS_REG]
        & (device::cop0::COP0_STATUS_IE
            | device::cop0::COP0_STATUS_EXL
            | device::cop0::COP0_STATUS_ERL))
        != device::cop0::COP0_STATUS_IE
    {
        // interrupts disabled globally, or error/exception is already set
        return;
    }

    if (device.cpu.cop0.regs[device::cop0::COP0_STATUS_REG]
        & device.cpu.cop0.regs[device::cop0::COP0_CAUSE_REG]
        & device::cop0::COP0_CAUSE_IP_MASK)
        == 0
    {
        // interrupt disabled, or no pending interrupts
        return;
    }

    if device.cpu.cop0.is_event {
        interrupt_exception(device);
    } else if device::events::get_event(device, device::events::EVENT_TYPE_INT).is_none() {
        device::events::create_event(device, device::events::EVENT_TYPE_INT, delay);
    }
}

fn set_exception_cause(device: &mut device::Device, cause: u64) {
    let regs = &mut device.cpu.cop0.regs;
    regs[device::cop0::COP0_CAUSE_REG] =
        (regs[device::cop0::COP0_CAUSE_REG] & device::cop0::COP0_CAUSE_IP_MASK) | cause;
}

pub fn interrupt_exception(device: &mut device::Device) {
    set_exception_cause(device, 0);
    exception_general(device, 0x180, FaultStage::Interrupt);
}

pub fn overflow_exception(device: &mut device::Device) {
    set_exception_cause(device, device::cop0::COP0_CAUSE_EXCCODE_OV);

    exception_general(device, 0x180, FaultStage::Execute)
}

pub fn floating_point_exception(device: &mut device::Device) {
    set_exception_cause(device, device::cop0::COP0_CAUSE_EXCCODE_FPE);

    exception_general(device, 0x180, FaultStage::Execute)
}

pub fn trap_exception(device: &mut device::Device) {
    set_exception_cause(device, device::cop0::COP0_CAUSE_EXCCODE_TR);

    exception_general(device, 0x180, FaultStage::Execute)
}

pub fn syscall_exception(device: &mut device::Device) {
    set_exception_cause(device, device::cop0::COP0_CAUSE_EXCCODE_SYS);

    exception_general(device, 0x180, FaultStage::Decode)
}

pub fn break_exception(device: &mut device::Device) {
    set_exception_cause(device, device::cop0::COP0_CAUSE_EXCCODE_BP);

    exception_general(device, 0x180, FaultStage::Decode)
}

pub fn reserved_exception(device: &mut device::Device, cop: u64) {
    set_exception_cause(device, device::cop0::COP0_CAUSE_EXCCODE_RI | cop);

    exception_general(device, 0x180, FaultStage::Decode)
}

pub fn cop_unusable_exception(device: &mut device::Device, cop: u64) {
    set_exception_cause(device, device::cop0::COP0_CAUSE_EXCCODE_CPU | cop);

    exception_general(device, 0x180, FaultStage::Decode)
}

pub fn address_error_exception(device: &mut device::Device, address: u64) {
    address_error(device, address, device::memory::AccessType::Read)
}

pub fn address_error(
    device: &mut device::Device,
    address: u64,
    access: device::memory::AccessType,
) {
    let cause = match access {
        device::memory::AccessType::Fetch | device::memory::AccessType::Read => {
            device::cop0::COP0_CAUSE_EXCCODE_ADEL
        }
        device::memory::AccessType::Write => device::cop0::COP0_CAUSE_EXCCODE_ADES,
    };
    set_exception_cause(device, cause);
    set_fault_address(device, address);
    exception_general(device, 0x180, FaultStage::Execute)
}

pub enum TlbFault {
    Miss,
    Invalid,
    Modification,
}

pub fn tlb_exception(
    device: &mut device::Device,
    address: u64,
    access: device::memory::AccessType,
    fault: TlbFault,
) {
    let status = device.cpu.cop0.regs[device::cop0::COP0_STATUS_REG];
    let vector = if !matches!(fault, TlbFault::Miss) || status & device::cop0::COP0_STATUS_EXL != 0
    {
        0x180
    } else if device::memory::extended_addressing(status) {
        0x80
    } else {
        0
    };
    let cause = match (fault, access) {
        (TlbFault::Modification, _) => device::cop0::COP0_CAUSE_EXCCODE_MOD,
        (_, device::memory::AccessType::Fetch | device::memory::AccessType::Read) => {
            device::cop0::COP0_CAUSE_EXCCODE_TLBL
        }
        (_, device::memory::AccessType::Write) => device::cop0::COP0_CAUSE_EXCCODE_TLBS,
    };
    set_exception_cause(device, cause);
    set_fault_address(device, address);
    exception_general(device, vector, FaultStage::Execute)
}

fn set_fault_address(device: &mut device::Device, address: u64) {
    let address =
        device::memory::fault_address(device.cpu.cop0.regs[device::cop0::COP0_STATUS_REG], address);
    device.cpu.cop0.regs[device::cop0::COP0_BADVADDR_REG] = address;
    device::memory::masked_write_64(
        &mut device.cpu.cop0.regs[device::cop0::COP0_CONTEXT_REG],
        address >> 9,
        device::cop0::COP0_CONTEXT_BADVPN2_MASK,
    );
    device::memory::masked_write_64(
        &mut device.cpu.cop0.regs[device::cop0::COP0_XCONTEXT_REG],
        address >> 9,
        device::cop0::COP0_XCONTEXT_BADVPN2_MASK,
    );
    device::memory::masked_write_64(
        &mut device.cpu.cop0.regs[device::cop0::COP0_XCONTEXT_REG],
        address >> 31,
        device::cop0::COP0_XCONTEXT_REGION_MASK,
    );
    device::memory::masked_write_64(
        &mut device.cpu.cop0.regs[device::cop0::COP0_ENTRYHI_REG],
        address,
        0xc000_00ff_ffff_e000,
    );
}

pub fn reset_event(device: &mut device::Device) {
    device.cpu.cop0.regs[device::cop0::COP0_CAUSE_REG] &= !device::cop0::COP0_CAUSE_IP4;

    device.cpu.cop0.regs[device::cop0::COP0_STATUS_REG] |= device::cop0::COP0_STATUS_ERL
        | device::cop0::COP0_STATUS_SR
        | device::cop0::COP0_STATUS_BEV;
    device.cpu.cop0.regs[device::cop0::COP0_STATUS_REG] &= !device::cop0::COP0_STATUS_TS;

    device.cpu.cop0.regs[device::cop0::COP0_ERROREPC_REG] = device.cpu.pc;
    device.cpu.interlock = device::cpu::Interlock::default();
    device.cpu.fetch = Default::default();
    device.cpu.pc = 0xffff_ffff_bfc0_0000;
    device.cpu.branch_state.state = device::cpu::State::Step;

    device::pif::reset_pif(device, true);

    ui::video::onscreen_message("Game reset", ui::video::MESSAGE_LENGTH_MESSAGE_SHORT);
}

// Synchronous faults detected in execution reach the vector one clock
// later than faults already known at decode. Keep external IRQ timing.
enum FaultStage {
    Interrupt = 2,
    Decode = 3,
    Execute = 4,
}

fn exception_general(device: &mut device::Device, vector_offset: u32, stage: FaultStage) {
    #[cfg(cartello_native)]
    crate::native::edges::event(
        device,
        1,
        "EXC",
        ((device.cpu.cop0.regs[device::cop0::COP0_CAUSE_REG] >> 2) & 31) as u32,
        device.cpu.pc as u32,
        ((device.cpu.cop0.regs[device::cop0::COP0_STATUS_REG] >> 1) & 1) as u32,
    );
    #[cfg(cartello_native)]
    if matches!(
        (device.cpu.cop0.regs[device::cop0::COP0_CAUSE_REG] >> 2) & 31,
        1..=5
    ) {
        let va = device.cpu.cop0.regs[device::cop0::COP0_BADVADDR_REG];
        crate::native::edges::event(
            device,
            1,
            "VADDR",
            va as u32,
            (va >> 32) as u32,
            device.cpu.pc as u32,
        );
    }
    if device.cpu.cop0.regs[device::cop0::COP0_STATUS_REG] & device::cop0::COP0_STATUS_EXL == 0 {
        device.cpu.cop0.regs[device::cop0::COP0_EPC_REG] = device.cpu.pc;
        if device::cpu::in_delay_slot(device) {
            device.cpu.cop0.regs[device::cop0::COP0_CAUSE_REG] |= device::cop0::COP0_CAUSE_BD;
            device.cpu.cop0.regs[device::cop0::COP0_EPC_REG] = device
                .cpu
                .branch_state
                .origin
                .unwrap_or_else(|| device.cpu.pc.wrapping_sub(4));
        } else {
            device.cpu.cop0.regs[device::cop0::COP0_CAUSE_REG] &= !device::cop0::COP0_CAUSE_BD;
        }
    }

    device.cpu.cop0.regs[device::cop0::COP0_STATUS_REG] |= device::cop0::COP0_STATUS_EXL;

    if device.cpu.cop0.regs[device::cop0::COP0_STATUS_REG] & device::cop0::COP0_STATUS_BEV == 0 {
        device.cpu.pc = device::cpu_instructions::se32((0x80000000 + vector_offset) as i32);
    } else {
        device.cpu.pc = device::cpu_instructions::se32((0xBFC00200 + vector_offset) as i32);
    }

    device.cpu.interlock = device::cpu::Interlock::default();
    device.cpu.fetch = Default::default();
    // A synchronous fault must suppress the faulting instruction's PC
    // advance. An interrupt runs between instructions, after that advance.
    device.cpu.branch_state.state = match stage {
        FaultStage::Interrupt => device::cpu::State::Step,
        FaultStage::Decode | FaultStage::Execute => device::cpu::State::Exception,
    };

    device::cop0::add_cycles(device, stage as u64);
}
