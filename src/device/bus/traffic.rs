//! Native RI bandwidth model. All deadlines use half CPU clocks. The
//! SI and PI grants queue data for publication by the device owner.
use super::{Port, RCP};
pub mod cartridge;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(usize)]
pub enum Client {
    Video,
    Audio,
    Serial,
    Cartridge,
    Raster,
}
use Client::*;
const ORDER: [Client; 5] = [Video, Audio, Serial, Cartridge, Raster];

#[derive(Clone, Copy, Default)]
struct Stream {
    end: u64,
    span: u64,
    total: u64,
    left: u64,
    carry: u64,
    origin: Option<usize>,
    // Optional exact spacing for a phase-locked AI window.
    cadence: Option<[u64; 3]>,
}

fn beats_remaining(end: u64, span: u64, total: u64, now: u64) -> u64 {
    if span == 0 {
        0
    } else {
        (end.saturating_sub(now).min(span) * total).div_ceil(span)
    }
}

impl Stream {
    fn next(self) -> u64 {
        if self.carry != 0 {
            return 0;
        }
        if self.left == 0 {
            return u64::MAX;
        }
        // The last grant falls in the last slot before the event.
        // Use the original denominator even after a Count rewrite.
        let offset = if let Some([step, bias, scale]) = self.cadence {
            (step * (self.left - 1) + bias) / scale
        } else {
            self.span * (self.left - 1) / self.total
        };
        self.end.saturating_sub(1 + offset)
    }

    fn take(&mut self) {
        if self.carry != 0 {
            self.carry -= 1;
        } else {
            self.left -= 1;
        }
    }
}

// A DMA may have several discontiguous destinations, including masked
// halfwords at PI page boundaries. Each grant advances one aligned beat.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub source: u32,
    pub target: u32,
    pub length: u32,
}
#[derive(Default)]
pub struct Payload {
    spans: std::collections::VecDeque<Span>,
}

impl Payload {
    pub fn stage(&mut self, source: u32, target: u32, length: u32) {
        if length != 0 {
            self.spans.push_back(Span {
                source,
                target,
                length,
            });
        }
    }
    pub fn grants(&self) -> u64 {
        self.spans
            .iter()
            .map(|s| u64::from((s.length + (s.target & 7)).div_ceil(8)))
            .sum()
    }
    fn beat(&mut self) -> Option<Span> {
        let s = self.spans.front_mut()?;
        let length = s.length.min(8 - (s.target & 7));
        let beat = Span { length, ..*s };
        s.source += length;
        s.target += length;
        s.length -= length;
        if s.length == 0 {
            self.spans.pop_front();
        }
        Some(beat)
    }
    pub fn clear(&mut self) {
        self.spans.clear();
    }
}

#[derive(Default)]
pub struct Traffic {
    pub audio: Payload,
    pub serial: Payload,
    pub rom: Payload,
    window: Option<cartridge::Window>,
    pub ready: std::collections::VecDeque<(Client, Span)>,
    pub banks: super::banks::Banks,
    streams: [Stream; 5],
    next: Option<u64>,
    cursor: u64,
    owner: Option<Client>,
    pub served: [u64; 5],
    pub waits: [u64; 5],
}

impl Traffic {
    fn refresh(&mut self) {
        let due = self.streams.iter().map(|s| s.next()).min().unwrap();
        self.next = (due != u64::MAX).then_some(due);
    }

    pub fn busy(&self, now: u64) -> bool {
        self.next.is_some() || (self.owner.is_some() && now < self.cursor)
    }

    // VI and AI consume sequential data. Skip the already elapsed prefix
    // when reconstructing a continuous interval from a restored event.
    pub fn track_reads(&mut self, client: Client, origin: usize) {
        self.streams[client as usize].origin = Some(origin);
    }
    // Remaining octbytes include a beat deferred by a previous collision.
    pub fn audio_bytes(&self) -> u64 {
        let stream = &self.streams[Audio as usize];
        8 * (stream.left + stream.carry)
    }

    // A running line-based DAC supplies an absolute fetch phase. This
    // is a new or retimed request, so no part of the new span is history.
    // A v1 reload still uses request() to reconstruct its elapsed prefix.
    #[cfg(cartello_native)]
    pub fn audio_window(&mut self, origin: u32, bytes: u32, end: u64, cadence: [u64; 3]) {
        assert_eq!(bytes & 7, 0);
        let total = u64::from(bytes / 8);
        self.audio.clear();
        self.audio.stage(0, origin, bytes);
        self.streams[Audio as usize] = Stream {
            end,
            cadence: Some(cadence),
            total,
            left: total,
            ..Stream::default()
        };
        self.refresh();
    }

    pub fn audio_restorable(&self, now: u64) -> bool {
        let s = &self.streams[Audio as usize];
        s.cadence.is_none()
            && s.carry == 0
            && s.left == beats_remaining(s.end, s.span, s.total, now)
    }

    pub fn unfinished(&self, client: Client) -> bool {
        self.streams[client as usize].next() != u64::MAX
    }
    pub fn moving(&self) -> bool {
        !self.ready.is_empty()
            || !self.audio.spans.is_empty()
            || !self.serial.spans.is_empty()
            || !self.rom.spans.is_empty()
    }
    pub fn transient(&self) -> bool {
        [Serial, Cartridge, Raster]
            .iter()
            .any(|&c| self.streams[c as usize].next() != u64::MAX)
    }

    // Before replacing a window, account for its grants up to the start
    // of the current slot. A pending collision survives the handoff.
    pub fn request(
        &mut self,
        port: &Port,
        client: Client,
        now: u64,
        end: u64,
        span: u64,
        bytes: u64,
    ) {
        self.catch_up(port, now);
        if client == Cartridge {
            self.window = None;
        }
        let s = &mut self.streams[client as usize];
        let total = bytes.div_ceil(8).min(span / RCP);
        let left = beats_remaining(end, span, total, now);
        let carry = if bytes == 0 || s.end > now {
            0
        } else {
            s.left + s.carry
        };
        *s = Stream {
            end,
            span,
            total,
            left,
            carry,
            origin: None,
            cadence: None,
        };
        self.refresh();
    }

    pub fn rebase(&mut self, old: u64, new: u64) {
        self.banks.rebase(old, new);
        if let Some(w) = &mut self.window {
            w.rebase(old, new);
        }
        for s in &mut self.streams {
            s.end = new + s.end.saturating_sub(old);
        }
        self.cursor = new + self.cursor.saturating_sub(old);
        self.refresh();
    }

    pub fn catch_up(&mut self, port: &Port, now: u64) {
        let start = port.slot_end(now).saturating_sub(RCP);
        if start > self.cursor {
            self.through(port, start, false);
        }
    }

    // The SP reserves an announced transfer first. A loser retains its
    // beat. Exact RI priority is provisional. Skip empty slots, even for
    // a CPU that slept for an entire video field.
    pub fn through(&mut self, port: &Port, end: u64, sp: bool) -> Option<Client> {
        if end <= self.cursor {
            return self.owner;
        }
        self.owner = None;
        while let Some(next) = self.next.filter(|&next| next < end) {
            let until = port.slot_end(next.max(self.cursor));
            // A refresh can consume the last slot without advancing
            // the stream. Never retire its retry beyond this observer.
            if until > end || (until == end && sp) {
                break;
            }
            if self.banks.advance(until - 1) {
                self.banks.stalls += 1;
                self.cursor = until;
                continue;
            }
            let client = ORDER
                .into_iter()
                .find(|&c| self.streams[c as usize].next() < until)
                .unwrap();
            let beat = match client {
                Audio => self.audio.beat(),
                Serial => self.serial.beat(),
                Cartridge => self.rom.beat(),
                _ => None,
            };
            if let Some(span) = beat {
                self.banks
                    .access(span.target as usize, client != Audio, false);
                // Coalesce only adjacent grants from the same producer.
                // Long sleeps must not allocate one record per octbyte.
                if let Some((previous, tail)) = self.ready.back_mut()
                    && *previous == client
                    && tail.target + tail.length == span.target
                    && tail.source + tail.length == span.source
                {
                    tail.length += span.length;
                } else {
                    self.ready.push_back((client, span));
                }
            } else {
                let stream = &self.streams[client as usize];
                if let Some(base) = stream.origin
                    && stream.carry == 0
                {
                    let offset = 8 * (stream.total - stream.left) as usize;
                    self.banks.access(base + offset, false, false);
                }
            }
            self.streams[client as usize].take();
            if client == Cartridge && !self.unfinished(Cartridge) {
                self.advance_rom();
            }
            self.served[client as usize] += 1;
            self.cursor = until;
            self.refresh();
            if until == end {
                self.owner = Some(client);
                break;
            }
        }
        self.cursor = end;
        self.owner
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn coincident_clients_retry_and_do_not_repeat() {
        let port = Port::default();
        let mut a = Traffic::default();
        for c in ORDER {
            a.request(&port, c, 0, 6, 6, 8);
        }
        assert!(a.busy(0) && a.transient());
        assert_eq!(a.through(&port, 3, false), None);
        assert_eq!(a.through(&port, 6, true), None);
        for (i, c) in ORDER.into_iter().enumerate() {
            let end = 9 + i as u64 * RCP;
            for _ in 0..2 {
                assert_eq!(a.through(&port, end, false), Some(c));
            }
        }
        assert!(!a.transient() && !a.busy(21));
        assert_eq!(a.served, [1; 5]);
        assert_eq!(a.waits, [0; 5]);
    }

    #[test]
    fn audio_retry_cannot_be_reconstructed_from_the_dac_deadline() {
        let mut t = Traffic::default();
        let p = Port::default();
        t.request(&p, Audio, 0, 12, 12, 16);
        t.request(&p, Video, 0, 6, 6, 8);
        assert!(t.audio_restorable(0));
        assert_eq!(t.through(&p, 6, false), Some(Video));
        assert_eq!(t.audio_bytes(), 16);
        assert!(!t.audio_restorable(6));
        assert_eq!(t.through(&p, 9, false), Some(Audio));
        assert_eq!(t.audio_bytes(), 8);
        assert!(t.audio_restorable(9));
        t.rebase(9, 18);
        assert!(t.audio_restorable(18));
        assert_eq!(t.through(&p, 21, false), Some(Audio));
        assert!(t.audio_restorable(21));
        assert_eq!(t.audio_bytes(), 0);
    }

    #[test]
    fn fractional_streams_and_rebase_match_a_slot_walk() {
        for old in 9..=35 {
            let mut port = Port::default();
            let mut a = Traffic::default();
            let mut b = Traffic::default();
            for t in [&mut a, &mut b] {
                t.request(&port, Video, 0, 61, 61, 64);
                t.request(&port, Cartridge, 0, 47, 47, 33);
            }
            a.catch_up(&port, old);
            let want: Vec<_> = (old..85)
                .map(|now| b.through(&port, port.slot_end(now), false))
                .collect();
            a.rebase(old, 2);
            port.rebase(old, 2);
            for (i, c) in want.into_iter().enumerate() {
                assert_eq!(a.through(&port, port.slot_end(2 + i as u64), false), c);
            }
            assert_eq!(a.served, [8, 0, 0, 5, 0]);
        }
    }

    #[test]
    fn reload_only_pending_audio_and_cancel_stale_work() {
        let port = Port::default();
        let mut a = Traffic::default();
        a.request(&port, Audio, 39, 80, 80, 64);
        a.rom.stage(0, 0x1000, 40);
        a.request(&port, Cartridge, 39, 90, 51, 40);
        assert!(a.moving());
        a.rom.clear();
        assert!(!a.moving());
        a.request(&port, Cartridge, 42, 42, 0, 0);
        a.catch_up(&port, 96);
        assert_eq!(a.served, [0, 5, 0, 0, 0]);
    }

    #[test]
    fn row_grants_and_payload_order_survive_rebase() {
        let mut t = Traffic::default();
        let mut p = Port::default();
        t.rom.stage(0, 0x802, 6);
        t.rom.stage(8, 0x810, 16);
        t.serial.stage(0, 0x800, 8);
        assert_eq!(t.rom.grants(), 3);
        t.request(&p, Cartridge, 0, 18, 18, 24);
        t.request(&p, Serial, 0, 12, 12, 8);
        t.request(&p, Audio, 0, 24, 24, 8);
        t.track_reads(Audio, 0x100000);
        t.catch_up(&p, 7);
        t.rebase(7, 0);
        p.rebase(7, 0);
        t.catch_up(&p, 28);
        assert_eq!(t.ready.len(), 3);
        assert_eq!(
            t.ready[0],
            (
                Cartridge,
                Span {
                    source: 0,
                    target: 0x802,
                    length: 6
                }
            )
        );
        assert_eq!(
            t.ready[1],
            (
                Serial,
                Span {
                    source: 0,
                    target: 0x800,
                    length: 8
                }
            )
        );
        assert_eq!(
            t.ready[2],
            (
                Cartridge,
                Span {
                    source: 8,
                    target: 0x810,
                    length: 16
                }
            )
        );
        assert_eq!(t.banks.status(), 0x103);
        assert!(!t.transient());
        assert!(t.moving());
        t.ready.clear();
        assert!(!t.moving());
    }
    #[test]
    fn blocked_payload_cannot_get_ahead_of_refresh() {
        let mut t = Traffic::default();
        let p = Port::default();
        t.banks
            .configure(0, super::super::banks::IPL_REFRESH, 300, 1);
        t.serial.stage(0, 0, 8);
        t.request(&p, Serial, 0, 303, 12, 8);
        t.through(&p, 456, false);
        assert!(t.ready.is_empty() && t.unfinished(Serial));
        assert_eq!(t.through(&p, 459, false), Some(Serial));
        assert_eq!(t.ready.len(), 1);
        assert_eq!(t.banks.stalls, 52);
    }
}
