//! Single threaded, isolated guest integration. The real CPU owns every fetch, fault, delay slot and event.
mod arm64;
pub mod boundaries;
pub mod bus;
pub mod edges;
pub mod signal;
mod transfers;
pub(crate) use arm64::kernels::{Bank, Float};
#[path = "machine.rs"]
mod machine;
use crate::{
    device::{self, Device, cop0::COP0_STATUS_REG, rdp::*},
    savestates,
};
use machine::legacy::Renderer;
use std::fs::File;
use std::io::Write;

unsafe extern "C" {
    fn cartello_begin() -> *const [u32; arm64::kernels::WORDS];
    fn cartello_forget();
    fn cartello_leaf(
        regs: &mut [u64; 32],
        words: &[u32; 8],
        count: usize,
        result: &mut u64,
        cursor: &mut u64,
    ) -> u32;
}

#[derive(Default)]
pub struct Session {
    assertions: Option<Vec<u8>>,
    probe: bool,
    pub dac: machine::clock::Dac,
    pub epoch: i128,
    pub(crate) meter: counters::Meter,
    pub pi_requests: u64,
    pub pi_bytes: u64,
    pub timing: bool,
    pub edges: edges::Ledger,
    serial: u32,
    polls: u32,
    pub lines: Option<machine::Lines>,
    scanout: Option<File>,
    pad: Vec<u32>,
    field: usize,
    surface: Option<File>,
    pixels: Option<File>,
    filtered: Option<File>,
    pending: Option<machine::Pending>,
    awaiting_irq: bool,
    hazards: u32,
    state: Vec<u8>,
    fifo: machine::stream::Stream,
    graphics: machine::Graphics,
    pub checkpoint: bool,
    restores: u32,
    translated: u64,
    bank: Option<Bank<'static>>,
    loads: u64,
    stores: u64,
    mapped_data: u64,
    mapped_blocks: u64,
    pub(crate) fp_count: u64,
    longest: usize,
    compiled: u64,
    reused: u64,
    pub chain_steps: u64,
    pub max_chain: usize,
    linked: u64,
    interpreted: u64,
    completed: u32,
    pub bus: bus::Bus,
    pub signal: signal::Signal,
    pub sp_transfers: u32,
    pub sp_instructions: u64,
}

impl Session {
    fn begin_translation(&mut self) {
        // Denial is a supported execution mode. Never construct a callable
        // bank from a failed mapping or retry with broader permissions.
        let ptr = unsafe { cartello_begin() };
        if !ptr.is_null() {
            self.bank = Some(unsafe { Bank::published(ptr) });
        }
    }

    pub fn start(&mut self, pad: &[u8]) -> std::io::Result<()> {
        self.probe = std::env::var_os("CARTELLO_TEST_GAME_PROBE").is_some();
        self.timing = self.probe && std::env::var_os("CARTELLO_TEST_TIMING").is_some();
        if self.timing
            && let Ok(spec) = std::env::var("CARTELLO_TEST_EDGES")
        {
            self.edges = edges::Ledger::parse(&spec).ok_or(std::io::ErrorKind::InvalidInput)?;
            if let Ok(taps) = std::env::var("CARTELLO_TEST_TAPS") {
                for item in taps.split(',') {
                    let n: usize = item.parse().map_err(|_| std::io::ErrorKind::InvalidInput)?;
                    if self.edges.mask & 32 == 0
                        || self.edges.taps.len() >= 32
                        || n >= pad.len() / 4
                        || self.edges.taps.contains(&n)
                    {
                        return Err(std::io::ErrorKind::InvalidInput.into());
                    }
                    self.edges.taps.push(n);
                }
            }
        }
        let max_fields = if self.probe { 108000 } else { 90 };
        assert!(pad.len().is_multiple_of(4) && (8..=max_fields * 4).contains(&pad.len()));
        if self.probe
            || std::env::var_os("CARTELLO_TEST_LINES").is_some()
            || std::env::var_os("CARTELLO_TEST_PRESENT").is_some()
        {
            self.lines = Some(machine::Lines::default());
            if !self.probe {
                self.scanout = Some(File::create_new("scanlines.bin")?);
            }
        }
        self.pad = pad.chunks_exact(4).map(le).collect();
        self.surface = Some(File::create_new("surface.bin")?);
        self.pixels = Some(File::create_new("rgba.bin")?);
        // A single worker owns this immutable bank until process exit.
        self.begin_translation();
        Ok(())
    }

    // Headless component assertions do not require display output. They
    // still execute the real VI, IRQ and DP command paths.
    pub fn start_assertions(&mut self) {
        self.begin_translation();
        self.assertions = Some(Vec::new());
    }

    pub fn end_of_assertions(&mut self, bytes: &[u8]) -> bool {
        let Some(line) = self.assertions.as_mut() else {
            return false;
        };
        for byte in bytes {
            if *byte == b'\n' {
                if line.starts_with(b"Slowest tests:") {
                    return true;
                }
                line.clear();
            } else if line.len() < 256 {
                line.push(*byte);
            }
        }
        false
    }

    pub fn rebase(&mut self, old: u64, new: u64) {
        self.epoch += i128::from(old) - i128::from(new);
        self.dac.rebase(old, new);
        if !self.state.is_empty() {
            machine::legacy::rebase(&mut self.state, old, new);
        }
    }

    pub fn vertical_event(&self, count: u64, reg: usize, value: u32, row: u32) {
        if self.timing && self.field < 4 && (reg <= 7 || reg == 16) && reg != 1 {
            println!("I {} {} {} {} {} 0", self.field, reg, value, count, row);
        }
    }

    pub fn serial_event(&mut self, count: u64, request: bool) {
        if self.timing {
            let (tag, index, limit) = if request {
                ("S", &mut self.serial, 128)
            } else {
                ("J", &mut self.polls, 16)
            };
            if *index < limit {
                *index += 1;
                println!("{tag} {} {} {count}", self.field, index);
            }
        }
    }

    pub fn input(&self) -> u32 {
        if self.assertions.is_some() {
            return 0;
        }
        self.pad[self.field]
    }

    pub fn finish(&self) {
        assert_eq!(self.field, self.pad.len());
        if self.probe && (self.awaiting_irq || !self.fifo.empty()) {
            // A fixed VI cutoff can fall during a new list. It is not
            // an emulated FullSync. Never manufacture an interrupt.
            assert!(self.pending.is_none());
            println!(
                "CUTOFF {} {}",
                u8::from(self.awaiting_irq),
                u8::from(!self.fifo.empty())
            );
        } else {
            assert!(self.pending.is_none() && !self.awaiting_irq && self.fifo.empty());
        }
        if self.bank.is_none() {
            println!("EXECUTION scalar fallback");
        }
        println!(
            "SCHEDULE {} {} {} {} {} {} {} {}",
            self.bus.restarts,
            self.bus.line_stalls,
            self.bus.contended,
            self.bus.posted,
            self.signal.slots,
            self.signal.idle,
            self.signal.dual,
            self.signal.overlap
        );
        let banks = &self.bus.traffic.banks;
        println!(
            "BANKS {} {} {}",
            banks.refreshes, banks.replacements, banks.stalls
        );
        print!("GRANTS {}", self.signal.local);
        for value in self
            .bus
            .traffic
            .served
            .into_iter()
            .chain(self.bus.traffic.waits)
        {
            print!(" {value}");
        }
        println!();
        println!(
            "BUS {} {} {} {} {}",
            self.bus.beats,
            self.bus.interleaved,
            self.bus.queued,
            self.bus.fills,
            self.bus.writebacks
        );
        println!(
            "CHAIN {} {} {}",
            self.chain_steps, self.max_chain, self.linked
        );
        println!(
            "LOWERED {} {} {} {} {}",
            self.loads, self.stores, self.mapped_data, self.mapped_blocks, self.fp_count
        );
        println!(
            "NATIVE {} {} {} {} {} {} {} {} {} {}",
            self.compiled,
            self.reused,
            self.interpreted,
            self.completed,
            self.restores,
            self.sp_transfers,
            self.sp_instructions,
            self.translated,
            self.longest,
            self.hazards
        );
    }

    pub fn executed_native(&self) -> bool {
        self.compiled > 0
            && self.reused > 0
            && self.translated > 0
            && self.completed == 1
            && self.hazards == 1
    }

    pub fn renderer(&self) -> Vec<u8> {
        assert!(self.can_encode());
        self.graphics
            .snapshot(&self.state)
            .expect("invalid v1 graphics state")
    }

    fn can_encode(&self) -> bool {
        self.lines.is_none()
            && !self.signal.active
            && !self.bus.pending()
            && self.pending.is_none()
            && !self.awaiting_irq
            && self.fifo.empty()
            && !self.state.is_empty()
    }

    pub fn restore(&mut self, data: &[u8]) {
        self.bus.cancel();
        self.signal.stop();
        self.fifo = Default::default();
        self.meter = Default::default();
        self.graphics.restore(data);
        self.pending = None;
        self.awaiting_irq = false;
        self.state = data.to_vec();
        unsafe { cartello_forget() };
        self.restores += 1;
    }
}

pub fn validate_renderer(data: &[u8], size: u32) -> Option<()> {
    let state = Renderer::decode(data, (size >> 20) as usize)?;
    // A partial FIFO cannot be resumed by the full-list decoder.
    state.commands.is_empty().then_some(())
}

pub struct Block {
    pub count: usize,
    last: u32,
    exit: arm64::Exit,
    result: u64,
}

impl Block {
    // Called with the faulting/branch PC live and the prefix retired. Branch
    // tests read the old link register, including BLTZAL r31 in a delay slot.
    #[inline]
    pub fn finish(self, d: &mut Device, next: u64) {
        use arm64::Exit::*;
        edges::call(d, self.last);
        match self.exit {
            Branch { likely, link } => {
                if link {
                    d.cpu.gpr[31] = next.wrapping_add(4);
                }
                device::cpu_instructions::branch(d, self.last, self.result != 0, likely);
            }
            Jump { indirect, link } => {
                use device::cpu::State;
                let target = if indirect {
                    self.result
                } else {
                    (next & !0x0fff_ffff) | self.result
                };
                d.cpu.branch_state.pc = target;
                d.cpu.branch_state.state = if target & 3 == 0 {
                    State::Take
                } else {
                    State::TakeAddressError
                };
                if link != 0 {
                    d.cpu.gpr[link as usize] = next.wrapping_add(4);
                }
            }
            Overflow if self.result != 0 => device::exceptions::overflow_exception(d),
            Trap if self.result != 0 => device::exceptions::trap_exception(d),
            _ => {}
        }
    }
}

// Memory and FP issue after the architectural interlock, with the
// faulting PC and branch state live. A failed guard must not modify state.
#[inline]
pub fn specialized(d: &mut Device, word: u32) -> bool {
    let Some(bank) = d.native.bank else {
        d.native.interpreted += 1;
        return false;
    };
    let executed = match word >> 26 {
        0 if matches!(word & 63, 24..=31) => {
            let index = (word & 7) as usize;
            if index >= 4 && !device::memory::wide_allowed(d.cpu.cop0.regs[COP0_STATUS_REG]) {
                false
            } else {
                let a = d.cpu.gpr[((word >> 21) & 31) as usize];
                let b = d.cpu.gpr[((word >> 16) & 31) as usize];
                let p = bank.hilo(index, a, b);
                d.cpu.lo = p.lo;
                d.cpu.hi = p.hi;
                device::cop0::add_cycles(d, [4, 36, 7, 68][index >> 1]);
                true
            }
        }
        17 => device::fpu_instructions::native::issue(d, bank, word),
        26 | 27 | 32..=63 => transfers::issue(d, bank, word),
        _ => false,
    };
    if executed {
        d.native.translated += 1;
    } else {
        d.native.interpreted += 1;
    }
    executed
}

// A completed fetch is authoritative. Limit lookahead to the same
// translated, resident I-cache line. A 32-byte line never crosses a TLB
// page. None of the interior ALU instructions can modify the mapping.
#[inline]
pub fn dispatch(
    d: &mut Device,
    word: u32,
    budget: usize,
    contiguous: bool,
    cursor: &mut u64,
) -> Option<Block> {
    use device::cache::{icache_hit, icache_line};
    d.native.bank?;
    let wide = device::memory::wide_allowed(d.cpu.cop0.regs[COP0_STATUS_REG]);
    let Some(mut exit) = arm64::classify(word, wide).filter(|_| word != 0) else {
        return None;
    };
    let mut code = [0; arm64::MAX_GUEST];
    code[0] = word;
    let mut count = 1;
    let pc = d.cpu.pc;
    let index = icache_line(pc);
    if exit == arm64::Exit::Next && budget > 1 && contiguous && icache_hit(d, index, d.cpu.pc_phys)
    {
        let line = &d.memory.icache[index].words;
        let first = (pc as usize >> 2) & 7;
        if line[first] == word {
            for &next in line[first + 1..].iter().take(budget - 1) {
                let Some(effect) = arm64::classify(next, wide) else {
                    break;
                };
                code[count] = next;
                count += 1;
                exit = effect;
                if exit != arm64::Exit::Next {
                    break;
                }
            }
        }
    }
    let mut result = 0;
    match unsafe { cartello_leaf(&mut d.cpu.gpr, &code, count, &mut result, cursor) } {
        1 => d.native.compiled += 1,
        2 => d.native.reused += 1,
        3 => {
            d.native.reused += 1;
            d.native.linked += 1;
        }
        0 => {
            // A rejected publication never enters the leaf. Issue just
            // the first fetched instruction and disable further attempts.
            d.native.bank = None;
            return None;
        }
        _ => unreachable!("invalid native dispatch status"),
    }
    if count > 1
        && pc >> 30 != 0xffff_ffff_8000_0000u64 >> 30
        && !(0x8000_0000_0000_0000..=0xbfff_ffff_ffff_ffff).contains(&pc)
    {
        d.native.mapped_blocks += 1;
    }
    d.native.translated += count as u64;
    d.native.longest = d.native.longest.max(count);
    Some(Block {
        count,
        last: code[count - 1],
        exit,
        result,
    })
}

fn le(x: &[u8]) -> u32 {
    u32::from_le_bytes(x.try_into().unwrap())
}

// Cartello owns aligned RDRAM in host word order. Every bit pattern is a valid
// u32. Keep the exclusive borrow shorter than the synchronous copy to Metal.
fn words(mem: &mut [u8]) -> &mut [u32] {
    let (before, data, after) = unsafe { mem.align_to_mut::<u32>() };
    assert!(before.is_empty() && after.is_empty());
    data
}

fn blocked(probe: bool, field: usize, reason: &str) -> ! {
    if probe {
        eprintln!("BLOCKED field={field} reason={reason}");
        std::process::exit(2);
    }
    panic!("{reason} at field {field}");
}

pub fn submit(d: &mut Device, now: u64) -> u64 {
    let (probe, field) = (d.native.probe, d.native.field as usize);
    bus::observe(d);
    let regs = &mut d.rdp.regs_dpc;
    let start = regs[DPC_CURRENT_REG] as usize;
    let end = regs[DPC_END_REG] as usize;
    if end == start {
        return 0;
    }
    let xbus = regs[DPC_STATUS_REG] & 1 != 0;
    let source: &[u8] = if xbus { &d.rsp.mem[..] } else { &d.rdram.mem };
    let batch = d
        .native
        .fifo
        .feed(start, end, source, xbus)
        .unwrap_or_else(|error| blocked(probe, field, error));
    d.native.edges.commands(source, start, end, xbus);
    regs[DPC_CURRENT_REG] = end as u32;
    let Some(batch) = batch else { return 0 };
    edges::synced(d);
    assert!(d.native.pending.is_none() && !d.native.awaiting_irq);
    d.native.awaiting_irq = true;
    use machine::stream::Batch;
    let list = match batch {
        Batch::Sync => return 1,
        Batch::Registers => {
            d.native.state.clear();
            d.native.graphics.changed = true;
            return 1;
        }
        Batch::Upload(loads) => {
            let bytes = d
                .native
                .graphics
                .transfers(words(&mut d.rdram.mem), loads)
                .unwrap_or_else(|| blocked(probe, field, "invalid TMEM source"))
                as u64;
            let duration = (bytes.div_ceil(8) * 3).div_ceil(2);
            counters::uploads(d, bytes);
            bus::request(d, bus::Client::Raster, now + duration, duration, bytes);
            d.native.state.clear();
            return duration;
        }
        Batch::Fill(list) => list,
        Batch::Program(programs) => {
            d.native.pending = Some(
                machine::Pending::ordered(
                    words(&mut d.rdram.mem),
                    &programs,
                    now,
                    &mut d.native.graphics,
                )
                .unwrap_or_else(|| blocked(probe, field, "invalid raster program")),
            );
            d.native.state.clear();
            return raster_traffic(d, now);
        }
    };
    // Provisional latency at one pixel per RCP cycle. The host queue and
    // any wait for Metal can never move the scheduled guest interrupt.
    let delay = machine::Pending::latency(&list)
        .unwrap_or_else(|| blocked(probe, field, "unsupported DP fill"));
    d.native.pending = Some(
        machine::Pending::submit(words(&mut d.rdram.mem), &list, now + delay)
            .expect("invalid span or Metal unavailable"),
    );
    let delay = raster_traffic(d, now);
    if list[1] & 0x0200_0000 != 0 {
        // A field-only clear cannot be reconstructed by the v1 fill encoder.
        d.native.state.clear();
    } else if d.native.assertions.is_none() && !d.native.graphics.changed {
        d.native.state =
            machine::legacy::fill_state(&list, (d.rdram.size >> 20) as usize, now + delay);
    }
    delay
}

fn raster_traffic(d: &mut Device, now: u64) -> u64 {
    let pending = d.native.pending.as_mut().unwrap();
    let (duration, bytes) = pending.reserve_window(now);
    let loads = pending.texture_bytes();
    counters::uploads(d, loads);
    bus::request(d, bus::Client::Raster, now + duration, duration, bytes);
    duration
}

// Host coherence is independent of the scheduled DP interrupt. An earlier
// conflicting access joins the Metal submission once, without raising IRQ or
// advancing guest time. Other accesses retain the original guest timeline.
pub fn access(d: &mut Device, address: usize, length: usize) {
    bus::observe(d);
    fence(d, address, length)
}

#[inline]
pub fn store_word(d: &mut Device, at: usize, value: u32, mask: u32) {
    d.native
        .graphics
        .store_word(d.rdram.mem.len(), at, value, mask);
}

pub fn store_span(d: &mut Device, at: usize, count: usize) {
    d.native.graphics.store_span(&d.rdram.mem, at, count);
}

pub fn fence(d: &mut Device, address: usize, length: usize) {
    if d.native
        .pending
        .as_ref()
        .is_some_and(|p| p.overlaps(address, length))
    {
        publish(d);
        d.native.hazards += 1;
    }
}

fn publish(d: &mut Device) {
    if let Some(pending) = d.native.pending.take() {
        pending.retire_into(words(&mut d.rdram.mem), Some(&mut d.native.graphics));
    }
}

pub fn complete(d: &mut Device) {
    assert!(d.native.awaiting_irq);
    publish(d);
    d.native.awaiting_irq = false;
    d.native.completed += 1;
}

pub fn sample_line(d: &mut Device) {
    let regs = d.vi.regs;
    if let Some(lines) = d.native.lines.as_ref() {
        let y = lines.row;
        let width = (regs[2] & 4095) as usize;
        let top = (((regs[10] >> 16) & 1023) as i32 - if regs[6] >= 600 { 45 } else { 35 }) >> 1;
        let idx = (((y as i32 - top).max(0) as usize * (regs[13] & 4095) as usize
            + ((regs[13] >> 16) & 4095) as usize)
            >> 10) as usize;
        let pitch = width * if regs[0] & 3 == 2 { 2 } else { 4 };
        let start = ((regs[1] & 0xffffff) as usize + idx * pitch).saturating_sub(pitch);
        fence(d, start, 4 * pitch);
        d.native
            .lines
            .as_mut()
            .unwrap()
            .sample(
                &regs,
                d.native.field as u32,
                words(&mut d.rdram.mem),
                &d.native.graphics,
            )
            .unwrap_or_else(|| {
                blocked(
                    d.native.probe,
                    d.native.field as usize,
                    "unsupported VI line",
                )
            });
    }
}

pub fn field(d: &mut Device) {
    let regs = d.vi.regs;
    let size = regs[0] & 3;
    if size < 2 {
        return;
    }
    if d.native.assertions.is_some() {
        device::ai::finish_field(d);
        return;
    }
    let beam = d.native.lines.as_ref().map(|lines| {
        lines.finish().unwrap_or_else(|| {
            blocked(
                d.native.probe,
                d.native.field as usize,
                "incomplete VI field",
            )
        })
    });
    if let (Some(output), Some(file)) = (&beam, &mut d.native.scanout) {
        file.write_all(output).unwrap();
    }
    if d.native.probe {
        device::ai::finish_field(d);
        edges::event(d, 127, "FIELD", regs[1] & 0xffffff, regs[2] & 4095, size);
        edges::field(d, &regs);
        if let Some(rgba) = &beam {
            d.native.edges.image(d.native.field, rgba);
        }
        let trace = d.ui.video.behavior.as_mut().unwrap();
        trace.field(&regs);
        trace.flush_probe();
        if d.native.timing {
            println!(
                "T {} {} {} {} {} {} {} {} {} {} {} {} {} {}",
                d.native.field,
                d.cpu.cop0.regs[device::cop0::COP0_COUNT_REG],
                d.native.pi_requests,
                d.native.pi_bytes,
                regs[9] >> 16 & 1023,
                regs[9] & 1023,
                regs[6] & 1023,
                regs[7] & 4095,
                d.vi.current_field(),
                d.vi.leap_phase(),
                d.native.dac.period(),
                d.cpu.fetch.issued,
                d.native.loads + d.native.stores,
                d.native.bus.restarts
            );
        }
        if d.native.field % 30 == 0 {
            if d.native.lines.as_ref().is_some_and(|l| l.closed())
                && regs[9] >> 16 & 1023 == regs[9] & 1023
            {
                println!("B {}", d.native.field);
            } else if let Some(rgba) = &beam {
                let height = rgba.len() / (640 * 4);
                let mut means = [0u8; 144];
                for row in 0..6 {
                    for col in 0..8 {
                        let mut total = [0u32; 3];
                        for y in row * height / 6..(row + 1) * height / 6 {
                            for x in col * 80..(col + 1) * 80 {
                                for c in 0..3 {
                                    total[c] += u32::from(rgba[4 * (640 * y + x) + c]);
                                }
                            }
                        }
                        for c in 0..3 {
                            means[(row * 8 + col) * 3 + c] =
                                (total[c] / (80 * height / 6) as u32) as u8;
                        }
                    }
                }
                println!(
                    "R {} {}",
                    d.native.field,
                    means.iter().map(|b| format!("{b:02x}")).collect::<String>()
                );
            } else {
                println!("UNSUPPORTED_VIDEO {}", d.native.field);
            }
        }
        d.native.field += 1;
        if d.native.field == d.native.pad.len() {
            // Join any submitted Metal work without stepping the guest.
            publish(d);
            d.cpu.running = false;
        }
        return;
    }
    assert_eq!(regs[2] & 4095, 320);
    let origin = (regs[1] & 0xffffff) as usize;
    device::ai::finish_field(d);
    d.ui.video.behavior.as_mut().unwrap().field(&regs);
    let len = 320 * 240 * if size == 2 { 2 } else { 4 };
    access(d, origin, len);
    let image = machine::scanout(words(&mut d.rdram.mem), origin, size).unwrap();
    d.native
        .surface
        .as_mut()
        .unwrap()
        .write_all(&d.rdram.mem[origin..origin + len])
        .unwrap();
    d.native.pixels.as_mut().unwrap().write_all(&image).unwrap();
    if regs[0] & !0x1035f == 0 {
        // Coverage and restoration can fetch one scanline outside the
        // image. Resolve DMA and DP conflicts on those words too.
        let row = len / 240;
        access(
            d,
            origin.checked_sub(row).expect("VI prefix"),
            len + 2 * row,
        );
        let output = machine::display(
            words(&mut d.rdram.mem),
            &regs,
            d.native.field as u32,
            &mut d.native.graphics,
        )
        .expect("unsupported VI");
        let file = d
            .native
            .filtered
            .get_or_insert_with(|| File::create_new("filtered.bin").unwrap());
        for value in [
            d.native.field as u32,
            640,
            if regs[6] >= 600 { 288 } else { 240 },
        ] {
            file.write_all(&value.to_le_bytes()).unwrap();
        }
        file.write_all(&output).unwrap();
    }
    d.native.field += 1;
    if d.native.field == d.native.pad.len() {
        d.cpu.running = false;
    } else if d.native.field == d.native.pad.len() / 2
        && std::env::var_os("CARTELLO_TEST_RESTORE").is_some()
    {
        d.native.checkpoint = true;
    }
}

pub fn checkpoint(d: &mut Device) {
    // v1 cannot encode partial cache lines, posted bytes, RSP pipeline
    // dependencies or active beats. Wait through their normal deadlines.
    bus::observe(d);
    bus::retire_requests(d);
    // V1 can reconstruct an active DAC window from the scheduled event.
    // Defer only while contention has left a different number of beats.
    let now = d.cpu.cop0.regs[device::cop0::COP0_COUNT_REG] * device::bus::CPU;
    if !d.native.bus.traffic.audio_restorable(now)
        || d.native.bus.in_flight()
        || d.native.signal.active
        || d.native.bus.traffic.transient()
    {
        return;
    }
    // Do not open a slot or disturb a running game when the renderer
    // cannot be represented by the v1 writer, including triangle batches.
    d.native.checkpoint = false;
    if !d.native.can_encode() || d.cpu.cop0.is_event {
        println!("CHECKPOINT unavailable renderer state");
        return;
    }
    let path = std::path::Path::new("checkpoint.zip");
    savestates::native_save(d, path);
    // Poison state to distinguish a real restore from continuing execution.
    let architectural = |d: &Device| {
        postcard::to_stdvec(&(
            d.cpu.pc,
            d.cpu.hi,
            d.cpu.lo,
            &d.cpu.cop1,
            &d.cpu.cop0.tlb_entries,
            &d.memory,
        ))
        .unwrap()
    };
    let before = architectural(d);
    let resident = |d: &Device| {
        device::memory::resident_data(d, 0x0040_0000, 4, device::memory::AccessType::Read)
    };
    if d.native.mapped_data != 0 {
        assert_eq!(resident(d).map(|(_, pa, _)| pa), Some(0x001f_0000));
    }
    d.cpu.pc = !d.cpu.pc;
    d.cpu.hi ^= u64::MAX;
    d.cpu.lo ^= u64::MAX;
    d.cpu.cop1.fgr.fill(u64::MAX);
    d.cpu.cop1.fcr31 ^= 3;
    d.cpu.cop0.tlb_entries[0].pfn_even ^= 1;
    d.memory.dcache[0].words.fill(0);
    d.memory.dcache[0].dirty = false;
    d.rdram.mem[0x100000..0x100004].fill(0);
    assert!(savestates::native_load(d, path));
    assert!(
        architectural(d) == before,
        "CPU, TLB or raw cache did not round-trip"
    );
    assert!(
        resident(d).is_none(),
        "stale host translation after restore"
    );
}
