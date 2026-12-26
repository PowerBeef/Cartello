//! Lab-only staging. V1 keeps its original SP FIFO and device layouts.
//! Legacy PI and SP data is already committed. SI completes via its event.
use super::Device;
use crate::device::{
    self,
    bus::{CPU, Port, RCP, Transfer, traffic::Traffic},
    cop0::COP0_COUNT_REG,
    events::EVENT_TYPE_SPDMA,
    rsp_interface::{self, RspDma, SP_DMA_FULL_REG},
};

#[derive(Default)]
pub struct Bus {
    refill: Option<Refill>,
    // VR4300 section 4.6.7. A cached store occupies the single
    // D-cache port in WB, one clock after its DC stage.
    store_wb: Option<u64>,
    port: Port,
    pub traffic: Traffic,
    // Bounded by one 18-bit descriptor. Only the line-driven test
    // worker latches these words. Never serialized in a v1 save.
    pub audio: Vec<u8>,
    pub reply: Option<[u8; 64]>,
    writes: std::collections::VecDeque<Store>,
    low_half: bool,
    pub posted: u64,
    pub contended: u64,
    pub restarts: u64,
    pub line_stalls: u64,
    pub active: Option<Transfer>,
    pub preparing: Option<RspDma>,
    pub staged: [Option<u32>; 2],
    pub beats: u64,
    pub interleaved: u64,
    pub fills: u64,
    pub writebacks: u64,
    pub queued: u64,
}

impl Bus {
    pub fn pending(&self) -> bool {
        self.reply.is_some()
            || self.traffic.transient()
            || self.in_flight()
            || self.staged.iter().any(Option::is_some)
    }
    pub fn has_cpu_work(&self) -> bool {
        self.refill.is_some() || !self.writes.is_empty()
    }
    pub fn in_flight(&self) -> bool {
        self.active.is_some() || self.has_cpu_work() || self.traffic.moving()
    }
    pub fn cancel(&mut self) {
        self.store_wb = None;
        self.audio.clear();
        self.reply = None;
        self.active = None;
        self.preparing = None;
        self.staged = [None; 2];
        self.refill = None;
        self.port = Port::default();
        let old = &self.traffic.banks;
        let counts = (old.refreshes, old.replacements, old.stalls);
        let (served, waits) = (self.traffic.served, self.traffic.waits);
        self.traffic = Traffic::default();
        let banks = &mut self.traffic.banks;
        (banks.refreshes, banks.replacements, banks.stalls) = counts;
        self.traffic.served = served;
        self.traffic.waits = waits;
        self.writes.clear();
        self.low_half = false;
    }
    pub fn begin(&mut self, dma: RspDma) {
        assert!(self.active.is_none());
        self.active = Some(Transfer::new(dma));
    }
    pub fn progress(&self, reg: usize) -> Option<u32> {
        if reg > 3 {
            return None;
        }
        self.active.map(|t| t.registers()[reg.min(2)])
    }
}

#[derive(Clone, Copy)]
struct Store {
    at: u64,
    start: usize,
    value: u64,
    mask: u64,
    high: bool,
}

impl Store {
    fn end(self) -> u64 {
        self.at + u64::from(self.high) * RCP
    }
}

// Same four-entry capacity as the CPU write buffer. The native path
// additionally defers visibility and retains the two masks of a doubleword.
pub fn post(d: &mut Device, address: u64, value: u64, mask: u64, wide: bool, clocks: u64) {
    drain_refill(d);
    observe(d);
    while d.native.bus.writes.len() >= 4 {
        let at = d.native.bus.writes[0].end();
        until(d, at);
    }
    device::cache::before_write(d, address, true);
    let base = d
        .native
        .bus
        .writes
        .back()
        .map_or(now(d), |s| s.end().max(now(d)));
    d.native.bus.writes.push_back(Store {
        at: base + clocks * CPU - u64::from(wide) * RCP,
        start: address as usize & device::rdram::RDRAM_MASK,
        value,
        mask,
        high: wide,
    });
    d.native.bus.posted += 1;
}

fn until(d: &mut Device, at: u64) {
    let count = &mut d.cpu.cop0.regs[COP0_COUNT_REG];
    *count = (*count).max(at.div_ceil(CPU));
    observe(d);
}

pub use crate::device::bus::traffic::Client;

// Ownership stays with the peripheral until both its event and its final
// RDRAM grant. A legacy v1 image has no staged payload.
fn publish_io(d: &mut Device) {
    while let Some((client, span)) = d.native.bus.traffic.ready.pop_front() {
        let target = span.target as usize;
        let n = span.length as usize;
        if client == Client::Audio {
            // Consume RDRAM in grant order. A subsequent store may reuse
            // the buffer long before the next AI_LEN read or VI drain.
            let mut read = 0;
            while read < n {
                let start = (target + read) & device::rdram::RDRAM_MASK;
                let size = (n - read).min(device::rdram::RDRAM_MASK + 1 - start);
                super::fence(d, start, size);
                let bytes = &mut d.native.bus.audio;
                let end = bytes.len() + size;
                if let Some(memory) = d.rdram.mem.get(start..) {
                    bytes.extend_from_slice(&memory[..size.min(memory.len())]);
                }
                bytes.resize(end, 0);
                read += size;
            }
            continue;
        }
        super::fence(d, target, n);
        if client == Client::Cartridge {
            device::cart::rom::copy_span(d, span.source, span.target, span.length);
        } else {
            if span.source == 0 && d.native.lines.is_some() {
                // Latch the reply on its first serial grant. In particular,
                // a VI between issue and reply can change the sampled input.
                d.pif.ram = d.native.bus.reply.unwrap();
                device::pif::update_pif_ram(d);
                d.native.bus.reply = Some(d.pif.ram);
            }
            let reply = d.native.bus.reply.as_ref().unwrap();
            for i in 0..n {
                if let Some(b) = d.rdram.mem.get_mut((target + i) ^ d.byte_swap) {
                    *b = reply[span.source as usize + i];
                }
            }
        }
        super::store_span(d, target, n);
    }
}

pub fn rom_cursor(d: &mut Device) -> Option<(u32, u32)> {
    observe(d);
    d.native.bus.traffic.rom_cursor(now(d))
}

pub fn cancel_io(d: &mut Device, client: Client) {
    observe(d);
    request(d, client, 0, 0, 0);
    let b = &mut d.native.bus;
    if client == Client::Cartridge {
        b.traffic.rom.clear();
    } else {
        b.traffic.serial.clear();
        b.reply = None;
    }
}

pub fn reply(d: &mut Device, address: usize) {
    let bus = &mut d.native.bus;
    bus.reply = Some(d.pif.ram);
    bus.traffic.serial.stage(0, address as u32 & !7, 64);
}

// Raster requests have no staged payload, so the ordinary data hazard
// path can leave their prefix unobserved until retirement. A TMEM counter
// read needs the grants before the current slot, including arbitration.
pub(crate) fn sample_raster(d: &mut Device) {
    observe(d);
    let at = now(d);
    let b = &mut d.native.bus;
    b.traffic.catch_up(&b.port, at);
    publish_io(d);
}

pub fn complete_io(d: &mut Device, client: Client, event: usize) -> bool {
    observe(d);
    let at = now(d);
    let sp = sp_slot(d, at);
    let b = &mut d.native.bus;
    b.traffic.through(&b.port, b.port.slot_end(at), sp);
    publish_io(d);
    if d.native.bus.traffic.unfinished(client) {
        device::events::create_event(d, event, RCP.div_ceil(CPU));
        return false;
    }
    true
}

pub fn request(d: &mut Device, client: Client, end: u64, duration: u64, bytes: u64) {
    let at = now(d);
    let b = &mut d.native.bus;
    b.traffic
        .request(&b.port, client, at, end * CPU, duration * CPU, bytes);
    publish_io(d);
}

pub fn audio_window(d: &mut Device, remaining: u64) {
    retire_requests(d);
    let a = d.ai.fifo[0];
    // A divider/control write can coincide with a bus grant before its
    // first word reaches the DAC. Never re-fetch an already owned beat.
    let pending = a.length - d.native.bus.audio.len() as u64;
    let len = (remaining & !7).min(pending);
    let origin = (a.address + a.length - len) as u32;
    let (end, cadence) = d.native.dac.grants(len);
    d.native
        .bus
        .traffic
        .audio_window(origin, len as u32, end, cadence);
}

pub fn retire_requests(d: &mut Device) {
    let at = now(d);
    let b = &mut d.native.bus;
    b.traffic.catch_up(&b.port, at);
    publish_io(d);
}

#[inline]
pub fn sp_slot(d: &Device, at: u64) -> bool {
    let next = d
        .native
        .bus
        .active
        .and_then(|t| t.remaining())
        .map(|delta| (d.cpu.events[EVENT_TYPE_SPDMA].count * CPU).saturating_sub(delta));
    d.native.bus.port.blocked(at, next)
}

#[inline]
fn denied(d: &mut Device, at: u64, addr: usize, write: bool) -> bool {
    let sp = sp_slot(d, at);
    let b = &mut d.native.bus;
    let owner = b.traffic.through(&b.port, b.port.slot_end(at), sp);
    if !sp && let Some(client) = owner {
        b.traffic.waits[client as usize] += 1;
    }
    let mut busy = sp || owner.is_some();
    if !busy {
        let banks = &mut b.traffic.banks;
        busy = banks.cpu_blocked(b.port.slot_end(at) - 1) || !banks.access(addr, write, true);
        banks.stalls += u64::from(busy);
    }
    d.native.bus.contended += u64::from(busy);
    publish_io(d);
    busy
}

// Synchronous requests may wait. A pending response instead leaves its
// observer at the exact requested time and retries on the next grant.
pub fn acquire(d: &mut Device, mut at: u64, addr: usize, write: bool) -> u64 {
    loop {
        super::signal::sync_until(d, at);
        advance_sp(d, at);
        if !denied(d, at, addr, write) {
            return at;
        }
        at += RCP;
    }
}

fn stores_until(d: &mut Device, ticks: u64) {
    while let Some(s) = d
        .native
        .bus
        .writes
        .front()
        .copied()
        .filter(|s| s.at <= ticks)
    {
        advance_sp(d, s.at);
        if !d.native.bus.low_half && denied(d, s.at, s.start, true) {
            for w in &mut d.native.bus.writes {
                w.at += RCP;
            }
            continue;
        }
        super::fence(d, s.start, 4);
        let shift = if s.high { 32 } else { 0 };
        let bytes = &mut d.rdram.mem[s.start..s.start + 4];
        let mut word = u32::from_ne_bytes(bytes[..].try_into().unwrap());
        device::memory::masked_write_32(
            &mut word,
            (s.value >> shift) as u32,
            (s.mask >> shift) as u32,
        );
        bytes.copy_from_slice(&word.to_ne_bytes());
        super::store_word(d, s.start, word, (s.mask >> shift) as u32);
        if s.high {
            let front = d.native.bus.writes.front_mut().unwrap();
            front.at += RCP;
            front.start += 4;
            front.high = false;
        } else {
            d.native.bus.writes.pop_front();
        }
        d.native.bus.low_half = s.high;
    }
}

// Only this native machine may have a partially filled line. The owner
// is a virtual cache index. The physical RAM offset selects the backing
// bytes even when the CPU accesses a mirror or changes a TLB entry.
#[derive(Clone, Copy)]
struct Refill {
    index: usize,
    ram: usize,
    order: [usize; 4],
    next: usize,
    at: u64,
    issued: u64,
}

impl Bus {
    // A speculative fetch ordered before a younger store must see all
    // older CPU writes when the bus eventually drains. Overlay only the
    // CPU snapshot, in queue order. RDRAM and SP observers stay untouched.
    pub fn forward<const N: usize>(&self, start: usize, mut words: [u32; N]) -> [u32; N] {
        for s in &self.writes {
            for lane in 0..=usize::from(s.high) {
                let at = s.start + lane * 4;
                if (start..start + 4 * N).contains(&at) {
                    let shift = if s.high && lane == 0 { 32 } else { 0 };
                    device::memory::masked_write_32(
                        &mut words[(at - start) / 4],
                        (s.value >> shift) as u32,
                        (s.mask >> shift) as u32,
                    );
                }
            }
        }
        words
    }

    pub fn locked(&self, index: usize) -> bool {
        self.refill.is_some_and(|r| r.index == index)
    }

    pub fn rebase(&mut self, old: u64, new: u64) {
        // MTC0 itself separates any preceding store and a following access.
        self.store_wb = None;
        self.traffic.catch_up(&self.port, old * CPU);
        self.traffic.rebase(old * CPU, new * CPU);
        self.port.rebase(old * CPU, new * CPU);
        for s in &mut self.writes {
            s.at = new * CPU + s.at.saturating_sub(old * CPU);
        }
        if let Some(r) = self.refill.as_mut() {
            r.at = new * CPU + r.at.saturating_sub(old * CPU);
        }
    }
}

#[inline]
fn now(d: &Device) -> u64 {
    if d.rsp.cpu.running {
        return d.native.signal.edge;
    }
    d.cpu.cop0.regs[COP0_COUNT_REG] * CPU
}

/// Called only after a successful cached translation. A delay from a
/// refill, exception, intervening instruction or uncached access absorbs
/// the conflict. Two halves of one scalar doubleword share one DC stage.
#[inline]
pub fn data_port(d: &mut Device) {
    let count = d.cpu.cop0.regs[COP0_COUNT_REG];
    if d.native.bus.store_wb.take() == Some(count) {
        device::cop0::add_cycles(d, 1);
        if d.native.edges.mask & 1 != 0 {
            d.native.edges.port += 1;
        }
    }
}

#[inline]
pub fn cached_store(d: &mut Device) {
    // Loads can restart with the requested word. A store miss instead
    // waits for allocation of the line before advancing to WB.
    d.native.bus.store_wb = Some(d.cpu.cop0.regs[COP0_COUNT_REG] + 1);
}

pub fn restart(d: &mut Device, index: usize, ram: usize, request: u64, latency: u64) {
    let bus = &mut d.native.bus;
    assert!(!bus.has_cpu_work());
    bus.restarts += 1;
    bus.fills += 1;
    // The load-miss sweep measures use of word zero at an integer CPU
    // boundary. Preserve that observation and the SysAD data phase.
    let first = (d.cpu.cop0.regs[COP0_COUNT_REG] + latency) * CPU - 1;
    bus.refill = Some(Refill {
        index,
        ram,
        order: device::bus::refill_order::<4>(request),
        next: 0,
        at: first,
        issued: d.cpu.fetch.issued,
    });
    wait_for(d, 1 + ((request >> 2) & 1) as usize);
}

fn wait_for(d: &mut Device, words: usize) {
    while let Some(r) = d.native.bus.refill {
        if r.next >= words {
            break;
        }
        let cycles = r.at.div_ceil(CPU);
        let count = &mut d.cpu.cop0.regs[COP0_COUNT_REG];
        *count = (*count).max(cycles);
        observe(d);
    }
}

#[inline]
pub fn lock_line(d: &mut Device, index: usize, address: u64) {
    if let Some(r) = d.native.bus.refill.filter(|r| r.index == index) {
        // LD/SD and their partial variants issue the second word through
        // the scalar bus with the same issued-instruction number.
        let pair = r.issued == d.cpu.fetch.issued
            && r.next == 1
            && (address as usize & device::rdram::RDRAM_MASK) == r.ram + 4 * r.order[1];
        if !pair && r.at > now(d) {
            d.native.bus.line_stalls += 1;
        }
        wait_for(d, if pair { 2 } else { 4 });
    }
}

#[inline]
pub fn drain(d: &mut Device) {
    drain_refill(d);
    while let Some(s) = d.native.bus.writes.back() {
        until(d, s.end());
    }
}

pub fn drain_refill(d: &mut Device) {
    if d.native.bus.refill.is_some() {
        wait_for(d, 4);
    }
}

#[inline]
pub fn observe(d: &mut Device) {
    if d.native.bus.in_flight() || d.native.signal.active {
        observe_at(d, now(d));
    }
}

pub fn observe_at(d: &mut Device, ticks: u64) {
    super::signal::sync_until(d, ticks);
    if !d.native.bus.writes.is_empty() {
        stores_until(d, ticks);
    }
    while let Some(mut r) = d.native.bus.refill.filter(|r| r.at <= ticks) {
        advance_sp(d, r.at);
        if r.next & 1 == 0 && denied(d, r.at, r.ram, false) {
            r.at += RCP;
            d.native.bus.refill = Some(r);
            continue;
        }
        let word = r.order[r.next];
        let start = r.ram + word * 4;
        super::fence(d, start, 4);
        d.memory.dcache[r.index].words[word] =
            u32::from_ne_bytes(d.rdram.mem[start..start + 4].try_into().unwrap());
        r.next += 1;
        r.at += RCP;
        d.native.bus.refill = (r.next != 4).then_some(r);
    }
    advance_sp(d, ticks);
    if d.native.bus.traffic.moving() {
        let b = &mut d.native.bus;
        b.traffic.catch_up(&b.port, ticks);
        publish_io(d);
    }
}

fn advance_sp(d: &mut Device, ticks: u64) {
    if d.native.bus.active.is_none() {
        return;
    }
    // A single miss can outlast the current descriptor and reach the
    // first beat of its successor. Handoff never runs RSP code or takes
    // an IRQ. The final completion remains with the scheduler.
    loop {
        let event = d.cpu.events[EVENT_TYPE_SPDMA];
        if !event.enabled {
            break;
        }
        let end = event.count * CPU;
        // Model one RCP clock of descriptor setup before completion.
        // The exact lead is provisional. Both visible pointers and the
        // final data beat still belong to the current descriptor.
        if d.rsp.regs[SP_DMA_FULL_REG] != 0
            && d.native.bus.preparing.is_none()
            && ticks + RCP >= end
        {
            rsp_interface::prepare_next(d);
        }
        if ticks < end || d.native.bus.preparing.is_none() {
            break;
        }
        rsp_interface::fifo_pop(d);
    }
    let end = d.cpu.events[EVENT_TYPE_SPDMA].count * CPU;
    deliver(d, end.saturating_sub(ticks));
}

fn deliver(d: &mut Device, left: u64) {
    while let Some(t) = d.native.bus.active.as_mut() {
        let Some(remaining) = t.remaining() else {
            break;
        };
        let Some(beat) = t.take_due(left) else { break };
        let when = (d.cpu.events[EVENT_TYPE_SPDMA].count * CPU).saturating_sub(remaining);
        let b = &mut d.native.bus;
        b.traffic.through(&b.port, b.port.slot_end(when), true);
        b.traffic.banks.advance(when);
        b.traffic.banks.access(beat.ram, beat.to_ram, false);
        b.port.reserve(when);
        publish_io(d);
        super::fence(d, beat.ram, 8);
        for lane in [0, 4] {
            let sp = beat.sp + lane;
            let ram = beat.ram + lane;
            if beat.to_ram {
                let word = u32::from_be_bytes(d.rsp.mem[sp..sp + 4].try_into().unwrap());
                super::edges::audio_write(d, ram, word);
                if let Some(out) = d.rdram.mem.get_mut(ram..ram + 4) {
                    out.copy_from_slice(&word.to_ne_bytes());
                    super::store_word(d, ram, word, u32::MAX);
                }
            } else {
                let word = d
                    .rdram
                    .mem
                    .get(ram..ram + 4)
                    .map_or(0, |bytes| u32::from_ne_bytes(bytes.try_into().unwrap()));
                d.rsp.mem[sp..sp + 4].copy_from_slice(&word.to_be_bytes());
                if sp & 0x1000 != 0 {
                    d.rsp.cpu.instructions[(sp & 4095) / 4] =
                        device::rsp_cpu::decode_opcode(d, word);
                }
            }
        }
        d.native.bus.beats += 1;
        d.native.bus.interleaved += u64::from(left != 0);
    }
}

pub fn finish(d: &mut Device) {
    // Finish exactly one descriptor. Never observe a later transfer here.
    deliver(d, 0);
    if let Some(t) = d.native.bus.active.take() {
        let [sp, ram, len] = t.registers();
        d.rsp.regs[..4].copy_from_slice(&[sp, ram, len, len]);
    }
}
