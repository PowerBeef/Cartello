//! Opt-in, bounded event ledger for isolated workers only. Never serialized.
//! Observation has no IO callbacks into the guest. All times are CPU clocks.
use super::Device;
use crate::device::cop0::COP0_COUNT_REG;
const MULT: u64 = 1_099_511_628_211;

#[derive(Default)]
pub struct Ledger {
    pub mask: u8,
    first: usize,
    last: usize,
    watch: Vec<u32>,
    pub taps: Vec<usize>,
    lines: [u64; 16],
    events: usize,
    pub hits: u64,
    pub read_hits: u64,
    pub misses: u64,
    pub writebacks: u64,
    pub instruction_misses: u64,
    pub interlocks: u64,
    pub port: u64,
    pub annulled: u64,
    pub maintenance: u64,
    pub hilo: u64,
    pub uncached: u64,
    pub other: u64,
    pub data_cycles: u64,
    pub fetch_cycles: u64,
    pub polls: u32,
    words: u32,
    digest: u64,
    addresses: u64,
    onset_words: u32,
    onset_digest: u64,
    packet: u64,
    packet_words: u32,
    parameters: usize,
    color: Option<(u32, u32)>,
    runs: Vec<(u32, u32, u32)>,
    audio_task: Option<(u32, u64)>,
}

impl Ledger {
    pub(super) fn parse(spec: &str) -> Option<Self> {
        let mut args = spec.split(',');
        let mut value = Self {
            mask: args.next()?.parse().ok()?,
            first: args.next()?.parse().ok()?,
            last: args.next()?.parse().ok()?,
            ..Self::default()
        };
        if !(1..=127).contains(&value.mask)
            || value.last > 108000
            || value.last.checked_sub(value.first)? > 16
        {
            return None;
        }
        for pc in args {
            if value.watch.len() == 32 || pc.len() > 8 {
                return None;
            }
            let pc = u32::from_str_radix(pc, 16).ok()?;
            if pc & 3 != 0 {
                return None;
            }
            let line = (pc >> 5 & 1023) as usize;
            value.lines[line >> 6] |= 1 << (line & 63);
            value.watch.push(pc);
        }
        Some(value)
    }
    pub(super) fn image(&self, field: usize, rgba: &[u8]) {
        if self.mask & 32 == 0 {
            return;
        }
        if self.taps.contains(&field) {
            use std::io::Write;
            let mut out = std::fs::File::create_new(format!("field-{field}.rgba")).unwrap();
            out.write_all(rgba).unwrap();
        }
        let mut h = 0u64;
        for pixel in rgba.chunks_exact(4) {
            for &channel in &pixel[..3] {
                h = h.wrapping_mul(MULT) ^ u64::from(channel);
            }
        }
        println!("IMAGE {field} 640 {} {h:016x}", rgba.len() / (640 * 4));
    }
}

#[inline]
pub fn event(d: &mut Device, mask: u8, label: &str, x: u32, y: u32, z: u32) {
    if d.native.edges.mask & mask != 0 {
        emit(d, label, x, y, z);
    }
}

#[cold]
fn emit(d: &mut Device, label: &str, x: u32, y: u32, z: u32) {
    let n = &mut d.native;
    let e = &mut n.edges;
    e.events += 1;
    assert!(e.events <= 500000, "too many test events");
    let count = d.cpu.cop0.regs[COP0_COUNT_REG];
    println!(
        "E {label} {} {} {count} {} {} {} {} {} {x} {y} {z} {} {} {} {} {} {} {} {} {} {}",
        n.field,
        n.epoch + i128::from(count),
        n.translated + n.interpreted,
        e.hits + n.loads + n.stores,
        e.misses,
        e.writebacks,
        e.instruction_misses,
        e.interlocks,
        e.data_cycles,
        e.fetch_cycles,
        e.read_hits + n.loads,
        e.port,
        e.maintenance,
        e.hilo,
        e.uncached,
        e.other,
        e.annulled
    );
}

// If an interior instruction is watched, end its preceding block immediately
// before it. No extra fetch, bus transaction or guest clock is charged.
pub fn instruction(d: &mut Device, stall: u64, budget: usize) -> usize {
    let pc = d.cpu.pc as u32;
    let e = &mut d.native.edges;
    let line = (pc >> 5 & 1023) as usize;
    if e.lines[line >> 6] & (1 << (line & 63)) == 0 {
        e.interlocks += stall;
        return budget;
    }
    let mut stop = budget;
    let mut hit = false;
    for &target in &e.watch {
        let i = (target.wrapping_sub(pc) >> 2) as usize;
        if i == 0 {
            hit = true;
        } else {
            stop = stop.min(i);
        }
    }
    if hit {
        emit(d, "WATCH", pc, d.cpu.gpr[31] as u32, d.cpu.gpr[29] as u32);
    }
    d.native.edges.interlocks += stall;
    stop
}

// Sample after the dependency check. A WATCH boundary includes the
// instruction fetch, but no issue cost for that instruction. Exclude
// data-cache time accounted for separately and preserve Count rebases.
#[inline]
pub fn execution_clock(d: &Device) -> i128 {
    let e = &d.native.edges;
    d.native.epoch + i128::from(d.cpu.cop0.regs[COP0_COUNT_REG])
        - i128::from(e.port)
        - i128::from(e.data_cycles)
}

#[inline]
pub fn account(d: &mut Device, word: u32, start: i128) {
    let elapsed = execution_clock(d) - start;
    if elapsed <= 0 {
        return;
    }
    let e = &mut d.native.edges;
    let target = match word >> 26 {
        47 => &mut e.maintenance,
        0 if matches!(word & 63, 24..=31) => &mut e.hilo,
        26 | 27 | 32..=63 => &mut e.uncached,
        _ => &mut e.other,
    };
    *target += elapsed as u64;
}

#[inline]
pub fn call(d: &mut Device, instruction: u32) {
    let e = &d.native.edges;
    if instruction >> 26 == 3 && e.mask & 1 != 0 && (e.first..e.last).contains(&d.native.field) {
        let pc = d.cpu.pc as u32;
        let target = (pc.wrapping_add(4) & 0xf0000000) | (instruction & 0x03ffffff) << 2;
        emit(d, "CALL", pc, target, d.cpu.gpr[31] as u32);
    }
}

pub fn sp(d: &mut Device, label: &str, value: u32, source: bool) {
    if d.native.edges.mask & 2 != 0 {
        let task = u32::from_be_bytes(d.rsp.mem[0xfc0..0xfc4].try_into().unwrap());
        emit(d, label, value, source as u32, task);
        if label == "BREAK"
            && let Some((bytes, digest)) = d.native.edges.audio_task.take()
        {
            emit(d, "ASPW", bytes, (digest >> 32) as u32, digest as u32);
        }
    }
}

// Observations only. Never force a writeback, join Metal, read the
// bus or advance the guest clock. These are snapshots at task launch
// and descriptor acceptance, not a claim about the data later fetched.
pub fn audio_snapshot(d: &mut Device, tag: &str, at: u32, bytes: u32) {
    if d.native.edges.mask & 4 == 0 {
        return;
    }
    let start = at as usize;
    if (at | bytes) & 3 != 0 || bytes > 0x40000 || start + bytes as usize > d.rdram.mem.len() {
        emit(d, tag, u32::MAX, 0, 0);
        return;
    }
    let mut h = 0u64;
    for word in d.rdram.mem[start..start + bytes as usize].chunks_exact(4) {
        h = h.wrapping_mul(MULT) ^ u64::from(u32::from_ne_bytes(word.try_into().unwrap()));
    }
    emit(d, tag, bytes, (h >> 32) as u32, h as u32);
}

// One aggregate for the task's SP-to-RDRAM DMA traffic through BREAK.
// Include destination addresses so equal bytes in another slot differ.
#[inline]
pub fn audio_write(d: &mut Device, at: usize, value: u32) {
    if let Some((n, h)) = &mut d.native.edges.audio_task {
        *n = n.wrapping_add(4);
        *h = (h.wrapping_mul(MULT) ^ (at & 0xfffffc) as u64).wrapping_mul(MULT) ^ u64::from(value);
    }
}

pub fn pcm(d: &mut Device, address: usize, bytes: &[u8]) {
    if d.native.edges.mask & 4 == 0 {
        return;
    }
    for (index, word) in bytes.chunks_exact(4).enumerate() {
        let i = (address + index * 4) & crate::device::rdram::RDRAM_MASK;
        let data = u32::from_ne_bytes(word.try_into().unwrap());
        if data != 0 || d.native.edges.onset_words != 0 {
            if d.native.edges.onset_words == 0 {
                emit(d, "ONSET", d.native.edges.words, i as u32, 0);
            }
            let e = &mut d.native.edges;
            e.onset_digest = e.onset_digest.wrapping_mul(MULT) ^ u64::from(data);
            e.onset_words += 1;
            if e.onset_words & 255 == 0 {
                let words = e.onset_words;
                let h = std::mem::take(&mut e.onset_digest);
                emit(d, "ACTIVE", words, (h >> 32) as u32, h as u32);
            }
        }
        let e = &mut d.native.edges;
        e.addresses = e.addresses.wrapping_mul(MULT) ^ i as u64;
        e.digest = e.digest.wrapping_mul(MULT) ^ u64::from(data);
        e.words += 1;
        if e.words & 255 == 0 {
            let h = std::mem::take(&mut e.digest);
            let a = std::mem::take(&mut e.addresses);
            let words = e.words;
            emit(d, "PCM", words, (h >> 32) as u32, h as u32);
            emit(d, "ADDR", words, (a >> 32) as u32, a as u32);
        }
    }
}

pub fn go(d: &mut Device) {
    if d.native.edges.mask & 2 != 0 {
        let word = |i: usize| u32::from_be_bytes(d.rsp.mem[i..i + 4].try_into().unwrap());
        let (kind, flags, ptr, bytes) = (word(0xfc0), word(0xfc4), word(0xff0), word(0xff4));
        emit(d, "GO", kind, flags, ptr);
        let audio = kind == 2 && d.native.edges.mask & 4 != 0;
        d.native.edges.audio_task = audio.then_some((0, 0));
        if audio {
            audio_snapshot(d, "ACMD", ptr, bytes);
        }
    }
}

impl Ledger {
    pub fn commands(&mut self, source: &[u8], start: usize, end: usize, xbus: bool) {
        if self.mask & 32 == 0 {
            return;
        }
        // feed has validated the range. Observe raw transport words before
        // masking unused fields, accumulating through split END writes.
        for at in (start..end).step_by(8) {
            let offset = if xbus { at & 4095 } else { at };
            let pair = &source[offset..offset + 8];
            let read = |bytes: &[u8]| {
                let data = bytes.try_into().unwrap();
                if xbus {
                    u32::from_be_bytes(data)
                } else {
                    u32::from_ne_bytes(data)
                }
            };
            let hi = read(&pair[..4]);
            let lo = read(&pair[4..]);
            for word in [hi, lo] {
                self.packet = self.packet.wrapping_mul(MULT) ^ u64::from(word);
            }
            self.packet_words += 2;
            // Skip every parameter, including across DPC_END writes. A
            // gradient or a texel coordinate can resemble SetColorImage.
            if self.parameters != 0 {
                self.parameters -= 1;
                continue;
            }
            let op = u64::from(hi >> 24) | 0xc0;
            self.parameters = super::machine::stream::command_words(op) - 1;
            match op {
                0xff => self.color = Some((lo & 0xffffff, hi & 0xf803ff)),
                0xc8..=0xcf | 0xe4 | 0xe5 | 0xf6 => {
                    let (address, layout) = self.color.unwrap_or((u32::MAX, 0));
                    match self.runs.last_mut() {
                        Some((a, l, count)) if (*a, *l) == (address, layout) => *count += 1,
                        _ => self.runs.push((address, layout, 1)),
                    }
                }
                _ => {}
            }
        }
    }
}
pub fn synced(d: &mut Device) {
    let e = &mut d.native.edges;
    if e.mask & 32 != 0 {
        debug_assert_eq!(e.parameters, 0);
        let (words, h) = (
            std::mem::take(&mut e.packet_words),
            std::mem::take(&mut e.packet),
        );
        // The FIFO bounds the run count. Keep the binding across FullSync.
        let mut runs = std::mem::take(&mut e.runs);
        let primitives = runs.iter().map(|r| r.2).sum();
        emit(d, "TARGETS", runs.len() as u32, primitives, words);
        for (address, layout, count) in runs.drain(..) {
            emit(d, "TARGET", address, layout, count);
        }
        d.native.edges.runs = runs;
        emit(d, "SYNC", words, (h >> 32) as u32, h as u32);
    }
}

pub fn field(d: &mut Device, regs: &[u32]) {
    let e = &d.native.edges;
    if e.mask & 4 != 0 {
        let (words, h) = (e.words, e.digest);
        emit(d, "TAIL", words, (h >> 32) as u32, h as u32);
    }
    if d.native.edges.mask & 32 == 0 {
        return;
    }
    emit(
        d,
        "MODE",
        regs[0] & 0x35f,
        regs[12] & 0xfff0fff,
        regs[13] & 0xfff0fff,
    );
    emit(
        d,
        "AREA",
        regs[9] & 0x3ff03ff,
        regs[10] & 0x3ff03ff,
        (regs[6] & 1023) << 1 | d.vi.wrap_parity(),
    );
    if !d.native.fifo.empty() {
        return;
    }
    let origin = (regs[1] & 0xffffff) as i32;
    let width = (regs[2] & 4095) as i32;
    let size = regs[0] & 3;
    if !(1..=1024).contains(&width) || size < 2 {
        return;
    }
    let stride = width * if size == 2 { 2 } else { 4 };
    let mut observe = |tag, start: i32, length: i32| {
        if start < 0
            || (start | length) & 3 != 0
            || start + length > d.rdram.size as i32
            || d.native
                .pending
                .as_ref()
                .is_some_and(|p| p.overlaps(start as usize, length as usize))
        {
            return;
        }
        let bytes = &d.rdram.mem[start as usize..(start + length) as usize];
        let h = bytes.chunks_exact(4).fold(0u64, |h, b| {
            h.wrapping_mul(MULT) ^ u64::from(u32::from_ne_bytes(b.try_into().unwrap()))
        });
        emit(d, tag, length as u32, (h >> 32) as u32, h as u32);
    };
    observe("WINDOW", origin, stride * 240);
    // End-of-field footprint only. Actual beam latches can change
    // mid-frame. Include the support rows of the two filter taps.
    let pal = regs[6] & 1023 >= 600;
    let offset = if pal { 45 } else { 35 };
    let top = (((regs[10] >> 16) & 1023) as i32 - offset) >> 1;
    let bottom = ((regs[10] & 1023) as i32 - offset) >> 1;
    let (first, stop) = (top.max(0), bottom.min(if pal { 288 } else { 240 }));
    let row = |y| ((y - top) * (regs[13] & 4095) as i32 + ((regs[13] >> 16) & 4095) as i32) >> 10;
    if stop > first && regs[9] >> 16 & 1023 != regs[9] & 1023 {
        observe(
            "SUPPORT",
            origin + (row(first) - 1) * stride,
            (row(stop - 1) - row(first) + 4) * stride,
        );
    }
}
