use crate::device;
use crate::device::cop1::{self, FCR31_CMP_BIT};
use std::cmp::Ordering;

pub fn fs(opcode: u32) -> u32 {
    (opcode >> 11) & 0x1F
}

pub fn ft(opcode: u32) -> u32 {
    (opcode >> 16) & 0x1F
}

fn fd(opcode: u32) -> u32 {
    (opcode >> 6) & 0x1F
}

pub trait FpuFloat: Copy {
    fn compare(self, other: Self) -> Option<Ordering>;
    fn signaling_nan(self) -> bool;
    const QUIET_NAN: Self;
    fn input_cause(self) -> u32;
    fn is_tiny(self) -> bool;
    fn special_operand(self) -> bool;
    fn zero_fraction(self) -> bool;
    fn flushed(self, mode: u32) -> Self;
    fn widen(self) -> f64;
    fn get_fs(device: &device::Device, index: u32) -> Self;
    fn get_ft(device: &device::Device, index: u32) -> Self;
    fn set_fd(device: &mut device::Device, index: u32, value: Self);
}

macro_rules! impl_fpu_float {
    ($t:ty, $bits:ty) => {
        impl FpuFloat for $t {
            fn signaling_nan(self) -> bool {
                // The VR4300 uses the opposite NaN polarity from modern ARM.
                let high_fraction = 1 << (<$t>::MANTISSA_DIGITS - 2);
                self.abs().to_bits() >= (<$t>::INFINITY.to_bits() | high_fraction)
            }
            fn compare(self, other: Self) -> Option<Ordering> {
                if self.abs().to_bits() > <$t>::INFINITY.to_bits()
                    || other.abs().to_bits() > <$t>::INFINITY.to_bits()
                {
                    return None;
                }

                // COP1 compares subnormals as-is. total_cmp compares the bits,
                // so host flush modes cannot turn a subnormal operand into zero.
                // Unlike total_cmp, COP1 treats +0 and -0 as equal.
                if (self.to_bits() | other.to_bits()) << 1 == 0 {
                    return Some(Ordering::Equal);
                }
                Some(self.total_cmp(&other))
            }
            const QUIET_NAN: Self = <$t>::from_bits(
                <$t>::INFINITY.to_bits() | ((1 << (<$t>::MANTISSA_DIGITS - 2)) - 1),
            );

            fn input_cause(self) -> u32 {
                let magnitude = self.abs().to_bits();
                if magnitude > Self::QUIET_NAN.to_bits() {
                    cop1::INVALID
                } else if magnitude > <$t>::INFINITY.to_bits() || self.is_subnormal() {
                    cop1::UNIMPLEMENTED
                } else {
                    0
                }
            }

            // Test the guest exponent and fraction without a host FP
            // operation. This also works for subnormals under host flush.
            fn special_operand(self) -> bool {
                let bits = self.abs().to_bits();
                bits < <$t>::MIN_POSITIVE.to_bits() || bits >= <$t>::INFINITY.to_bits()
            }
            fn zero_fraction(self) -> bool {
                self.to_bits() & ((1 << (<$t>::MANTISSA_DIGITS - 1)) - 1) == 0
            }

            fn is_tiny(self) -> bool {
                self.is_subnormal()
            }

            fn flushed(self, mode: u32) -> Self {
                let away = if self.is_sign_negative() {
                    ROUND_FLOOR
                } else {
                    ROUND_CEIL
                };
                let magnitude = if mode == away {
                    <$t>::MIN_POSITIVE
                } else {
                    0.0
                };
                magnitude.copysign(self)
            }

            fn widen(self) -> f64 {
                f64::from(self)
            }
            fn get_fs(device: &device::Device, index: u32) -> Self {
                <$t>::from_bits(device.cpu.cop1.fgr[device::cop1::fs_index(device, index)] as $bits)
            }
            fn get_ft(device: &device::Device, index: u32) -> Self {
                <$t>::from_bits(device.cpu.cop1.fgr[index as usize] as $bits)
            }
            // 32 bit results clear the upper half of the register
            fn set_fd(device: &mut device::Device, index: u32, value: Self) {
                device.cpu.cop1.fgr[index as usize] = value.to_bits() as u64
            }
        }
    };
}

impl_fpu_float!(f32, u32);
impl_fpu_float!(f64, u64);

fn get_fs_s32(device: &device::Device, index: u32) -> i32 {
    device.cpu.cop1.fgr[device::cop1::fs_index(device, index)] as i32
}

fn get_fs_s64(device: &device::Device, index: u32) -> i64 {
    device.cpu.cop1.fgr[device::cop1::fs_index(device, index)] as i64
}

fn set_fd_s32(device: &mut device::Device, index: u32, value: i32) {
    device.cpu.cop1.fgr[index as usize] = value as u32 as u64
}

fn set_fd_s64(device: &mut device::Device, index: u32, value: i64) {
    device.cpu.cop1.fgr[index as usize] = value as u64
}

// Explicitly scope all controls, including flush, default NaN and traps.
// The tests also use this sequence inside a synthetic host environment.
macro_rules! scoped_fp {
    ($instruction:literal) => {
        concat!(
            "mrs {saved_control}, fpcr\n",
            "mrs {saved_status}, fpsr\n",
            "msr fpcr, {control}\n",
            "msr fpsr, xzr\n",
            $instruction,
            "\n",
            "mrs {flags}, fpsr\n",
            "msr fpsr, {saved_status}\n",
            "msr fpcr, {saved_control}"
        )
    };
}

// Run exactly one instruction with the guest rounding mode. Rust's normal
// arithmetic assumes round-to-nearest and cannot expose exception flags.
// Keep FPCR/FPSR changes inside one asm block, including both restores.
macro_rules! fp_op {
    ($mode:expr, $instruction:literal, $($operand:ident = $class:ident($input:expr)),+) => {{
        // MIPS RN, RZ, RP, RM -> Arm RN, RZ, RP, RM encodings.
        let control = [0u64, 3, 1, 2][($mode & 3) as usize] << 22;
        let result;
        let flags: u64;
        // SAFETY: register-only scalar FP on Apple silicon. Disable host
        // traps, flush and default NaN for this operation. No calls or memory.
        unsafe {
            std::arch::asm!(
                scoped_fp!($instruction),
                saved_control = out(reg) _,
                saved_status = out(reg) _,
                control = in(reg) control,
                flags = lateout(reg) flags,
                result = lateout(vreg) result,
                $($operand = in($class) $input,)+
                options(nomem, nostack, preserves_flags),
            );
        }
        // FPSR bits IOC..IXC are reversed relative to FCSR cause bits.
        (result, ((flags as u32) & 31).reverse_bits() >> 15)
    }};
}

#[cfg(cartello_native)]
pub(crate) mod native;
mod single;

#[inline]
fn finish<F: FpuFloat>(device: &mut device::Device, opcode: u32, mut result: F, mut cause: u32) {
    let fcsr = device.cpu.cop1.fcr31;
    if cause & cop1::INVALID != 0 {
        result = F::QUIET_NAN;
    } else if cause & cop1::UNDERFLOW != 0 || result.is_tiny() {
        // An exact subnormal also takes the VR4300 underflow path. Enabling
        // either exception changes this into an unimplemented operation.
        if fcsr & cop1::FCR31_FS_BIT == 0 || fcsr & ((cop1::UNDERFLOW | cop1::INEXACT) >> 5) != 0 {
            cause = cop1::UNIMPLEMENTED;
        } else {
            cause = cop1::UNDERFLOW | cop1::INEXACT;
            result = result.flushed(fcsr & 3);
        }
    }
    if !cop1::signal(device, cause) {
        F::set_fd(device, fd(opcode), result);
    }
}

#[inline]
fn handle_input<F: FpuFloat>(device: &mut device::Device, opcode: u32, causes: u32) {
    // Subnormals and the guest quiet NaN encoding take priority over Invalid.
    let cause = if causes & cop1::UNIMPLEMENTED != 0 {
        cop1::UNIMPLEMENTED
    } else {
        cop1::INVALID
    };
    if !cop1::signal(device, cause) {
        F::set_fd(device, fd(opcode), F::QUIET_NAN);
    }
}

// These are issue intervals in CPU clocks. The dispatch loop charges
// the first clock. Result dependencies and exception entry are separate.
#[derive(Clone, Copy)]
enum Binary {
    AddSub,
    Multiply,
    Divide,
}

impl Binary {
    fn cycles<F: FpuFloat>(self, a: F, b: F) -> u64 {
        if a.special_operand() || b.special_operand() {
            return 2;
        }
        let single = size_of::<F>() == 4;
        match self {
            Self::AddSub => 3,
            Self::Multiply if a.zero_fraction() || b.zero_fraction() => 2,
            Self::Multiply => {
                if single {
                    5
                } else {
                    8
                }
            }
            Self::Divide => {
                if single {
                    29
                } else {
                    58
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Unary {
    Sign,
    Widen,
    Narrow,
    SquareRoot,
}

impl Unary {
    fn cycles<F: FpuFloat>(self, a: F) -> u64 {
        match self {
            Self::Sign | Self::Widen => 1,
            Self::Narrow => 2,
            Self::SquareRoot if a.special_operand() || a.widen().is_sign_negative() => 2,
            Self::SquareRoot => {
                if size_of::<F>() == 4 {
                    29
                } else {
                    58
                }
            }
        }
    }
}

#[inline(always)]
fn binary_op<F: FpuFloat>(
    device: &mut device::Device,
    opcode: u32,
    kind: Binary,
    op: impl FnOnce(u32, F, F) -> (F, u32),
) {
    let a = F::get_fs(device, fs(opcode));
    let b = F::get_ft(device, ft(opcode));
    let cause = a.input_cause() | b.input_cause();
    if cause == 0 {
        let (value, flags) = op(device.cpu.cop1.fcr31, a, b);
        finish(device, opcode, value, flags);
    } else {
        handle_input::<F>(device, opcode, cause);
    }
    device::cop0::add_cycles(device, kind.cycles(a, b) - 1)
}

#[inline(always)]
fn unary_op<F: FpuFloat, R: FpuFloat>(
    device: &mut device::Device,
    opcode: u32,
    kind: Unary,
    op: impl FnOnce(u32, F) -> (R, u32),
) {
    let a = F::get_fs(device, fs(opcode));
    let cause = a.input_cause();
    if cause == 0 {
        let (value, flags) = op(device.cpu.cop1.fcr31, a);
        finish(device, opcode, value, flags);
    } else {
        handle_input::<R>(device, opcode, cause);
    }
    device::cop0::add_cycles(device, kind.cycles(a) - 1)
}

const ROUND_NEAREST: u32 = 0;
const ROUND_TRUNC: u32 = 1;
const ROUND_CEIL: u32 = 2;
const ROUND_FLOOR: u32 = 3;

// Conversion to a 32 bit (W) or 64 bit (L) integer
#[inline(always)]
fn float_to_int<F: FpuFloat, const LONG: bool>(
    device: &mut device::Device,
    opcode: u32,
    mode: u32,
) {
    convert_integer::<F, LONG>(device, opcode, |input| {
        let value = input.widen();
        let rounded = match mode {
            ROUND_NEAREST => value.round_ties_even(),
            ROUND_TRUNC => value.trunc(),
            ROUND_CEIL => value.ceil(),
            _ => value.floor(),
        };
        (
            rounded as i64,
            if value != rounded { cop1::INEXACT } else { 0 },
        )
    })
}

#[inline(always)]
fn convert_integer<F: FpuFloat, const LONG: bool>(
    device: &mut device::Device,
    opcode: u32,
    round: impl FnOnce(F) -> (i64, u32),
) {
    let input = F::get_fs(device, fs(opcode));
    // Large exponents can be rejected before rounding. Word overflow
    // between 2^31 and 2^32 still goes through the full conversion.
    let limit = if LONG {
        (1u64 << 53) as f64
    } else {
        (1u64 << 32) as f64
    };
    // Classify NaNs and subnormals before widening can alter their bits.
    if input.input_cause() != 0 || input.widen().abs() >= limit {
        device::cop0::add_cycles(device, 1);
        let _ = cop1::signal(device, cop1::UNIMPLEMENTED);
        return;
    }
    device::cop0::add_cycles(device, 4);
    let (result, flags) = round(input);
    let cause = if !LONG && i32::try_from(result).is_err() {
        cop1::UNIMPLEMENTED
    } else {
        flags
    };
    if !cop1::signal(device, cause) {
        if LONG {
            set_fd_s64(device, fd(opcode), result);
        } else {
            set_fd_s32(device, fd(opcode), result as i32);
        }
    }
}

#[inline(always)]
fn int_to_float<F: FpuFloat>(
    device: &mut device::Device,
    opcode: u32,
    value: i64,
    convert: impl FnOnce(u32, i64) -> (F, u32),
) {
    // CVT.S.L and CVT.D.L accept signed 56-bit source values.
    let in_range = (-(1 << 55)..(1 << 55)).contains(&value);
    device::cop0::add_cycles(device, if value == 0 || !in_range { 1 } else { 4 });
    if !in_range {
        let _ = cop1::signal(device, cop1::UNIMPLEMENTED);
        return;
    }
    let (result, flags) = convert(device.cpu.cop1.fcr31, value);
    finish(device, opcode, result, flags);
}

/// C.cond.fmt, COND is the 4 bit condition from the opcode:
/// bit 0: true if unordered, bit 1: true if equal, bit 2: true if less than,
/// bit 3: signal Invalid even for quiet NaNs.
pub fn c_cond<F: FpuFloat, const COND: u32>(device: &mut device::Device, opcode: u32) {
    let a = F::get_fs(device, fs(opcode));
    let b = F::get_ft(device, ft(opcode));
    let order = a.compare(b);
    let invalid = order.is_none() && (COND & 8 != 0 || a.signaling_nan() || b.signaling_nan());
    let condition = match order {
        None => COND & 1 != 0,
        Some(Ordering::Equal) => COND & 2 != 0,
        Some(Ordering::Less) => COND & 4 != 0,
        Some(Ordering::Greater) => false,
    };
    commit_condition(device, if invalid { cop1::INVALID } else { 0 }, condition);
}

#[inline]
fn commit_condition(device: &mut device::Device, cause: u32, condition: bool) {
    if cop1::signal(device, cause) {
        return;
    }
    if condition {
        device.cpu.cop1.fcr31 |= FCR31_CMP_BIT
    } else {
        device.cpu.cop1.fcr31 &= !FCR31_CMP_BIT
    }
}

pub fn bc1f(device: &mut device::Device, opcode: u32) {
    let taken = device.cpu.cop1.fcr31 & FCR31_CMP_BIT == 0;
    device::cpu_instructions::branch(device, opcode, taken, false)
}

pub fn bc1t(device: &mut device::Device, opcode: u32) {
    let taken = device.cpu.cop1.fcr31 & FCR31_CMP_BIT != 0;
    device::cpu_instructions::branch(device, opcode, taken, false)
}

pub fn bc1fl(device: &mut device::Device, opcode: u32) {
    let taken = device.cpu.cop1.fcr31 & FCR31_CMP_BIT == 0;
    device::cpu_instructions::branch(device, opcode, taken, true)
}

pub fn bc1tl(device: &mut device::Device, opcode: u32) {
    let taken = device.cpu.cop1.fcr31 & FCR31_CMP_BIT != 0;
    device::cpu_instructions::branch(device, opcode, taken, true)
}

pub fn add_s(device: &mut device::Device, opcode: u32) {
    binary_op::<f32>(device, opcode, Binary::AddSub, |mode, a, b| {
        single::add(mode, a, b).unwrap_or_else(|| {
            fp_op!(
                mode,
                "fadd {result:s}, {a:s}, {b:s}",
                a = vreg(a),
                b = vreg(b)
            )
        })
    })
}

pub fn sub_s(device: &mut device::Device, opcode: u32) {
    binary_op::<f32>(device, opcode, Binary::AddSub, |mode, a, b| {
        single::add(mode, a, -b).unwrap_or_else(|| {
            fp_op!(
                mode,
                "fsub {result:s}, {a:s}, {b:s}",
                a = vreg(a),
                b = vreg(b)
            )
        })
    })
}

pub fn mul_s(device: &mut device::Device, opcode: u32) {
    binary_op::<f32>(device, opcode, Binary::Multiply, |mode, a, b| {
        single::multiply(mode, a, b).unwrap_or_else(|| {
            fp_op!(
                mode,
                "fmul {result:s}, {a:s}, {b:s}",
                a = vreg(a),
                b = vreg(b)
            )
        })
    })
}

pub fn div_s(device: &mut device::Device, opcode: u32) {
    binary_op::<f32>(device, opcode, Binary::Divide, |mode, a, b| {
        fp_op!(
            mode,
            "fdiv {result:s}, {a:s}, {b:s}",
            a = vreg(a),
            b = vreg(b)
        )
    })
}

pub fn sqrt_s(device: &mut device::Device, opcode: u32) {
    unary_op::<f32, f32>(device, opcode, Unary::SquareRoot, |mode, a| {
        fp_op!(mode, "fsqrt {result:s}, {a:s}", a = vreg(a))
    })
}

pub fn abs_s(device: &mut device::Device, opcode: u32) {
    unary_op::<f32, f32>(device, opcode, Unary::Sign, |_, a| (a.abs(), 0))
}

// MOV copies the whole register and doesn't touch FCR31
pub fn mov_s(device: &mut device::Device, opcode: u32) {
    device.cpu.cop1.fgr[fd(opcode) as usize] =
        device.cpu.cop1.fgr[device::cop1::fs_index(device, fs(opcode))]
}

pub fn neg_s(device: &mut device::Device, opcode: u32) {
    unary_op::<f32, f32>(device, opcode, Unary::Sign, |_, a| (-a, 0))
}

pub fn round_l_s(device: &mut device::Device, opcode: u32) {
    float_to_int::<f32, true>(device, opcode, ROUND_NEAREST)
}

pub fn trunc_l_s(device: &mut device::Device, opcode: u32) {
    float_to_int::<f32, true>(device, opcode, ROUND_TRUNC)
}

pub fn ceil_l_s(device: &mut device::Device, opcode: u32) {
    float_to_int::<f32, true>(device, opcode, ROUND_CEIL)
}

pub fn floor_l_s(device: &mut device::Device, opcode: u32) {
    float_to_int::<f32, true>(device, opcode, ROUND_FLOOR)
}

pub fn round_w_s(device: &mut device::Device, opcode: u32) {
    float_to_int::<f32, false>(device, opcode, ROUND_NEAREST)
}

pub fn trunc_w_s(device: &mut device::Device, opcode: u32) {
    float_to_int::<f32, false>(device, opcode, ROUND_TRUNC)
}

pub fn ceil_w_s(device: &mut device::Device, opcode: u32) {
    float_to_int::<f32, false>(device, opcode, ROUND_CEIL)
}

pub fn floor_w_s(device: &mut device::Device, opcode: u32) {
    float_to_int::<f32, false>(device, opcode, ROUND_FLOOR)
}

pub fn cvt_d_s(device: &mut device::Device, opcode: u32) {
    unary_op::<f32, f64>(device, opcode, Unary::Widen, |mode, a| {
        fp_op!(mode, "fcvt {result:d}, {a:s}", a = vreg(a))
    })
}

pub fn cvt_w_s(device: &mut device::Device, opcode: u32) {
    let mode = device.cpu.cop1.fcr31 & 3;
    float_to_int::<f32, false>(device, opcode, mode)
}

pub fn cvt_l_s(device: &mut device::Device, opcode: u32) {
    let mode = device.cpu.cop1.fcr31 & 3;
    float_to_int::<f32, true>(device, opcode, mode)
}

pub fn add_d(device: &mut device::Device, opcode: u32) {
    binary_op::<f64>(device, opcode, Binary::AddSub, |mode, a, b| {
        fp_op!(
            mode,
            "fadd {result:d}, {a:d}, {b:d}",
            a = vreg(a),
            b = vreg(b)
        )
    })
}

pub fn sub_d(device: &mut device::Device, opcode: u32) {
    binary_op::<f64>(device, opcode, Binary::AddSub, |mode, a, b| {
        fp_op!(
            mode,
            "fsub {result:d}, {a:d}, {b:d}",
            a = vreg(a),
            b = vreg(b)
        )
    })
}

pub fn mul_d(device: &mut device::Device, opcode: u32) {
    binary_op::<f64>(device, opcode, Binary::Multiply, |mode, a, b| {
        fp_op!(
            mode,
            "fmul {result:d}, {a:d}, {b:d}",
            a = vreg(a),
            b = vreg(b)
        )
    })
}

pub fn div_d(device: &mut device::Device, opcode: u32) {
    binary_op::<f64>(device, opcode, Binary::Divide, |mode, a, b| {
        fp_op!(
            mode,
            "fdiv {result:d}, {a:d}, {b:d}",
            a = vreg(a),
            b = vreg(b)
        )
    })
}

pub fn sqrt_d(device: &mut device::Device, opcode: u32) {
    unary_op::<f64, f64>(device, opcode, Unary::SquareRoot, |mode, a| {
        fp_op!(mode, "fsqrt {result:d}, {a:d}", a = vreg(a))
    })
}

pub fn abs_d(device: &mut device::Device, opcode: u32) {
    unary_op::<f64, f64>(device, opcode, Unary::Sign, |_, a| (a.abs(), 0))
}

pub fn mov_d(device: &mut device::Device, opcode: u32) {
    mov_s(device, opcode)
}

pub fn neg_d(device: &mut device::Device, opcode: u32) {
    unary_op::<f64, f64>(device, opcode, Unary::Sign, |_, a| (-a, 0))
}

pub fn round_l_d(device: &mut device::Device, opcode: u32) {
    float_to_int::<f64, true>(device, opcode, ROUND_NEAREST)
}

pub fn trunc_l_d(device: &mut device::Device, opcode: u32) {
    float_to_int::<f64, true>(device, opcode, ROUND_TRUNC)
}

pub fn ceil_l_d(device: &mut device::Device, opcode: u32) {
    float_to_int::<f64, true>(device, opcode, ROUND_CEIL)
}

pub fn floor_l_d(device: &mut device::Device, opcode: u32) {
    float_to_int::<f64, true>(device, opcode, ROUND_FLOOR)
}

pub fn round_w_d(device: &mut device::Device, opcode: u32) {
    float_to_int::<f64, false>(device, opcode, ROUND_NEAREST)
}

pub fn trunc_w_d(device: &mut device::Device, opcode: u32) {
    float_to_int::<f64, false>(device, opcode, ROUND_TRUNC)
}

pub fn ceil_w_d(device: &mut device::Device, opcode: u32) {
    float_to_int::<f64, false>(device, opcode, ROUND_CEIL)
}

pub fn floor_w_d(device: &mut device::Device, opcode: u32) {
    float_to_int::<f64, false>(device, opcode, ROUND_FLOOR)
}

pub fn cvt_s_d(device: &mut device::Device, opcode: u32) {
    unary_op::<f64, f32>(device, opcode, Unary::Narrow, |mode, a| {
        fp_op!(mode, "fcvt {result:s}, {a:d}", a = vreg(a))
    })
}

pub fn cvt_w_d(device: &mut device::Device, opcode: u32) {
    let mode = device.cpu.cop1.fcr31 & 3;
    float_to_int::<f64, false>(device, opcode, mode)
}

pub fn cvt_l_d(device: &mut device::Device, opcode: u32) {
    let mode = device.cpu.cop1.fcr31 & 3;
    float_to_int::<f64, true>(device, opcode, mode)
}

pub fn cvt_s_l(device: &mut device::Device, opcode: u32) {
    let input = get_fs_s64(device, fs(opcode));
    int_to_float::<f32>(device, opcode, input, single::from_integer);
}

pub fn cvt_d_l(device: &mut device::Device, opcode: u32) {
    let input = get_fs_s64(device, fs(opcode));
    int_to_float::<f64>(device, opcode, input, |mode, a| {
        fp_op!(mode, "scvtf {result:d}, {a:x}", a = reg(a))
    });
}

pub fn cvt_s_w(device: &mut device::Device, opcode: u32) {
    let input = i64::from(get_fs_s32(device, fs(opcode)));
    int_to_float::<f32>(device, opcode, input, single::from_integer);
}

pub fn cvt_d_w(device: &mut device::Device, opcode: u32) {
    let input = i64::from(get_fs_s32(device, fs(opcode)));
    // All signed words are exactly representable in binary64.
    int_to_float::<f64>(device, opcode, input, |_, a| (f64::from(a as i32), 0));
}

#[cfg(test)]
mod tests {
    use super::*;
    use device::cop0::*;

    const FT2: u32 = 2 << 16;
    const INVALID_ENABLE: u32 = 1 << 11;
    const INVALID_FLAG: u32 = 1 << 6;

    #[test]
    fn compare_quiet_and_signaling_nan_preserves_sticky_flags() {
        let mut d = device::Device::new(false);
        d.cpu.cop1.fgr[0] = 0x7fbf_ffff;
        d.cpu.cop1.fcr31 = cop1::INVALID | 4;
        c_cond::<f32, 2>(&mut d, FT2);
        assert_eq!(d.cpu.cop1.fcr31, 4);
        c_cond::<f32, 10>(&mut d, FT2);
        assert_eq!(d.cpu.cop1.fcr31, cop1::INVALID | INVALID_FLAG | 4);
        d.cpu.cop1.fgr[0] = 0x8000_0000;
        c_cond::<f32, 2>(&mut d, FT2);
        assert_eq!(d.cpu.cop1.fcr31, FCR31_CMP_BIT | INVALID_FLAG | 4);
        d.cpu.cop1.fgr[2] = 0xfff8_0000_0000_0000;
        c_cond::<f64, 1>(&mut d, FT2);
        assert_eq!(
            d.cpu.cop1.fcr31,
            cop1::INVALID | FCR31_CMP_BIT | INVALID_FLAG | 4
        );
    }

    #[test]
    fn compare_trap_preserves_condition_and_delay_slot_epc() {
        let mut d = device::Device::new(false);
        d.cpu.pc = 0x1004;
        d.cpu.branch_state.state = device::cpu::State::DelaySlotTaken;
        d.cpu.cop1.fgr[2] = 0x7fc0_0001;
        d.cpu.cop1.fcr31 = FCR31_CMP_BIT | INVALID_ENABLE;
        c_cond::<f32, 2>(&mut d, FT2);
        assert_eq!(
            d.cpu.cop1.fcr31,
            FCR31_CMP_BIT | INVALID_ENABLE | cop1::INVALID
        );
        assert_eq!(d.cpu.cop0.regs[COP0_EPC_REG], 0x1000);
        assert_eq!(
            d.cpu.cop0.regs[COP0_CAUSE_REG],
            COP0_CAUSE_BD | COP0_CAUSE_EXCCODE_FPE
        );
    }

    const FD4: u32 = 4 << 6;

    #[test]
    fn arm64_fp_scope_isolates_host_flush_and_sticky_flags() {
        // Exercise a nonempty FPSR. Changing just FZ must
        // still install a clean FPCR so an exact subnormal survives.
        let sticky = (1u64 << 27) | 0x1f; // QC and cumulative exceptions
        for host in [0u64, 1 << 24, 1 << 25, 3 << 22] {
            let (control_after, status_after, flags): (u64, u64, u64);
            let result: f32;
            // SAFETY: synthetic and original thread states are both scoped
            // within the asm block. No call, memory access or Rust FP
            // operation can see the temporary environment.
            unsafe {
                std::arch::asm!(
                    "mrs {outer_control}, fpcr",
                    "mrs {outer_status}, fpsr",
                    "msr fpcr, {host}",
                    "msr fpsr, {sticky}",
                    scoped_fp!("fmul {result:s}, {a:s}, {b:s}"),
                    "mrs {control_after}, fpcr",
                    "mrs {status_after}, fpsr",
                    "msr fpcr, {outer_control}",
                    "msr fpsr, {outer_status}",
                    outer_control = out(reg) _,
                    outer_status = out(reg) _,
                    host = in(reg) host,
                    sticky = in(reg) sticky,
                    control = in(reg) 0u64,
                    saved_control = out(reg) _,
                    saved_status = out(reg) _,
                        flags = lateout(reg) flags,
                    control_after = lateout(reg) control_after,
                    status_after = lateout(reg) status_after,
                    result = lateout(vreg) result,
                    a = in(vreg) f32::MIN_POSITIVE,
                    b = in(vreg) 0.5f32,
                    options(nomem, nostack, preserves_flags),
                );
            }
            assert_eq!((control_after, status_after), (host, sticky));
            assert_eq!(result.to_bits(), 0x0040_0000);
            assert_eq!(flags & 31, 0);
        }
    }

    #[test]
    fn arithmetic_rounding_and_host_fp_state() {
        fn host_state() -> (u64, u64) {
            let (control, status);
            // SAFETY: read-only snapshots of this thread's FP registers.
            unsafe {
                std::arch::asm!("mrs {}, fpcr", "mrs {}, fpsr", out(reg) control, out(reg) status,
                    options(nomem, nostack, preserves_flags));
            }
            (control, status)
        }
        let mut d = device::Device::new(false);
        d.cpu.cop1.fgr[0] = 1.0f32.to_bits() as u64;
        d.cpu.cop1.fgr[2] = 0x3380_0000; // half an ulp at 1.0
        for mode in [ROUND_NEAREST, ROUND_TRUNC, ROUND_CEIL, ROUND_FLOOR] {
            d.cpu.cop1.fcr31 = mode;
            let before = host_state();
            add_s(&mut d, FT2 | FD4);
            assert_eq!(host_state(), before);
            assert_eq!(
                d.cpu.cop1.fgr[4],
                0x3f80_0000 + u64::from(mode == ROUND_CEIL)
            );
            assert_eq!(
                d.cpu.cop1.fcr31,
                mode | cop1::INEXACT | (cop1::INEXACT >> 10)
            );
        }
    }

    #[test]
    fn flush_and_exception_paths_preserve_destination() {
        let mut d = device::Device::new(false);
        d.cpu.cop1.fgr[0] = f64::MIN_POSITIVE.to_bits();
        d.cpu.cop1.fgr[2] = 0.5f64.to_bits();
        d.cpu.cop1.fcr31 = cop1::FCR31_FS_BIT | ROUND_CEIL;
        mul_d(&mut d, FT2 | FD4);
        assert_eq!(d.cpu.cop1.fgr[4], f64::MIN_POSITIVE.to_bits());
        let causes = cop1::INEXACT | cop1::UNDERFLOW;
        assert_eq!(
            d.cpu.cop1.fcr31,
            cop1::FCR31_FS_BIT | ROUND_CEIL | causes | (causes >> 10)
        );

        d.cpu.cop1.fgr[4] = 0x1234;
        d.cpu.cop1.fcr31 = cop1::FCR31_FS_BIT | (cop1::INEXACT >> 5);
        mul_d(&mut d, FT2 | FD4);
        assert_eq!(
            d.cpu.cop1.fcr31,
            cop1::FCR31_FS_BIT | (cop1::INEXACT >> 5) | cop1::UNIMPLEMENTED
        );
        assert_eq!(d.cpu.cop1.fgr[4], 0x1234);
        d.cpu.cop1.fgr[2] = 0;
        d.cpu.cop1.fcr31 = cop1::DIVIDE_ZERO >> 5;
        div_d(&mut d, FT2 | FD4);
        assert_eq!(
            d.cpu.cop1.fcr31,
            cop1::DIVIDE_ZERO | (cop1::DIVIDE_ZERO >> 5)
        );
        assert_eq!(d.cpu.cop1.fgr[4], 0x1234);
    }

    #[test]
    fn operand_classes_select_issue_interval() {
        assert_eq!(Binary::AddSub.cycles(1.5f32, 2.25), 3);
        assert_eq!(Binary::Multiply.cycles(1.5f32, 2.25), 5);
        assert_eq!(Binary::Multiply.cycles(1.5f64, 2.25), 8);
        assert_eq!(Binary::Multiply.cycles(1.5f64, -2.0), 2);
        assert_eq!(Binary::Divide.cycles(1.5f32, 2.0), 29);
        assert_eq!(Binary::Divide.cycles(1.5f64, 2.0), 58);
        assert_eq!(Unary::SquareRoot.cycles(2.25f64), 58);
        assert_eq!(Unary::SquareRoot.cycles(-2.25f32), 2);
        for special in [-0.0, f32::INFINITY, f32::from_bits(1), f32::NAN] {
            assert_eq!(Binary::Divide.cycles(special, 2.25), 2);
            assert_eq!(Binary::AddSub.cycles(2.25, special), 2);
            assert_eq!(Unary::SquareRoot.cycles(special), 2);
        }
    }

    #[test]
    fn word_overflow_takes_full_conversion_until_early_rejection() {
        let mut d = device::Device::new(false);
        for (value, extra) in [
            (2147483648.0f64, 4),
            (4294967295.0, 4),
            (4294967296.0, 1),
            (f64::NAN, 1),
        ] {
            d.cpu.cop1.fgr[0] = value.to_bits();
            d.cpu.cop1.fgr[4] = 0xabcd;
            d.cpu.cop0.regs[COP0_COUNT_REG] = 0;
            cvt_w_d(&mut d, FD4);
            assert_eq!(d.cpu.cop1.fgr[4], 0xabcd);
            assert_eq!(d.cpu.cop1.fcr31, cop1::UNIMPLEMENTED);
            // Includes execute-stage exception entry. Dispatch pays one more.
            assert_eq!(d.cpu.cop0.regs[COP0_COUNT_REG], extra + 4);
        }
    }

    #[test]
    fn conversion_limits_and_raw_nan_classes() {
        let mut d = device::Device::new(false);
        d.cpu.cop1.fgr[0] = (-(1i64 << 55)) as u64;
        cvt_d_l(&mut d, FD4);
        let result = d.cpu.cop1.fgr[4];
        assert_eq!(result, (-36028797018963968f64).to_bits());
        d.cpu.cop1.fgr[0] = 1 << 55;
        cvt_d_l(&mut d, FD4);
        assert_eq!(d.cpu.cop1.fgr[4], result);
        assert_eq!(d.cpu.cop1.fcr31, cop1::UNIMPLEMENTED);
        d.cpu.cop1.fgr[0] = (9007199254740992f64).to_bits();
        cvt_l_d(&mut d, FD4);
        assert_eq!(d.cpu.cop1.fgr[4], result);
        assert_eq!(d.cpu.cop1.fcr31, cop1::UNIMPLEMENTED);
        d.cpu.cop1.fgr[0] = 0x7fc0_0001;
        abs_s(&mut d, FD4);
        assert_eq!(d.cpu.cop1.fgr[4], 0x7fbf_ffff);
        assert_eq!(d.cpu.cop1.fcr31, cop1::INVALID | INVALID_FLAG);
        d.cpu.cop1.fgr[0] = 0x7f80_0001;
        neg_s(&mut d, FD4);
        assert_eq!(d.cpu.cop1.fgr[4], 0x7fbf_ffff);
        assert_eq!(d.cpu.cop1.fcr31, cop1::UNIMPLEMENTED | INVALID_FLAG);
    }
}
