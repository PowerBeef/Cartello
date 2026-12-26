//! Lower COP1 arithmetic only after normal dependency issue and CU1 checks.
//! Keep operand classification, FCSR handling, timing and writeback shared.
use super::*;
use crate::native::{Bank, Float};

trait Operand: FpuFloat {
    const DOUBLE: bool;
    fn bits(self) -> u64;
    fn decode(bits: u64) -> Self;
}

impl Operand for f32 {
    const DOUBLE: bool = false;
    fn bits(self) -> u64 {
        u64::from(self.to_bits())
    }
    fn decode(bits: u64) -> Self {
        Self::from_bits(bits as u32)
    }
}

impl Operand for f64 {
    const DOUBLE: bool = true;
    fn bits(self) -> u64 {
        self.to_bits()
    }
    fn decode(bits: u64) -> Self {
        Self::from_bits(bits)
    }
}

// Count only operations that actually enter emitted code. Some input
// exceptions are completely handled by the guest before host arithmetic.
struct Executor<'a> {
    bank: Bank<'a>,
    ran: bool,
}

impl Executor<'_> {
    fn result<F: Operand>(
        &mut self,
        op: Float,
        double: bool,
        mode: u32,
        a: u64,
        b: u64,
    ) -> (F, u32) {
        self.ran = true;
        let (bits, flags) = self.bank.fp(op, double, mode, a, b);
        (F::decode(bits), flags)
    }

    fn floating<F: Operand, Other: Operand>(&mut self, d: &mut device::Device, word: u32) -> bool {
        let func = word & 63;
        match func {
            0..=3 => {
                let (op, kind) = match func {
                    0 => (Float::Add, Binary::AddSub),
                    1 => (Float::Sub, Binary::AddSub),
                    2 => (Float::Mul, Binary::Multiply),
                    _ => (Float::Div, Binary::Divide),
                };
                binary_op::<F>(d, word, kind, |mode, a, b| {
                    self.result(op, F::DOUBLE, mode, a.bits(), b.bits())
                });
            }
            4 | 5 | 7 => {
                let (op, kind) = match func {
                    4 => (Float::Sqrt, Unary::SquareRoot),
                    5 => (Float::Abs, Unary::Sign),
                    _ => (Float::Neg, Unary::Sign),
                };
                unary_op::<F, F>(d, word, kind, |mode, a| {
                    self.result(op, F::DOUBLE, mode, a.bits(), 0)
                });
            }
            8..=15 | 36 | 37 => {
                let mode = if func < 16 {
                    func & 3
                } else {
                    d.cpu.cop1.fcr31 & 3
                };
                let round = |input: F| {
                    self.ran = true;
                    let (value, flags) =
                        self.bank.fp(Float::ToInt, F::DOUBLE, mode, input.bits(), 0);
                    (value as i64, flags)
                };
                if matches!(func, 8..=11 | 37) {
                    convert_integer::<F, true>(d, word, round)
                } else {
                    convert_integer::<F, false>(d, word, round)
                }
            }
            32 | 33 if (func == 32) == F::DOUBLE => {
                let kind = if F::DOUBLE {
                    Unary::Narrow
                } else {
                    Unary::Widen
                };
                unary_op::<F, Other>(d, word, kind, |mode, a| {
                    self.result(Float::Convert, F::DOUBLE, mode, a.bits(), 0)
                });
            }
            48..=63 => {
                let a = F::get_fs(d, fs(word));
                let b = F::get_ft(d, ft(word));
                // The guest and ARM disagree on NaN polarity. Leave all
                // exceptional inputs to bitwise guest comparison.
                if a.input_cause() | b.input_cause() != 0 {
                    return false;
                }
                self.ran = true;
                let (nzcv, _) = self
                    .bank
                    .fp(Float::Compare, F::DOUBLE, 0, a.bits(), b.bits());
                let condition = (nzcv & (1 << 31) != 0 && func & 4 != 0)
                    || (nzcv & (1 << 30) != 0 && func & 2 != 0);
                commit_condition(d, 0, condition);
            }
            _ => return false,
        }
        true
    }
}

pub(crate) fn issue(d: &mut device::Device, bank: Bank<'_>, word: u32) -> bool {
    if d.cpu.cop0.regs[device::cop0::COP0_STATUS_REG] & device::cop0::COP0_STATUS_CU1 == 0 {
        return false;
    }
    let mut exec = Executor { bank, ran: false };
    let fmt = (word >> 21) & 31;
    let handled = match fmt {
        16 => exec.floating::<f32, f64>(d, word),
        17 => exec.floating::<f64, f32>(d, word),
        20 | 21 if matches!(word & 63, 32 | 33) => {
            let value = if fmt == 20 {
                i64::from(get_fs_s32(d, fs(word)))
            } else {
                get_fs_s64(d, fs(word))
            };
            if word & 1 == 0 {
                int_to_float::<f32>(d, word, value, |mode, v| {
                    exec.result(Float::FromInt, false, mode, v as u64, 0)
                });
            } else {
                int_to_float::<f64>(d, word, value, |mode, v| {
                    exec.result(Float::FromInt, true, mode, v as u64, 0)
                });
            }
            true
        }
        _ => false,
    };
    d.native.fp_count += u64::from(exec.ran);
    handled
}
