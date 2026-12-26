use crate::device;
use device::__m128i;
use device::simd::*;

fn rd(opcode: u32) -> u32 {
    (opcode >> 11) & 0x1F
}

fn rs(opcode: u32) -> u32 {
    (opcode >> 21) & 0x1F
}

fn rt(opcode: u32) -> u32 {
    (opcode >> 16) & 0x1F
}

fn sa(opcode: u32) -> u32 {
    (opcode >> 6) & 0x1F
}

fn imm(opcode: u32) -> u16 {
    opcode as u16
}

fn se16(value: i16) -> u32 {
    value as i32 as u32
}

fn voffset(opcode: u32) -> u8 {
    (opcode & 0x7F) as u8
}

fn velement(opcode: u32) -> u8 {
    ((opcode >> 7) & 0xF) as u8
}

fn sign_extend_7bit_offset(offset: u8, shift_amount: u32) -> u32 {
    let soffset = (((offset << 1) & 0x80) | offset) as i8;

    (((soffset) as i32) as u32) << shift_amount
}

// RSP element zero is the most significant lane. Apple silicon is
// little-endian, so all element sizes use the same reversed index. Keep
// the native vector representation (including its serialized byte order).
macro_rules! vector_lane {
    ($get:ident, $set:ident, $ty:ty, $n:literal) => {
        #[inline]
        pub(super) fn $get(vpr: __m128i, element: u8) -> $ty {
            // Both types contain 128 bits without padding or invalid values.
            let lanes = unsafe { std::mem::transmute::<__m128i, [$ty; $n]>(vpr) };
            lanes[($n - 1) - (element as usize & ($n - 1))]
        }

        #[inline]
        pub(super) fn $set(vpr: &mut __m128i, element: u8, value: $ty) {
            // A vector is at least as aligned as any of the scalar lanes.
            // Borrow just for this update so no alias escapes the helper.
            let lanes = unsafe { &mut *std::ptr::from_mut(vpr).cast::<[$ty; $n]>() };
            lanes[($n - 1) - (element as usize & ($n - 1))] = value;
        }
    };
}

vector_lane!(get_vpr8, modify_vpr8, u8, 16);
vector_lane!(get_vpr16, modify_vpr16, u16, 8);
vector_lane!(get_vpr32, modify_vpr32, u32, 4);
vector_lane!(get_vpr64, modify_vpr64, u64, 2);

#[test]
fn lane_access_preserves_guest_order_and_adjacent_bits() {
    let mut bits = 0x0123_4567_89ab_cdef_fedc_ba98_7654_3210u128;
    let mut vector = device::zero_m128i();
    modify_vpr128(&mut vector, bits);
    macro_rules! exercise {
        ($read:ident, $write:ident, $ty:ty, $e:ident) => {{
            let width = <$ty>::BITS;
            let shift = 128 - width * (1 + (u32::from($e) % (128 / width)));
            let value = (bits >> shift) as $ty;
            assert_eq!($read(vector, $e), value);
            let new = value.rotate_left(3) ^ ($e as $ty).wrapping_mul(117);
            $write(&mut vector, $e, new);
            bits ^= u128::from(new ^ value) << shift;
            assert_eq!(get_vpr128(vector), bits);
        }};
    }
    for e in 0..=u8::MAX {
        exercise!(get_vpr8, modify_vpr8, u8, e);
        exercise!(get_vpr16, modify_vpr16, u16, e);
        exercise!(get_vpr32, modify_vpr32, u32, e);
        exercise!(get_vpr64, modify_vpr64, u64, e);
    }
}

fn modify_vpr128(vpr: &mut __m128i, value: u128) {
    unsafe { *vpr = std::mem::transmute::<u128, __m128i>(value) }
}

fn get_vpr128(vpr: __m128i) -> u128 {
    unsafe { std::mem::transmute::<__m128i, u128>(vpr) }
}

// A branch or jump in the delay slot of a taken branch is ignored.
// Execution continues at the first branch's target.
fn branch(device: &mut device::Device, opcode: u32, taken: bool) {
    if device::rsp_cpu::in_delay_slot_taken(device) {
        return;
    }
    if taken {
        device.rsp.cpu.branch_state.state = device::cpu::State::Take;
        let pc = device.rsp.regs2[device::rsp_interface::SP_PC_REG];
        let target = pc.wrapping_add(se16(imm(opcode) as i16) << 2) + 4;
        device.rsp.cpu.branch_state.pc = target;
        // A taken branch back to the instruction before it is a 2-instruction
        // loop, which is how RSP microcode can poll memory or a status register.
        // End so that the CPU can react.
        if (target & 0xFFC) == (pc.wrapping_sub(4) & 0xFFC) {
            device.rsp.cpu.sync_point = true;
        }
    } else {
        device.rsp.cpu.branch_state.state = device::cpu::State::NotTaken;
    }
}

fn link(device: &mut device::Device, reg: usize) {
    device.rsp.cpu.gpr[reg] = if device::rsp_cpu::in_delay_slot_taken(device) {
        (device.rsp.cpu.branch_state.pc + 4) & 0xFFF
    } else {
        (device.rsp.regs2[device::rsp_interface::SP_PC_REG] + 8) & 0xFFF
    }
}

pub fn j(device: &mut device::Device, opcode: u32) {
    if device::rsp_cpu::in_delay_slot_taken(device) {
        return;
    }
    device.rsp.cpu.branch_state.state = device::cpu::State::Take;
    device.rsp.cpu.branch_state.pc = (device.rsp.regs2[device::rsp_interface::SP_PC_REG] + 4)
        & 0xF0000000
        | ((opcode & 0x3FFFFFF) << 2)
}

pub fn jal(device: &mut device::Device, opcode: u32) {
    if device::rsp_cpu::in_delay_slot_taken(device) {
        device.rsp.cpu.gpr[31] = (device.rsp.cpu.branch_state.pc + 4) & 0xFFF
    } else {
        device.rsp.cpu.gpr[31] = (device.rsp.regs2[device::rsp_interface::SP_PC_REG] + 8) & 0xFFF
    }
    if !device::rsp_cpu::in_delay_slot_taken(device) {
        device.rsp.cpu.branch_state.state = device::cpu::State::Take;
        device.rsp.cpu.branch_state.pc = (device.rsp.regs2[device::rsp_interface::SP_PC_REG] + 4)
            & 0xF0000000
            | ((opcode & 0x3FFFFFF) << 2)
    } else if !device::rsp_cpu::in_delay_slot(device) {
        device.rsp.cpu.branch_state.state = device::cpu::State::NotTaken;
    }
}

pub fn beq(device: &mut device::Device, opcode: u32) {
    let taken = device.rsp.cpu.gpr[rs(opcode) as usize] == device.rsp.cpu.gpr[rt(opcode) as usize];
    branch(device, opcode, taken)
}

pub fn bne(device: &mut device::Device, opcode: u32) {
    let taken = device.rsp.cpu.gpr[rs(opcode) as usize] != device.rsp.cpu.gpr[rt(opcode) as usize];
    branch(device, opcode, taken)
}

pub fn blez(device: &mut device::Device, opcode: u32) {
    let taken = device.rsp.cpu.gpr[rs(opcode) as usize] as i32 <= 0;
    branch(device, opcode, taken)
}

pub fn bgtz(device: &mut device::Device, opcode: u32) {
    let taken = device.rsp.cpu.gpr[rs(opcode) as usize] as i32 > 0;
    branch(device, opcode, taken)
}

pub fn addi(device: &mut device::Device, opcode: u32) {
    device.rsp.cpu.gpr[rt(opcode) as usize] =
        device.rsp.cpu.gpr[rs(opcode) as usize].wrapping_add(imm(opcode) as i16 as i32 as u32)
}

pub fn addiu(device: &mut device::Device, opcode: u32) {
    device.rsp.cpu.gpr[rt(opcode) as usize] =
        device.rsp.cpu.gpr[rs(opcode) as usize].wrapping_add(imm(opcode) as i16 as i32 as u32)
}

pub fn slti(device: &mut device::Device, opcode: u32) {
    device.rsp.cpu.gpr[rt(opcode) as usize] =
        ((device.rsp.cpu.gpr[rs(opcode) as usize] as i32) < (imm(opcode) as i16 as i32)) as u32
}

pub fn sltiu(device: &mut device::Device, opcode: u32) {
    device.rsp.cpu.gpr[rt(opcode) as usize] =
        (device.rsp.cpu.gpr[rs(opcode) as usize] < (imm(opcode) as i16 as i32 as u32)) as u32
}

pub fn andi(device: &mut device::Device, opcode: u32) {
    device.rsp.cpu.gpr[rt(opcode) as usize] =
        device.rsp.cpu.gpr[rs(opcode) as usize] & (imm(opcode)) as u32
}

pub fn ori(device: &mut device::Device, opcode: u32) {
    device.rsp.cpu.gpr[rt(opcode) as usize] =
        device.rsp.cpu.gpr[rs(opcode) as usize] | (imm(opcode)) as u32
}

pub fn xori(device: &mut device::Device, opcode: u32) {
    device.rsp.cpu.gpr[rt(opcode) as usize] =
        device.rsp.cpu.gpr[rs(opcode) as usize] ^ (imm(opcode)) as u32
}

pub fn lui(device: &mut device::Device, opcode: u32) {
    device.rsp.cpu.gpr[rt(opcode) as usize] = (imm(opcode) as u32) << 16
}

pub fn lb(device: &mut device::Device, opcode: u32) {
    let address =
        device.rsp.cpu.gpr[rs(opcode) as usize].wrapping_add(imm(opcode) as i16 as i32 as u32);

    device.rsp.cpu.gpr[rt(opcode) as usize] =
        device.rsp.mem[address as usize & 0xFFF] as i8 as i32 as u32
}

pub fn lh(device: &mut device::Device, opcode: u32) {
    let address =
        device.rsp.cpu.gpr[rs(opcode) as usize].wrapping_add(imm(opcode) as i16 as i32 as u32);

    // Optimize for aligned access when possible
    let addr_masked = address as usize & 0xFFF;
    let value = if addr_masked <= 0xFFE {
        u16::from_be_bytes(
            device.rsp.mem[addr_masked..addr_masked + 2]
                .try_into()
                .unwrap(),
        )
    } else {
        let w0 = device.rsp.mem[addr_masked];
        let w1 = device.rsp.mem[(addr_masked + 1) & 0xFFF];
        ((w0 as u16) << 8) | w1 as u16
    };

    device.rsp.cpu.gpr[rt(opcode) as usize] = value as i16 as i32 as u32;
}

pub fn lw(device: &mut device::Device, opcode: u32) {
    let address =
        device.rsp.cpu.gpr[rs(opcode) as usize].wrapping_add(imm(opcode) as i16 as i32 as u32);

    // Optimize for aligned access when possible
    let addr_masked = address as usize & 0xFFF;
    let value = if addr_masked <= 0xFFC {
        u32::from_be_bytes(
            device.rsp.mem[addr_masked..addr_masked + 4]
                .try_into()
                .unwrap(),
        )
    } else {
        let mut value = 0;
        for i in 0..4 {
            value |= (device.rsp.mem[(addr_masked + i) & 0xFFF] as u32) << (8 * (3 - i));
        }
        value
    };

    device.rsp.cpu.gpr[rt(opcode) as usize] = value;
}

pub fn lbu(device: &mut device::Device, opcode: u32) {
    let address =
        device.rsp.cpu.gpr[rs(opcode) as usize].wrapping_add(imm(opcode) as i16 as i32 as u32);

    device.rsp.cpu.gpr[rt(opcode) as usize] = device.rsp.mem[address as usize & 0xFFF] as u32
}

pub fn lhu(device: &mut device::Device, opcode: u32) {
    let address =
        device.rsp.cpu.gpr[rs(opcode) as usize].wrapping_add(imm(opcode) as i16 as i32 as u32);

    // Optimize for aligned access when possible
    let addr_masked = address as usize & 0xFFF;
    let value = if addr_masked <= 0xFFE {
        u16::from_be_bytes(
            device.rsp.mem[addr_masked..addr_masked + 2]
                .try_into()
                .unwrap(),
        )
    } else {
        let w0 = device.rsp.mem[addr_masked];
        let w1 = device.rsp.mem[(addr_masked + 1) & 0xFFF];
        ((w0 as u16) << 8) | w1 as u16
    };

    device.rsp.cpu.gpr[rt(opcode) as usize] = value as u32;
}

pub fn lwu(device: &mut device::Device, opcode: u32) {
    let address =
        device.rsp.cpu.gpr[rs(opcode) as usize].wrapping_add(imm(opcode) as i16 as i32 as u32);

    // Optimize for aligned access when possible
    let addr_masked = address as usize & 0xFFF;
    let value = if addr_masked <= 0xFFC {
        u32::from_be_bytes(
            device.rsp.mem[addr_masked..addr_masked + 4]
                .try_into()
                .unwrap(),
        )
    } else {
        let mut value = 0;
        for i in 0..4 {
            value |= (device.rsp.mem[(addr_masked + i) & 0xFFF] as u32) << (8 * (3 - i));
        }
        value
    };

    device.rsp.cpu.gpr[rt(opcode) as usize] = value;
}

pub fn sb(device: &mut device::Device, opcode: u32) {
    let address =
        device.rsp.cpu.gpr[rs(opcode) as usize].wrapping_add(imm(opcode) as i16 as i32 as u32);

    device.rsp.mem[address as usize & 0xFFF] = (device.rsp.cpu.gpr[rt(opcode) as usize]) as u8;
}

pub fn sh(device: &mut device::Device, opcode: u32) {
    let address =
        device.rsp.cpu.gpr[rs(opcode) as usize].wrapping_add(imm(opcode) as i16 as i32 as u32);

    let addr_masked = address as usize & 0xFFF;
    let value = device.rsp.cpu.gpr[rt(opcode) as usize] as u16;
    // Optimize for aligned access when possible
    if addr_masked <= 0xFFE {
        device.rsp.mem[addr_masked..addr_masked + 2].copy_from_slice(&value.to_be_bytes());
    } else {
        device.rsp.mem[addr_masked] = (value >> 8) as u8;
        device.rsp.mem[(addr_masked + 1) & 0xFFF] = value as u8;
    }
}

pub fn sw(device: &mut device::Device, opcode: u32) {
    let address =
        device.rsp.cpu.gpr[rs(opcode) as usize].wrapping_add(imm(opcode) as i16 as i32 as u32);

    let addr_masked = address as usize & 0xFFF;
    let value = device.rsp.cpu.gpr[rt(opcode) as usize];
    // Optimize for aligned access when possible
    if addr_masked <= 0xFFC {
        device.rsp.mem[addr_masked..addr_masked + 4].copy_from_slice(&value.to_be_bytes());
    } else {
        for i in 0..4 {
            device.rsp.mem[(addr_masked + i) & 0xFFF] = (value >> ((3 - i) * 8)) as u8;
        }
    }
}

pub fn sll(device: &mut device::Device, opcode: u32) {
    device.rsp.cpu.gpr[rd(opcode) as usize] = device.rsp.cpu.gpr[rt(opcode) as usize] << sa(opcode)
}

pub fn srl(device: &mut device::Device, opcode: u32) {
    device.rsp.cpu.gpr[rd(opcode) as usize] = device.rsp.cpu.gpr[rt(opcode) as usize] >> sa(opcode)
}

pub fn sra(device: &mut device::Device, opcode: u32) {
    device.rsp.cpu.gpr[rd(opcode) as usize] =
        ((device.rsp.cpu.gpr[rt(opcode) as usize] as i32) >> sa(opcode)) as u32
}

pub fn sllv(device: &mut device::Device, opcode: u32) {
    device.rsp.cpu.gpr[rd(opcode) as usize] =
        device.rsp.cpu.gpr[rt(opcode) as usize] << (device.rsp.cpu.gpr[rs(opcode) as usize] & 31)
}

pub fn srlv(device: &mut device::Device, opcode: u32) {
    device.rsp.cpu.gpr[rd(opcode) as usize] =
        device.rsp.cpu.gpr[rt(opcode) as usize] >> (device.rsp.cpu.gpr[rs(opcode) as usize] & 31)
}

pub fn srav(device: &mut device::Device, opcode: u32) {
    device.rsp.cpu.gpr[rd(opcode) as usize] = ((device.rsp.cpu.gpr[rt(opcode) as usize] as i32)
        >> (device.rsp.cpu.gpr[rs(opcode) as usize] & 31))
        as u32
}

pub fn jr(device: &mut device::Device, opcode: u32) {
    if !device::rsp_cpu::in_delay_slot_taken(device) {
        device.rsp.cpu.branch_state.state = device::cpu::State::Take;
        device.rsp.cpu.branch_state.pc = device.rsp.cpu.gpr[rs(opcode) as usize]
    } else if !device::rsp_cpu::in_delay_slot(device) {
        device.rsp.cpu.branch_state.state = device::cpu::State::NotTaken;
    }
}

pub fn jalr(device: &mut device::Device, opcode: u32) {
    let in_delay_slot_taken = device::rsp_cpu::in_delay_slot_taken(device);

    if !in_delay_slot_taken {
        device.rsp.cpu.branch_state.state = device::cpu::State::Take;
        device.rsp.cpu.branch_state.pc = device.rsp.cpu.gpr[rs(opcode) as usize]
    } else if !device::rsp_cpu::in_delay_slot(device) {
        device.rsp.cpu.branch_state.state = device::cpu::State::NotTaken;
    }

    if in_delay_slot_taken {
        device.rsp.cpu.gpr[rd(opcode) as usize] = (device.rsp.cpu.branch_state.pc + 4) & 0xFFF
    } else {
        device.rsp.cpu.gpr[rd(opcode) as usize] =
            (device.rsp.regs2[device::rsp_interface::SP_PC_REG] + 8) & 0xFFF
    }
}

pub fn break_(device: &mut device::Device, _opcode: u32) {
    device.rsp.cpu.broken = true;
}

pub fn add(device: &mut device::Device, opcode: u32) {
    device.rsp.cpu.gpr[rd(opcode) as usize] = device.rsp.cpu.gpr[rs(opcode) as usize]
        .wrapping_add(device.rsp.cpu.gpr[rt(opcode) as usize])
}

pub fn addu(device: &mut device::Device, opcode: u32) {
    device.rsp.cpu.gpr[rd(opcode) as usize] = device.rsp.cpu.gpr[rs(opcode) as usize]
        .wrapping_add(device.rsp.cpu.gpr[rt(opcode) as usize])
}

pub fn sub(device: &mut device::Device, opcode: u32) {
    device.rsp.cpu.gpr[rd(opcode) as usize] = device.rsp.cpu.gpr[rs(opcode) as usize]
        .wrapping_sub(device.rsp.cpu.gpr[rt(opcode) as usize])
}

pub fn subu(device: &mut device::Device, opcode: u32) {
    device.rsp.cpu.gpr[rd(opcode) as usize] = device.rsp.cpu.gpr[rs(opcode) as usize]
        .wrapping_sub(device.rsp.cpu.gpr[rt(opcode) as usize])
}

pub fn and(device: &mut device::Device, opcode: u32) {
    device.rsp.cpu.gpr[rd(opcode) as usize] =
        device.rsp.cpu.gpr[rs(opcode) as usize] & device.rsp.cpu.gpr[rt(opcode) as usize]
}

pub fn or(device: &mut device::Device, opcode: u32) {
    device.rsp.cpu.gpr[rd(opcode) as usize] =
        device.rsp.cpu.gpr[rs(opcode) as usize] | device.rsp.cpu.gpr[rt(opcode) as usize]
}

pub fn xor(device: &mut device::Device, opcode: u32) {
    device.rsp.cpu.gpr[rd(opcode) as usize] =
        device.rsp.cpu.gpr[rs(opcode) as usize] ^ device.rsp.cpu.gpr[rt(opcode) as usize]
}

pub fn nor(device: &mut device::Device, opcode: u32) {
    device.rsp.cpu.gpr[rd(opcode) as usize] =
        !(device.rsp.cpu.gpr[rs(opcode) as usize] | device.rsp.cpu.gpr[rt(opcode) as usize])
}

pub fn slt(device: &mut device::Device, opcode: u32) {
    device.rsp.cpu.gpr[rd(opcode) as usize] = ((device.rsp.cpu.gpr[rs(opcode) as usize] as i32)
        < (device.rsp.cpu.gpr[rt(opcode) as usize] as i32))
        as u32
}

pub fn sltu(device: &mut device::Device, opcode: u32) {
    device.rsp.cpu.gpr[rd(opcode) as usize] =
        (device.rsp.cpu.gpr[rs(opcode) as usize] < device.rsp.cpu.gpr[rt(opcode) as usize]) as u32
}

pub fn bltz(device: &mut device::Device, opcode: u32) {
    let taken = (device.rsp.cpu.gpr[rs(opcode) as usize] as i32) < 0;
    branch(device, opcode, taken)
}

pub fn bgez(device: &mut device::Device, opcode: u32) {
    let taken = device.rsp.cpu.gpr[rs(opcode) as usize] as i32 >= 0;
    branch(device, opcode, taken)
}

pub fn bltzal(device: &mut device::Device, opcode: u32) {
    let taken = (device.rsp.cpu.gpr[rs(opcode) as usize] as i32) < 0;
    link(device, 31);
    branch(device, opcode, taken)
}

pub fn bgezal(device: &mut device::Device, opcode: u32) {
    let taken = (device.rsp.cpu.gpr[rs(opcode) as usize] as i32) >= 0;
    link(device, 31);
    branch(device, opcode, taken)
}

pub fn mfc0(device: &mut device::Device, opcode: u32) {
    #[cfg(not(cartello_native))]
    let was_sync_point = device.rsp.cpu.sync_point;
    if rd(opcode) < device::rsp_interface::SP_REGS_COUNT as u32 {
        device.rsp.cpu.gpr[rt(opcode) as usize] = device::rsp_interface::read_regs(
            device,
            (rd(opcode) << 2) as u64,
            device::memory::AccessSize::Word,
        )
    } else {
        device.rsp.cpu.gpr[rt(opcode) as usize] = device::rdp::read_regs_dpc(
            device,
            ((rd(opcode) - device::rsp_interface::SP_REGS_COUNT as u32) << 2) as u64,
            device::memory::AccessSize::Word,
        )
    }

    // This read ended the RSP execution. Re-execute the mfc0 when the
    // RSP resumes instead of acting on a stale value. Delay slots are left alone
    // as the branch state can't be rewound. Semaphore reads are not re-executed:
    // the read itself sets the semaphore, so the value isn't stale.
    #[cfg(not(cartello_native))]
    if !was_sync_point
        && device.rsp.cpu.sync_point
        && rd(opcode) != device::rsp_interface::SP_SEMAPHORE_REG as u32
        && device.rsp.cpu.branch_state.state == device::cpu::State::Step
    {
        device.rsp.regs2[device::rsp_interface::SP_PC_REG] =
            device.rsp.regs2[device::rsp_interface::SP_PC_REG].wrapping_sub(4) & 0xFFC;
    }
}

pub fn mtc0(device: &mut device::Device, opcode: u32) {
    if rd(opcode) < device::rsp_interface::SP_REGS_COUNT as u32 {
        device::rsp_interface::write_regs(
            device,
            (rd(opcode) << 2) as u64,
            device.rsp.cpu.gpr[rt(opcode) as usize],
            0xFFFFFFFF,
        )
    } else {
        device::rdp::write_regs_dpc(
            device,
            ((rd(opcode) - device::rsp_interface::SP_REGS_COUNT as u32) << 2) as u64,
            device.rsp.cpu.gpr[rt(opcode) as usize],
            0xFFFFFFFF,
        )
    }
}

pub fn mfc2(device: &mut device::Device, opcode: u32) {
    let hi = get_vpr8(device.rsp.cpu.vpr[rd(opcode) as usize], velement(opcode));
    let lo = get_vpr8(
        device.rsp.cpu.vpr[rd(opcode) as usize],
        velement(opcode) + 1,
    );
    device.rsp.cpu.gpr[rt(opcode) as usize] =
        (((hi as u16) << 8) | (lo as u16)) as i16 as i32 as u32
}

pub fn cfc2(device: &mut device::Device, opcode: u32) {
    let hi;
    let lo;
    let zero = unsafe { _mm_setzero_si128() };
    match rd(opcode) & 3 {
        0x00 => {
            hi = &device.rsp.cpu.vcoh;
            lo = &device.rsp.cpu.vcol;
        }
        0x01 => {
            hi = &device.rsp.cpu.vcch;
            lo = &device.rsp.cpu.vccl;
        }
        0x02 | 0x03 => {
            hi = &zero;
            lo = &device.rsp.cpu.vce;
        }
        _ => {
            panic!("unknown cfc2")
        }
    }

    unsafe {
        let reverse = _mm_set_epi8(0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15);
        device.rsp.cpu.gpr[rt(opcode) as usize] =
            (_mm_movemask_epi8(_mm_shuffle_epi8(_mm_packs_epi16(*hi, *lo), reverse))) as i16 as u32;
    }
}

pub fn mtc2(device: &mut device::Device, opcode: u32) {
    modify_vpr8(
        &mut device.rsp.cpu.vpr[rd(opcode) as usize],
        velement(opcode),
        (device.rsp.cpu.gpr[rt(opcode) as usize] >> 8) as u8,
    );
    if velement(opcode) != 15 {
        modify_vpr8(
            &mut device.rsp.cpu.vpr[rd(opcode) as usize],
            velement(opcode) + 1,
            device.rsp.cpu.gpr[rt(opcode) as usize] as u8,
        );
    }
}

pub fn ctc2(device: &mut device::Device, opcode: u32) {
    let hi;
    let lo;
    let mut zero = unsafe { _mm_setzero_si128() };
    match rd(opcode) & 3 {
        0x00 => {
            hi = &mut device.rsp.cpu.vcoh;
            lo = &mut device.rsp.cpu.vcol;
        }
        0x01 => {
            hi = &mut device.rsp.cpu.vcch;
            lo = &mut device.rsp.cpu.vccl;
        }
        0x02 | 0x03 => {
            hi = &mut zero;
            lo = &mut device.rsp.cpu.vce;
        }
        _ => {
            panic!("unknown ctc2")
        }
    }

    unsafe {
        let mask = _mm_set_epi16(
            0x0101,
            0x0202,
            0x0404,
            0x0808,
            0x1010,
            0x2020,
            0x4040,
            0x8080u16 as i16,
        );
        *lo = _mm_cmpeq_epi8(
            _mm_and_si128(
                _mm_set1_epi8(!device.rsp.cpu.gpr[rt(opcode) as usize] as i8),
                mask,
            ),
            _mm_setzero_si128(),
        );
        *hi = _mm_cmpeq_epi8(
            _mm_and_si128(
                _mm_set1_epi8(!(device.rsp.cpu.gpr[rt(opcode) as usize] >> 8) as i8),
                mask,
            ),
            _mm_setzero_si128(),
        );
    }
}

pub fn lbv(device: &mut device::Device, opcode: u32) {
    let address = device.rsp.cpu.gpr[rs(opcode) as usize]
        .wrapping_add(sign_extend_7bit_offset(voffset(opcode), 0));

    let element = velement(opcode);
    modify_vpr8(
        &mut device.rsp.cpu.vpr[rt(opcode) as usize],
        element,
        device.rsp.mem[(address & 0xFFF) as usize],
    );
}

pub fn lsv(device: &mut device::Device, opcode: u32) {
    let mut address = device.rsp.cpu.gpr[rs(opcode) as usize]
        .wrapping_add(sign_extend_7bit_offset(voffset(opcode), 1));

    let mut element = velement(opcode);

    if element.is_multiple_of(2) {
        modify_vpr16(
            &mut device.rsp.cpu.vpr[rt(opcode) as usize],
            element / 2,
            ((device.rsp.mem[(address & 0xFFF) as usize] as u16) << 8)
                | (device.rsp.mem[((address + 1) & 0xFFF) as usize] as u16),
        );
    } else {
        let end = std::cmp::min(element + 2, 16);
        while element < end {
            modify_vpr8(
                &mut device.rsp.cpu.vpr[rt(opcode) as usize],
                element,
                device.rsp.mem[(address & 0xFFF) as usize],
            );
            address += 1;
            element += 1;
        }
    }
}

pub fn llv(device: &mut device::Device, opcode: u32) {
    let mut address = device.rsp.cpu.gpr[rs(opcode) as usize]
        .wrapping_add(sign_extend_7bit_offset(voffset(opcode), 2));

    let mut element = velement(opcode);

    if element.is_multiple_of(4) {
        // Optimize for aligned access when possible
        let addr_masked = address as usize & 0xFFF;
        let value = if addr_masked <= 0xFFC {
            u32::from_be_bytes(
                device.rsp.mem[addr_masked..addr_masked + 4]
                    .try_into()
                    .unwrap(),
            )
        } else {
            let mut value = 0;
            for i in 0..4 {
                value |= (device.rsp.mem[(addr_masked + i) & 0xFFF] as u32) << (8 * (3 - i));
            }
            value
        };
        modify_vpr32(
            &mut device.rsp.cpu.vpr[rt(opcode) as usize],
            element / 4,
            value,
        );
    } else {
        let end = std::cmp::min(element + 4, 16);
        while element < end {
            modify_vpr8(
                &mut device.rsp.cpu.vpr[rt(opcode) as usize],
                element,
                device.rsp.mem[(address & 0xFFF) as usize],
            );
            address += 1;
            element += 1;
        }
    }
}

pub fn ldv(device: &mut device::Device, opcode: u32) {
    let mut address = device.rsp.cpu.gpr[rs(opcode) as usize]
        .wrapping_add(sign_extend_7bit_offset(voffset(opcode), 3));

    let mut element = velement(opcode);

    if element.is_multiple_of(8) {
        // Optimize for aligned access when possible
        let addr_masked = address as usize & 0xFFF;
        let value = if addr_masked <= 0xFF8 {
            u64::from_be_bytes(
                device.rsp.mem[addr_masked..addr_masked + 8]
                    .try_into()
                    .unwrap(),
            )
        } else {
            let mut value = 0;
            for i in 0..8 {
                value |= (device.rsp.mem[(addr_masked + i) & 0xFFF] as u64) << (8 * (7 - i));
            }
            value
        };
        modify_vpr64(
            &mut device.rsp.cpu.vpr[rt(opcode) as usize],
            element / 8,
            value,
        );
    } else {
        let end = std::cmp::min(element + 8, 16);
        while element < end {
            modify_vpr8(
                &mut device.rsp.cpu.vpr[rt(opcode) as usize],
                element,
                device.rsp.mem[(address & 0xFFF) as usize],
            );
            address += 1;
            element += 1;
        }
    }
}

pub fn lqv(device: &mut device::Device, opcode: u32) {
    let mut address = device.rsp.cpu.gpr[rs(opcode) as usize]
        .wrapping_add(sign_extend_7bit_offset(voffset(opcode), 4));

    let mut element = velement(opcode);

    if element == 0 && address.is_multiple_of(16) {
        // Optimize for aligned 16-byte access
        let addr_masked = address as usize & 0xFFF;
        let value = if addr_masked <= 0xFF0 {
            u128::from_be_bytes(
                device.rsp.mem[addr_masked..addr_masked + 16]
                    .try_into()
                    .unwrap(),
            )
        } else {
            let mut value = 0;
            for i in 0..16 {
                value |= (device.rsp.mem[(addr_masked + i) & 0xFFF] as u128) << (8 * (15 - i));
            }
            value
        };
        modify_vpr128(&mut device.rsp.cpu.vpr[rt(opcode) as usize], value);
    } else {
        let end = std::cmp::min(16 + element - ((address & 15) as u8), 16);
        while element < end {
            modify_vpr8(
                &mut device.rsp.cpu.vpr[rt(opcode) as usize],
                element,
                device.rsp.mem[(address & 0xFFF) as usize],
            );
            address += 1;
            element += 1;
        }
    }
}

pub fn lrv(device: &mut device::Device, opcode: u32) {
    let mut address = device.rsp.cpu.gpr[rs(opcode) as usize]
        .wrapping_add(sign_extend_7bit_offset(voffset(opcode), 4));

    let mut element = 16u8.wrapping_sub(((address & 15) as u8).wrapping_sub(velement(opcode)));
    address &= !15;
    if element == 0 {
        // Optimize for aligned 16-byte access
        let addr_masked = address as usize & 0xFFF;
        let value = if addr_masked <= 0xFF0 {
            u128::from_be_bytes(
                device.rsp.mem[addr_masked..addr_masked + 16]
                    .try_into()
                    .unwrap(),
            )
        } else {
            let mut value = 0;
            for i in 0..16 {
                value |= (device.rsp.mem[(addr_masked + i) & 0xFFF] as u128) << (8 * (15 - i));
            }
            value
        };
        modify_vpr128(&mut device.rsp.cpu.vpr[rt(opcode) as usize], value);
    } else {
        while element < 16 {
            modify_vpr8(
                &mut device.rsp.cpu.vpr[rt(opcode) as usize],
                element,
                device.rsp.mem[(address & 0xFFF) as usize],
            );
            address += 1;
            element += 1;
        }
    }
}

pub fn lpv(device: &mut device::Device, opcode: u32) {
    let mut address = device.rsp.cpu.gpr[rs(opcode) as usize]
        .wrapping_add(sign_extend_7bit_offset(voffset(opcode), 3));

    let index = ((address & 7) as u8).wrapping_sub(velement(opcode));
    address &= !7;
    let mut value = 0;
    for i in 0..8 {
        value |= (((device.rsp.mem
            [((address.wrapping_add(((index.wrapping_add(i)) & 15) as u32)) & 0xFFF) as usize]
            as u16)
            << 8) as u128)
            << (16 * (7 - i));
    }
    modify_vpr128(&mut device.rsp.cpu.vpr[rt(opcode) as usize], value);
}

pub fn luv(device: &mut device::Device, opcode: u32) {
    let mut address = device.rsp.cpu.gpr[rs(opcode) as usize]
        .wrapping_add(sign_extend_7bit_offset(voffset(opcode), 3));

    let index = ((address & 7) as u8).wrapping_sub(velement(opcode));
    address &= !7;
    let mut value = 0;
    for i in 0..8 {
        value |= (((device.rsp.mem
            [((address.wrapping_add(((index.wrapping_add(i)) & 15) as u32)) & 0xFFF) as usize]
            as u16)
            << 7) as u128)
            << (16 * (7 - i));
    }
    modify_vpr128(&mut device.rsp.cpu.vpr[rt(opcode) as usize], value);
}

pub fn lhv(device: &mut device::Device, opcode: u32) {
    let mut address = device.rsp.cpu.gpr[rs(opcode) as usize]
        .wrapping_add(sign_extend_7bit_offset(voffset(opcode), 4));

    let index = ((address & 7) as u8).wrapping_sub(velement(opcode));
    address &= !7;
    let mut value = 0;
    for i in 0..8 {
        value |= (((device.rsp.mem
            [((address.wrapping_add(((index.wrapping_add(i * 2)) & 15) as u32)) & 0xFFF) as usize]
            as u16)
            << 7) as u128)
            << (16 * (7 - i));
    }
    modify_vpr128(&mut device.rsp.cpu.vpr[rt(opcode) as usize], value);
}

pub fn lfv(device: &mut device::Device, opcode: u32) {
    let mut address = device.rsp.cpu.gpr[rs(opcode) as usize]
        .wrapping_add(sign_extend_7bit_offset(voffset(opcode), 4));

    let index = ((address & 7) as u8).wrapping_sub(velement(opcode));
    address &= !7;
    let start = velement(opcode);
    let end = std::cmp::min(start + 8, 16);
    let mut tmp: __m128i = unsafe { _mm_setzero_si128() };
    let mut offset: u8 = 0;
    while offset < 4 {
        modify_vpr16(
            &mut tmp,
            offset,
            (device.rsp.mem[((address.wrapping_add(((index.wrapping_add(offset * 4)) & 15) as u32))
                & 0xFFF) as usize] as u16)
                << 7,
        );
        modify_vpr16(
            &mut tmp,
            offset + 4,
            (device.rsp.mem[((address
                .wrapping_add(((index.wrapping_add(offset * 4).wrapping_add(8)) & 15) as u32))
                & 0xFFF) as usize] as u16)
                << 7,
        );
        offset += 1;
    }
    offset = start;
    while offset < end {
        let value = get_vpr8(tmp, offset);
        modify_vpr8(&mut device.rsp.cpu.vpr[rt(opcode) as usize], offset, value);
        offset += 1;
    }
}

pub fn lwv(_device: &mut device::Device, _opcode: u32) {}

pub fn ltv(device: &mut device::Device, opcode: u32) {
    let mut address = device.rsp.cpu.gpr[rs(opcode) as usize]
        .wrapping_add(sign_extend_7bit_offset(voffset(opcode), 4));

    let begin = address & !7;
    address = begin + (((velement(opcode)) as u32 + (address & 8)) & 15);
    let vtbase = rt(opcode) & !7;
    let mut vtoff = (velement(opcode)) as u32 >> 1;
    for i in 0..8 {
        modify_vpr8(
            &mut device.rsp.cpu.vpr[(vtbase + vtoff) as usize],
            i * 2,
            device.rsp.mem[(address & 0xFFF) as usize],
        );
        address += 1;
        if address == begin + 16 {
            address = begin
        }
        modify_vpr8(
            &mut device.rsp.cpu.vpr[(vtbase + vtoff) as usize],
            i * 2 + 1,
            device.rsp.mem[(address & 0xFFF) as usize],
        );
        address += 1;
        if address == begin + 16 {
            address = begin
        }
        vtoff = (vtoff + 1) & 7;
    }
}

pub fn sbv(device: &mut device::Device, opcode: u32) {
    let address = device.rsp.cpu.gpr[rs(opcode) as usize]
        .wrapping_add(sign_extend_7bit_offset(voffset(opcode), 0));

    device.rsp.mem[(address & 0xFFF) as usize] =
        get_vpr8(device.rsp.cpu.vpr[rt(opcode) as usize], velement(opcode))
}

pub fn ssv(device: &mut device::Device, opcode: u32) {
    let mut address = device.rsp.cpu.gpr[rs(opcode) as usize]
        .wrapping_add(sign_extend_7bit_offset(voffset(opcode), 1));

    let mut element = velement(opcode);
    let start = (address & 0xFFF) as usize;

    if element.is_multiple_of(2) && start <= 0xFFE {
        device.rsp.mem[start..start + 2].copy_from_slice(
            &get_vpr16(device.rsp.cpu.vpr[rt(opcode) as usize], element / 2).to_be_bytes(),
        );
    } else {
        let end = element + 2;
        while element < end {
            device.rsp.mem[(address & 0xFFF) as usize] =
                get_vpr8(device.rsp.cpu.vpr[rt(opcode) as usize], element);
            address += 1;
            element += 1;
        }
    }
}

pub fn slv(device: &mut device::Device, opcode: u32) {
    let mut address = device.rsp.cpu.gpr[rs(opcode) as usize]
        .wrapping_add(sign_extend_7bit_offset(voffset(opcode), 2));

    let mut element = velement(opcode);
    let start = (address & 0xFFF) as usize;

    if element.is_multiple_of(4) && start <= 0xFFC {
        device.rsp.mem[start..start + 4].copy_from_slice(
            &get_vpr32(device.rsp.cpu.vpr[rt(opcode) as usize], element / 4).to_be_bytes(),
        );
    } else {
        let end = element + 4;
        while element < end {
            device.rsp.mem[(address & 0xFFF) as usize] =
                get_vpr8(device.rsp.cpu.vpr[rt(opcode) as usize], element);
            address += 1;
            element += 1;
        }
    }
}

pub fn sdv(device: &mut device::Device, opcode: u32) {
    let mut address = device.rsp.cpu.gpr[rs(opcode) as usize]
        .wrapping_add(sign_extend_7bit_offset(voffset(opcode), 3));

    let mut element = velement(opcode);
    let start = (address & 0xFFF) as usize;

    if element.is_multiple_of(8) && start <= 0xFF8 {
        device.rsp.mem[start..start + 8].copy_from_slice(
            &get_vpr64(device.rsp.cpu.vpr[rt(opcode) as usize], element / 8).to_be_bytes(),
        );
    } else {
        let end = element + 8;
        while element < end {
            device.rsp.mem[(address & 0xFFF) as usize] =
                get_vpr8(device.rsp.cpu.vpr[rt(opcode) as usize], element);
            address += 1;
            element += 1;
        }
    }
}

pub fn sqv(device: &mut device::Device, opcode: u32) {
    let mut address = device.rsp.cpu.gpr[rs(opcode) as usize]
        .wrapping_add(sign_extend_7bit_offset(voffset(opcode), 4));

    let mut element = velement(opcode);

    if element == 0 && address.is_multiple_of(16) {
        let start = (address & 0xFFF) as usize;
        device.rsp.mem[start..start + 16]
            .copy_from_slice(&get_vpr128(device.rsp.cpu.vpr[rt(opcode) as usize]).to_be_bytes());
    } else {
        let end = element + (16 - (address & 15)) as u8;
        while element < end {
            device.rsp.mem[(address & 0xFFF) as usize] =
                get_vpr8(device.rsp.cpu.vpr[rt(opcode) as usize], element);
            address += 1;
            element += 1;
        }
    }
}

pub fn srv(device: &mut device::Device, opcode: u32) {
    let mut address = device.rsp.cpu.gpr[rs(opcode) as usize]
        .wrapping_add(sign_extend_7bit_offset(voffset(opcode), 4));

    let mut element = velement(opcode);
    let end = element + (address & 15) as u8;
    let base = (16 - (address & 15)) as u8;
    address &= !15;

    if element == 0 && base == 0 {
        let start = (address & 0xFFF) as usize;
        device.rsp.mem[start..start + 16]
            .copy_from_slice(&get_vpr128(device.rsp.cpu.vpr[rt(opcode) as usize]).to_be_bytes());
    } else {
        while element < end {
            device.rsp.mem[(address & 0xFFF) as usize] =
                get_vpr8(device.rsp.cpu.vpr[rt(opcode) as usize], element + base);
            address += 1;
            element += 1;
        }
    }
}

pub fn spv(device: &mut device::Device, opcode: u32) {
    let mut address = device.rsp.cpu.gpr[rs(opcode) as usize]
        .wrapping_add(sign_extend_7bit_offset(voffset(opcode), 3));

    let mut element = velement(opcode);
    let end = element + 8;
    while element < end {
        if (element & 15) < 8 {
            device.rsp.mem[(address & 0xFFF) as usize] =
                get_vpr8(device.rsp.cpu.vpr[rt(opcode) as usize], (element & 7) << 1);
        } else {
            device.rsp.mem[(address & 0xFFF) as usize] =
                (get_vpr16(device.rsp.cpu.vpr[rt(opcode) as usize], element) >> 7) as u8;
        }
        address += 1;
        element += 1;
    }
}

pub fn suv(device: &mut device::Device, opcode: u32) {
    let mut address = device.rsp.cpu.gpr[rs(opcode) as usize]
        .wrapping_add(sign_extend_7bit_offset(voffset(opcode), 3));

    let mut element = velement(opcode);
    let end = element + 8;
    while element < end {
        if (element & 15) < 8 {
            device.rsp.mem[(address & 0xFFF) as usize] =
                (get_vpr16(device.rsp.cpu.vpr[rt(opcode) as usize], element) >> 7) as u8;
        } else {
            device.rsp.mem[(address & 0xFFF) as usize] =
                get_vpr8(device.rsp.cpu.vpr[rt(opcode) as usize], (element & 7) << 1);
        }
        address += 1;
        element += 1;
    }
}

pub fn shv(device: &mut device::Device, opcode: u32) {
    let mut address = device.rsp.cpu.gpr[rs(opcode) as usize]
        .wrapping_add(sign_extend_7bit_offset(voffset(opcode), 4));

    let element = velement(opcode);
    let index = (address & 7) as u8;
    address &= !7;
    for offset in 0..8 {
        let byte_val = element + offset * 2;
        let value = (get_vpr8(device.rsp.cpu.vpr[rt(opcode) as usize], byte_val) << 1)
            | (get_vpr8(device.rsp.cpu.vpr[rt(opcode) as usize], byte_val + 1) >> 7);
        device.rsp.mem[((address + ((index + offset * 2) & 15) as u32) & 0xFFF) as usize] = value;
    }
}

pub fn sfv(device: &mut device::Device, opcode: u32) {
    let mut address = device.rsp.cpu.gpr[rs(opcode) as usize]
        .wrapping_add(sign_extend_7bit_offset(voffset(opcode), 4));
    let base = address & 7;
    address &= !7;
    let elements = match velement(opcode) {
        0 | 15 => [0, 1, 2, 3],
        1 => [6, 7, 4, 5],
        4 => [1, 2, 3, 0],
        5 => [7, 4, 5, 6],
        8 => [4, 5, 6, 7],
        11 => [3, 0, 1, 2],
        12 => [5, 6, 7, 4],
        _ => {
            device.rsp.mem[((address + (base & 15)) & 0xFFF) as usize] = 0;
            device.rsp.mem[((address + ((base + 4) & 15)) & 0xFFF) as usize] = 0;
            device.rsp.mem[((address + ((base + 8) & 15)) & 0xFFF) as usize] = 0;
            device.rsp.mem[((address + ((base + 12) & 15)) & 0xFFF) as usize] = 0;
            return;
        }
    };
    let mut offset = 0;
    for element in elements {
        device.rsp.mem[((address + ((base + offset) & 15)) & 0xFFF) as usize] =
            (get_vpr16(device.rsp.cpu.vpr[rt(opcode) as usize], element) >> 7) as u8;
        offset += 4;
    }
}

pub fn swv(device: &mut device::Device, opcode: u32) {
    let mut address = device.rsp.cpu.gpr[rs(opcode) as usize]
        .wrapping_add(sign_extend_7bit_offset(voffset(opcode), 4));

    let mut element = velement(opcode);
    let end = element + 16;
    let mut base = address & 7;
    address &= !7;
    while element < end {
        device.rsp.mem[((address + (base & 15)) & 0xFFF) as usize] =
            get_vpr8(device.rsp.cpu.vpr[rt(opcode) as usize], element);
        base += 1;
        element += 1;
    }
}

pub fn stv(device: &mut device::Device, opcode: u32) {
    let mut address = device.rsp.cpu.gpr[rs(opcode) as usize]
        .wrapping_add(sign_extend_7bit_offset(voffset(opcode), 4));
    let start = rt(opcode) & !7;
    let end = start + 8;
    let mut element = 16 - (velement(opcode) & !1);
    let mut base = (address & 7).wrapping_sub((velement(opcode) & !1) as u32);
    address &= !7;
    let mut offset = start;
    while offset < end {
        device.rsp.mem[((address + (base & 15)) & 0xFFF) as usize] =
            get_vpr8(device.rsp.cpu.vpr[offset as usize], element);
        base = base.wrapping_add(1);
        element += 1;
        device.rsp.mem[((address + (base & 15)) & 0xFFF) as usize] =
            get_vpr8(device.rsp.cpu.vpr[offset as usize], element);
        base = base.wrapping_add(1);
        element += 1;
        offset += 1;
    }
}

pub fn special_reserved(device: &mut device::Device, opcode: u32) {
    device.rsp.cpu.gpr[rd(opcode) as usize] =
        device.rsp.cpu.gpr[rs(opcode) as usize] >> (device.rsp.cpu.gpr[rs(opcode) as usize] & 31)
}

pub fn reserved(_device: &mut device::Device, _opcode: u32) {}
