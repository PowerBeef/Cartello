//! Single precision has a 24-bit significand. The complete product and
//! the aligned sum fit in one arm64 integer register. Keep guard, round
//! and sticky bits until the guest rounding decision. No host FP state is
//! read or changed on this path.

use super::{FpuFloat, ROUND_CEIL, ROUND_NEAREST, cop1};

const SIGN: u32 = 1 << 31;
const HIDDEN: u32 = 1 << 23;

#[inline]
fn exponent(bits: u32) -> u32 {
    (bits >> 23) & 255
}

#[inline]
fn significand(bits: u32) -> u64 {
    u64::from(HIDDEN | (bits & (HIDDEN - 1)))
}

#[inline]
fn round(mode: u32, sign: u32, top_exponent: i32, magnitude: u64) -> Option<(f32, u32)> {
    // top_exponent is the biased exponent if bit 63 is set. Cancellation
    // can shift the leading one far to the left. Keep both exponent
    // boundaries and signed zero on the scoped hardware path.
    let shift = magnitude.leading_zeros();
    let exp = top_exponent - shift as i32;
    if magnitude == 0 || !(1..254).contains(&exp) {
        return None;
    }
    Some(pack(mode, sign, exp as u32, magnitude << shift))
}

// Requires a normal exponent below 254 and a leading one at bit 63.
#[inline]
fn pack(mode: u32, sign: u32, exp: u32, normalized: u64) -> (f32, u32) {
    let mantissa = (normalized >> 40) as u32;
    let discarded = normalized & ((1 << 40) - 1);
    let halfway = 1 << 39;
    let inexact = discarded != 0;
    let up = if mode & 3 == ROUND_NEAREST {
        discarded > halfway || (discarded == halfway && mantissa & 1 != 0)
    } else {
        inexact && mode & 3 == ROUND_CEIL + (sign >> 31)
    };
    // Adding the hidden bit to exp - 1 also carries a rounded 2.0 into
    // the next exponent. This result cannot overflow in the range above.
    let bits = sign | (((exp - 1) << 23) + mantissa + u32::from(up));
    (
        f32::from_bits(bits),
        if inexact { cop1::INEXACT } else { 0 },
    )
}

#[inline]
pub(super) fn from_integer(mode: u32, value: i64) -> (f32, u32) {
    if value == 0 {
        return (0.0, 0);
    }
    let sign = if value < 0 { SIGN } else { 0 };
    let magnitude = value.unsigned_abs();
    let shift = magnitude.leading_zeros();
    // Every nonzero integer in the signed guest range normalizes here.
    pack(mode, sign, 127 + 63 - shift, magnitude << shift)
}

#[inline]
pub(super) fn add(mode: u32, a: f32, b: f32) -> Option<(f32, u32)> {
    if a.special_operand() || b.special_operand() {
        return None;
    }
    let (a, b) = (a.to_bits(), b.to_bits());
    let (large, small) = if a & !SIGN >= b & !SIGN {
        (a, b)
    } else {
        (b, a)
    };
    let gap = exponent(large) - exponent(small);
    // Put the leading one at bit 62, leaving one carry bit and 39 low
    // bits. Beyond that range only a nonzero sticky bit can affect rounding,
    // including subtraction just below a power of two.
    let lhs = significand(large) << 39;
    let rhs = if gap <= 39 {
        significand(small) << (39 - gap)
    } else {
        1
    };
    let magnitude = if (large ^ small) & SIGN == 0 {
        lhs + rhs
    } else {
        lhs - rhs
    };
    round(mode, large & SIGN, exponent(large) as i32 + 1, magnitude)
}

#[inline]
pub(super) fn multiply(mode: u32, a: f32, b: f32) -> Option<(f32, u32)> {
    if a.special_operand() || b.special_operand() {
        return None;
    }
    let (a, b) = (a.to_bits(), b.to_bits());
    // The product's binary point is at bit 46. Account for the bias once.
    let exp = (exponent(a) + exponent(b)) as i32 - 127 + (63 - 46);
    round(mode, (a ^ b) & SIGN, exp, significand(a) * significand(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(a: f32, b: f32) {
        for mode in 0..4 {
            if let Some((value, cause)) = add(mode, a, b) {
                let (expected, flags): (f32, u32) = fp_op!(
                    mode,
                    "fadd {result:s}, {a:s}, {b:s}",
                    a = vreg(a),
                    b = vreg(b)
                );
                assert_eq!(
                    (value.to_bits(), cause),
                    (expected.to_bits(), flags),
                    "{a:?} + {b:?}, mode {mode}"
                );
            }
            if let Some((value, cause)) = multiply(mode, a, b) {
                let (expected, flags): (f32, u32) = fp_op!(
                    mode,
                    "fmul {result:s}, {a:s}, {b:s}",
                    a = vreg(a),
                    b = vreg(b)
                );
                assert_eq!(
                    (value.to_bits(), cause),
                    (expected.to_bits(), flags),
                    "{a:?} * {b:?}, mode {mode}"
                );
            }
        }
    }

    #[test]
    fn all_exponent_gaps_ties_cancellation_and_signs() {
        for exp in 1..=254 {
            for fraction in [0, 1, 0x3f_ffff, 0x40_0000, 0x7f_ffff] {
                let a = f32::from_bits(exp << 23 | fraction);
                for b in [
                    1.0f32,
                    1.0f32.next_up(),
                    a,
                    a.next_down(),
                    f32::MIN_POSITIVE,
                ] {
                    for x in [a, -a] {
                        check(x, b);
                        check(x, -b);
                        check(-b, x);
                    }
                }
            }
        }
    }

    #[test]
    fn both_integer_widths_round_at_even_and_odd_midpoints() {
        for exponent in 0..=54 {
            let unit = 1i64 << exponent;
            let half = (unit >> 24).max(1);
            for magnitude in [
                unit - 1,
                unit,
                unit + 1,
                unit + half,
                unit + 3 * half,
                unit + 3 * half + 1,
            ] {
                for x in [magnitude, -magnitude] {
                    for mode in 0..4 {
                        let (value, cause) = from_integer(mode, x);
                        let (expected, flags): (f32, u32) =
                            fp_op!(mode, "scvtf {result:s}, {a:x}", a = reg(x));
                        assert_eq!(
                            (value.to_bits(), cause),
                            (expected.to_bits(), flags),
                            "{x}, mode {mode}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn randomized_significands_match_scoped_arm64() {
        use rand::{RngExt, SeedableRng, rngs::StdRng};
        let mut rng = StdRng::seed_from_u64(0x4300);
        for _ in 0..100_000 {
            check(f32::from_bits(rng.random()), f32::from_bits(rng.random()));
        }
    }
}
