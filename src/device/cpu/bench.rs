//! Fixed-work VR4300 programs. Boot, allocation, hashing and assertions stay
//! outside the timer. Unit-test builds have no renderer or RDP fence waits.

use super::{device, init, run};
use device::{cache, cop0::*, memory, rdram, tlb};
use std::time::Instant;

const KSEG0: u64 = 0xffff_ffff_8000_0000;
const CODE: usize = 0x10000;
const DATA: usize = 0x20000;
const STOP: u32 = 63 << 26; // SD slot replaced only on this test device

fn map_page(d: &mut device::Device, index: u64, va: u64, pa: usize) {
    let regs = &mut d.cpu.cop0.regs;
    regs[COP0_ENTRYHI_REG] = (va & !0x1fff) | 0x42;
    regs[COP0_ENTRYLO0_REG] = ((pa as u64) >> 6) | (3 << 3) | 6;
    regs[COP0_ENTRYLO1_REG] = 0;
    tlb::write(d, index);
}

fn measure(name: &str, mapped_data: Option<u64>, body: &[u32], rounding: u32) {
    let mut d = device::Device::new(false);
    init(&mut d);
    cache::init(&mut d);
    memory::init(&mut d);
    rdram::init(&mut d).unwrap();
    d.cpu.instrs[(STOP >> 26) as usize] = |d, _| d.cpu.running = false;
    d.cpu.cop0.regs[COP0_STATUS_REG] = COP0_STATUS_CU1 | COP0_STATUS_FR;
    d.cpu.cop1.fgr[0] = 1.25f32.to_bits().into();
    d.cpu.cop1.fgr[2] = 0.1f32.to_bits().into();
    d.cpu.cop1.fcr31 = rounding;
    let (start, data) = match mapped_data {
        Some(va) => {
            // High TLB indices exercise a real table walk on a host miss.
            map_page(&mut d, 30, 0x0040_0000, CODE);
            map_page(&mut d, 31, va, DATA);
            (0x0040_0000, va)
        }
        None => (KSEG0 + CODE as u64, KSEG0 + DATA as u64),
    };
    let words = body.len() + 3;
    let loops = (1 << 24) / words as u64;
    d.cpu.pc = start;
    d.cpu.gpr[1] = loops;
    d.cpu.gpr[2] = data;
    d.cpu.gpr[3] = data;
    d.cpu.gpr[4] = 0x1234;
    for offset in (0..65536).step_by(4) {
        rdram::write_mem(
            &mut d,
            DATA as u64 + offset,
            (offset as u32) ^ 0x7654_3210,
            !0,
        );
    }
    let tail = [
        0x2421_ffff,                                      // addiu r1,r1,-1
        0x1420_0000 | ((1 - words as i32) as u16 as u32), // bne r1,r0,start
        0x24e7_0001,                                      // addiu r7,r7,1 in the delay slot
        STOP,
    ];
    for (i, &word) in body.iter().chain(&tail).enumerate() {
        rdram::write_mem(&mut d, (CODE + i * 4) as u64, word, !0);
    }

    let timer = Instant::now();
    run(&mut d);
    let elapsed = timer.elapsed().as_nanos();

    let issued = loops * words as u64 + 1;
    assert_eq!(d.cpu.fetch.issued, issued);
    assert_eq!(d.cpu.gpr[1], 0);
    assert_eq!(d.cpu.gpr[7], loops);
    assert_eq!(d.cpu.pc, start + (words as u64 + 1) * 4);
    assert_eq!(d.cpu.cop0.regs[COP0_CAUSE_REG], 0);
    let mut state = postcard::to_stdvec(&(&d.cpu, &d.memory)).unwrap();
    state.extend_from_slice(&d.rdram.mem[DATA..DATA + 65536]);
    println!(
        "VR4300 {name} {issued} {} {} {elapsed}",
        d.cpu.cop0.regs[COP0_COUNT_REG],
        device::cart::rom::calculate_hash(&state)
    );
}

#[test]
#[ignore = "native release-mode interpreter benchmark"]
fn interpreter_timing() {
    let integer = [
        0x2484_000d, // addiu r4,r4,13
        0x0087_2826, // xor r5,r4,r7
        0x0005_3100, // sll r6,r5,4
        0x00c4_2021, // addu r4,r6,r4
        0x3086_ffff, // andi r6,r4,65535
    ];
    let load = [
        0x8c64_0000, // lw r4,0(r3)
        0x0085_2821, // addu r5,r4,r5
        0x8c66_0004, // lw r6,4(r3)
        0x00c5_3026, // xor r6,r6,r5
        0xac66_0008, // sw r6,8(r3)
    ];
    let fp = [
        0x4602_0100, // add.s f4,f0,f2
        0x4604_1182, // mul.s f6,f2,f4
        0x4602_3201, // sub.s f8,f6,f2
        0x4608_0280, // add.s f10,f0,f8
        0x460a_4302, // mul.s f12,f8,f10
    ];
    measure("integer", None, &integer, 0);
    measure("loads", None, &load, 0);
    measure("mapped", Some(0x0041_2000), &load, 0);
    measure("mapped-alias", Some(0x0041_0000), &load, 0);
    measure("single", None, &fp, 0);
    measure("single-rz", None, &fp, 1);
    measure("icache", None, &integer.repeat(1024), 0);
    let mut stream = load.to_vec();
    stream.extend([
        0x2463_0010, // addiu r3,r3,16
        0x3063_ffff, // andi r3,r3,65535
        0x0062_1825, // or r3,r3,r2
    ]);
    measure("dcache", None, &stream, 0);
}

// Fixed remapping sequence. Include an overlapping ASID so a snapshot
// cannot be reconstructed by visiting active entries in index order.
#[test]
#[ignore = "native release-mode TLB rewrite benchmark"]
fn remap_timing() {
    for (mask, iterations) in [(0u64, 500_000), (0x3ff, 2_000), (0xfff, 500)] {
        let mut d = device::Device::new(false);
        init(&mut d);
        d.cpu.cop0.regs[COP0_PAGEMASK_REG] = mask << 13;
        let timer = Instant::now();
        for n in 0..iterations {
            let regs = &mut d.cpu.cop0.regs;
            regs[COP0_ENTRYHI_REG] = 0x0400_0000 | (n & 0xff);
            regs[COP0_ENTRYLO0_REG] = ((n & 7) << 18) | (3 << 3) | 6;
            regs[COP0_ENTRYLO1_REG] = (1 << 18) | (2 << 3) | 6;
            tlb::write(&mut d, 9);
        }
        let elapsed = timer.elapsed().as_nanos();
        d.cpu.cop0.regs[COP0_PAGEMASK_REG] = 0;
        map_page(&mut d, 1, 0x0400_2000, DATA);
        let data = postcard::to_stdvec(&d.cpu.cop0).unwrap();
        println!(
            "REMAP {} {iterations} {} {} {elapsed}",
            (mask + 1) * 4096,
            data.len(),
            device::cart::rom::calculate_hash(&data)
        );
    }
}
