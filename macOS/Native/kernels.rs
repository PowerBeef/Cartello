//! Fixed arm64 templates shared by all translated memory and floating-point
//! instructions. Only the registered JIT writer can install them, once per
//! worker, outside the replaceable integer slots. No guest addresses or
//! untrusted opcode bits are embedded in these templates.
pub const WORDS: usize = 3072;
const RET: u32 = 0xd65f03c0;
const MEM_STRIDE: usize = 8;
const FP_STRIDE: usize = 24;
const FP_BASE: usize = MEMORY.len() * 16 * MEM_STRIDE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Memory {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    U64,
    Lwl,
    Lwr,
    Ldl,
    Ldr,
    Store8,
    Store16,
    Store32,
    Store64,
    Swl,
    Swr,
    Sdl,
    Sdr,
}
use Memory::*;
const MEMORY: [Memory; 19] = [
    I8, U8, I16, U16, I32, U32, U64, Lwl, Lwr, Ldl, Ldr, Store8, Store16, Store32, Store64, Swl,
    Swr, Sdl, Sdr,
];

impl Memory {
    pub fn width(self) -> u64 {
        match self {
            I8 | U8 | Store8 => 1,
            I16 | U16 | Store16 => 2,
            I32 | U32 | Store32 | Lwl | Lwr | Swl | Swr => 4,
            U64 | Store64 | Ldl | Ldr | Sdl | Sdr => 8,
        }
    }
    pub fn store(self) -> bool {
        (self as u8) >= Store8 as u8
    }

    fn partial(self) -> bool {
        matches!(self, Lwl | Lwr | Ldl | Ldr | Swl | Swr | Sdl | Sdr)
    }

    // Merge instructions translate a byte first, even though they operate
    // on its containing word. This also selects the correct reverse lane.
    pub fn alignment(self) -> u64 {
        if self.partial() { 1 } else { self.width() }
    }

    // Read the aligned word into x2. BFI/BFXIL transfers a contiguous
    // field between x2 and x1 without clobbering the untouched bytes.
    fn emit_partial(self, lane: usize, dst: &mut [u32]) {
        let width = self.width() as usize;
        let double = width == 8;
        let imm = ((lane / width) as u32) << 10;
        let left = matches!(self, Lwl | Ldl | Swl | Sdl);
        let n = lane % width;
        let shift = (8 * if left { n } else { width - 1 - n }) as u32;
        let bits = (8 * width) as u32;
        let (immr, imms) = if left != self.store() {
            (shift.wrapping_neg() & 63, bits - shift - 1)
        } else {
            (shift, bits - 1)
        };
        let bfm = 0xb3400000 | immr << 16 | imms << 10;
        let mut at = 0;
        let mut emit = |insn| {
            dst[at] = insn;
            at += 1;
        };
        emit(if double { 0xf9400002 } else { 0xb9400002 } | imm);
        if double {
            emit(0x93c28042);
        } // ror x2,x2,#32
        if self.store() {
            emit(bfm | 0x22); // x2 <- x1
            if double {
                emit(0x93c28042);
            }
            emit(if double { 0xf9000002 } else { 0xb9000002 } | imm);
            emit(0xaa1f03e0);
        } else {
            emit(bfm | 0x41); // x1 <- x2
            // Only a load that writes bit 31 sign-extends a word.
            emit(if !double && (left || shift == 0) {
                0x93407c20
            } else {
                0xaa0103e0
            });
        }
        emit(RET);
    }

    fn offset(self, lane: usize) -> usize {
        (self as usize * 16 + lane) * MEM_STRIDE
    }

    // x0 points to exactly four native-endian cache words. x1 is store data.
    // Addressing is a constant scaled immediate. An aligned transfer cannot
    // cross this line. Rotate doublewords because the high word comes first.
    fn emit(self, lane: usize, dst: &mut [u32]) {
        let width = self.width() as usize;
        if self.partial() {
            return self.emit_partial(lane, dst);
        }
        let offset = lane ^ 4usize.saturating_sub(width);
        let imm = ((offset / width) as u32) << 10;
        let word = match self {
            I8 => 0x39800000,
            U8 => 0x39400000,
            I16 => 0x79800000,
            U16 => 0x79400000,
            I32 => 0xb9800000,
            U32 => 0xb9400000,
            U64 => 0xf9400000,
            Store8 => 0x39000001,
            Store16 => 0x79000001,
            Store32 => 0xb9000001,
            Store64 => 0xf9000001,
            _ => unreachable!(),
        } | imm;
        match self {
            Store64 => dst[..4].copy_from_slice(&[0x93c18021, word, 0xaa1f03e0, RET]),
            U64 => dst[..3].copy_from_slice(&[word, 0x93c08000, RET]),
            op if op.store() => dst[..3].copy_from_slice(&[word, 0xaa1f03e0, RET]),
            _ => dst[..2].copy_from_slice(&[word, RET]),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Float {
    Add,
    Sub,
    Mul,
    Div,
    Sqrt,
    Abs,
    Neg,
    Convert,
    FromInt,
    ToInt,
    Compare,
}

const FLOATS: [Float; 11] = [
    Float::Add,
    Float::Sub,
    Float::Mul,
    Float::Div,
    Float::Sqrt,
    Float::Abs,
    Float::Neg,
    Float::Convert,
    Float::FromInt,
    Float::ToInt,
    Float::Compare,
];
// SPECIAL 24..31. Generate a two-register result and let the scheduler
// charge the issue interval before another guest instruction can observe it.
const HILO_BASE: usize = FP_BASE + 2 * FLOATS.len() * FP_STRIDE;
const HILO_STRIDE: usize = 12;
const _: () = assert!(HILO_BASE + 8 * HILO_STRIDE <= WORDS);

#[derive(Clone, Copy)]
#[repr(C)]
pub struct Product {
    pub lo: u64,
    pub hi: u64,
}

fn emit_hilo(index: usize, dst: &mut [u32]) {
    match index {
        // MULT consumes a full left operand and a signed 35-bit right
        // operand. Each half of the result is independently sign extended.
        0 => dst[..5].copy_from_slice(&[0x93408821, 0x9b017c00, 0x9360fc01, 0x93407c00, RET]),
        1 => dst[..4].copy_from_slice(&[0x9ba17c00, 0x9360fc01, 0x93407c00, RET]),
        4 | 5 => {
            let high = if index == 4 { 0x9b417c02 } else { 0x9bc17c02 }; // smulh / umulh
            dst[..4].copy_from_slice(&[high, 0x9b017c00, 0xaa0203e1, RET]);
        }
        2 | 3 | 6 | 7 => {
            let wide = index >= 4;
            let sf = u32::from(wide) << 31;
            let signed = index & 1 == 0;
            // ARM's division by zero gives zero, so MSUB already leaves
            // the dividend in the remainder. Replace just the quotient.
            dst[0] = sf | if signed { 0x1ac10c02 } else { 0x1ac10802 };
            dst[1] = sf | 0x1b018043; // msub r3,r2,r1,r0
            dst[2] = sf | 0x35000081; // cbnz r1,+16
            dst[3] = sf | 0x7100001f; // cmp r0,0
            dst[4] = sf | 0x12800002; // mov r2,-1
            dst[5] = if signed { sf | 0x5a82a442 } else { 0xd503201f }; // cneg r2,r2,lt
            dst[6] = if wide { 0xaa0203e0 } else { 0x93407c40 };
            dst[7] = if wide { 0xaa0303e1 } else { 0x93407c61 };
            dst[8] = RET;
        }
        _ => unreachable!(),
    }
}

impl Bank<'_> {
    #[inline]
    pub fn hilo(self, index: usize, a: u64, b: u64) -> Product {
        assert!(index < 8);
        let code = &self.0[HILO_BASE + index * HILO_STRIDE] as *const u32;
        let run = unsafe {
            std::mem::transmute::<*const u32, unsafe extern "C" fn(u64, u64) -> Product>(code)
        };
        unsafe { run(a, b) }
    }
}

impl Float {
    fn offset(self, double: bool) -> usize {
        FP_BASE + (self as usize * 2 + double as usize) * FP_STRIDE
    }

    // x0,x1 are raw operands. x2 is constructed only from the low two
    // bits of guest FCSR. x3,x4 save the host FP environment. x5 avoids
    // redundant FPCR writes when the *entire* host mode already matches.
    fn emit(self, double: bool, dst: &mut [u32]) {
        use Float::*;
        let mut at = 0;
        let mut emit = |insn| {
            dst[at] = insn;
            at += 1;
        };
        let precision = u32::from(double) << 22;
        emit(0xd53b4403); // mrs x3,fpcr
        emit(0xd53b4424); // mrs x4,fpsr
        emit(0xca020065); // eor x5,x3,x2
        emit(0xb4000045); // cbz x5,+8
        emit(0xd51b4402); // msr fpcr,x2
        emit(0xd51b443f); // msr fpsr,xzr
        if self != FromInt {
            emit(if double { 0x9e670000 } else { 0x1e270000 }); // fmov d0,x0 or s0,w0
        }
        if matches!(self, Add | Sub | Mul | Div | Compare) {
            emit(if double { 0x9e670021 } else { 0x1e270021 });
        }
        match self {
            Add => emit(0x1e212800 | precision),
            Sub => emit(0x1e213800 | precision),
            Mul => emit(0x1e210800 | precision),
            Div => emit(0x1e211800 | precision),
            Sqrt => emit(0x1e21c000 | precision),
            Abs => emit(0x1e20c000 | precision),
            Neg => emit(0x1e214000 | precision),
            Convert => emit(if double { 0x1e624000 } else { 0x1e22c000 }),
            FromInt => emit(0x9e220000 | precision), // scvtf
            ToInt => {
                emit(0x1e274000 | precision); // frintx records inexact
                emit(0x9e380000 | precision); // fcvtzs x0, rounded integral value
            }
            Compare => {
                emit(0x1e212000 | precision); // fcmp
                emit(0xd53b4200); // mrs x0,nzcv
            }
        }
        if !matches!(self, ToInt | Compare) {
            emit(if double ^ (self == Convert) {
                0x9e660000
            } else {
                0x1e260000
            });
        }
        emit(0xd53b4421); // mrs x1,fpsr
        emit(0xd51b4424); // msr fpsr,x4
        emit(0xb4000045); // cbz x5,+8
        emit(0xd51b4403); // msr fpcr,x3
        emit(RET);
    }
}

/// # Safety
/// The allowlisted publisher supplies the first WORDS words of a new,
/// exclusively writable mapping. No worker may execute it during installation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cartello_emit_kernels(out: *mut [u32; WORDS], length: usize) -> bool {
    if out.is_null() || length != WORDS {
        return false;
    }
    let dst = unsafe { &mut *out };
    dst.fill(0xd4200000); // brk in all padding and undefined slots
    for op in MEMORY {
        for lane in (0..16).step_by(op.alignment() as usize) {
            let at = op.offset(lane);
            op.emit(lane, &mut dst[at..at + MEM_STRIDE]);
        }
    }
    for index in 0..8 {
        let at = HILO_BASE + index * HILO_STRIDE;
        emit_hilo(index, &mut dst[at..at + HILO_STRIDE]);
    }
    for op in FLOATS {
        for double in [false, true] {
            let at = op.offset(double);
            op.emit(double, &mut dst[at..at + FP_STRIDE]);
        }
    }
    true
}

#[derive(Clone, Copy)]
pub struct Bank<'a>(&'a [u32; WORDS]);

#[repr(C)]
struct ResultBits {
    value: u64,
    flags: u64,
}

impl<'a> Bank<'a> {
    /// # Safety
    /// The published allocation must contain the verified, immutable
    /// templates and remain mapped for the entire lifetime of the bank.
    pub unsafe fn published(address: *const [u32; WORDS]) -> Self {
        Self(unsafe { address.as_ref() }.expect("kernel publication failed"))
    }

    #[inline]
    pub fn transfer(self, op: Memory, words: &mut [u32; 4], lane: usize, data: u64) -> u64 {
        assert!(lane < 16 && lane & (op.alignment() as usize - 1) == 0);
        let code = &self.0[op.offset(lane)] as *const u32;
        // Only the validated lane and operation choose a template. The only
        // address seen by that template is a scoped cache payload borrow.
        let run = unsafe {
            std::mem::transmute::<*const u32, unsafe extern "C" fn(*mut [u32; 4], u64) -> u64>(code)
        };
        unsafe { run(words, data) }
    }

    #[inline]
    pub fn fp(self, op: Float, double: bool, mode: u32, a: u64, b: u64) -> (u64, u32) {
        let control = [0u64, 3, 1, 2][(mode & 3) as usize] << 22;
        let code = &self.0[op.offset(double)] as *const u32;
        let run = unsafe {
            std::mem::transmute::<*const u32, unsafe extern "C" fn(u64, u64, u64) -> ResultBits>(
                code,
            )
        };
        let result = unsafe { run(a, b, control) };
        // ARM IOC..IXC -> reversed MIPS Invalid..Inexact Cause.
        (
            result.value,
            ((result.flags as u32) & 31).reverse_bits() >> 15,
        )
    }
}

#[cfg(cartello_probe)]
#[unsafe(no_mangle)]
unsafe extern "C" fn cartello_check_kernels(address: *const [u32; WORDS]) -> bool {
    let bank = unsafe { Bank::published(address) };
    for op in MEMORY {
        let size = op.width() as usize;
        for lane in (0..16).step_by(op.alignment() as usize) {
            let mut words = [0x80ff1234u32, 0xfedcba98, 0x01234567, 0x99887766];
            let mut bytes = [0; 16];
            for (word, dst) in words.iter().zip(bytes.chunks_exact_mut(4)) {
                dst.copy_from_slice(&word.to_be_bytes());
            }
            let data = 0x77334455fe0099ddu64;
            let actual = bank.transfer(op, &mut words, lane, data);
            if op.partial() {
                // Independent big-endian byte oracle. Test all 16 offsets,
                // including full-width replacements and partial LWR upper bits.
                let within = lane % size;
                let (mem, reg, count) = if matches!(op, Lwl | Ldl | Swl | Sdl) {
                    (lane, 8 - size, size - within)
                } else {
                    (lane - within, 7 - within, within + 1)
                };
                let mut gpr = data.to_be_bytes();
                if op.store() {
                    bytes[mem..mem + count].copy_from_slice(&gpr[reg..reg + count]);
                    assert_eq!(actual, 0);
                } else {
                    gpr[reg..reg + count].copy_from_slice(&bytes[mem..mem + count]);
                    if size == 4 && reg == 4 {
                        let sign = if gpr[4] & 128 != 0 { 255 } else { 0 };
                        gpr[..4].fill(sign);
                    }
                    assert_eq!(actual, u64::from_be_bytes(gpr), "{op:?} lane={lane}");
                }
            } else if op.store() {
                bytes[lane..lane + size].copy_from_slice(&data.to_be_bytes()[8 - size..]);
                assert_eq!(actual, 0);
            } else {
                let mut expected = [0u8; 8];
                if matches!(op, I8 | I16 | I32) && bytes[lane] & 128 != 0 {
                    expected.fill(255);
                }
                expected[8 - size..].copy_from_slice(&bytes[lane..lane + size]);
                assert_eq!(actual, u64::from_be_bytes(expected));
            }
            for (word, expected) in words.iter().zip(bytes.chunks_exact(4)) {
                assert_eq!(word.to_be_bytes(), expected);
            }
        }
    }
    let limits = [
        0,
        1,
        u64::MAX,
        0x7fffffff,
        0x80000000,
        0x400000001,
        0xfffffff800000002,
        1 << 63,
        (1 << 63) - 1,
        0x1234567887654321,
    ];
    for index in 0..8 {
        for a in limits {
            for b in limits {
                let extend = |x: u64| x as i32 as u64;
                let (lo, hi) = match index {
                    0 | 1 => {
                        let v = if index == 0 {
                            a.wrapping_mul(((b as i64) << 29 >> 29) as u64)
                        } else {
                            (a as u32 as u64) * (b as u32 as u64)
                        };
                        (extend(v), extend(v >> 32))
                    }
                    4 | 5 => {
                        let v = if index == 4 {
                            ((a as i64 as i128) * (b as i64 as i128)) as u128
                        } else {
                            u128::from(a) * u128::from(b)
                        };
                        (v as u64, (v >> 64) as u64)
                    }
                    _ => {
                        // Independent wider arithmetic also represents MIN/-1.
                        let operand = |v: u64| match index {
                            2 => v as i32 as i128,
                            3 => v as u32 as i128,
                            6 => v as i64 as i128,
                            _ => i128::from(v),
                        };
                        let (x, y) = (operand(a), operand(b));
                        let (q, r) = if y == 0 {
                            (if x < 0 { 1 } else { -1 }, x)
                        } else {
                            (x / y, x % y)
                        };
                        if index < 4 {
                            (extend(q as u64), extend(r as u64))
                        } else {
                            (q as u64, r as u64)
                        }
                    }
                };
                let p = bank.hilo(index, a, b);
                assert_eq!((p.lo, p.hi), (lo, hi), "HI/LO {index} {a:#x} {b:#x}");
            }
        }
    }
    use Float::*;
    let read_env = || {
        let (c, s): (u64, u64);
        unsafe {
            std::arch::asm!("mrs {},fpcr","mrs {},fpsr",out(reg)c,out(reg)s,options(nostack))
        };
        (c, s)
    };
    let set_env = |(c, s): (u64, u64)| unsafe {
        std::arch::asm!("msr fpcr,{}","msr fpsr,{}",in(reg)c,in(reg)s,options(nostack))
    };
    let original = read_env();
    for env in [(0, 0), ((1 << 24) | (1 << 25) | (2 << 22), 0x0800001f)] {
        set_env(env);
        let saved = read_env();
        for double in [false, true] {
            let bits = |v: f64| {
                if double {
                    v.to_bits()
                } else {
                    u64::from((v as f32).to_bits())
                }
            };
            for mode in 0..4 {
                for (op, a, b, result, flags) in [
                    (Add, bits(2.), bits(3.), bits(5.), 0),
                    (Sub, bits(2.), bits(3.), bits(-1.), 0),
                    (Mul, bits(2.), bits(3.), bits(6.), 0),
                    (Div, bits(2.), bits(-0.), bits(f64::NEG_INFINITY), 1 << 15),
                    (Sqrt, bits(9.), 0, bits(3.), 0),
                    (Abs, bits(-0.), 0, bits(0.), 0),
                    (Neg, bits(0.), 0, bits(-0.), 0),
                    (
                        Convert,
                        bits(-1.5),
                        0,
                        if double {
                            0xbfc00000
                        } else {
                            0xbff8000000000000
                        },
                        0,
                    ),
                    (FromInt, (-7i64) as u64, 0, bits(-7.), 0),
                    (
                        ToInt,
                        bits(-1.5),
                        0,
                        [-2i64, -1, -1, -2][mode] as u64,
                        1 << 12,
                    ),
                    (Compare, bits(-2.), bits(3.), 0x80000000, 0),
                    (Compare, bits(3.), bits(3.), 0x60000000, 0),
                    (
                        Add,
                        bits(1.),
                        if double {
                            0x3ca0000000000000
                        } else {
                            0x33800000
                        },
                        bits(1.) + u64::from(mode == 2),
                        1 << 12,
                    ),
                ] {
                    let output = bank.fp(op, double, mode as u32, a, b);
                    assert_eq!(read_env(), saved);
                    assert_eq!(
                        output,
                        (result, flags),
                        "{op:?} double={double} mode={mode}"
                    );
                }
            }
        }
    }
    set_env(original);
    true
}

#[cfg(test)]
#[test]
fn publication_size_and_padding() {
    let mut words = [0; WORDS];
    unsafe {
        assert!(!cartello_emit_kernels(&mut words, WORDS - 1));
        assert!(!cartello_emit_kernels(std::ptr::null_mut(), WORDS));
        assert!(cartello_emit_kernels(&mut words, WORDS));
    }
    for op in MEMORY {
        for lane in 0..16 {
            let start = op.offset(lane);
            assert_eq!(
                words[start..start + MEM_STRIDE].contains(&RET),
                lane % op.alignment() as usize == 0
            );
        }
    }
    for op in FLOATS {
        for double in [false, true] {
            let start = op.offset(double);
            assert!(words[start..start + FP_STRIDE].contains(&RET));
        }
    }
}
