//! Exercise the same private helpers as the core without adding a public ABI.
use std::arch::aarch64::int64x2_t;
use std::mem::transmute;

#[allow(non_camel_case_types)] // Matches the private register name imported by neon.rs.
#[derive(Copy, Clone)]
#[repr(transparent)]
struct __m128i(int64x2_t);

#[allow(dead_code)]
#[path = "../../../src/compat/neon.rs"]
mod neon;

use neon::*;

pub type Lanes = [i16; 8];
pub type Product = (Lanes, Lanes, Lanes);

pub fn scalar(a: Lanes, b: Lanes) -> Product {
    let p: [i32; 8] = std::array::from_fn(|i| i32::from(a[i]) * i32::from(b[i]));
    (
        p.map(|v| v as i16),
        p.map(|v| (v >> 16) as i16),
        p.map(|v| v.clamp(-32768, 32767) as i16),
    )
}

// SAFETY: on arm64 a register and the corresponding arrays are 16 bytes,
// and all bit patterns are valid. Both input and output use native lane order.
pub fn vmudh(a: Lanes, b: Lanes) -> Product {
    unsafe {
        let x = transmute::<Lanes, __m128i>(a);
        let y = transmute::<Lanes, __m128i>(b);
        let m = _mm_mullo_epi16(x, y);
        let h = _mm_mulhi_epi16(x, y);
        let d = _mm_packs_epi32(_mm_unpacklo_epi16(m, h), _mm_unpackhi_epi16(m, h));
        (
            transmute::<__m128i, Lanes>(m),
            transmute::<__m128i, Lanes>(h),
            transmute::<__m128i, Lanes>(d),
        )
    }
}

pub fn unsigned_high(a: [u16; 8], b: [u16; 8]) -> [u16; 8] {
    unsafe {
        transmute::<__m128i, [u16; 8]>(_mm_mulhi_epu16(
            transmute::<[u16; 8], __m128i>(a),
            transmute::<[u16; 8], __m128i>(b),
        ))
    }
}

pub fn shuffle(a: [u8; 16], mask: [u8; 16]) -> [u8; 16] {
    unsafe {
        transmute::<__m128i, [u8; 16]>(_mm_shuffle_epi8(
            transmute::<[u8; 16], __m128i>(a),
            transmute::<[u8; 16], __m128i>(mask),
        ))
    }
}
