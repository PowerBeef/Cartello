//! Inline the RSP vector ALU on Apple silicon. Keep the existing register
//! representation and operand order so save states and the decoder are shared.
use super::__m128i as V;
use std::arch::aarch64::*;

macro_rules! binary {
    ($name:ident, $op:ident, $input:ident, $output:ident) => {
        #[inline(always)]
        pub(super) unsafe fn $name(a: V, b: V) -> V {
            unsafe { V($output($op($input(a.0), $input(b.0)))) }
        }
    };
}
macro_rules! signed {
    ($name:ident, $op:ident) => {
        binary!($name, $op, vreinterpretq_s16_s64, vreinterpretq_s64_s16);
    };
}
signed!(_mm_add_epi16, vaddq_s16);
signed!(_mm_sub_epi16, vsubq_s16);
signed!(_mm_adds_epi16, vqaddq_s16);
signed!(_mm_subs_epi16, vqsubq_s16);
signed!(_mm_min_epi16, vminq_s16);
signed!(_mm_max_epi16, vmaxq_s16);
signed!(_mm_mullo_epi16, vmulq_s16);
signed!(_mm_and_si128, vandq_s16);
signed!(_mm_or_si128, vorrq_s16);
signed!(_mm_xor_si128, veorq_s16);
signed!(_mm_unpacklo_epi16, vzip1q_s16);
signed!(_mm_unpackhi_epi16, vzip2q_s16);
binary!(
    _mm_adds_epu16,
    vqaddq_u16,
    vreinterpretq_u16_s64,
    vreinterpretq_s64_u16
);
binary!(
    _mm_subs_epu16,
    vqsubq_u16,
    vreinterpretq_u16_s64,
    vreinterpretq_s64_u16
);
binary!(
    _mm_cmpeq_epi16,
    vceqq_s16,
    vreinterpretq_s16_s64,
    vreinterpretq_s64_u16
);
binary!(
    _mm_cmpgt_epi16,
    vcgtq_s16,
    vreinterpretq_s16_s64,
    vreinterpretq_s64_u16
);
binary!(
    _mm_cmplt_epi16,
    vcltq_s16,
    vreinterpretq_s16_s64,
    vreinterpretq_s64_u16
);

#[inline(always)]
pub(super) unsafe fn _mm_andnot_si128(a: V, b: V) -> V {
    unsafe { V(vbicq_s64(b.0, a.0)) }
}

#[inline(always)]
pub(super) unsafe fn _mm_mulhi_epi16(a: V, b: V) -> V {
    unsafe {
        let a = vreinterpretq_s16_s64(a.0);
        let b = vreinterpretq_s16_s64(b.0);
        let lo = vmull_s16(vget_low_s16(a), vget_low_s16(b));
        let hi = vmull_high_s16(a, b);
        V(vreinterpretq_s64_s16(vuzp2q_s16(
            vreinterpretq_s16_s32(lo),
            vreinterpretq_s16_s32(hi),
        )))
    }
}

#[inline(always)]
pub(super) unsafe fn _mm_mulhi_epu16(a: V, b: V) -> V {
    unsafe {
        let a = vreinterpretq_u16_s64(a.0);
        let b = vreinterpretq_u16_s64(b.0);
        let lo = vmull_u16(vget_low_u16(a), vget_low_u16(b));
        let hi = vmull_high_u16(a, b);
        V(vreinterpretq_s64_u16(vuzp2q_u16(
            vreinterpretq_u16_u32(lo),
            vreinterpretq_u16_u32(hi),
        )))
    }
}

#[inline(always)]
pub(super) unsafe fn _mm_packs_epi32(a: V, b: V) -> V {
    unsafe {
        let lo = vqmovn_s32(vreinterpretq_s32_s64(a.0));
        V(vreinterpretq_s64_s16(vqmovn_high_s32(
            lo,
            vreinterpretq_s32_s64(b.0),
        )))
    }
}

#[inline(always)]
pub(super) unsafe fn _mm_blendv_epi8(a: V, b: V, mask: V) -> V {
    unsafe {
        let select = vcltzq_s8(vreinterpretq_s8_s64(mask.0));
        V(vbslq_s64(vreinterpretq_u64_u8(select), b.0, a.0))
    }
}

#[inline(always)]
pub(super) unsafe fn _mm_shuffle_epi8(a: V, mask: V) -> V {
    // PSHUFB ignores bits 4..6 and clears the lane when bit 7 is set.
    unsafe {
        let index = vandq_u8(vreinterpretq_u8_s64(mask.0), vdupq_n_u8(0x8f));
        V(vreinterpretq_s64_u8(vqtbl1q_u8(
            vreinterpretq_u8_s64(a.0),
            index,
        )))
    }
}

#[inline(always)]
pub(super) unsafe fn _mm_slli_epi16(a: V, n: i32) -> V {
    unsafe {
        V(vreinterpretq_s64_s16(vshlq_s16(
            vreinterpretq_s16_s64(a.0),
            vdupq_n_s16(n as i16),
        )))
    }
}

#[inline(always)]
pub(super) unsafe fn _mm_srai_epi16(a: V, n: i32) -> V {
    unsafe {
        V(vreinterpretq_s64_s16(vshlq_s16(
            vreinterpretq_s16_s64(a.0),
            vdupq_n_s16(-n as i16),
        )))
    }
}

#[inline(always)]
pub(super) unsafe fn _mm_srli_epi16(a: V, n: i32) -> V {
    unsafe {
        V(vreinterpretq_s64_u16(vshlq_u16(
            vreinterpretq_u16_s64(a.0),
            vdupq_n_s16(-n as i16),
        )))
    }
}

#[inline(always)]
pub(super) unsafe fn _mm_setzero_si128() -> V {
    unsafe { V(vdupq_n_s64(0)) }
}
#[inline(always)]
pub(super) unsafe fn _mm_set1_epi16(value: i16) -> V {
    unsafe { V(vreinterpretq_s64_s16(vdupq_n_s16(value))) }
}
#[inline(always)]
pub(super) unsafe fn _mm_set1_epi32(value: i32) -> V {
    unsafe { V(vreinterpretq_s64_s32(vdupq_n_s32(value))) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::simd as reference;
    use std::mem::transmute;

    fn bits(value: V) -> u128 {
        unsafe { transmute(value) }
    }

    // Reproduce the product + saturated pack used by VMUDH. This measures
    // just the vector kernel, excluding instruction dispatch and GPU time.
    #[test]
    #[ignore = "microbenchmark; run in release mode with --ignored --nocapture"]
    fn vector_kernel_timing() {
        use std::hint::black_box;
        use std::time::Instant;
        let a = unsafe { transmute::<u128, V>(0xffff80007fff00701234abcd0000ffff) };
        let b = unsafe { transmute::<u128, V>(0x00010002ff000010111100000001ffff) };
        macro_rules! time_kernel {
            ($ops:ident) => {{
                let mut result = 0;
                let mut times = [0; 7];
                for time in &mut times {
                    let start = Instant::now();
                    for _ in 0..1_000_000 {
                        let (x, y) = (black_box(a), black_box(b));
                        unsafe {
                            let lo = $ops::_mm_mullo_epi16(x, y);
                            let hi = $ops::_mm_mulhi_epi16(x, y);
                            let packed = $ops::_mm_packs_epi32(
                                $ops::_mm_unpacklo_epi16(lo, hi),
                                $ops::_mm_unpackhi_epi16(lo, hi),
                            );
                            result = bits(black_box(packed));
                        }
                    }
                    *time = start.elapsed().as_micros();
                }
                times.sort();
                println!(
                    "{} median for 1M products: {} us",
                    stringify!($ops),
                    times[3]
                );
                result
            }};
        }
        use crate::device::neon;
        assert_eq!(time_kernel!(reference), time_kernel!(neon));
    }

    #[test]
    fn matches_sse2neon() {
        let mut seed = 0x42ce77d535a987u128;
        let mut next = || {
            seed = seed.wrapping_mul(0x5851f42d4c957f2d).wrapping_add(1);
            unsafe { transmute::<u128, V>(seed) }
        };
        for _ in 0..4096 {
            let (a, b, mask) = (next(), next(), next());
            macro_rules! check {
                ($op:ident $(, $arg:expr)*) => {
                    unsafe { assert_eq!(bits($op($($arg),*)), bits(reference::$op($($arg),*)), stringify!($op)) }
                };
            }
            check!(_mm_add_epi16, a, b);
            check!(_mm_sub_epi16, a, b);
            check!(_mm_adds_epi16, a, b);
            check!(_mm_subs_epi16, a, b);
            check!(_mm_adds_epu16, a, b);
            check!(_mm_subs_epu16, a, b);
            check!(_mm_min_epi16, a, b);
            check!(_mm_max_epi16, a, b);
            check!(_mm_mullo_epi16, a, b);
            check!(_mm_mulhi_epi16, a, b);
            check!(_mm_mulhi_epu16, a, b);
            check!(_mm_cmpeq_epi16, a, b);
            check!(_mm_cmplt_epi16, a, b);
            check!(_mm_cmpgt_epi16, a, b);
            check!(_mm_andnot_si128, a, b);
            check!(_mm_and_si128, a, b);
            check!(_mm_or_si128, a, b);
            check!(_mm_xor_si128, a, b);
            check!(_mm_unpacklo_epi16, a, b);
            check!(_mm_unpackhi_epi16, a, b);
            check!(_mm_packs_epi32, a, b);
            check!(_mm_blendv_epi8, a, b, mask);
            check!(_mm_shuffle_epi8, a, mask);
            check!(_mm_setzero_si128);
            check!(_mm_set1_epi16, -32768);
            check!(_mm_set1_epi32, -1);
            check!(_mm_slli_epi16, a, 1);
            check!(_mm_srai_epi16, a, 15);
            let lanes = unsafe { transmute::<V, [u16; 8]>(a) };
            assert_eq!(
                unsafe { transmute::<V, [u16; 8]>(_mm_srli_epi16(a, 15)) },
                lanes.map(|x| x >> 15)
            );
        }
    }
}
