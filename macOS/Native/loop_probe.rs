//! Small mixed-execution exercise. It uses injected issue costs and two
//! physical code lines, not the hardware TLB or full cache timing model.
use super::clock::{CPU, Clock};
use super::decode;

unsafe extern "C" {
    fn cartello_dispatch_alu(gpr: &mut [u64; 32], word: u32) -> bool;
}

const BASE: u64 = 0xffff_ffff_8000_1000;
const DATA: u64 = 0xffff_ffff_8000_2000;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Branch {
    origin: u64,
    target: u64,
}

#[derive(Debug, Clone, PartialEq)]
struct Frame {
    pc: u64,
    branch: Option<Branch>,
    clock: Clock,
    regs: [u64; 32],
    word: u32,
    writes: usize,
    retired: usize,
}

#[derive(Debug, PartialEq)]
enum Exit {
    Deadline,
    Complete,
    Unsupported,
    Address { epc: u64, bd: bool, bad: u64 },
    Publication,
}

#[derive(Clone)]
struct Code {
    ram: [[u32; 8]; 2],
    line: Option<(usize, [u32; 8])>,
    mapping: usize,
}

impl Code {
    fn fetch(&mut self, pc: u64) -> Option<u32> {
        let offset = pc.checked_sub(BASE)?;
        if offset >= 32 || offset & 3 != 0 {
            return None;
        }
        let tag = self.mapping;
        if self.line.is_none_or(|line| line.0 != tag) {
            self.line = Some((tag, self.ram[tag]));
        }
        Some(self.line?.1[offset as usize / 4])
    }
}

impl Frame {
    fn start(count: u64) -> Self {
        let mut regs = [0; 32];
        regs[2] = count;
        regs[4] = DATA;
        regs[5] = DATA;
        Self {
            pc: BASE,
            branch: None,
            clock: Clock::default(),
            regs,
            word: 0x7fffffff,
            writes: 0,
            retired: 0,
        }
    }

    fn address_error(&self, bad: u64) -> Exit {
        Exit::Address {
            epc: self.branch.map_or(self.pc, |b| b.origin),
            bd: self.branch.is_some(),
            bad,
        }
    }

    fn run(&mut self, code: &mut Code, end: u64, native: bool) -> Exit {
        loop {
            if self.pc == BASE + 20 {
                return Exit::Complete;
            }
            // Stop before touching a new instruction or issuing its transfer.
            if self.clock.now + CPU > end {
                return Exit::Deadline;
            }
            let Some(word) = code.fetch(self.pc) else {
                return Exit::Unsupported;
            };
            let rs = ((word >> 21) & 31) as usize;
            let rt = ((word >> 16) & 31) as usize;
            let address = self.regs[rs].wrapping_add_signed(word as i16 as i64);
            let mut next = self.branch.map_or(self.pc + 4, |b| b.target);
            let mut branch = None;
            match word >> 26 {
                0x23 => {
                    if address != DATA {
                        return self.address_error(address);
                    }
                    if rt != 0 {
                        self.regs[rt] = self.word as i32 as u64;
                    }
                }
                0x2b => {
                    if address != DATA {
                        return self.address_error(address);
                    }
                    self.word = self.regs[rt] as u32;
                    self.writes += 1;
                }
                0x09 => {
                    if native {
                        // This leaf returns to the precise scheduler before any
                        // control transfer, helper, memory operation or deadline.
                        if decode(word).is_none()
                            || !unsafe { cartello_dispatch_alu(&mut self.regs, word) }
                        {
                            return Exit::Publication;
                        }
                    } else if rt != 0 {
                        self.regs[rt] = address as i32 as u64;
                    }
                }
                op @ (5 | 21) if self.branch.is_none() => {
                    let taken = self.regs[rs] != self.regs[rt];
                    if !taken && op == 21 {
                        next += 4;
                    } else {
                        let target = if taken {
                            next.wrapping_add_signed((word as i16 as i64) * 4)
                        } else {
                            next + 4
                        };
                        branch = Some(Branch {
                            origin: self.pc,
                            target,
                        });
                    }
                }
                _ => return Exit::Unsupported,
            }
            self.clock.advance(self.clock.now + CPU);
            self.pc = next;
            self.branch = branch;
            self.retired += 1;
        }
    }
}

fn exercise(native: bool) -> bool {
    for likely in [false, true] {
        for count in [1u64, 2, 3, 17] {
            // LW r1,0(r4) / ADDIU r1,1 / ADDIU r2,-1 / BNE(L) / SW r1,0(r5)
            let mut line = [
                0x8c810000, 0x24210001, 0x2442ffff, 0x1440fffc, 0xaca10000, 0, 0, 0,
            ];
            if likely {
                line[3] |= 1 << 30;
            }
            let mut code = Code {
                ram: [line, line],
                mapping: 0,
                line: None,
            };
            let mut frame = Frame::start(count);
            let mut scalar = frame.clone();
            let mut other = code.clone();
            let retired = count * 5 - likely as u64;
            for index in 0..=retired {
                let at = index * CPU;
                let exit = frame.run(&mut code, at, native);
                let slow = scalar.run(&mut other, at, false);
                let wanted = if index == retired {
                    Exit::Complete
                } else {
                    Exit::Deadline
                };
                if exit != wanted
                    || slow != exit
                    || scalar != frame
                    || frame.retired as u64 != index
                {
                    eprintln!("retirement {index}, pc {:#x}, exit {exit:?}", frame.pc);
                    return false;
                }
            }
            let writes = count - likely as u64;
            if frame.word != 0x7fff_ffff + writes as u32
                || frame.writes as u64 != writes
                || frame.clock.now != retired * CPU
            {
                return false;
            }
        }
    }
    let line = [
        0x8c810000, 0x24210001, 0x2442ffff, 0x1440fffc, 0xaca10000, 0, 0, 0,
    ];
    let mut code = Code {
        ram: [line, line],
        mapping: 0,
        line: None,
    };
    let mut frame = Frame::start(2);
    frame.clock.write_compare(2);
    frame.regs[5] += 2;
    if frame.run(&mut code, 8, native) != Exit::Deadline
        || !frame.clock.ip7
        || frame.branch.map(|b| b.origin) != Some(BASE + 12)
        || frame.writes != 0
    {
        return false;
    }
    let saved = frame.clone();
    if frame.run(&mut code, 10, native)
        != (Exit::Address {
            epc: BASE + 12,
            bd: true,
            bad: DATA + 2,
        })
        || frame != saved
    {
        return false;
    }
    frame.regs[5] = DATA;
    if frame.run(&mut code, 10, native) != Exit::Deadline || frame.writes != 1 || frame.pc != BASE {
        return false;
    }
    // Backing-store edits stay hidden until line replacement. A remap must
    // expose the new physical line immediately.
    code.ram[0][1] = 0x24210005;
    code.ram[1][1] = 0x24210008;
    for (tag, invalidate, delta) in [(0, false, 1u32), (0, true, 5), (1, false, 8)] {
        code.mapping = tag;
        if invalidate {
            code.line = None;
        }
        let mut single = Frame::start(1);
        if single.run(&mut code, 10, native) != Exit::Complete
            || single.word != 0x7fff_ffff + delta
            || single.writes != 1
        {
            return false;
        }
    }
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn cartello_check_loop(native: bool) -> bool {
    exercise(native)
}
