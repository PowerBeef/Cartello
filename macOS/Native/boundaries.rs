//! Component checks for the actual scheduler and the real ARM64 worker.
//! Runs before any guest boot, using an isolated synthetic machine.
use super::bus;
use crate::device::{self, Device, cache, cop0::*, cpu, events, rsp_interface as sp};

pub fn run(d: &mut Device) {
    d.native.begin_translation();
    assert!(d.native.bank.is_some());
    for event in &mut d.cpu.events {
        event.enabled = false;
    }
    d.cpu.cop0.regs[COP0_STATUS_REG] = 0;
    d.cpu.running = true;
    let base = 0xffff_ffff_8000_0000;
    let line = &mut d.memory.icache[0];
    line.valid = true;
    line.tag = 0;
    // Three iterations. One dependent load clock, then a store in the slot.
    line.words = [
        0x8d2a0000, 0x254a0001, 0x258cffff, 0x1d80fffc, 0xad2a0000, 0, 0, 0,
    ];
    cache::decode_line(d, 0);
    let slot = cache::dcache_line(0x1000);
    let data = &mut d.memory.dcache[slot];
    data.valid = true;
    data.tag = 0x1000;
    // Five instructions, one load interlock per iteration and WB of
    // each taken delay-slot store contending with the next iteration's LW.
    let retire = [1, 3, 4, 5, 6, 8, 10, 11, 12, 13, 15, 17, 18, 19, 20];
    for deadline in 1..=20 {
        d.native.bus.cancel();
        d.cpu.pc = base;
        d.cpu.gpr[9] = base + 0x1000;
        d.cpu.gpr[10] = 0;
        d.cpu.gpr[12] = 3;
        d.cpu.branch_state.state = cpu::State::Step;
        d.cpu.branch_state.origin = None;
        d.cpu.interlock = Default::default();
        d.cpu.cop0.regs[COP0_COUNT_REG] = 0;
        d.memory.dcache[slot].words[0] = 0;
        events::create_event_at(d, events::EVENT_TYPE_INT, deadline);
        cpu::step(d);
        // Interlock + consumer complete together. The scheduler must exit
        // before another issue when either crosses the deadline.
        let i = retire.partition_point(|&t| t < deadline);
        let cycles = retire[i];
        let iteration = (i + 1) as u64 / 5;
        let pos = (i + 1) % 5;
        let expected = if i + 1 == retire.len() {
            20
        } else {
            pos as u64 * 4
        };
        assert_eq!(d.cpu.cop0.regs[COP0_COUNT_REG], cycles, "exit {deadline}");
        assert_eq!(d.cpu.pc, base + expected);
        assert_eq!(cpu::in_delay_slot(d), pos == 4);
        assert_eq!(d.cpu.gpr[10], iteration + u64::from(pos >= 2));
        assert_eq!(d.cpu.gpr[12], 3 - iteration - u64::from(pos >= 3));
        assert_eq!(d.memory.dcache[slot].words[0], iteration as u32);
    }
    assert!(d.native.linked > 0);
    // LUI only writes t2 but the encoded rt still matches the prior LW.
    // A load to zero must hit the D-cache without creating an interlock.
    d.memory.icache[0].words = [0x8d2a0000, 0x3c0a55aa, 0x8d200000, 0x240b0001, 0, 0, 0, 0];
    cache::decode_line(d, 0);
    d.cpu.pc = base;
    d.cpu.cop0.regs[COP0_COUNT_REG] = 0;
    events::create_event_at(d, events::EVENT_TYPE_INT, 5);
    cpu::step(d);
    assert_eq!(d.cpu.pc, base + 16);
    assert_eq!(d.cpu.cop0.regs[COP0_COUNT_REG], 5);
    assert_eq!(d.cpu.gpr[10], 0x55aa_0000);
    assert_eq!(d.cpu.gpr[11], 1);
    assert_eq!(d.cpu.gpr[0], 0);
    events::remove_event(d, events::EVENT_TYPE_INT);
    d.cpu.cop0.regs[COP0_COUNT_REG] = 0;
    d.vi.regs[0] = 0;
    let ram = 0x10000;
    let write =
        |d: &mut Device, index: u64, value: u32| sp::write_regs(d, index * 4, value, u32::MAX);
    let issue = |d: &mut Device, addr: u32, dram: u32, dir: u64| {
        write(d, 0, addr);
        write(d, 1, dram);
        write(d, dir, 15);
    };
    let set_sp = |d: &mut Device, addr: usize, value: u32| {
        d.rsp.mem[addr..addr + 4].copy_from_slice(&value.to_be_bytes())
    };
    let get_sp =
        |d: &Device, addr: usize| u32::from_be_bytes(d.rsp.mem[addr..addr + 4].try_into().unwrap());
    d.rdram.mem[ram..ram + 32].fill(0);
    for i in 0..4 {
        set_sp(d, i * 4, 1 + i as u32);
    }
    // Launch SP four clocks later in the refill fixtures. CPU samples
    // at 40.5 and 42. The third beat at 43.5 loses its slot to SP
    // at 44, moving words 2 and 3 to 45 and 46.5.
    let shift_sp = |d: &mut Device| {
        let end = d.cpu.events[events::EVENT_TYPE_SPDMA].count;
        events::create_event_at(d, events::EVENT_TYPE_SPDMA, end + 4);
    };
    issue(d, 0, ram as u32, 3);
    assert!(d.native.bus.pending());
    d.native.checkpoint = true;
    super::checkpoint(d);
    assert!(d.native.checkpoint && !std::path::Path::new("checkpoint.zip").exists());
    d.native.checkpoint = false;
    d.memory.dcache[0].valid = false;
    shift_sp(d);
    assert_eq!(cache::dcache_read(d, ram as u64, ram as u64), 0);
    assert_eq!(d.cpu.cop0.regs[COP0_COUNT_REG], 41);
    assert!(d.native.bus.locked(0));
    bus::drain(d);
    assert_eq!(d.memory.dcache[0].words, [0, 0, 3, 4]);
    assert_eq!(d.native.bus.contended, 1);
    assert_eq!(d.cpu.cop0.regs[COP0_COUNT_REG], 47);
    assert_eq!(d.native.bus.interleaved, 1);
    assert_eq!(d.cpu.next_event, events::EVENT_TYPE_SPDMA);
    events::trigger_event(d);

    // SP consumes a writeback midway, wraps within IMEM and leaves DMEM
    // untouched. A second DMA waits for the first, with separate addresses.
    d.memory.dcache[0].words = [11, 12, 13, 14];
    d.rdram.mem[ram..ram + 32].fill(0);
    issue(d, 0x1fff, ram as u32, 2);
    issue(d, 0x1ff8, ram as u32 + 16, 3);
    assert_eq!(d.native.bus.progress(0), Some(0x1ff8));
    assert_eq!(d.native.bus.progress(1), Some(ram as u32));
    assert_eq!(d.rsp.regs[5], 1);
    device::cop0::add_cycles(d, 5);
    cache::dcache_writeback(d, 0);
    assert_eq!(
        [
            get_sp(d, 0x1ff8),
            get_sp(d, 0x1ffc),
            get_sp(d, 0x1000),
            get_sp(d, 0x1004)
        ],
        [11, 12, 0, 0]
    );
    assert_eq!(get_sp(d, 0), 1);
    // The writeback crossed the handoff without a CPU scheduler exit.
    assert_eq!(d.rsp.regs[5], 0);
    assert_eq!(d.rsp.regs[6], 1);
    let remaining = d.cpu.next_event_count - d.cpu.cop0.regs[COP0_COUNT_REG];
    assert_eq!(d.native.bus.contended, 3);
    assert_eq!(remaining, 36);
    d.cpu.gpr[2] = 0x1000;
    device::cop0::execute(d, 0x40824800); // MTC0 v0,Count
    let end = d.cpu.events[events::EVENT_TYPE_SPDMA].count;
    assert_eq!(end - d.cpu.cop0.regs[COP0_COUNT_REG], remaining - 1);
    d.cpu.cop0.regs[COP0_COUNT_REG] = end - 1;
    bus::observe(d);
    assert_eq!(d.native.bus.progress(1), Some(ram as u32 + 24));
    assert_eq!(d.native.bus.progress(2), Some(0));
    assert_eq!(d.native.bus.progress(3), Some(0));
    assert_eq!(d.rdram.mem[ram + 24..ram + 32], [0; 8]);
    d.cpu.cop0.regs[COP0_COUNT_REG] = end + 1;
    events::trigger_event(d);
    assert_eq!(d.rsp.regs[6], 0);
    assert_eq!(d.rsp.regs[2], 0xff8);
    assert!(!d.native.bus.pending());
    for (i, w) in [11u32, 12, 0, 0].iter().enumerate() {
        let at = ram + 16 + i * 4;
        assert_eq!(d.rdram.mem[at..at + 4], w.to_ne_bytes());
    }
    assert_eq!((d.native.bus.beats, d.native.bus.queued), (6, 1));
    // Both transfers can overlap a single refill. The first
    // finishes five cycles after issue. Its successor writes at 43.5 and
    // 45, tied with words 2 and 3. SP wins a tie but cannot rewrite a
    // word the CPU already sampled.
    d.rdram.mem[ram..ram + 32].fill(0);
    issue(d, 0, ram as u32 + 16, 3);
    issue(d, 0, ram as u32, 3);
    device::cop0::add_cycles(d, 35);
    d.memory.dcache[0].valid = false;
    cache::dcache_read(d, ram as u64, ram as u64);
    bus::drain(d);
    assert_eq!(d.memory.dcache[0].words, [0, 0, 3, 4]);
    assert_eq!(d.rsp.regs[5], 0);
    assert_eq!(d.cpu.next_event_count + 3, d.cpu.cop0.regs[COP0_COUNT_REG]);
    assert_eq!(d.native.bus.contended, 5);
    events::trigger_event(d);
    assert!(!d.native.bus.pending());
    assert_eq!((d.native.bus.beats, d.native.bus.queued), (10, 2));
    // CTC1 examines the next opcode at decode without charging a fetch.
    // A cold lookahead sees only already delivered beats.
    let target = base + ram as u64;
    d.cpu.pc = target - 4;
    d.cpu.pc_phys = ram as u64 - 4;
    d.memory.icache[0].valid = false;
    let add = 0x2401_0001;
    set_sp(d, 0, add);
    set_sp(d, 8, add + 3);
    d.rdram.mem[ram..ram + 32].fill(0);
    issue(d, 0, ram as u32, 3);
    let end = d.cpu.next_event_count;
    device::cop0::add_cycles(d, 38);
    assert_eq!(cache::next_opcode(d), Some(0));
    device::cop0::add_cycles(d, 1);
    assert_eq!(cache::next_opcode(d), Some(add));
    assert_eq!(d.cpu.cop0.regs[COP0_COUNT_REG], end - 1);
    assert!(!d.memory.icache[0].valid);
    device::cop0::add_cycles(d, 1);
    events::trigger_event(d);

    // A writeback cannot advance the snapshot to the final SysAD
    // beat. SP wins the upper doubleword grant, so the CPU writes it last.
    d.rdram.mem[ram..ram + 32].fill(0);
    d.memory.dcache[0].words = [11, 12, 13, 14];
    issue(d, 0, ram as u32, 3);
    device::cop0::add_cycles(d, 5);
    cache::dcache_writeback(d, 0);
    for (i, word) in [add, 2, 13, 14].into_iter().enumerate() {
        let at = ram + i * 4;
        assert_eq!(d.rdram.mem[at..at + 4], word.to_ne_bytes());
    }
    events::trigger_event(d);
    d.cpu.pc = target;
    cpu::step(d);
    assert_eq!(d.memory.icache[0].words, [0; 8]);
    d.memory.icache[0].valid = false;
    d.cpu.pc = target - 4;
    d.cpu.pc_phys = ram as u64 - 4;

    // In a separate request the buffered CPU store wins in RAM. The
    // overlapped I-cache snapshot keeps the first SP beat, without the
    // second beat or the newer CPU store. A warm decode uses that line.
    d.rdram.mem[ram..ram + 32].fill(0);
    issue(d, 0, ram as u32, 3);
    device::cop0::add_cycles(d, 39);
    device::memory::data_write(d, ram as u64, add + 1, u32::MAX, None);
    d.cpu.pc = target;
    d.cpu.gpr[1] = 0;
    cpu::step(d);
    assert_eq!(d.cpu.gpr[1], 1);
    assert_eq!(d.memory.icache[0].words[..4], [add, 2, 0, 0]);
    assert_eq!(d.rdram.mem[ram..ram + 4], (add + 1).to_ne_bytes());
    assert_eq!(d.rdram.mem[ram + 8..ram + 12], (add + 3).to_ne_bytes());
    assert!(!d.native.bus.pending());
    d.cpu.pc = target - 4;
    assert_eq!(cache::next_opcode(d), Some(add));
    assert_eq!(d.native.bus.beats, 16);

    // Request either word of the upper doubleword: CPU reads words
    // 2,3,0,1 while the producer still writes in address order.
    // Use the same free-running phase for each independent collision.
    let align = |d: &mut Device| {
        assert!(!d.native.bus.in_flight());
        d.native.bus.cancel();
        let count = &mut d.cpu.cop0.regs[COP0_COUNT_REG];
        *count = count.next_multiple_of(3);
    };
    for offset in [8, 12] {
        align(d);
        d.rdram.mem[ram..ram + 32].fill(0);
        d.memory.dcache[0].valid = false;
        issue(d, 0, ram as u32, 3);
        shift_sp(d);
        let addr = ram as u64 + offset;
        assert_eq!(cache::dcache_read(d, base + addr, addr), 0);
        bus::drain(d);
        assert_eq!(d.memory.dcache[0].words, [add, 2, 0, 0]);
        assert_eq!(d.cpu.cop0.regs[COP0_COUNT_REG], d.cpu.next_event_count + 3);
        events::trigger_event(d);
    }
    // Even a miss on the last instruction starts at word zero.
    align(d);
    device::cop0::add_cycles(d, 1);
    d.rdram.mem[ram..ram + 32].fill(0);
    issue(d, 0, ram as u32, 3);
    cache::icache_fill(d, 0, ram as u64 + 28, None);
    assert_eq!(d.memory.icache[0].words, [0, 2, add + 3, 4, 0, 0, 0, 0]);
    events::trigger_event(d);
    assert_eq!(d.native.bus.beats, 22);

    // Register reads have side effects. Record their actual addresses,
    // then check that values still land at the original line offsets.
    fn record(d: &mut Device, addr: u64, _: device::memory::AccessSize) -> u32 {
        d.cpu.lo = (d.cpu.lo << 4) | (addr & 15);
        addr as u32 & 15
    }
    let regs = 0x03f0_0000u64; // RDRAM register aperture
    d.cpu.lo = 0;
    d.memory.memory_map_read[(regs >> 16) as usize] = record;
    assert_eq!(cache::dcache_read(d, base + regs + 12, regs + 12), 12);
    assert_eq!(d.cpu.lo, 0x8c04);
    assert_eq!(d.memory.dcache[0].words, [0, 4, 8, 12]);
    // This fixture measures a cold refill with no older dirty row.
    assert!(!d.native.bus.pending());
    d.native.bus.cancel();
    early_restart(d, base);
    posted_stores(d);
    arbitration(d);
    scheduling(d);
    handoff(d);
    grants(d);
    data_port(d, base);
    peripherals(d);
    yield_windows(d);
    last_beat(d);
    timer_handoff(d);
    cancel_draw(d);
    // Restore must discard every partial host transaction. A legacy
    // image contains the guest bytes already and has no outstanding tail.
    let ram = 0x72000usize;
    d.rdram.mem[ram..ram + 4].fill(0);
    device::memory::data_write(d, ram as u64, 0x12345678, u32::MAX, None);
    assert!(d.native.bus.in_flight());
    d.native.restore(&[]);
    device::cop0::add_cycles(d, 32);
    bus::observe(d);
    assert_eq!(d.rdram.mem[ram..ram + 4], [0; 4]);
    assert!(!d.native.bus.pending());
    scanout_clocks(d);
    dp_counters(d);
    println!(
        "PASS chain deadlines 20, restart, arbitration, posted writes, SP issue, halt, Count rebase, deferred checkpoint, refill order, bank timing, PI and SI visibility, AI and DP completion"
    );
}

fn early_restart(d: &mut Device, base: u64) {
    use device::memory::{AccessType, resident_data};
    let address = 0x31000;
    let index = cache::dcache_line(address);
    let start = address as usize;
    for (i, value) in [5u32, 6, 7, 8].into_iter().enumerate() {
        let at = start + i * 4;
        d.rdram.mem[at..at + 4].copy_from_slice(&value.to_ne_bytes());
    }
    // Cold LW, two independent ALU operations, then a same-line load.
    let code = &mut d.memory.icache[0];
    code.valid = true;
    code.tag = 0;
    code.words = [0x8d2a0000, 0x340b0001, 0x340c0002, 0x8d2d0008, 0, 0, 0, 0];
    cache::decode_line(d, 0);
    d.cpu.gpr[9] = base + address;
    d.cpu.interlock = Default::default();
    d.cpu.pc = base;
    d.memory.dcache[index].valid = false;
    d.memory.dcache[index].words = [0; 4];
    let start_time = d.cpu.cop0.regs[COP0_COUNT_REG];
    cpu::step(d);
    assert_eq!(d.cpu.gpr[10], 5);
    assert_eq!(d.cpu.cop0.regs[COP0_COUNT_REG], start_time + 42);
    assert_eq!(d.memory.dcache[index].words, [5, 6, 0, 0]);
    assert!(resident_data(d, base + address, 4, AccessType::Read).is_none());
    d.native.checkpoint = true;
    super::checkpoint(d);
    assert!(d.native.checkpoint);
    d.native.checkpoint = false;
    events::create_event_at(d, events::EVENT_TYPE_INT, start_time + 44);
    cpu::step(d);
    assert_eq!(d.cpu.pc, base + 12);
    assert_eq!(d.cpu.cop0.regs[COP0_COUNT_REG], start_time + 44);
    assert_eq!(d.memory.dcache[index].words, [5, 6, 7, 0]);
    assert_eq!((d.cpu.gpr[11], d.cpu.gpr[12]), (1, 2));
    events::remove_event(d, events::EVENT_TYPE_INT);
    cpu::step(d);
    assert_eq!(d.cpu.gpr[13], 7);
    assert_eq!(d.cpu.cop0.regs[COP0_COUNT_REG], start_time + 46);
    assert_eq!(d.memory.dcache[index].words, [5, 6, 7, 8]);
    assert!(resident_data(d, base + address, 4, AccessType::Read).is_some());

    let then = d.cpu.cop0.regs[COP0_COUNT_REG];
    d.memory.dcache[index].valid = false;
    for off in [8, 12] {
        assert_eq!(
            cache::dcache_read(d, base + address + off, address + off),
            5 + off as u32 / 4
        );
    }
    assert_eq!(d.cpu.cop0.regs[COP0_COUNT_REG], then + 42);
    assert!(d.native.bus.locked(index));
    d.cpu.gpr[2] = 123;
    device::cop0::execute(d, 0x40824800);
    // MTC0 spends one clock before replacing Count. Two remain.
    assert_eq!(d.cpu.cop0.regs[COP0_COUNT_REG], (123 - 1) * 2);
    assert!(d.native.bus.locked(index));
    bus::drain(d);
    assert_eq!(d.cpu.cop0.regs[COP0_COUNT_REG], (123 - 1) * 2 + 2);
    assert!(!d.native.bus.in_flight());
}

fn posted_stores(d: &mut Device) {
    use device::memory::{data_write, write_doubleword_masked};
    let address = 0x60000usize;
    let read = |d: &Device, i: usize| {
        u32::from_ne_bytes(
            d.rdram.mem[address + i..address + i + 4]
                .try_into()
                .unwrap(),
        )
    };
    d.rdram.mem[address..address + 32].fill(0);
    d.native.bus.cancel();
    d.cpu.cop0.regs[COP0_COUNT_REG] = 0;
    for i in 0..4 {
        data_write(d, (address + i * 4) as u64, 11 + i as u32, u32::MAX, None);
    }
    assert_eq!(read(d, 0), 0);
    assert_eq!(d.native.bus.forward(address, [0; 4]), [11, 12, 13, 14]);
    d.native.checkpoint = true;
    super::checkpoint(d);
    assert!(d.native.checkpoint);
    d.native.checkpoint = false;
    data_write(d, address as u64, 0xff00, 0xff00, None);
    assert_eq!(d.cpu.cop0.regs[COP0_COUNT_REG], 12);
    assert_eq!(read(d, 0), 11);
    assert_eq!(
        d.native.bus.forward(address, [11, 0, 0, 0]),
        [0xff0b, 12, 13, 14]
    );
    assert_eq!(read(d, 4), 0);
    d.cpu.gpr[2] = 1;
    device::cop0::execute(d, 0x40824800);
    bus::drain(d);
    assert_eq!(d.cpu.cop0.regs[COP0_COUNT_REG], 47);
    assert_eq!(
        [read(d, 0), read(d, 4), read(d, 8), read(d, 12)],
        [0xff0b, 12, 13, 14]
    );
    write_doubleword_masked(
        d,
        address as u64,
        0x12345678_87654321,
        0xffff0000_0000ffff,
        None,
    );
    device::cop0::add_cycles(d, 23);
    bus::observe(d);
    assert_eq!([read(d, 0), read(d, 4)], [0x1234ff0b, 12]);
    assert_eq!(
        d.native.bus.forward(address, [0x1234ff0b, 12]),
        [0x1234ff0b, 0x4321]
    );
    bus::drain(d);
    assert_eq!([read(d, 0), read(d, 4)], [0x1234ff0b, 0x4321]);
    assert!(!d.native.bus.in_flight());
}

fn arbitration(d: &mut Device) {
    // The SP engine reads the first 8 bytes at 38.5, the second at
    // 40. A CPU write scheduled at clock 39 loses the [39,40.5) slot.
    let ram = 0x62000usize;
    d.native.bus.cancel();
    d.cpu.cop0.regs[COP0_COUNT_REG] = 0;
    let old = 0x11223344u32;
    d.rdram.mem[ram..ram + 4].copy_from_slice(&old.to_ne_bytes());
    let losses = d.native.bus.contended;
    sp::write_regs(d, 0, 0, u32::MAX);
    sp::write_regs(d, 4, ram as u32, u32::MAX);
    sp::write_regs(d, 8, 15, u32::MAX);
    device::cop0::add_cycles(d, 27);
    device::memory::data_write(d, ram as u64, 0x55667788, u32::MAX, None);
    device::cop0::add_cycles(d, 13);
    bus::observe(d);
    assert_eq!(d.rsp.mem[..4], old.to_be_bytes());
    assert_eq!(d.rdram.mem[ram..ram + 4], old.to_ne_bytes());
    assert_eq!(d.native.bus.contended, losses + 1);
    events::trigger_event(d);
    bus::drain(d);
    assert_eq!(d.cpu.cop0.regs[COP0_COUNT_REG], 41);
    assert_eq!(d.rdram.mem[ram..ram + 4], 0x55667788u32.to_ne_bytes());
}

fn scheduling(d: &mut Device) {
    use device::{events::EVENT_TYPE_SP, mi};
    let regs = |d: &mut Device, w: u32| sp::write_regs(d, 16, w, u32::MAX);
    let install = |d: &mut Device, code: &[u32]| {
        for (i, word) in code.iter().enumerate() {
            sp::write_mem(d, 0x1000 + 4 * i as u64, *word, u32::MAX);
        }
        sp::write_regs2(d, 0, 0, u32::MAX);
    };
    let advance = |d: &mut Device| {
        assert_eq!(d.cpu.next_event, EVENT_TYPE_SP);
        d.cpu.cop0.regs[COP0_COUNT_REG] = d.cpu.next_event_count;
        events::trigger_event(d);
    };
    // A vector/scalar pair, branch and its delay, bubble, semaphore
    // read, two dependent stalls, consumer and BREAK. Run during DMEM DMA.
    install(
        d,
        &[
            0x24010001, 0x4a0210ec, 0x10000002, 0x24210001, 0x24017777, 0x40023800, 0x24430008, 13,
        ],
    );
    d.rsp.regs[sp::SP_SEMAPHORE_REG] = 0;
    sp::write_regs(d, 0, 0, u32::MAX);
    sp::write_regs(d, 4, 0x62000, u32::MAX);
    sp::write_regs(d, 8, 15, u32::MAX);
    let then = d.cpu.cop0.regs[COP0_COUNT_REG];
    regs(d, 0x10d);
    d.native.checkpoint = true;
    super::checkpoint(d);
    assert!(d.native.checkpoint);
    d.native.checkpoint = false;
    for (i, pc) in [8, 12, 20, 20, 24, 24, 24, 28, 32].into_iter().enumerate() {
        assert_eq!(
            d.cpu.next_event_count,
            then + ((i + 1) * 3).div_ceil(2) as u64
        );
        advance(d);
        assert_eq!(d.rsp.regs2[0], pc);
    }
    assert_eq!(d.rsp.cpu.gpr[1..4], [2, 0, 8]);
    assert_eq!(d.rsp.regs[sp::SP_SEMAPHORE_REG], 1);
    assert_eq!(d.rsp.regs[4] & 3, 3);
    assert_ne!(d.mi.regs[mi::MI_INTR_REG] & mi::MI_INTR_SP, 0);
    assert_eq!(d.native.sp_instructions, 7);
    assert_eq!(d.native.signal.slots, 9);
    assert_eq!(d.native.signal.dual, 1);
    assert_eq!(d.native.signal.idle, 3);
    assert_eq!(d.native.signal.overlap, 6);
    assert!(!d.native.signal.active && d.native.bus.in_flight());
    d.cpu.cop0.regs[COP0_COUNT_REG] = d.cpu.next_event_count;
    events::trigger_event(d);

    // One instruction in single-step, even with a valid dual-issue pair.
    install(d, &[0x24010000, 0x4a0210ec, 0x24210001, 0x08000002, 0]);
    regs(d, 0xcd);
    advance(d);
    assert_eq!(d.rsp.regs2[0], 4);
    assert_eq!(d.rsp.regs[4] & 3, 1);
    assert_eq!(d.mi.regs[mi::MI_INTR_REG] & mi::MI_INTR_SP, 0);
    assert!(!d.native.signal.active);

    // An otherwise unbounded microcode loop must yield to an earlier
    // event. Catch up only to that boundary, rebase Count and halt it.
    regs(d, 0x21);
    let before = d.native.signal.slots;
    events::create_event(d, events::EVENT_TYPE_INT, 7);
    device::cop0::add_cycles(d, 12);
    super::signal::sync(d);
    assert_eq!(d.native.signal.slots - before, 4);
    assert_eq!(d.cpu.next_event, events::EVENT_TYPE_INT);
    events::trigger_event(d);
    super::signal::sync(d);
    assert_eq!(d.native.signal.slots - before, 8);
    d.cpu.gpr[2] = 42;
    device::cop0::execute(d, 0x40824800);
    assert_eq!(d.cpu.next_event_count, d.cpu.cop0.regs[COP0_COUNT_REG] + 1);
    device::cop0::add_cycles(d, 11);
    regs(d, sp::SP_SET_HALT);
    assert_eq!(d.native.signal.slots - before, 16);
    assert!(d.rsp.cpu.gpr[1] >= 3);
    assert!(!d.native.signal.active);
    assert!(events::get_event(d, EVENT_TYPE_SP).is_none());
}

fn handoff(d: &mut Device) {
    let ram = 0x70000usize;
    d.native.bus.cancel();
    d.cpu.cop0.regs[COP0_COUNT_REG] = 0;
    d.rdram.mem[ram..ram + 48].fill(0);
    let submit = |d: &mut Device, i: usize| {
        for w in 0..4 {
            sp::write_mem(d, (16 * i + w * 4) as u64, (i * 4 + w + 1) as u32, u32::MAX);
        }
        sp::write_regs(d, 0, 16 * i as u32, u32::MAX);
        sp::write_regs(d, 4, (ram + 16 * i) as u32, u32::MAX);
        sp::write_regs(d, 12, 15, u32::MAX);
    };
    submit(d, 0);
    submit(d, 1);
    let end = d.cpu.next_event_count;
    d.cpu.cop0.regs[COP0_COUNT_REG] = end - 2;
    bus::observe(d);
    assert_eq!(d.rsp.regs[sp::SP_DMA_FULL_REG], 1);
    device::cop0::add_cycles(d, 1);
    bus::observe(d);
    assert_eq!(d.rsp.regs[sp::SP_DMA_FULL_REG], 0);
    assert_eq!(d.rsp.regs[4] & 12, 4); // BUSY remains asserted
    assert_eq!(d.native.bus.progress(1), Some(ram as u32 + 8));
    assert_eq!(&d.rdram.mem[ram + 8..ram + 16], &[0; 8]);
    submit(d, 2);
    assert_eq!(d.rsp.regs[sp::SP_DMA_FULL_REG], 1);
    for i in 1..=3 {
        assert_eq!(d.cpu.next_event, events::EVENT_TYPE_SPDMA);
        d.cpu.cop0.regs[COP0_COUNT_REG] = d.cpu.next_event_count;
        events::trigger_event(d);
        for j in 0..12 {
            let at = ram + 4 * j;
            let expected = if j < 4 * i { j as u32 + 1 } else { 0 };
            assert_eq!(d.rdram.mem[at..at + 4], expected.to_ne_bytes());
        }
    }
    assert!(!d.native.bus.pending());
    assert_eq!(d.rsp.regs[4] & 12, 0);
}

fn grants(d: &mut Device) {
    use bus::Client::*;
    d.native.bus.cancel();
    d.cpu.cop0.regs[COP0_COUNT_REG] = 0;
    let before = d.native.bus.traffic.waits;
    for c in [Video, Audio, Serial, Cartridge, Raster] {
        bus::request(d, c, 3, 3, 8);
    }
    d.native.checkpoint = true;
    super::checkpoint(d);
    assert!(d.native.checkpoint);
    d.native.checkpoint = false;
    assert_eq!(bus::acquire(d, 3, 0, false), 18);
    assert_eq!(d.native.bus.traffic.waits, before.map(|v| v + 1));
    assert!(!d.native.bus.pending());
    d.cpu.cop0.regs[COP0_COUNT_REG] = 10;
}

// Exercise a real nonzero timer edge before an IP0 exception. Preserve
// the exact status, Cause, vector and EPC checks independently of which
// zero-crossing policy an engine implements.
fn timer_handoff(d: &mut Device) {
    let base = 0xffff_ffff_8000_0000;
    d.cpu.cop0.regs[COP0_STATUS_REG] = 0;
    d.cpu.cop0.regs[COP0_CAUSE_REG] = 0;
    d.cpu.gpr[2] = 0x40;
    execute(d, 0x40825800);
    d.cpu.gpr[2] = 0x30;
    execute(d, 0x40824800);
    assert_eq!(d.cpu.next_event, events::EVENT_TYPE_COMPARE);
    d.cpu.cop0.regs[COP0_COUNT_REG] = d.cpu.next_event_count + 1;
    events::trigger_event(d);
    assert_eq!(d.cpu.cop0.regs[COP0_CAUSE_REG], COP0_CAUSE_IP7);
    d.cpu.gpr[2] = 123;
    execute(d, 0x40824800);
    assert_eq!(d.cpu.cop0.regs[COP0_CAUSE_REG], COP0_CAUSE_IP7);
    d.cpu.gpr[2] = 0x101;
    execute(d, 0x40826000);
    d.cpu.pc = base;
    d.cpu.gpr[2] = 0x100;
    d.cpu.branch_state.state = cpu::State::Step;
    let line = &mut d.memory.icache[0];
    line.valid = true;
    line.tag = 0;
    line.words = [0x40826800, 0, 0x40806800, 0, 0, 0, 0, 0];
    cache::decode_line(d, 0);
    cpu::step(d);
    assert_eq!(d.cpu.next_event, events::EVENT_TYPE_INT);
    cpu::step(d);
    assert_eq!(d.cpu.pc, base + 0x180);
    assert_eq!(d.cpu.cop0.regs[COP0_EPC_REG], base + 8);
    assert_eq!(d.cpu.cop0.regs[COP0_STATUS_REG], 0x103);
    assert_eq!(d.cpu.cop0.regs[COP0_CAUSE_REG], 0x8100);
    execute(d, 0x40806800);
    assert_eq!(d.cpu.cop0.regs[COP0_CAUSE_REG], 0x8000);
    execute(d, 0x40805800);
    assert_eq!(d.cpu.cop0.regs[COP0_CAUSE_REG], 0);
}

fn data_port(d: &mut Device, base: u64) {
    // Same resident data and two-issue sequences. Only DC after store WB
    // conflicts. A branch delay slot and a doubleword share the same rule.
    let addr = 0x52000u64;
    let sw = 0xad200000;
    let sd = 0xfd200000;
    let lw = 0x8d2a0000;
    let other = 0x8d2b0004;
    let add = 0x254b0001;
    for (ops, slots, clocks) in [
        ([lw, other, 0], 2, 2),
        ([lw, add, 0], 2, 3),
        ([sw, add, 0], 2, 2),
        ([sw, lw, 0], 2, 3),
        ([sw, sw, 0], 2, 3),
        ([sw, 0, lw], 3, 3),
        ([sd, other, 0], 2, 3),
        ([0x10000001, sw, other], 3, 4),
    ] {
        d.native.bus.cancel();
        d.cpu.pc = base;
        d.cpu.branch_state.state = cpu::State::Step;
        d.cpu.branch_state.origin = None;
        d.cpu.interlock = Default::default();
        d.cpu.gpr[9] = base + addr;
        d.cpu.cop0.regs[COP0_COUNT_REG] = 0;
        let code = &mut d.memory.icache[0];
        code.tag = 0;
        code.valid = true;
        code.words = [0; 8];
        code.words[..3].copy_from_slice(&ops);
        cache::decode_line(d, 0);
        let data = &mut d.memory.dcache[cache::dcache_line(addr)];
        data.valid = true;
        data.dirty = false;
        data.tag = addr as u32;
        data.words = [1, 2, 3, 4];
        events::create_event_at(d, events::EVENT_TYPE_INT, clocks);
        for _ in 0..slots {
            if d.cpu.cop0.regs[COP0_COUNT_REG] >= clocks {
                break;
            }
            cpu::step(d);
        }
        assert_eq!(
            (d.cpu.pc - base, d.cpu.cop0.regs[COP0_COUNT_REG]),
            (slots * 4, clocks),
            "resident sequence {ops:x?}"
        );
        events::remove_event(d, events::EVENT_TYPE_INT);
    }
    // A dirty miss drains the complete line before a store can enter WB.
    d.native.bus.cancel();
    let idx = cache::dcache_line(addr);
    d.memory.dcache[idx].valid = false;
    cache::dcache_write(d, base + addr, addr, 0x89abcdef, u32::MAX);
    assert!(!d.native.bus.locked(idx));
    device::cop0::add_cycles(d, 1);
    let at = d.cpu.cop0.regs[COP0_COUNT_REG];
    assert_eq!(cache::dcache_read(d, base + addr, addr), 0x89abcdef);
    assert_eq!(d.cpu.cop0.regs[COP0_COUNT_REG], at + 1);
    cache::dcache_read(d, base + addr + 8192, addr + 8192);
    bus::drain(d);
    assert_eq!(
        u32::from_ne_bytes(
            d.rdram.mem[addr as usize..addr as usize + 4]
                .try_into()
                .unwrap()
        ),
        0x89abcdef
    );
    d.native.bus.cancel();
    println!("PASS native data port, store allocation and dirty eviction");
}

fn peripherals(d: &mut Device) {
    use bus::Client;
    use device::{memory::AccessSize, pi, ri, si};
    use events::{EVENT_TYPE_PI, EVENT_TYPE_SI};
    d.native.bus.cancel();
    d.cpu.cop0.regs[COP0_COUNT_REG] = 0;
    // Same row, another bank, then a dirty replacement.
    assert_eq!(bus::acquire(d, 0, 0x20000, true), 0);
    assert_eq!(bus::acquire(d, 3, 0x207ff, false), 3);
    assert_eq!(bus::acquire(d, 6, 0x100000, false), 6);
    assert_eq!(bus::acquire(d, 9, 0x20800, false), 12);
    assert_eq!(ri::read_regs(d, 28, AccessSize::Word), 3);
    ri::write_regs(d, 28, 0, u32::MAX);
    assert_eq!(ri::read_regs(d, 28, AccessSize::Word), 0xff00);
    ri::write_regs(d, 16, 0, 1 << 17);
    assert_eq!(ri::read_regs(d, 16, AccessSize::Word) & (1 << 17), 0);
    d.native.bus.cancel();

    let pi_write = |d: &mut Device, offset, v| pi::write_regs(d, offset, v, u32::MAX);
    let begin = |d: &mut Device, addr: u32, size: u32| {
        pi_write(d, 0, addr);
        pi_write(d, 4, 0x10000000);
        pi_write(d, 12, size - 1);
    };
    let target = 0x68000usize;
    let data = |d: &Device, i: usize| d.rdram.mem[(target + i) ^ d.byte_swap];
    for i in 0..256 {
        d.cart.rom[i] = i as u8;
    }
    d.rdram.mem[target..target + 256].fill(0xff);
    begin(d, target as u32, 128);
    assert_eq!(data(d, 0), 0xff);
    let start = d.cpu.cop0.regs[COP0_COUNT_REG];
    let end = d.cpu.events[EVENT_TYPE_PI].count;
    d.cpu.cop0.regs[COP0_COUNT_REG] = (start + end) / 2;
    bus::observe(d);
    assert!(d.native.bus.pending());
    // The first 128-byte block is still on the slower PI side.
    assert_eq!(data(d, 0), 0xff);
    let (dest, source) = bus::rom_cursor(d).unwrap();
    assert_eq!(dest, target as u32);
    assert!(source > 0x10000000 && source < 0x10000080);
    assert_eq!(data(d, 127), 0xff);
    assert_eq!(d.pi.regs[4] & 9, 1);
    pi_write(d, 16, 1);
    assert!(events::get_event(d, EVENT_TYPE_PI).is_none());
    assert_eq!(d.pi.regs[0], dest);
    assert_eq!(d.pi.regs[1], source);
    assert!(bus::rom_cursor(d).is_none());
    d.cpu.cop0.regs[COP0_COUNT_REG] = end + 1;
    bus::observe(d);
    assert_eq!(data(d, 127), 0xff);
    assert_eq!(d.pi.regs[4] & 9, 0);

    // A 2-byte misalignment skips two ROM bytes on the first buffer.
    d.rdram.mem[target..target + 256].fill(0xff);
    begin(d, target as u32 + 2, 160);
    let end = d.cpu.events[EVENT_TYPE_PI].count;
    // A VI fetch wins the last scheduled slot. PI must stay busy.
    bus::request(d, Client::Video, end, 2, 8);
    d.cpu.cop0.regs[COP0_COUNT_REG] = end - 1;
    events::remove_event(d, EVENT_TYPE_PI);
    pi::dma_event(d);
    assert_eq!(d.pi.regs[4] & 9, 1);
    assert!(events::get_event(d, EVENT_TYPE_PI).is_some());
    d.cpu.cop0.regs[COP0_COUNT_REG] = end + 9;
    events::remove_event(d, EVENT_TYPE_PI);
    pi::dma_event(d);
    assert_eq!(d.pi.regs[4] & 9, 8);
    for i in 0..168 {
        assert_eq!(
            data(d, i),
            if (2..126).contains(&i) || (128..162).contains(&i) {
                (i - 2) as u8
            } else {
                0xff
            }
        );
    }
    pi_write(d, 16, 2);

    d.pif.ram.fill(0x6a);
    d.rdram.mem[target..target + 64].fill(0xff);
    si::write_regs(d, 0, target as u32, u32::MAX);
    si::write_regs(d, 4, 0x1fc007c0, u32::MAX);
    let packet = d.pif.ram;
    let end = d.cpu.events[EVENT_TYPE_SI].count;
    d.pif.ram.fill(0);
    assert_eq!(data(d, 0), 0xff);
    d.cpu.cop0.regs[COP0_COUNT_REG] = end - 5;
    bus::observe(d);
    assert_eq!(data(d, 0), packet[0]);
    assert_eq!(data(d, 63), 0xff);
    assert_eq!(d.si.regs[6] & 0x1001, 1);
    d.cpu.cop0.regs[COP0_COUNT_REG] = end + 4;
    events::remove_event(d, EVENT_TYPE_SI);
    si::dma_event(d);
    for (i, byte) in packet.into_iter().enumerate() {
        assert_eq!(data(d, i), byte);
    }
    assert_eq!(d.si.regs[6] & 0x1001, 0x1000);
    si::write_regs(d, 24, 0, u32::MAX);
    assert!(!d.native.bus.pending());
    d.native.bus.cancel();
}

// Put the final audio read and final raster write behind the same VI beat.
// Exercise both callback orders at their original and rescheduled edges.
fn last_beat(d: &mut Device) {
    use bus::Client::{Audio, Raster, Video};
    use device::{ai, mi, rdp};
    use events::{EVENT_TYPE_AI, EVENT_TYPE_DP};
    for dp_first in [true, false] {
        d.native.bus.cancel();
        d.cpu.cop0.regs[COP0_COUNT_REG] = 0;
        d.ai.regs[ai::AI_STATUS_REG] = ai::AI_STATUS_BUSY;
        d.ai.fifo[0] = ai::AiDma {
            address: 0x10000,
            length: 8,
            duration: 3,
        };
        d.ai.last_read = 8;
        d.native.awaiting_irq = true;
        let completed = d.native.completed;
        d.mi.regs[mi::MI_INTR_REG] &= !mi::MI_INTR_DP;
        for c in [Raster, Audio, Video] {
            bus::request(d, c, 3, 3, 8);
        }
        d.cpu.cop0.regs[COP0_COUNT_REG] = 2;
        if dp_first {
            rdp::rdp_interrupt_event(d);
            ai::dma_event(d);
        } else {
            ai::dma_event(d);
            rdp::rdp_interrupt_event(d);
        }
        assert!(d.native.awaiting_irq);
        assert_eq!(d.mi.regs[mi::MI_INTR_REG] & mi::MI_INTR_DP, 0);
        assert_eq!(d.native.bus.traffic.audio_bytes(), 8);
        assert_eq!(d.ai.last_read, 8);
        assert_eq!(d.ai.regs[ai::AI_STATUS_REG], ai::AI_STATUS_BUSY);
        for id in [EVENT_TYPE_AI, EVENT_TYPE_DP] {
            assert_eq!(events::get_event(d, id).unwrap().count, 4);
        }
        d.cpu.cop0.regs[COP0_COUNT_REG] = 4;
        events::remove_event(d, EVENT_TYPE_AI);
        ai::dma_event(d);
        assert_eq!(d.ai.regs[ai::AI_STATUS_REG], 0);
        assert_eq!(d.ai.last_read, 0);
        assert_eq!(d.native.bus.traffic.audio_bytes(), 0);
        assert!(d.native.awaiting_irq);
        events::remove_event(d, EVENT_TYPE_DP);
        rdp::rdp_interrupt_event(d);
        assert!(d.native.awaiting_irq);
        d.cpu.cop0.regs[COP0_COUNT_REG] = 6;
        events::remove_event(d, EVENT_TYPE_DP);
        rdp::rdp_interrupt_event(d);
        assert!(!d.native.awaiting_irq);
        assert_eq!(d.native.completed, completed + 1);
        assert_ne!(d.mi.regs[mi::MI_INTR_REG] & mi::MI_INTR_DP, 0);
        mi::clear_rcp_interrupt(d, mi::MI_INTR_DP);
        assert!(!d.native.bus.pending());
    }
}

// Inject restore while both a real Metal submission and the corresponding
// guest raster request are live. Neither may modify the newly restored RAM.
fn cancel_draw(d: &mut Device) {
    use super::machine::{Pending, legacy};
    let list = [
        0xff10013f00100000,
        0xed000000005003c0,
        0xef30000000000000,
        0xf7000000f80107c1,
        0xf64fc3bc00000000,
        0xe900000000000000,
    ];
    let now = d.cpu.cop0.regs[COP0_COUNT_REG];
    let state = legacy::fill_state(&list, (d.rdram.size >> 20) as usize, now);
    let completed = d.native.completed;
    let interrupts = d.mi.regs[device::mi::MI_INTR_REG];
    let span = 0x100000..0x100000 + 320 * 240 * 2;
    d.rdram.mem[span.clone()].fill(0x53);
    let at = now + Pending::latency(&list).unwrap();
    d.native.pending = Some(Pending::submit(super::words(&mut d.rdram.mem), &list, at).unwrap());
    d.native.awaiting_irq = true;
    assert!(!d.native.bus.traffic.transient());
    let duration = super::raster_traffic(d, now);
    assert!(d.native.bus.traffic.transient() && !d.native.can_encode());
    d.native.restore(&state);
    assert!(d.native.can_encode());
    assert_eq!(d.native.renderer(), state);
    d.cpu.cop0.regs[COP0_COUNT_REG] = now + duration + 1;
    bus::observe(d);
    super::fence(d, span.start, span.len());
    assert_eq!(d.native.completed, completed);
    assert_eq!(d.mi.regs[device::mi::MI_INTR_REG], interrupts);
    assert!(d.rdram.mem[span].iter().all(|&b| b == 0x53));
    println!("PASS canceled pending Metal and raster on v1 restore");
}

// The normal synthetic boot tests exercise the slot-compatible worker.
// Exercise the additional line-based clocks here, without any ROM state.
fn scanout_clocks(d: &mut Device) {
    use device::{
        ai,
        memory::AccessSize,
        pif::{JoybusAction, JoybusError},
        si, vi,
    };
    use events::{EVENT_TYPE_AI, EVENT_TYPE_SI, EVENT_TYPE_VI_FIELD, EVENT_TYPE_VI_INTERRUPT};
    d.native.lines = Some(Default::default());
    d.native.epoch = 0;
    d.native.dac = Default::default();
    d.native.bus.cancel();
    d.cpu.cop0.regs[COP0_COUNT_REG] = 0;
    d.ai.regs.fill(0);
    d.ai.delayed_carry = false;
    let audio = |d: &mut Device, reg: u64, value: u32| ai::write_regs(d, reg * 4, value, u32::MAX);
    audio(d, 0, 0x1ff8);
    audio(d, 1, 8);
    assert!(events::get_event(d, EVENT_TYPE_AI).is_none());
    audio(d, 2, 1);
    let first = d.cpu.events[EVENT_TYPE_AI].count;
    audio(d, 0, 0x8000);
    audio(d, 1, 16);
    audio(d, 1, 32);
    assert_eq!(d.ai.fifo[1].length, 16);
    d.cpu.cop0.regs[COP0_COUNT_REG] = first - 1;
    audio(d, 2, 0);
    assert_eq!(d.ai.last_read, 4);
    d.cpu.cop0.regs[COP0_COUNT_REG] = first + 9000;
    assert_eq!(ai::read_regs(d, 16, AccessSize::Word), 4);
    audio(d, 2, 1);
    let complete = |d: &mut Device| {
        d.cpu.cop0.regs[COP0_COUNT_REG] = d.cpu.events[EVENT_TYPE_AI].count + 4;
        events::remove_event(d, EVENT_TYPE_AI);
        ai::dma_event(d);
    };
    complete(d);
    assert_eq!((d.ai.fifo[0].address, d.ai.last_read), (0xa000, 16));
    complete(d);
    audio(d, 0, 0);
    audio(d, 1, 0);
    assert_ne!(d.ai.regs[ai::AI_STATUS_REG] & ai::AI_STATUS_BUSY, 0);
    complete(d);
    assert_eq!(d.ai.regs[ai::AI_STATUS_REG], 0);
    assert!(!d.ai.delayed_carry);
    audio(d, 0, 0x4000);
    audio(d, 1, 8);
    assert_eq!(d.ai.fifo[0].address, 0x4000);
    complete(d);

    // A 64-bit AI grant owns both words. Change RAM during the first
    // pair, pause on the half-pair, and change the rate before resuming.
    d.vi.clock = 48_681_818;
    audio(d, 4, 1520);
    let at = d.cpu.cop0.regs[COP0_COUNT_REG];
    d.rdram.mem[0x6000..0x6010].fill(0x15);
    audio(d, 0, 0x6000);
    audio(d, 1, 16);
    let end = d.cpu.events[EVENT_TYPE_AI].count;
    assert!(end > at + 8500);
    d.cpu.cop0.regs[COP0_COUNT_REG] = end - 8000;
    bus::retire_requests(d);
    assert_eq!(d.native.bus.audio, [0x15; 8]);
    d.rdram.mem[0x6000..0x6010].fill(0xb6);
    audio(d, 2, 0);
    assert_eq!(d.ai.last_read, 12);
    ai::write_regs(d, 16, 0x20, 0xff);
    assert_eq!(d.ai.freq, 48_681_818 / (0x520 + 1));
    d.cpu.cop0.regs[COP0_COUNT_REG] += 20_000;
    audio(d, 2, 1);
    complete(d);
    assert_eq!(d.native.bus.audio, [[0x15; 8], [0xb6; 8]].concat());
    assert_eq!(d.ai.last_read, 0);
    // 24-bit bus wraps to zero. Unpopulated RDRAM does not alias the
    // installed memory, even with the Expansion Pak.
    d.rdram.mem[..8].fill(0xc1);
    audio(d, 0, 0xff_ffff);
    audio(d, 1, 17);
    complete(d);
    assert_eq!(d.native.bus.audio, [[0; 8], [0xc1; 8]].concat());
    audio(d, 0, 0x1ff8);
    audio(d, 1, 8);
    complete(d);
    audio(d, 0, 0xff_e000);
    audio(d, 1, 8);
    assert_eq!(d.ai.fifo[0].address, 0);
    complete(d);
    assert_eq!(d.native.bus.audio, [0xc1; 8]);

    // A change between SI issue and the first grant reaches this reply.
    fn sample(
        d: &mut Device,
        _: usize,
        _: &[u8],
        out: &mut [u8],
    ) -> Result<JoybusAction, JoybusError> {
        out[0] = d.cpu.lo as u8;
        d.cpu.lo += 1;
        Ok(JoybusAction::None)
    }
    for c in &mut d.pif.channels {
        c.header = None;
    }
    d.pif.ram.fill(0);
    d.pif.channels[0].header = Some(0);
    d.pif.channels[0].process = Some(sample);
    d.pif.ram[..3].copy_from_slice(&[1, 1, 1]);
    d.cpu.lo = 10;
    si::write_regs(d, 0, 0x68000, u32::MAX);
    si::write_regs(d, 4, 0x1fc007c0, u32::MAX);
    assert_eq!(d.cpu.lo, 10);
    d.cpu.lo = 33;
    d.cpu.cop0.regs[COP0_COUNT_REG] = d.cpu.events[EVENT_TYPE_SI].count + 8;
    events::remove_event(d, EVENT_TYPE_SI);
    si::dma_event(d);
    assert_eq!(d.cpu.lo, 34);
    assert_eq!(d.rdram.mem[0x68003 ^ d.byte_swap], 33);

    // Verify the first fractional row and a live shorter field without
    // resetting the phase or raising an extra vertical interrupt.
    d.native.bus.cancel();
    d.cpu.cop0.regs[COP0_COUNT_REG] = 1000;
    d.vi = Default::default();
    vi::init(d);
    let video = |d: &mut Device, reg: u64, value: u32| vi::write_regs(d, reg * 4, value, u32::MAX);
    video(d, 7, 3093);
    video(d, 6, 525);
    video(d, 3, 2);
    video(d, 0, 2);
    let first = d.cpu.events[EVENT_TYPE_VI_INTERRUPT].count;
    assert_eq!(first, 2048 * d.cpu.clock_rate / d.vi.clock);
    let end = d.cpu.events[EVENT_TYPE_VI_FIELD].count;
    d.cpu.cop0.regs[COP0_COUNT_REG] = first + 8;
    video(d, 6, 521);
    assert!(events::get_event(d, EVENT_TYPE_VI_INTERRUPT).is_none());
    assert_eq!(
        d.cpu.events[EVENT_TYPE_VI_FIELD].count,
        (2048 + 260 * 3094) * d.cpu.clock_rate / d.vi.clock
    );
    assert!(d.cpu.events[EVENT_TYPE_VI_FIELD].count < end);
    println!("PASS live VI retime, AI pause, FIFO and SI sampling");
}

// Small standalone signal program. The first MFC0 samples the request once.
// A request after that sample must not turn an ordinary finish into a yield.
// SIG0 is requested by the CPU, SIG1 is the SP response and SIG2 marks done.
fn yield_windows(d: &mut Device) {
    use device::{mi, rdp};
    const SIG1: u32 = 1 << 8;
    const SIG2: u32 = 1 << 9;
    let sources = mi::MI_INTR_DP | mi::MI_INTR_SP;
    let previous = (
        d.mi.regs[mi::MI_INTR_MASK_REG],
        d.cpu.cop0.regs[COP0_STATUS_REG],
    );
    let regs = |d: &mut Device, v| sp::write_regs(d, 16, v, u32::MAX);
    let irq = |d: &Device| d.mi.regs[mi::MI_INTR_REG] & sources;
    let pending = |d: &Device| d.cpu.cop0.regs[COP0_CAUSE_REG] & COP0_CAUSE_IP2 != 0;
    let run = |d: &mut Device, pc| {
        sp::write_regs2(d, 0, pc, u32::MAX);
        regs(d, 0x2b00); // clear signals, enable interrupt on break
        regs(d, 0x125);
    };
    let finish = |d: &mut Device| {
        for _ in 0..24 {
            if !d.native.signal.active {
                break;
            }
            assert_eq!(d.cpu.next_event, events::EVENT_TYPE_SP);
            d.cpu.cop0.regs[COP0_COUNT_REG] = d.cpu.next_event_count;
            events::trigger_event(d);
        }
        assert!(!d.native.signal.active);
        assert_eq!(d.rsp.regs[4] & 3, 3);
        assert!(events::get_event(d, events::EVENT_TYPE_SP).is_none());
        assert_ne!(irq(d) & mi::MI_INTR_SP, 0);
    };
    let submit = |d: &mut Device| {
        // A real, independent FullSync on the RDRAM command path.
        rdp::write_regs_dpc(d, 12, 5, u32::MAX);
        rdp::write_regs_dpc(d, 0, 0x54000, u32::MAX);
        rdp::write_regs_dpc(d, 4, 0x54008, u32::MAX);
        assert!(d.native.awaiting_irq);
        assert_eq!(d.cpu.next_event, events::EVENT_TYPE_DP);
        d.cpu.cop0.regs[COP0_COUNT_REG] = d.cpu.next_event_count;
        events::trigger_event(d);
        assert!(!d.native.awaiting_irq);
        assert_ne!(irq(d) & mi::MI_INTR_DP, 0);
    };
    d.native.bus.cancel();
    d.cpu.cop0.regs[COP0_STATUS_REG] = COP0_STATUS_EXL;
    d.mi.regs[mi::MI_INTR_MASK_REG] = 0;
    mi::clear_rcp_interrupt(d, sources);
    mi::write_regs(d, 12, 0x802, u32::MAX);
    d.rdram.mem[0x54000..0x54004].copy_from_slice(&0xe9000000u32.to_ne_bytes());
    d.rdram.mem[0x54004..0x54008].fill(0);
    for (i, word) in [
        0x40012000, 0x30210080, 0x10200004, 0, 0x34025000, 0x40822000,
        13, // acknowledge yield
        0x34024000, 0x40822000, 13, // normal completion
        0x24630001, 0x34024000, 0x40822000, 13, // audio stand-in
        0x24840001, 0x34024000, 0x40822000, 13, // resumed graphics
    ]
    .into_iter()
    .enumerate()
    {
        sp::write_mem(d, 0x1000 + 4 * i as u64, word, u32::MAX);
    }
    let mut resumed = 0;
    for early in [false, true] {
        for offset in 0..=24 {
            d.rsp.cpu.gpr[3..5].fill(0);
            let completed = d.native.completed;
            let start = d.cpu.cop0.regs[COP0_COUNT_REG];
            run(d, 0);
            if early {
                submit(d);
            }
            d.cpu.cop0.regs[COP0_COUNT_REG] = (start + offset).max(d.cpu.cop0.regs[COP0_COUNT_REG]);
            regs(d, 0x400);
            finish(d);
            let signals = d.rsp.regs[4];
            assert_ne!(signals & SIG2, 0);
            let yielded = signals & SIG1 != 0;
            assert_eq!(yielded, offset < 2, "SP status sample at offset {offset}");
            if !early {
                submit(d);
            }
            assert_eq!(irq(d), sources);
            assert!(pending(d));
            // IP2 must follow the live MI line even while EXL masks delivery.
            mi::write_regs(d, 12, 0x401, u32::MAX);
            assert!(!pending(d));
            mi::write_regs(d, 12, 0x802, u32::MAX);
            assert!(pending(d));
            if early {
                mi::write_regs(d, 0, 0x800, u32::MAX);
            } else {
                regs(d, 8);
            }
            assert!(pending(d));
            assert_eq!(
                irq(d),
                if early {
                    mi::MI_INTR_SP
                } else {
                    mi::MI_INTR_DP
                }
            );
            if early {
                regs(d, 8);
            } else {
                mi::write_regs(d, 0, 0x800, u32::MAX);
            }
            assert!(!pending(d));
            run(d, 40);
            finish(d);
            regs(d, 8);
            if yielded {
                run(d, 56);
                finish(d);
                regs(d, 8);
                resumed += 1;
            }
            assert_eq!(d.rsp.cpu.gpr[3..5], [1, u32::from(yielded)]);
            assert_eq!(irq(d), 0);
            assert_eq!(d.native.completed, completed + 1);
            assert!(events::get_event(d, events::EVENT_TYPE_INT).is_none());
        }
    }
    assert_eq!(resumed, 4);
    d.mi.regs[mi::MI_INTR_MASK_REG] = previous.0;
    d.cpu.cop0.regs[COP0_STATUS_REG] = previous.1;
    device::exceptions::check_pending_interrupts(d);
    println!("PASS SP yield 50 windows, 4 resumes, 46 normal finishes, independent DP");
}

// Exercise both MMIO ports. A status clear is not a completion, a frozen
// END isn't a submission, and reading the meters cannot advance RSP time.
fn dp_counters(d: &mut Device) {
    use device::{memory::AccessSize, rdp::*};
    let write = |d: &mut Device, offset, bits| write_regs_dpc(d, offset, bits, u32::MAX);
    let sample = |d: &mut Device, offset| {
        d.rsp.cpu.running = true;
        d.native.signal.edge = d.cpu.cop0.regs[COP0_COUNT_REG] * 2;
        let value = read_regs_dpc(d, offset, AccessSize::Word);
        d.rsp.cpu.running = false;
        value
    };
    let addr = 0x20_0000;
    let load = [
        0xfd100007u32,
        0x180000,
        0xf5100400,
        0x07000000,
        0xe6000000,
        0,
        0xf4000000,
        0x0701c01c,
        0xe7000000,
        0,
        0xe9000000,
        0,
    ];
    for (i, word) in load.iter().enumerate() {
        let a = addr as usize + i * 4;
        d.rdram.mem[a..a + 4].copy_from_slice(&word.to_ne_bytes());
    }
    for (overclock, clocks, rcp) in [(false, 3, 2), (true, 2, 1)] {
        d.native.restore(&[]);
        d.native.epoch = 0;
        d.rsp.cpu.running = false;
        d.cpu.overclock = overclock;
        d.cpu.cop0.regs[COP0_COUNT_REG] = 300;
        d.rdp.regs_dpc.fill(0);
        d.rdp.wait_frozen = false;
        for event in &mut d.cpu.events {
            event.enabled = false;
        }
        events::remove_event(d, events::EVENT_TYPE_DP);
        write(d, 0, addr);
        write(d, 4, addr);
        write(d, 12, 8);
        write(d, 4, addr + 8);
        device::cop0::add_cycles(d, 90);
        assert_eq!(sample(d, 24), 0);
        assert_eq!(sample(d, 12) & 0x70, 0);
        write(d, 12, 4);
        device::cop0::add_cycles(d, 17 * clocks);
        assert_eq!(sample(d, 24), 17 * rcp);
        assert_eq!(sample(d, 20), 0);
        write(d, 12, 0x200);
        assert_eq!(sample(d, 16), 0);
        rebase_clock(d, 7);
        d.cpu.cop0.regs[COP0_COUNT_REG] = 7;
        device::cop0::add_cycles(d, 5 * clocks);
        assert_eq!(sample(d, 24), 22 * rcp);
        write(d, 12, 0x80);
        assert_eq!(sample(d, 24), 0);
        assert_eq!(sample(d, 12) & 0x70, 0x20);
        write(d, 24, 1234);
        device::cop0::add_cycles(d, (0x1000000 / u64::from(rcp) + 11) * clocks);
        assert_eq!(sample(d, 24), 11 * rcp);
        d.native.restore(&[]);
        device::cop0::add_cycles(d, 90);
        assert_eq!(sample(d, 24), 11 * rcp);
    }

    d.cpu.overclock = false;
    for clear in [false, true] {
        d.native.restore(&[]);
        d.native.epoch = 0;
        d.cpu.cop0.regs[COP0_COUNT_REG] = 300;
        d.rdp.regs_dpc.fill(0);
        write(d, 0, addr);
        write(d, 4, addr + 16);
        device::cop0::add_cycles(d, 90);
        write(d, 4, addr + 48);
        assert_eq!(sample(d, 12) & 0x70, 0x70);
        device::cop0::add_cycles(d, 9);
        let grants = sample(d, 28);
        assert!((1..=6).contains(&grants));
        assert_eq!(sample(d, 20), 6);
        assert_eq!(sample(d, 24), 66);
        if clear {
            write(d, 12, 0x140);
            assert_eq!(sample(d, 12) & 0x70, 0x70);
            assert_eq!(sample(d, 28), 0);
            assert_eq!(sample(d, 20), 0);
            assert_eq!(sample(d, 24), 66);
        }
        while d.native.awaiting_irq {
            assert_eq!(d.cpu.next_event, events::EVENT_TYPE_DP);
            assert!(d.cpu.next_event_count < 500);
            d.cpu.cop0.regs[COP0_COUNT_REG] = d.cpu.next_event_count;
            events::trigger_event(d);
        }
        assert_eq!(sample(d, 12) & 0x70, 0);
        let stopped = d.rdp.regs_dpc;
        assert_eq!(stopped[7], if clear { 16 - grants } else { 16 });
        assert_eq!(stopped[6] - stopped[5], if clear { 66 } else { 60 });
        device::cop0::add_cycles(d, 600);
        for reg in 5..=7 {
            assert_eq!(
                read_regs_dpc(d, reg * 4, AccessSize::Word),
                stopped[reg as usize]
            );
        }
        write(d, 12, 0x1c0);
        assert_eq!(&d.rdp.regs_dpc[5..], &[0, 0, 0]);
    }
    println!("PASS DP counters, split DMA, grants, clear, wrap and restore");
}
