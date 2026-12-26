//! A single guarded D-cache transfer. A failed guard has no side effects,
//! including on the translation cache. Scalar issue owns the entire miss.
use super::{
    Device,
    arm64::kernels::{Bank, Memory},
};
use crate::device::{
    cop0::*,
    cop1,
    memory::{self, AccessType},
};

#[inline]
pub(super) fn issue(d: &mut Device, bank: Bank<'_>, word: u32) -> bool {
    use Memory::*;
    let op = word >> 26;
    let kind = match op {
        26 => Ldl,
        27 => Ldr,
        34 => Lwl,
        38 => Lwr,
        42 => Swl,
        44 => Sdl,
        45 => Sdr,
        46 => Swr,
        32 => I8,
        33 => I16,
        35 | 48 => I32,
        36 => U8,
        37 => U16,
        39 | 49 => U32,
        52 | 53 | 55 => U64,
        40 => Store8,
        41 => Store16,
        43 | 56 | 57 => Store32,
        60 | 61 | 63 => Store64,
        _ => return false,
    };
    let status = d.cpu.cop0.regs[COP0_STATUS_REG];
    if (matches!(op, 26 | 27 | 39 | 44 | 45 | 52 | 55 | 60 | 63) && !memory::wide_allowed(status))
        || (matches!(op, 49 | 53 | 57 | 61) && status & COP0_STATUS_CU1 == 0)
        || (matches!(op, 56 | 60) && !d.cpu.llbit)
    {
        return false;
    }
    let base = d.cpu.gpr[((word >> 21) & 31) as usize];
    let address = base.wrapping_add_signed(word as i16 as i64);
    let access = if kind.store() {
        AccessType::Write
    } else {
        AccessType::Read
    };
    let Some((index, physical, mapped)) =
        memory::resident_data(d, address, kind.alignment(), access)
    else {
        return false;
    };
    let rt = (word >> 16) & 31;
    let value = match op {
        57 => u64::from(cop1::get_fpr_word(d, rt)),
        61 => cop1::get_fpr_dword(d, rt),
        _ => d.cpu.gpr[rt as usize],
    };
    super::bus::data_port(d);
    let line = &mut d.memory.dcache[index];
    let result = bank.transfer(kind, &mut line.words, (physical & 15) as usize, value);
    if kind.store() {
        line.dirty = true;
        super::bus::cached_store(d);
        d.native.stores += 1;
        if matches!(op, 56 | 60) {
            d.cpu.gpr[rt as usize] = 1;
        }
    } else {
        d.native.loads += 1;
        match op {
            49 => cop1::set_fpr_word(d, rt, result as u32),
            53 => cop1::set_fpr_dword(d, rt, result),
            _ => d.cpu.gpr[rt as usize] = result,
        }
        if matches!(op, 48 | 52) {
            d.cpu.llbit = true;
            d.cpu.cop0.regs[COP0_LLADDR_REG] = physical >> 4;
        }
    }
    d.native.mapped_data += u64::from(mapped);
    true
}
