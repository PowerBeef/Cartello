//! Native RSP issue rules. Masks use bits 0..31 for scalar registers
//! and 32..63 for vectors. Delay state stays with the shared interpreter.
#[derive(Clone, Copy, Default)]
struct Op {
    read: u64,
    write: u64,
    latency: usize,
    vu: bool,
    load: bool,
    store: bool,
    solo: bool,
    controls: u8,
    pair_only: u64,
}

impl Op {
    fn decode(word: u32) -> Self {
        let op = word >> 26;
        let f = word & 63;
        let s = (word >> 21) & 31;
        let t = (word >> 16) & 31;
        let d = (word >> 11) & 31;
        let rs = 1u64 << s;
        let rt = 1u64 << t;
        let rd = 1u64 << d;
        let mut a = Self {
            latency: 1,
            ..Default::default()
        };
        (a.read, a.write) = match op {
            0 => match f {
                0 | 2 | 3 => (rt, rd),
                8 => (rs, 0),
                9 => (rs, rd),
                13 => {
                    a.solo = true;
                    (0, 0)
                }
                _ => (rs | rt, rd),
            },
            1 => (rs, if t & 16 != 0 { 1 << 31 } else { 0 }),
            2 => (0, 0),
            3 => (0, 1 << 31),
            4 | 5 => (rs | rt, 0),
            6 | 7 => (rs, 0),
            15 => (0, rt),
            18 if s >= 16 => {
                a.vu = true;
                a.latency = 4;
                let dest = 1u64 << (32 + ((word >> 6) & 31));
                // VCO, VCC, VCE. CFC2/CTC2 cannot pair with an access
                // to the same flags, even a VU read such as VMRG.
                a.controls = match f {
                    0x10 | 0x11 | 0x14 | 0x15 => 1,
                    0x20..=0x23 | 0x27 => 3,
                    0x24..=0x26 => 7,
                    _ => 0,
                };
                // For single-lane opcodes the second-slot detector
                // sees the element field as an extra source register.
                // This is not a register dependency on later clocks.
                if (0x30..=0x37).contains(&f) {
                    a.pair_only = rd << 32;
                }
                match f {
                    0x37 | 0x3f => (0, 0), // VNOP / VNULL
                    0x1d => (0, dest),     // VSAR
                    0x30..=0x36 => (rt << 32, dest),
                    _ => ((rt | rd) << 32, dest),
                }
            }
            16 | 18 => {
                a.load = true;
                a.store = true;
                a.solo = op == 16;
                if op == 18 && matches!(s, 2 | 6) {
                    a.controls = 1 << (d & 3).min(2);
                }
                match (op, s) {
                    (18, 4) => {
                        a.latency = 4;
                        (rt, rd << 32)
                    }
                    (_, 4 | 6) => (rt, 0),
                    _ => {
                        a.latency = 3;
                        (if (op, s) == (18, 0) { rd << 32 } else { 0 }, rt)
                    }
                }
            }
            32..=37 => {
                a.load = true;
                a.latency = 3;
                (rs, rt)
            }
            40..=43 => {
                a.store = true;
                (rs | rt, 0)
            }
            50 | 58 => {
                // LTV/STV cover a group of eight vector registers.
                let v = if d == 11 {
                    0xffu64 << (32 + (t & 24))
                } else {
                    rt << 32
                };
                if op == 50 {
                    a.load = true;
                    a.latency = 4;
                    (rs, v)
                } else {
                    a.store = true;
                    (rs | v, 0)
                }
            }
            _ => (rs, rt),
        };
        a.write &= !1;
        a
    }
}

#[derive(Default)]
pub struct Pipeline {
    blocked: [u64; 3],
    loads: u8,
    bubble: bool,
    target: bool,
}

impl Pipeline {
    fn ready(&self, a: Op) -> bool {
        self.blocked[0] & a.read == 0 && !(a.store && self.loads & 2 != 0)
    }

    pub fn idle(&mut self) {
        self.blocked = [self.blocked[1], self.blocked[2], 0];
        self.loads = (self.loads << 1) & 3;
    }

    fn produced(&mut self, a: Op) {
        for (i, mask) in self.blocked.iter_mut().enumerate() {
            *mask &= !a.write;
            if i + 1 < a.latency {
                *mask |= a.write;
            }
        }
        self.loads |= u8::from(a.load);
    }

    // A pair is selected before testing availability. An interlock
    // on the second op holds the first and its side effects as well.
    #[cfg(test)]
    fn issue(&mut self, word: u32, partner: Option<u32>, pc: u32, delay: bool) -> usize {
        self.tick(word, partner, pc, delay, [true; 2])
    }
    pub fn tick(
        &mut self,
        word: u32,
        partner: Option<u32>,
        pc: u32,
        delay: bool,
        available: [bool; 2],
    ) -> usize {
        if std::mem::take(&mut self.bubble) {
            self.idle();
            return 0;
        }
        let a = Op::decode(word);
        let b = partner.map(Op::decode).filter(|b| {
            !delay
                && !(self.target && pc & 4 != 0)
                && a.vu != b.vu
                && !a.solo
                && !b.solo
                && a.write & (b.read | b.write | b.pair_only) == 0
                && a.controls & b.controls == 0
        });
        if !available[0] || !self.ready(a) || b.is_some_and(|op| !available[1] || !self.ready(op)) {
            self.idle();
            return 0;
        }
        self.bubble = delay;
        self.target = delay;
        self.idle();
        self.produced(a);
        if let Some(b) = b {
            self.produced(b);
            2
        } else {
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dependencies_across_yields_and_pair_hazards() {
        let mut pipe = Pipeline::default();
        for op in [0x40010000, 0x48010000, 0x8c010000] {
            assert_eq!(pipe.issue(op, None, 0, false), 1);
            for _ in 0..2 {
                assert_eq!(pipe.issue(0x24220001, None, 4, false), 0);
            }
            assert_eq!(pipe.issue(0x24220001, None, 4, false), 1);
        }
        let vxor = 0x4a0210ec; // v3 <- v2 xor v2
        assert_eq!(pipe.issue(0x24010001, Some(vxor), 0, false), 2);
        for _ in 0..3 {
            assert_eq!(pipe.issue(0x48011800, None, 8, false), 0);
        }
        assert_eq!(pipe.issue(0x48011800, None, 8, false), 1);
        let mut pipe = Pipeline::default();
        assert_eq!(pipe.issue(vxor, Some(0x48011800), 0, false), 1);
        assert_eq!(pipe.issue(0, Some(vxor), 4, true), 1);
        assert_eq!(pipe.issue(0, Some(vxor), 12, false), 0);
        assert_eq!(pipe.issue(0, Some(vxor), 12, false), 1);
        assert_eq!(pipe.issue(0, Some(vxor), 16, false), 2);
    }

    #[test]
    fn stalls_are_atomic_and_controls_are_independent() {
        let mut p = Pipeline::default();
        let set3 = 0x4a0210ec; // VXOR v3,v2,v2
        let use3 = 0x4a03112c;
        assert_eq!(p.issue(set3, None, 0, false), 1);
        for _ in 0..3 {
            assert_eq!(p.issue(0x24010001, Some(use3), 4, false), 0);
        }
        assert_eq!(p.issue(0x24010001, Some(use3), 4, false), 2);
        assert_eq!(p.tick(set3, Some(0x8c010000), 12, false, [true, false]), 0);
        assert_eq!(p.tick(set3, Some(0x8c010000), 12, false, [true, true]), 2);
        let pair = |a, b| Pipeline::default().issue(a, Some(b), 0, false);
        assert_eq!(pair(0x48c10000, 0x4a000010), 1); // CTC2 VCO and VADD
        assert_eq!(pair(0x48c10800, 0x4a000010), 2);
        assert_eq!(pair(0x4a000027, 0x48410800), 1); // VMRG and CFC2 VCC
        assert_eq!(pair(0x4a00002c, 0x48410800), 2);
        // MTC2 v4, followed by VRCP with matching element field.
        assert_eq!(pair(0x48812000, 0x4a022070), 1);
        assert_eq!(pair(0x48812000, 0x4a026070), 2);
        assert_eq!(pair(0x4a022070, 0x48812000), 2);
    }

    #[test]
    fn store_port_and_vector_groups() {
        let mut pipe = Pipeline::default();
        assert_eq!(pipe.issue(0x8c010000, None, 0, false), 1);
        assert_eq!(pipe.issue(0, None, 4, false), 1);
        assert_eq!(pipe.issue(0xac020000, None, 8, false), 0);
        assert_eq!(pipe.issue(0xac020000, None, 8, false), 1);
        assert_eq!(Op::decode(0xc80a5800).write, 0xff << 40);
        assert_eq!(Op::decode(0xe80e5800).read >> 32, 0xff00);
        assert_eq!(Op::decode(0x8c000000).write, 0);
    }
}
