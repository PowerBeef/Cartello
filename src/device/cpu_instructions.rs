use crate::device;

pub fn rd(opcode: u32) -> u32 {
    (opcode >> 11) & 0x1F
}

pub fn rs(opcode: u32) -> u32 {
    (opcode >> 21) & 0x1F
}

pub fn rt(opcode: u32) -> u32 {
    (opcode >> 16) & 0x1F
}

fn sa(opcode: u32) -> u32 {
    (opcode >> 6) & 0x1F
}

pub fn imm(opcode: u32) -> u16 {
    opcode as u16
}

pub fn se32(value: i32) -> u64 {
    value as i64 as u64
}

pub fn se16(value: i16) -> u64 {
    value as i64 as u64
}

fn se8(value: i8) -> u64 {
    value as i64 as u64
}

fn bshift<T: Into<u64>>(address: T) -> u64 {
    ((address.into() & 3) ^ 3) << 3
}

fn hshift<T: Into<u64>>(address: T) -> u64 {
    ((address.into() & 2) ^ 2) << 3
}

fn bits_below_mask<T: Into<u64>>(x: T) -> u64 {
    (1 << x.into()) - 1
}

fn bits_above_mask<T: Into<u64>>(x: T) -> u64 {
    !bits_below_mask(x)
}

// A branch to itself with an empty delay slot waits for the next event. One
// round adds two cycles and retires two instructions, nothing else. Advance
// by whole rounds that end before the event, then let the loop run normally.
// Both words must already be cached. The slot can differ from RAM, or fault
// on a new page. A linking branch that tests r31 replaces its own condition,
// so its next round can leave the loop.
#[cold]
fn skip_idle_rounds(device: &mut device::Device) {
    use device::memory::resident_instruction;
    let pc = device.cpu.pc;
    let slot = pc.wrapping_add(4);
    if device::cpu::in_delay_slot(device)
        || pc >> 12 != slot >> 12
        || device.cpu.next_event_count == u64::MAX
    {
        return;
    }
    let cached = |pc| {
        let address = resident_instruction(device, pc)?;
        let line = &device.memory.icache[device::cache::icache_line(pc)];
        Some(line.words[((address >> 2) & 7) as usize])
    };
    let tests_own_link = |word| word & 0xfff0_0000 == 0x07f0_0000;
    if cached(slot) != Some(0) || cached(pc).is_none_or(tests_own_link) {
        return;
    }
    let now = device.cpu.cop0.regs[device::cop0::COP0_COUNT_REG];
    let cycles = device.cpu.next_event_count.saturating_sub(now) & !1;
    device::cop0::add_cycles(device, cycles);
    device::cop0::retire_many(&mut device.cpu.cop0, cycles);
    device.cpu.fetch.issued = device.cpu.fetch.issued.wrapping_add(cycles);
}

#[inline]
fn check_idle_loop(device: &mut device::Device, target: u64) {
    if cfg!(not(cartello_native)) && target == device.cpu.pc {
        skip_idle_rounds(device);
    }
}

pub fn branch(device: &mut device::Device, opcode: u32, taken: bool, likely: bool) {
    use device::cpu::State;
    if taken {
        let target = device::cpu::next_pc(device).wrapping_add(se16(imm(opcode) as i16) << 2);
        check_idle_loop(device, target);
        device.cpu.branch_state.pc = target;
        device.cpu.branch_state.state = State::Take;
    } else {
        device.cpu.branch_state.state = if likely {
            State::Discard
        } else {
            State::NotTaken
        };
    }
}

pub fn j(device: &mut device::Device, opcode: u32) {
    let target =
        device::cpu::next_pc(device) & 0xFFFF_FFFF_F000_0000 | ((opcode & 0x3FFFFFF) << 2) as u64;
    check_idle_loop(device, target);
    device.cpu.branch_state.state = device::cpu::State::Take;
    device.cpu.branch_state.pc = target
}

pub fn jal(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[31] = device::cpu::next_pc(device).wrapping_add(4);
    j(device, opcode)
}

pub fn beq(device: &mut device::Device, opcode: u32) {
    let taken = device.cpu.gpr[rs(opcode) as usize] == device.cpu.gpr[rt(opcode) as usize];
    branch(device, opcode, taken, false)
}

pub fn bne(device: &mut device::Device, opcode: u32) {
    let taken = device.cpu.gpr[rs(opcode) as usize] != device.cpu.gpr[rt(opcode) as usize];
    branch(device, opcode, taken, false)
}

pub fn blez(device: &mut device::Device, opcode: u32) {
    let taken = device.cpu.gpr[rs(opcode) as usize] as i64 <= 0;
    branch(device, opcode, taken, false)
}

pub fn bgtz(device: &mut device::Device, opcode: u32) {
    let taken = device.cpu.gpr[rs(opcode) as usize] as i64 > 0;
    branch(device, opcode, taken, false)
}

pub fn addi(device: &mut device::Device, opcode: u32) {
    match (device.cpu.gpr[rs(opcode) as usize] as i32).checked_add(imm(opcode) as i16 as i32) {
        Some(result) => device.cpu.gpr[rt(opcode) as usize] = se32(result),
        None => device::exceptions::overflow_exception(device),
    }
}

pub fn addiu(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rt(opcode) as usize] =
        se32((device.cpu.gpr[rs(opcode) as usize] as i32).wrapping_add(imm(opcode) as i16 as i32))
}

pub fn slti(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rt(opcode) as usize] =
        ((device.cpu.gpr[rs(opcode) as usize] as i64) < (imm(opcode) as i16 as i64)) as u64
}

pub fn sltiu(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rt(opcode) as usize] =
        (device.cpu.gpr[rs(opcode) as usize] < se16(imm(opcode) as i16)) as u64
}

pub fn andi(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rt(opcode) as usize] = device.cpu.gpr[rs(opcode) as usize] & imm(opcode) as u64
}

pub fn ori(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rt(opcode) as usize] = device.cpu.gpr[rs(opcode) as usize] | imm(opcode) as u64
}

pub fn xori(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rt(opcode) as usize] = device.cpu.gpr[rs(opcode) as usize] ^ imm(opcode) as u64
}

pub fn lui(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rt(opcode) as usize] = se32(((imm(opcode) as u32) << 16) as i32)
}

pub fn beql(device: &mut device::Device, opcode: u32) {
    let taken = device.cpu.gpr[rs(opcode) as usize] == device.cpu.gpr[rt(opcode) as usize];
    branch(device, opcode, taken, true)
}

pub fn bnel(device: &mut device::Device, opcode: u32) {
    let taken = device.cpu.gpr[rs(opcode) as usize] != device.cpu.gpr[rt(opcode) as usize];
    branch(device, opcode, taken, true)
}

pub fn blezl(device: &mut device::Device, opcode: u32) {
    let taken = device.cpu.gpr[rs(opcode) as usize] as i64 <= 0;
    branch(device, opcode, taken, true)
}

pub fn bgtzl(device: &mut device::Device, opcode: u32) {
    let taken = device.cpu.gpr[rs(opcode) as usize] as i64 > 0;
    branch(device, opcode, taken, true)
}

pub fn daddi(device: &mut device::Device, opcode: u32) {
    match (device.cpu.gpr[rs(opcode) as usize] as i64).checked_add(imm(opcode) as i16 as i64) {
        Some(result) => device.cpu.gpr[rt(opcode) as usize] = result as u64,
        None => device::exceptions::overflow_exception(device),
    }
}

pub fn daddiu(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rt(opcode) as usize] =
        device.cpu.gpr[rs(opcode) as usize].wrapping_add(se16(imm(opcode) as i16))
}

pub fn ldl(device: &mut device::Device, opcode: u32) {
    let addr = device.cpu.gpr[rs(opcode) as usize].wrapping_add(se16(imm(opcode) as i16));
    let (mut phys_address, cached, err) =
        device::memory::translate_aligned::<1>(device, addr, device::memory::AccessType::Read);
    if err {
        return;
    }
    let n = phys_address & 7;
    let shift = 8 * n;

    let mask = bits_below_mask(8 * n);

    phys_address &= !7;

    let mut w = [0; 2];
    w[0] = device::memory::data_read(
        device,
        phys_address,
        device::memory::AccessSize::Dword,
        cached,
    );
    w[1] = device::memory::data_read(
        device,
        phys_address + 4,
        device::memory::AccessSize::Dword,
        cached,
    );
    device.cpu.gpr[rt(opcode) as usize] = (device.cpu.gpr[rt(opcode) as usize] & mask)
        | (((((w[0]) as u64) << 32) | (w[1]) as u64) << shift)
}

pub fn ldr(device: &mut device::Device, opcode: u32) {
    let addr = device.cpu.gpr[rs(opcode) as usize].wrapping_add(se16(imm(opcode) as i16));
    let (mut phys_address, cached, err) =
        device::memory::translate_aligned::<1>(device, addr, device::memory::AccessType::Read);
    if err {
        return;
    }
    let n = phys_address & 7;
    let shift = 8 * (7 - n);

    let mask = if n == 7 {
        0
    } else {
        bits_above_mask(8 * (n + 1))
    };

    phys_address &= !7;

    let mut w = [0; 2];
    w[0] = device::memory::data_read(
        device,
        phys_address,
        device::memory::AccessSize::Dword,
        cached,
    );
    w[1] = device::memory::data_read(
        device,
        phys_address + 4,
        device::memory::AccessSize::Dword,
        cached,
    );
    device.cpu.gpr[rt(opcode) as usize] = (device.cpu.gpr[rt(opcode) as usize] & mask)
        | (((((w[0]) as u64) << 32) | (w[1]) as u64) >> shift)
}

pub fn lb(device: &mut device::Device, opcode: u32) {
    let (phys_address, cached, err) = device::memory::translate_aligned::<1>(
        device,
        device.cpu.gpr[rs(opcode) as usize].wrapping_add(se16(imm(opcode) as i16)),
        device::memory::AccessType::Read,
    );
    if err {
        return;
    }

    let phys_address = device::memory::subword_address(device, phys_address, cached);
    let shift = bshift(phys_address);
    device.cpu.gpr[rt(opcode) as usize] = se8((device::memory::data_read(
        device,
        phys_address & !0x3,
        device::memory::AccessSize::Word,
        cached,
    ) >> shift) as u8 as i8)
}

pub fn lh(device: &mut device::Device, opcode: u32) {
    let (phys_address, cached, err) = device::memory::translate_aligned::<2>(
        device,
        device.cpu.gpr[rs(opcode) as usize].wrapping_add(se16(imm(opcode) as i16)),
        device::memory::AccessType::Read,
    );
    if err {
        return;
    }

    let phys_address = device::memory::subword_address(device, phys_address, cached);
    let shift = hshift(phys_address);
    device.cpu.gpr[rt(opcode) as usize] = se16(
        (device::memory::data_read(
            device,
            phys_address & !0x3,
            device::memory::AccessSize::Word,
            cached,
        ) >> shift) as u16 as i16,
    )
}

pub fn lwl(device: &mut device::Device, opcode: u32) {
    let addr = device.cpu.gpr[rs(opcode) as usize].wrapping_add(se16(imm(opcode) as i16));
    let (mut phys_address, cached, err) =
        device::memory::translate_aligned::<1>(device, addr, device::memory::AccessType::Read);
    if err {
        return;
    }
    let n = phys_address & 3;
    let shift = 8 * n;

    let mask = bits_below_mask(8 * n) as u32;

    phys_address &= !3;

    device.cpu.gpr[rt(opcode) as usize] = se32(
        ((device.cpu.gpr[rt(opcode) as usize] as u32) & mask
            | (device::memory::data_read(
                device,
                phys_address,
                device::memory::AccessSize::Word,
                cached,
            ) << shift)) as i32,
    )
}

pub fn lw(device: &mut device::Device, opcode: u32) {
    let (phys_address, cached, err) = device::memory::translate_aligned::<4>(
        device,
        device.cpu.gpr[rs(opcode) as usize].wrapping_add(se16(imm(opcode) as i16)),
        device::memory::AccessType::Read,
    );
    if err {
        return;
    }

    device.cpu.gpr[rt(opcode) as usize] = se32(device::memory::data_read(
        device,
        phys_address,
        device::memory::AccessSize::Word,
        cached,
    ) as i32)
}

pub fn lbu(device: &mut device::Device, opcode: u32) {
    let (phys_address, cached, err) = device::memory::translate_aligned::<1>(
        device,
        device.cpu.gpr[rs(opcode) as usize].wrapping_add(se16(imm(opcode) as i16)),
        device::memory::AccessType::Read,
    );
    if err {
        return;
    }

    let phys_address = device::memory::subword_address(device, phys_address, cached);
    let shift = bshift(phys_address);
    device.cpu.gpr[rt(opcode) as usize] = (device::memory::data_read(
        device,
        phys_address & !0x3,
        device::memory::AccessSize::Word,
        cached,
    ) >> shift) as u8 as u64
}

pub fn lhu(device: &mut device::Device, opcode: u32) {
    let (phys_address, cached, err) = device::memory::translate_aligned::<2>(
        device,
        device.cpu.gpr[rs(opcode) as usize].wrapping_add(se16(imm(opcode) as i16)),
        device::memory::AccessType::Read,
    );
    if err {
        return;
    }

    let phys_address = device::memory::subword_address(device, phys_address, cached);
    let shift = hshift(phys_address);
    device.cpu.gpr[rt(opcode) as usize] = (device::memory::data_read(
        device,
        phys_address & !0x3,
        device::memory::AccessSize::Word,
        cached,
    ) >> shift) as u16 as u64
}

pub fn lwr(device: &mut device::Device, opcode: u32) {
    let addr = device.cpu.gpr[rs(opcode) as usize].wrapping_add(se16(imm(opcode) as i16));
    let (mut phys_address, cached, err) =
        device::memory::translate_aligned::<1>(device, addr, device::memory::AccessType::Read);
    if err {
        return;
    }
    let n = phys_address & 3;
    let shift = 8 * (3 - n);

    let mask = if n == 3 {
        0
    } else {
        bits_above_mask(8 * (n + 1))
    };

    phys_address &= !3;

    let word = device::memory::data_read(
        device,
        phys_address,
        device::memory::AccessSize::Word,
        cached,
    );
    let dest = &mut device.cpu.gpr[rt(opcode) as usize];
    // Only a full replacement writes bit 31 and sign-extends the word.
    *dest = if n == 3 {
        se32(word as i32)
    } else {
        (*dest & mask) | u64::from(word >> shift)
    };
}

pub fn lwu(device: &mut device::Device, opcode: u32) {
    let (phys_address, cached, err) = device::memory::translate_aligned::<4>(
        device,
        device.cpu.gpr[rs(opcode) as usize].wrapping_add(se16(imm(opcode) as i16)),
        device::memory::AccessType::Read,
    );
    if err {
        return;
    }

    device.cpu.gpr[rt(opcode) as usize] = device::memory::data_read(
        device,
        phys_address,
        device::memory::AccessSize::Word,
        cached,
    ) as u64
}

pub fn sb(device: &mut device::Device, opcode: u32) {
    let (phys_address, cached, err) = device::memory::translate_aligned::<1>(
        device,
        device.cpu.gpr[rs(opcode) as usize].wrapping_add(se16(imm(opcode) as i16)),
        device::memory::AccessType::Write,
    );
    if err {
        return;
    }

    let shift = bshift(phys_address);

    device::memory::data_write(
        device,
        phys_address & !0x3,
        (device.cpu.gpr[rt(opcode) as usize] as u32) << shift,
        0xFF << shift,
        cached,
    )
}

pub fn sh(device: &mut device::Device, opcode: u32) {
    let (phys_address, cached, err) = device::memory::translate_aligned::<2>(
        device,
        device.cpu.gpr[rs(opcode) as usize].wrapping_add(se16(imm(opcode) as i16)),
        device::memory::AccessType::Write,
    );
    if err {
        return;
    }

    let shift = hshift(phys_address);

    device::memory::data_write(
        device,
        phys_address & !0x3,
        (device.cpu.gpr[rt(opcode) as usize] as u32) << shift,
        0xFFFF << shift,
        cached,
    )
}

pub fn swl(device: &mut device::Device, opcode: u32) {
    let addr = device.cpu.gpr[rs(opcode) as usize].wrapping_add(se16(imm(opcode) as i16));
    let (mut phys_address, cached, err) =
        device::memory::translate_aligned::<1>(device, addr, device::memory::AccessType::Write);
    if err {
        return;
    }
    let n = phys_address & 3;
    let shift = 8 * n;

    let mask = if n == 0 {
        u32::MAX
    } else {
        bits_below_mask(8 * (4 - n)) as u32
    };

    phys_address &= !3;

    device::memory::data_write(
        device,
        phys_address,
        (device.cpu.gpr[rt(opcode) as usize] >> shift) as u32,
        mask,
        cached,
    )
}

pub fn sw(device: &mut device::Device, opcode: u32) {
    let (phys_address, cached, err) = device::memory::translate_aligned::<4>(
        device,
        device.cpu.gpr[rs(opcode) as usize].wrapping_add(se16(imm(opcode) as i16)),
        device::memory::AccessType::Write,
    );
    if err {
        return;
    }

    device::memory::data_write(
        device,
        phys_address,
        device.cpu.gpr[rt(opcode) as usize] as u32,
        0xFFFFFFFF,
        cached,
    )
}

pub fn sdl(device: &mut device::Device, opcode: u32) {
    let addr = device.cpu.gpr[rs(opcode) as usize].wrapping_add(se16(imm(opcode) as i16));
    let (mut phys_address, cached, err) =
        device::memory::translate_aligned::<1>(device, addr, device::memory::AccessType::Write);
    if err {
        return;
    }
    let n = phys_address & 7;
    let shift = 8 * n;

    let mask = if n == 0 {
        u64::MAX
    } else {
        bits_below_mask(8 * (8 - n))
    };

    phys_address &= !7;

    let value = device.cpu.gpr[rt(opcode) as usize] >> shift;
    device::memory::write_doubleword_masked(device, phys_address, value, mask, cached)
}

pub fn sdr(device: &mut device::Device, opcode: u32) {
    let addr = device.cpu.gpr[rs(opcode) as usize].wrapping_add(se16(imm(opcode) as i16));
    let (mut phys_address, cached, err) =
        device::memory::translate_aligned::<1>(device, addr, device::memory::AccessType::Write);
    if err {
        return;
    }
    let n = phys_address & 7;
    let shift = 8 * (7 - n);

    let mask = bits_above_mask(8 * (7 - n));

    phys_address &= !7;

    let value = device.cpu.gpr[rt(opcode) as usize] << shift;
    device::memory::write_doubleword_masked(device, phys_address, value, mask, cached)
}

pub fn swr(device: &mut device::Device, opcode: u32) {
    let addr = device.cpu.gpr[rs(opcode) as usize].wrapping_add(se16(imm(opcode) as i16));
    let (mut phys_address, cached, err) =
        device::memory::translate_aligned::<1>(device, addr, device::memory::AccessType::Write);
    if err {
        return;
    }
    let n = phys_address & 3;
    let shift = 8 * (3 - n);

    let mask = bits_above_mask(8 * (3 - n)) as u32;

    phys_address &= !3;

    device::memory::data_write(
        device,
        phys_address,
        (device.cpu.gpr[rt(opcode) as usize] << shift) as u32,
        mask,
        cached,
    )
}

pub fn cache(device: &mut device::Device, opcode: u32) {
    let virt_address = device.cpu.gpr[rs(opcode) as usize].wrapping_add(se16(imm(opcode) as i16));
    let (phys_address, _, err) = device::memory::translate_aligned::<4>(
        device,
        virt_address,
        device::memory::AccessType::Read,
    );
    if err {
        return;
    }

    let phys_address = phys_address & device::memory::BUS_MASK;
    #[cfg(cartello_native)]
    if rt(opcode) & 1 != 0 {
        crate::native::bus::drain(device);
    }
    // Base CACHE cost beyond the issue clock. Dirty writeback and line
    // fills retain their own memory transfer costs.
    let extra = match rt(opcode) {
        0x01 | 0x11 | 0x15 | 0x19 => 4,
        0x00 | 0x05 | 0x09 | 0x10 | 0x18 => 5,
        0x04 | 0x08 | 0x0d => 6,
        _ => 0,
    };
    device::cop0::add_cycles(device, extra);
    let ptag = (phys_address & !0xFFF) as u32;
    let dcache_line = device::cache::dcache_line(virt_address);
    let icache_line = device::cache::icache_line(virt_address);
    match rt(opcode) {
        0x00 => {
            //icache index invalidate (the ptag is replaced with the one of the address)
            device::cache::invalidate(device, icache_line);
            device.memory.icache[icache_line].tag = ptag
        }
        0x04 => {
            //icache load tag
            let valid = device.memory.icache[icache_line].valid as u64;
            device.cpu.cop0.regs[device::cop0::COP0_TAGLO_REG] =
                (valid << 7) | ((device.memory.icache[icache_line].tag >> 4) as u64 & 0xFFFFF00)
        }
        0x08 => {
            //icache store tag
            device.memory.icache[icache_line].valid =
                (device.cpu.cop0.regs[device::cop0::COP0_TAGLO_REG] & 0x80) >> 7 != 0;
            device.memory.icache[icache_line].tag =
                ((device.cpu.cop0.regs[device::cop0::COP0_TAGLO_REG] & 0xFFFFF00) << 4) as u32
        }
        0x10 => {
            //icache hit invalidate
            if device::cache::icache_hit(device, icache_line, phys_address) {
                device::cache::invalidate(device, icache_line)
            }
        }
        0x14 => {
            //icache fill
            device::cache::icache_fill(device, icache_line, phys_address, None)
        }
        0x18 => {
            //icache hit write back
            if device::cache::icache_hit(device, icache_line, phys_address) {
                device::cache::icache_writeback(device, icache_line)
            }
        }
        // The dcache invalidate operations only clear the valid flag, the dirty flag is kept
        0x01 => {
            //dcache index write back invalidate (a valid line also takes the ptag of the address)
            if device.memory.dcache[dcache_line].valid {
                if device.memory.dcache[dcache_line].dirty {
                    device::cache::dcache_writeback(device, dcache_line)
                }
                device.memory.dcache[dcache_line].valid = false;
                device.memory.dcache[dcache_line].tag = ptag
            }
        }
        0x05 => {
            //dcache index load tag (a valid line always reports the dirty state)
            let state = if device.memory.dcache[dcache_line].valid {
                0xC0
            } else {
                0
            };
            device.cpu.cop0.regs[device::cop0::COP0_TAGLO_REG] =
                state | ((device.memory.dcache[dcache_line].tag >> 4) as u64 & 0xFFFFF00)
        }
        0x09 => {
            //dcache index store tag (the dirty flag can't be changed)
            device.memory.dcache[dcache_line].valid =
                (device.cpu.cop0.regs[device::cop0::COP0_TAGLO_REG] & 0x80) >> 7 != 0;
            device.memory.dcache[dcache_line].tag =
                ((device.cpu.cop0.regs[device::cop0::COP0_TAGLO_REG] & 0xFFFFF00) << 4) as u32
        }
        0x0D => {
            //dcache create dirty exclusive (doesn't set the dirty flag)
            if !device::cache::dcache_hit(device, dcache_line, phys_address) {
                if device.memory.dcache[dcache_line].valid
                    && device.memory.dcache[dcache_line].dirty
                {
                    device::cache::dcache_writeback(device, dcache_line)
                }
                device.memory.dcache[dcache_line].dirty = false;
                device.memory.dcache[dcache_line].tag = ptag;
                device.memory.dcache[dcache_line].valid = true
            }
        }
        0x11 => {
            //dcache hit invalidate
            if device::cache::dcache_hit(device, dcache_line, phys_address) {
                device.memory.dcache[dcache_line].valid = false
            }
        }
        0x15 => {
            //dcache hit write back invalidate
            if device::cache::dcache_hit(device, dcache_line, phys_address) {
                if device.memory.dcache[dcache_line].dirty {
                    device::cache::dcache_writeback(device, dcache_line)
                }
                device.memory.dcache[dcache_line].valid = false
            }
        }
        0x19 => {
            //dcache hit write back
            if device::cache::dcache_hit(device, dcache_line, phys_address)
                && device.memory.dcache[dcache_line].dirty
            {
                device::cache::dcache_writeback(device, dcache_line);
                device.memory.dcache[dcache_line].dirty = false
            }
        }
        _ => {
            panic!("unknown cache code {:x}", rt(opcode))
        }
    }
}

pub fn ll(device: &mut device::Device, opcode: u32) {
    let (phys_address, cached, err) = device::memory::translate_aligned::<4>(
        device,
        device.cpu.gpr[rs(opcode) as usize].wrapping_add(se16(imm(opcode) as i16)),
        device::memory::AccessType::Read,
    );
    if err {
        return;
    }

    device.cpu.gpr[rt(opcode) as usize] = se32(device::memory::data_read(
        device,
        phys_address,
        device::memory::AccessSize::Word,
        cached,
    ) as i32);
    device.cpu.llbit = true;
    device.cpu.cop0.regs[device::cop0::COP0_LLADDR_REG] = phys_address >> 4
}

pub fn lld(device: &mut device::Device, opcode: u32) {
    let (phys_address, cached, err) = device::memory::translate_aligned::<8>(
        device,
        device.cpu.gpr[rs(opcode) as usize].wrapping_add(se16(imm(opcode) as i16)),
        device::memory::AccessType::Read,
    );
    if err {
        return;
    }

    let mut w = [0; 2];
    w[0] = device::memory::data_read(
        device,
        phys_address,
        device::memory::AccessSize::Dword,
        cached,
    );
    w[1] = device::memory::data_read(
        device,
        phys_address + 4,
        device::memory::AccessSize::Dword,
        cached,
    );
    device.cpu.gpr[rt(opcode) as usize] = ((w[0] as u64) << 32) | (w[1]) as u64;

    device.cpu.llbit = true;
    device.cpu.cop0.regs[device::cop0::COP0_LLADDR_REG] = phys_address >> 4
}

pub fn ld(device: &mut device::Device, opcode: u32) {
    let (phys_address, cached, err) = device::memory::translate_aligned::<8>(
        device,
        device.cpu.gpr[rs(opcode) as usize].wrapping_add(se16(imm(opcode) as i16)),
        device::memory::AccessType::Read,
    );
    if err {
        return;
    }

    let mut w = [0; 2];
    w[0] = device::memory::data_read(
        device,
        phys_address,
        device::memory::AccessSize::Dword,
        cached,
    );
    w[1] = device::memory::data_read(
        device,
        phys_address + 4,
        device::memory::AccessSize::Dword,
        cached,
    );
    device.cpu.gpr[rt(opcode) as usize] = ((w[0] as u64) << 32) | (w[1]) as u64
}

pub fn sc(device: &mut device::Device, opcode: u32) {
    if device.cpu.llbit {
        let (phys_address, cached, err) = device::memory::translate_aligned::<4>(
            device,
            device.cpu.gpr[rs(opcode) as usize].wrapping_add(se16(imm(opcode) as i16)),
            device::memory::AccessType::Write,
        );
        if err {
            return;
        }

        device::memory::data_write(
            device,
            phys_address,
            device.cpu.gpr[rt(opcode) as usize] as u32,
            0xFFFFFFFF,
            cached,
        );
        device.cpu.gpr[rt(opcode) as usize] = 1
    } else {
        device.cpu.gpr[rt(opcode) as usize] = 0
    }
}

pub fn scd(device: &mut device::Device, opcode: u32) {
    if device.cpu.llbit {
        let (phys_address, cached, err) = device::memory::translate_aligned::<8>(
            device,
            device.cpu.gpr[rs(opcode) as usize].wrapping_add(se16(imm(opcode) as i16)),
            device::memory::AccessType::Write,
        );
        if err {
            return;
        }

        device::memory::write_doubleword(
            device,
            phys_address,
            device.cpu.gpr[rt(opcode) as usize],
            cached,
        );
        device.cpu.gpr[rt(opcode) as usize] = 1
    } else {
        device.cpu.gpr[rt(opcode) as usize] = 0
    }
}

pub fn sd(device: &mut device::Device, opcode: u32) {
    let (phys_address, cached, err) = device::memory::translate_aligned::<8>(
        device,
        device.cpu.gpr[rs(opcode) as usize].wrapping_add(se16(imm(opcode) as i16)),
        device::memory::AccessType::Write,
    );
    if err {
        return;
    }

    if cached.is_none()
        && phys_address < device::memory::MM_RDRAM_REGS as u64
        && device.mi.regs[device::mi::MI_INIT_MODE_REG] & device::mi::MI_INIT_MODE != 0
    {
        device::memory::drain_writes(device);
        device::cop0::add_cycles(device, 2 * device::memory::write_cycles(phys_address));
        device::rdram::repeat(
            device,
            phys_address as usize,
            device.cpu.gpr[rt(opcode) as usize],
        );
        return;
    }

    device::memory::write_doubleword(
        device,
        phys_address,
        device.cpu.gpr[rt(opcode) as usize],
        cached,
    )
}

pub fn sll(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rd(opcode) as usize] =
        se32(((device.cpu.gpr[rt(opcode) as usize] as u32) << sa(opcode)) as i32)
}

pub fn srl(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rd(opcode) as usize] =
        se32(((device.cpu.gpr[rt(opcode) as usize] as u32) >> sa(opcode)) as i32)
}

pub fn sra(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rd(opcode) as usize] =
        se32(((device.cpu.gpr[rt(opcode) as usize] as i64) >> sa(opcode)) as i32)
}

pub fn sllv(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rd(opcode) as usize] = se32(
        ((device.cpu.gpr[rt(opcode) as usize] as u32)
            << (device.cpu.gpr[rs(opcode) as usize] as u32 & 31)) as i32,
    )
}

pub fn srlv(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rd(opcode) as usize] = se32(
        ((device.cpu.gpr[rt(opcode) as usize] as u32)
            >> (device.cpu.gpr[rs(opcode) as usize] as u32 & 31)) as i32,
    )
}

pub fn srav(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rd(opcode) as usize] = se32(
        ((device.cpu.gpr[rt(opcode) as usize] as i64) >> (device.cpu.gpr[rs(opcode) as usize] & 31))
            as i32,
    )
}

pub fn jr(device: &mut device::Device, opcode: u32) {
    let target = device.cpu.gpr[rs(opcode) as usize];
    device.cpu.branch_state.state = if target & 3 == 0 {
        device::cpu::State::Take
    } else {
        device::cpu::State::TakeAddressError
    };
    device.cpu.branch_state.pc = target;
}

pub fn jalr(device: &mut device::Device, opcode: u32) {
    let link = device::cpu::next_pc(device).wrapping_add(4);
    jr(device, opcode);
    device.cpu.gpr[rd(opcode) as usize] = link;
}

pub fn sync(device: &mut device::Device, _opcode: u32) {
    device::memory::drain_writes(device)
}

pub fn mfhi(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rd(opcode) as usize] = device.cpu.hi
}

pub fn mthi(device: &mut device::Device, opcode: u32) {
    device.cpu.hi = device.cpu.gpr[rs(opcode) as usize]
}

pub fn mflo(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rd(opcode) as usize] = device.cpu.lo
}

pub fn mtlo(device: &mut device::Device, opcode: u32) {
    device.cpu.lo = device.cpu.gpr[rs(opcode) as usize]
}

pub fn dsllv(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rd(opcode) as usize] =
        device.cpu.gpr[rt(opcode) as usize] << (device.cpu.gpr[rs(opcode) as usize] & 63)
}

pub fn dsrlv(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rd(opcode) as usize] =
        device.cpu.gpr[rt(opcode) as usize] >> (device.cpu.gpr[rs(opcode) as usize] & 63)
}

pub fn dsrav(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rd(opcode) as usize] = ((device.cpu.gpr[rt(opcode) as usize] as i64)
        >> (device.cpu.gpr[rs(opcode) as usize] & 63))
        as u64
}

pub fn mult(device: &mut device::Device, opcode: u32) {
    // VR4300 quirk: rs is used as a full 64-bit value and rt as a sign-extended
    // 35-bit value; the low 64 bits of the product are split into HI/LO.
    let result = (device.cpu.gpr[rs(opcode) as usize] as i64)
        .wrapping_mul(((device.cpu.gpr[rt(opcode) as usize] as i64) << 29) >> 29);

    device.cpu.lo = se32((result) as i32);
    device.cpu.hi = se32((result >> 32) as i32);

    device::cop0::add_cycles(device, 4);
}

pub fn multu(device: &mut device::Device, opcode: u32) {
    let result = (device.cpu.gpr[rs(opcode) as usize] as u32 as u64)
        .wrapping_mul(device.cpu.gpr[rt(opcode) as usize] as u32 as u64);

    device.cpu.lo = se32((result) as u32 as i32);
    device.cpu.hi = se32((result >> 32) as u32 as i32);

    device::cop0::add_cycles(device, 4);
}

pub fn div(device: &mut device::Device, opcode: u32) {
    if (device.cpu.gpr[rt(opcode) as usize]) as i32 != 0 {
        device.cpu.lo = se32(
            (device.cpu.gpr[rs(opcode) as usize] as i32)
                .wrapping_div(device.cpu.gpr[rt(opcode) as usize] as i32),
        );
        device.cpu.hi = se32(
            (device.cpu.gpr[rs(opcode) as usize] as i32)
                .wrapping_rem(device.cpu.gpr[rt(opcode) as usize] as i32),
        );
    } else {
        if (device.cpu.gpr[rs(opcode) as usize] as i32) < 0 {
            device.cpu.lo = 1
        } else {
            device.cpu.lo = u64::MAX
        }
        device.cpu.hi = se32(device.cpu.gpr[rs(opcode) as usize] as i32)
    }

    device::cop0::add_cycles(device, 36)
}

pub fn divu(device: &mut device::Device, opcode: u32) {
    if (device.cpu.gpr[rt(opcode) as usize]) as u32 != 0 {
        device.cpu.lo = se32(
            ((device.cpu.gpr[rs(opcode) as usize] as u32)
                / (device.cpu.gpr[rt(opcode) as usize] as u32)) as i32,
        );
        device.cpu.hi = se32(
            ((device.cpu.gpr[rs(opcode) as usize] as u32)
                % (device.cpu.gpr[rt(opcode) as usize] as u32)) as i32,
        );
    } else {
        device.cpu.lo = u64::MAX;
        device.cpu.hi = se32(device.cpu.gpr[rs(opcode) as usize] as u32 as i32)
    }

    device::cop0::add_cycles(device, 36)
}

pub fn dmult(device: &mut device::Device, opcode: u32) {
    let result = ((device.cpu.gpr[rs(opcode) as usize] as i64 as i128)
        * (device.cpu.gpr[rt(opcode) as usize] as i64 as i128)) as u128;
    device.cpu.lo = result as u64;
    device.cpu.hi = (result >> 64) as u64;
    device::cop0::add_cycles(device, 7)
}

pub fn dmultu(device: &mut device::Device, opcode: u32) {
    let result = (device.cpu.gpr[rs(opcode) as usize] as u128)
        * (device.cpu.gpr[rt(opcode) as usize] as u128);
    device.cpu.lo = result as u64;
    device.cpu.hi = (result >> 64) as u64;
    device::cop0::add_cycles(device, 7)
}

pub fn ddiv(device: &mut device::Device, opcode: u32) {
    let lhs = device.cpu.gpr[rs(opcode) as usize] as i64;
    let rhs = device.cpu.gpr[rt(opcode) as usize] as i64;
    // Native arm64 SDIV and MSUB cover the full signed guest range.
    // MIN / -1 wraps to MIN with a zero remainder. A zero divisor has
    // distinct VR4300 results and never reaches the host division.
    (device.cpu.lo, device.cpu.hi) = if rhs == 0 {
        (if lhs < 0 { 1 } else { u64::MAX }, lhs as u64)
    } else {
        (lhs.wrapping_div(rhs) as u64, lhs.wrapping_rem(rhs) as u64)
    };
    device::cop0::add_cycles(device, 68);
}

#[test]
fn ddiv_preserves_signed_edges_remainder_and_latency() {
    use device::cop0::COP0_COUNT_REG;
    let mut d = device::Device::new(false);
    let cases = [
        i64::MIN,
        i64::MIN + 1,
        -0x1_0000_0001,
        -3,
        -1,
        0,
        1,
        3,
        0x1_0000_0001,
        i64::MAX,
    ];
    for a in cases {
        for b in cases {
            d.cpu.gpr[1] = a as u64;
            d.cpu.gpr[2] = b as u64;
            let count = d.cpu.cop0.regs[COP0_COUNT_REG];
            ddiv(&mut d, (1 << 21) | (2 << 16));
            let expected = if b == 0 {
                (if a < 0 { 1 } else { u64::MAX }, a as u64)
            } else {
                let (a, b) = (i128::from(a), i128::from(b));
                ((a / b) as u64, (a % b) as u64)
            };
            assert_eq!((d.cpu.lo, d.cpu.hi), expected);
            assert_eq!(d.cpu.cop0.regs[COP0_COUNT_REG] - count, 68);
        }
    }
}

pub fn ddivu(device: &mut device::Device, opcode: u32) {
    if device.cpu.gpr[rt(opcode) as usize] != 0 {
        device.cpu.lo = device.cpu.gpr[rs(opcode) as usize] / device.cpu.gpr[rt(opcode) as usize];
        device.cpu.hi = device.cpu.gpr[rs(opcode) as usize] % device.cpu.gpr[rt(opcode) as usize]
    } else {
        device.cpu.lo = u64::MAX;
        device.cpu.hi = device.cpu.gpr[rs(opcode) as usize]
    }
    device::cop0::add_cycles(device, 68);
}

pub fn add(device: &mut device::Device, opcode: u32) {
    match (device.cpu.gpr[rs(opcode) as usize] as i32)
        .checked_add(device.cpu.gpr[rt(opcode) as usize] as i32)
    {
        Some(result) => device.cpu.gpr[rd(opcode) as usize] = se32(result),
        None => device::exceptions::overflow_exception(device),
    }
}

pub fn addu(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rd(opcode) as usize] = se32(
        (device.cpu.gpr[rs(opcode) as usize] as u32)
            .wrapping_add(device.cpu.gpr[rt(opcode) as usize] as u32) as i32,
    )
}

pub fn sub(device: &mut device::Device, opcode: u32) {
    match (device.cpu.gpr[rs(opcode) as usize] as i32)
        .checked_sub(device.cpu.gpr[rt(opcode) as usize] as i32)
    {
        Some(result) => device.cpu.gpr[rd(opcode) as usize] = se32(result),
        None => device::exceptions::overflow_exception(device),
    }
}

pub fn subu(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rd(opcode) as usize] = se32(
        (device.cpu.gpr[rs(opcode) as usize] as u32)
            .wrapping_sub(device.cpu.gpr[rt(opcode) as usize] as u32) as i32,
    )
}

pub fn and(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rd(opcode) as usize] =
        device.cpu.gpr[rs(opcode) as usize] & device.cpu.gpr[rt(opcode) as usize]
}

pub fn or(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rd(opcode) as usize] =
        device.cpu.gpr[rs(opcode) as usize] | device.cpu.gpr[rt(opcode) as usize]
}

pub fn xor(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rd(opcode) as usize] =
        device.cpu.gpr[rs(opcode) as usize] ^ device.cpu.gpr[rt(opcode) as usize]
}

pub fn nor(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rd(opcode) as usize] =
        !(device.cpu.gpr[rs(opcode) as usize] | device.cpu.gpr[rt(opcode) as usize])
}

pub fn slt(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rd(opcode) as usize] = ((device.cpu.gpr[rs(opcode) as usize] as i64)
        < (device.cpu.gpr[rt(opcode) as usize] as i64))
        as u64
}

pub fn sltu(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rd(opcode) as usize] =
        (device.cpu.gpr[rs(opcode) as usize] < device.cpu.gpr[rt(opcode) as usize]) as u64
}

pub fn dadd(device: &mut device::Device, opcode: u32) {
    match (device.cpu.gpr[rs(opcode) as usize] as i64)
        .checked_add(device.cpu.gpr[rt(opcode) as usize] as i64)
    {
        Some(result) => device.cpu.gpr[rd(opcode) as usize] = result as u64,
        None => device::exceptions::overflow_exception(device),
    }
}

pub fn daddu(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rd(opcode) as usize] =
        device.cpu.gpr[rs(opcode) as usize].wrapping_add(device.cpu.gpr[rt(opcode) as usize])
}

pub fn dsub(device: &mut device::Device, opcode: u32) {
    match (device.cpu.gpr[rs(opcode) as usize] as i64)
        .checked_sub(device.cpu.gpr[rt(opcode) as usize] as i64)
    {
        Some(result) => device.cpu.gpr[rd(opcode) as usize] = result as u64,
        None => device::exceptions::overflow_exception(device),
    }
}

pub fn dsubu(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rd(opcode) as usize] =
        device.cpu.gpr[rs(opcode) as usize].wrapping_sub(device.cpu.gpr[rt(opcode) as usize])
}

pub fn tge(device: &mut device::Device, opcode: u32) {
    if (device.cpu.gpr[rs(opcode) as usize] as i64) >= (device.cpu.gpr[rt(opcode) as usize] as i64)
    {
        device::exceptions::trap_exception(device)
    }
}

pub fn tgeu(device: &mut device::Device, opcode: u32) {
    if device.cpu.gpr[rs(opcode) as usize] >= device.cpu.gpr[rt(opcode) as usize] {
        device::exceptions::trap_exception(device)
    }
}

pub fn tlt(device: &mut device::Device, opcode: u32) {
    if (device.cpu.gpr[rs(opcode) as usize] as i64) < (device.cpu.gpr[rt(opcode) as usize] as i64) {
        device::exceptions::trap_exception(device)
    }
}

pub fn tltu(device: &mut device::Device, opcode: u32) {
    if device.cpu.gpr[rs(opcode) as usize] < device.cpu.gpr[rt(opcode) as usize] {
        device::exceptions::trap_exception(device)
    }
}

pub fn teq(device: &mut device::Device, opcode: u32) {
    if device.cpu.gpr[rs(opcode) as usize] == device.cpu.gpr[rt(opcode) as usize] {
        device::exceptions::trap_exception(device)
    }
}

pub fn tne(device: &mut device::Device, opcode: u32) {
    if device.cpu.gpr[rs(opcode) as usize] != device.cpu.gpr[rt(opcode) as usize] {
        device::exceptions::trap_exception(device)
    }
}

pub fn dsll(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rd(opcode) as usize] = device.cpu.gpr[rt(opcode) as usize] << sa(opcode)
}

pub fn dsrl(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rd(opcode) as usize] = device.cpu.gpr[rt(opcode) as usize] >> sa(opcode)
}

pub fn dsra(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rd(opcode) as usize] =
        ((device.cpu.gpr[rt(opcode) as usize] as i64) >> sa(opcode)) as u64
}

pub fn dsll32(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rd(opcode) as usize] = device.cpu.gpr[rt(opcode) as usize] << (32 + sa(opcode))
}

pub fn dsrl32(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rd(opcode) as usize] = device.cpu.gpr[rt(opcode) as usize] >> (32 + sa(opcode))
}

pub fn dsra32(device: &mut device::Device, opcode: u32) {
    device.cpu.gpr[rd(opcode) as usize] =
        ((device.cpu.gpr[rt(opcode) as usize] as i64) >> (32 + sa(opcode))) as u64
}

pub fn bltz(device: &mut device::Device, opcode: u32) {
    let taken = ((device.cpu.gpr[rs(opcode) as usize]) as i64) < 0;
    branch(device, opcode, taken, false)
}

pub fn bgez(device: &mut device::Device, opcode: u32) {
    let taken = (device.cpu.gpr[rs(opcode) as usize] as i64) >= 0;
    branch(device, opcode, taken, false)
}

pub fn bltzl(device: &mut device::Device, opcode: u32) {
    let taken = ((device.cpu.gpr[rs(opcode) as usize]) as i64) < 0;
    branch(device, opcode, taken, true)
}

pub fn bgezl(device: &mut device::Device, opcode: u32) {
    let taken = (device.cpu.gpr[rs(opcode) as usize] as i64) >= 0;
    branch(device, opcode, taken, true)
}

pub fn tgei(device: &mut device::Device, opcode: u32) {
    if (device.cpu.gpr[rs(opcode) as usize] as i64) >= (imm(opcode) as i16 as i64) {
        device::exceptions::trap_exception(device)
    }
}

pub fn tgeiu(device: &mut device::Device, opcode: u32) {
    if device.cpu.gpr[rs(opcode) as usize] >= se16(imm(opcode) as i16) {
        device::exceptions::trap_exception(device)
    }
}

pub fn tlti(device: &mut device::Device, opcode: u32) {
    if (device.cpu.gpr[rs(opcode) as usize] as i64) < (imm(opcode) as i16 as i64) {
        device::exceptions::trap_exception(device)
    }
}

pub fn tltiu(device: &mut device::Device, opcode: u32) {
    if device.cpu.gpr[rs(opcode) as usize] < se16(imm(opcode) as i16) {
        device::exceptions::trap_exception(device)
    }
}

pub fn teqi(device: &mut device::Device, opcode: u32) {
    if (device.cpu.gpr[rs(opcode) as usize] as i64) == (imm(opcode) as i16 as i64) {
        device::exceptions::trap_exception(device)
    }
}

pub fn tnei(device: &mut device::Device, opcode: u32) {
    if (device.cpu.gpr[rs(opcode) as usize] as i64) != (imm(opcode) as i16 as i64) {
        device::exceptions::trap_exception(device)
    }
}

pub fn bltzal(device: &mut device::Device, opcode: u32) {
    let taken = ((device.cpu.gpr[rs(opcode) as usize]) as i64) < 0;
    device.cpu.gpr[31] = device::cpu::next_pc(device).wrapping_add(4);
    branch(device, opcode, taken, false)
}

pub fn bgezal(device: &mut device::Device, opcode: u32) {
    let taken = device.cpu.gpr[rs(opcode) as usize] as i64 >= 0;
    device.cpu.gpr[31] = device::cpu::next_pc(device).wrapping_add(4);
    branch(device, opcode, taken, false)
}

pub fn bltzall(device: &mut device::Device, opcode: u32) {
    let taken = ((device.cpu.gpr[rs(opcode) as usize]) as i64) < 0;
    device.cpu.gpr[31] = device::cpu::next_pc(device).wrapping_add(4);
    branch(device, opcode, taken, true)
}

pub fn bgezall(device: &mut device::Device, opcode: u32) {
    let taken = device.cpu.gpr[rs(opcode) as usize] as i64 >= 0;
    device.cpu.gpr[31] = device::cpu::next_pc(device).wrapping_add(4);
    branch(device, opcode, taken, true)
}
