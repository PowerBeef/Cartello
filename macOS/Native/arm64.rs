//! Register blocks with at most one terminal instruction. Guest targets are returned as data. They never select a host branch.
//! The scheduler must supply an already fetched, guarded line and a safe issue budget.
#[cfg(cartello_probe)]
#[allow(dead_code)] // The standalone service exercises only the CPU clock.
mod clock;
#[cfg(cartello_probe)]
mod loop_probe;

#[path = "kernels.rs"]
#[cfg_attr(test, allow(dead_code))]
pub mod kernels;

pub const MAX_GUEST: usize = 8;
// Seven SRAVs (six host words each) followed by checked 32-bit
// arithmetic (eight words) plus the result and return.
pub const MAX_NATIVE: usize = 6 * (MAX_GUEST - 1) + 10;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Exit {
    Next,
    Overflow,
    Trap,
    Branch { likely: bool, link: bool },
    Jump { indirect: bool, link: u32 },
}

#[derive(Clone, Copy)]
enum Predicate {
    Eq,
    Ne,
    Lt,
    Ge,
    Le,
    Gt,
    Lo,
    Hs,
}

fn trap_condition(code: u32) -> Option<Predicate> {
    use Predicate::*;
    Some(match code {
        0 => Ge,
        1 => Hs,
        2 => Lt,
        3 => Lo,
        4 => Eq,
        6 => Ne,
        _ => return None,
    })
}

#[derive(Clone, Copy)]
enum Kind {
    Add32,
    Sub32,
    Add64,
    Sub64,
    And,
    Or,
    Xor,
    Nor,
    Slt,
    Sltu,
    Lui,
    Sll,
    Srl,
    Sra,
    Test(Predicate),
    Target,
    Dsll,
    Dsrl,
    Dsra,
}

#[derive(Clone, Copy)]
enum Operand {
    Reg(u32),
    Imm(i32),
}

#[derive(Clone, Copy)]
struct Op {
    kind: Kind,
    source: u32,
    dest: u32,
    rhs: Operand,
    exit: Exit,
}

fn decode(word: u32) -> Option<Op> {
    use Kind::*;
    use Operand::*;
    let rs = (word >> 21) & 31;
    let rt = (word >> 16) & 31;
    let rd = (word >> 11) & 31;
    let sa = (word >> 6) & 31;
    let f = word & 63;
    let signed = Imm(word as i16 as i32);
    let zero = Imm(word as u16 as i32);
    let op = word >> 26;
    let mut exit = Exit::Next;
    let (kind, rhs) = match op {
        2 | 3 => {
            exit = Exit::Jump {
                indirect: false,
                link: if op == 3 { 31 } else { 0 },
            };
            (Target, Imm(((word & 0x03ff_ffff) << 2) as i32))
        }
        0 if (f == 8 && rd == 0 || f == 9) && rt == 0 && sa == 0 => {
            exit = Exit::Jump {
                indirect: true,
                link: rd,
            };
            (Target, Reg(rs))
        }
        0 if (48..=54).contains(&f) => {
            exit = Exit::Trap;
            (Test(trap_condition(f - 48)?), Reg(rt))
        }
        1 if (8..=14).contains(&rt) => {
            exit = Exit::Trap;
            (Test(trap_condition(rt - 8)?), signed)
        }
        1 if matches!(rt, 0..=3 | 16..=19) => {
            exit = Exit::Branch {
                likely: rt & 2 != 0,
                link: rt & 16 != 0,
            };
            (
                Test(if rt & 1 == 0 {
                    Predicate::Lt
                } else {
                    Predicate::Ge
                }),
                Reg(0),
            )
        }
        4..=7 | 20..=23 => {
            exit = Exit::Branch {
                likely: op >= 20,
                link: false,
            };
            let cond = match op & 3 {
                0 => Predicate::Eq,
                1 => Predicate::Ne,
                2 if rt == 0 => Predicate::Le,
                3 if rt == 0 => Predicate::Gt,
                _ => return None,
            };
            (Test(cond), Reg(rt))
        }
        0 => {
            let (kind, source, rhs) = match f {
                0 | 2 | 3 | 56 | 58 | 59 | 60 | 62 | 63 if rs == 0 => {
                    let k = match f {
                        0 => Sll,
                        2 => Srl,
                        3 => Sra,
                        56 | 60 => Dsll,
                        58 | 62 => Dsrl,
                        _ => Dsra,
                    };
                    (k, rt, Imm((sa + if f >= 60 { 32 } else { 0 }) as i32))
                }
                4 | 6 | 7 | 20 | 22 | 23 if sa == 0 => {
                    let k = match f {
                        4 => Sll,
                        6 => Srl,
                        7 => Sra,
                        20 => Dsll,
                        22 => Dsrl,
                        _ => Dsra,
                    };
                    (k, rt, Reg(rs))
                }
                _ if sa == 0 => {
                    if matches!(f, 32 | 34 | 44 | 46) {
                        exit = Exit::Overflow;
                    }
                    let k = match f {
                        32 | 33 => Add32,
                        34 | 35 => Sub32,
                        36 => And,
                        37 => Or,
                        38 => Xor,
                        39 => Nor,
                        42 => Slt,
                        43 => Sltu,
                        44 | 45 => Add64,
                        46 | 47 => Sub64,
                        _ => return None,
                    };
                    (k, rs, Reg(rt))
                }
                _ => return None,
            };
            return Some(Op {
                kind,
                source,
                exit,
                dest: rd,
                rhs,
            });
        }
        8 | 24 => {
            exit = Exit::Overflow;
            (if op == 8 { Add32 } else { Add64 }, signed)
        }
        9 => (Add32, signed),
        10 => (Slt, signed),
        11 => (Sltu, signed),
        12 => (And, zero),
        13 => (Or, zero),
        14 => (Xor, zero),
        15 if rs == 0 => (Lui, zero),
        25 => (Add64, signed),
        _ => return None,
    };
    Some(Op {
        kind,
        source: rs,
        exit,
        dest: rt,
        rhs,
    })
}

#[cfg(any(test, cartello_native))]
#[inline]
pub fn classify(word: u32, wide: bool) -> Option<Exit> {
    use Kind::*;
    let op = decode(word)?;
    (wide || !matches!(op.kind, Add64 | Sub64 | Dsll | Dsrl | Dsra)).then_some(op.exit)
}

// x0 points at the 32 guest GPRs. X0 returns a target or a condition bit
// (overflow, trap, branch taken). Only the scheduler changes guest PC,
// raises faults or creates a link. No host branch depends on a guest address.
fn emit(input: &[u32], output: &mut [u32; MAX_NATIVE]) -> Option<usize> {
    use Kind::*;
    if input.is_empty() || input.len() > MAX_GUEST {
        return None;
    }
    let mut n = 0;
    let mut push = |insn| {
        output[n] = insn;
        n += 1;
    };
    let load = |guest: u32, reg: u32| {
        if guest == 0 {
            0xaa1f03e0 | reg
        } else {
            0xf9400000 | guest << 10 | reg
        }
    };
    for (i, &word) in input.iter().enumerate() {
        let op = decode(word)?;
        if op.exit != Exit::Next && i + 1 != input.len() {
            return None;
        }
        if op.dest == 0 && op.exit == Exit::Next {
            continue;
        }
        if matches!(op.kind, Target) {
            // Materialize the low 28 bits of a direct jump, or read the
            // full register before the scheduler writes a possibly aliased link.
            match op.rhs {
                Operand::Reg(rs) => push(load(rs, 0)),
                Operand::Imm(address) => {
                    push(0x52800000 | (address as u32 & 65535) << 5);
                    push(0x72a00000 | (address as u32 >> 16) << 5);
                }
            }
            push(0xd65f03c0);
            return Some(n);
        }
        if let (Lui, Operand::Imm(k)) = (op.kind, op.rhs) {
            push(0x52a00001 | (k as u32) << 5);
        } else {
            push(load(op.source, 1));
            push(match op.rhs {
                Operand::Reg(rt) => load(rt, 2),
                Operand::Imm(k) if k < 0 => 0x92800002 | (!k as u32) << 5,
                Operand::Imm(k) => 0xd2800002 | (k as u32) << 5,
            });
            if matches!(op.kind, Sra) && matches!(op.rhs, Operand::Reg(_)) {
                // VR4300 SRAV uses five shift bits but shifts the full
                // source before sign-extending the low word.
                push(0x12001042); // and w2,w2,#31
            }
            let flags = if op.exit == Exit::Overflow {
                1 << 29
            } else {
                0
            };
            let instruction = match op.kind {
                Test(cond) => {
                    push(0xeb02003f); // cmp x1,x2
                    push(match cond {
                        Predicate::Eq => 0x1a9f17e0,
                        Predicate::Ne => 0x1a9f07e0,
                        Predicate::Lt => 0x1a9fa7e0,
                        Predicate::Ge => 0x1a9fb7e0,
                        Predicate::Le => 0x1a9fc7e0,
                        Predicate::Gt => 0x1a9fd7e0,
                        Predicate::Lo => 0x1a9f27e0,
                        Predicate::Hs => 0x1a9f37e0,
                    }); // cset w0,cond
                    push(0xd65f03c0);
                    return Some(n);
                }
                Add32 => 0x0b020021 | flags,
                Sub32 => 0x4b020021 | flags,
                Add64 => 0x8b020021 | flags,
                Sub64 => 0xcb020021 | flags,
                And => 0x8a020021,
                Or | Nor => 0xaa020021,
                Xor => 0xca020021,
                Slt | Sltu => 0xeb02003f, // cmp x1, x2
                Sll => 0x1ac22021,
                Srl => 0x1ac22421,
                Dsll => 0x9ac22021,
                Dsrl => 0x9ac22421,
                Sra | Dsra => 0x9ac22821,
                Lui | Target => return None,
            };
            push(instruction);
            if op.exit == Exit::Overflow {
                push(0x54000067); // b.vc +12
                push(0x52800020); // mov w0,#1
                push(0xd65f03c0); // ret before any write, even for r0
                if op.dest == 0 {
                    continue;
                }
            }
        }
        match op.kind {
            Add32 | Sub32 | Sll | Srl | Sra | Lui => push(0x93407c21), // sxtw
            Nor => push(0xaa2103e1),                                   // mvn
            Slt => push(0x9a9fa7e1),                                   // cset lt
            Sltu => push(0x9a9f27e1),                                  // cset lo
            _ => {}
        }
        push(0xf9000001 | op.dest << 10);
    }
    push(0x52800000); // mov w0,#0
    push(0xd65f03c0);
    Some(n)
}

/// # Safety
/// The registered writer owns an immutable eight-word copy and a 52-word scratch buffer.
/// It must reject a zero return without publishing any bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cartello_emit_alu(
    words: *const [u32; MAX_GUEST],
    count: usize,
    out: *mut [u32; MAX_NATIVE],
) -> usize {
    if words.is_null() || out.is_null() || count > MAX_GUEST {
        return 0;
    }
    let copy = unsafe { *words };
    emit(&copy[..count], unsafe { &mut *out }).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_and_oversize_blocks_are_rejected() {
        let mut buf = [0; MAX_NATIVE];
        for op in 0..64 {
            let valid = matches!(op, 0..=15 | 20..=25);
            assert_eq!(emit(&[op << 26], &mut buf).is_some(), valid);
        }
        assert!(emit(&[0x3c20ffff], &mut buf).is_none());
        assert!(emit(&[0x2421ffff; 9], &mut buf).is_none());
        let mut longest = [0x0022_1807; MAX_GUEST];
        longest[7] = 0x2021_ffff;
        assert_eq!(emit(&longest, &mut buf), Some(MAX_NATIVE));
        assert_eq!(emit(&[0x2400ffff], &mut buf), Some(2));
        assert_eq!(buf[1], 0xd65f03c0);
        for word in [
            0x2021_0001,
            0x5022_0000,
            0x0022_0034,
            0x0fff_ffff,
            0x0020_0809,
        ] {
            assert!(emit(&[word, 0], &mut buf).is_none());
            assert!(emit(&[0, word], &mut buf).is_some());
        }
        for word in [0x6001_0001, 0x0022_182c, 0x0022_182e] {
            assert_eq!(classify(word, false), None);
            assert_eq!(classify(word, true), Some(Exit::Overflow));
        }
        for word in [
            0x1801_0000,
            0x040d_0000,
            0x0022_0035,
            0x0022_1847,
            0x0022_0008,
            0x0020_0049,
        ] {
            assert_eq!(classify(word, true), None);
        }
    }
}
