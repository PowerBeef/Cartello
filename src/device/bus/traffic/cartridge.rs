//! Cartridge reads fill one PI buffer before competing for RDRAM.
//! See the PI transfer observations in docs/n64/pi-dma.md. Intra-buffer
//! timings are a model. Total duration still comes from the domain registers
//! and the separately tested PI interrupt clock.
use super::{Client::Cartridge, Payload, RCP, Stream, Traffic};

#[derive(Clone, Copy)]
pub struct Timing {
    pub cart: u32,
    pub fetched: u32,
    pub page: u32,
    pub setup: u32,
    pub halfword: u32,
}

impl Timing {
    fn reads(self, bytes: u32) -> u64 {
        let length = u64::from(bytes);
        let pages =
            (length + u64::from(self.cart & (self.page - 1))).div_ceil(u64::from(self.page));
        pages * u64::from(self.setup) + length / 2 * u64::from(self.halfword)
    }
}

// Only the active buffer needs a deadline. The payload queue already
// describes all masked bytes and the occasional hole at a page edge.
pub(super) struct Window {
    timing: Timing,
    end: u64,
    span: u64,
    work: u64,
    retired: u64,
    start: u32,
    stop: u32,
}

impl Window {
    fn new(clock: Stream, payload: &Payload, timing: Timing) -> Self {
        let mut work = timing.reads(timing.fetched) + payload.grants();
        for part in &payload.spans {
            let head = part.length.min(2048 - (part.target & 2047));
            let blocks =
                (head + (part.target & 7)).div_ceil(128) + (part.length - head).div_ceil(128);
            work += u64::from(blocks) * 12;
        }
        Self {
            timing,
            end: clock.end,
            span: clock.span,
            work,
            retired: 0,
            start: 0,
            stop: 0,
        }
    }

    // Anchor to the end to survive Count rewrites, including one that
    // moves Count earlier than the beginning of the current buffer.
    fn time(&self, cost: u64) -> u64 {
        let remaining = self.work.saturating_sub(cost);
        let ticks = (u128::from(self.span) * u128::from(remaining)) / u128::from(self.work);
        self.end.saturating_sub(ticks as u64)
    }

    fn schedule(&mut self, payload: &Payload) -> Option<Stream> {
        let part = payload.spans.front()?;
        let offset = part.target & 7;
        let n = part
            .length
            .min(128 - offset)
            .min(2048 - (part.target & 2047));
        let beats = u64::from((n + offset).div_ceil(8));
        // A masked first buffer can consume more halfwords than it
        // publishes. The next contiguous grant starts at the next span.
        self.start = self.stop;
        self.stop = if n < part.length {
            part.source.wrapping_add(n).wrapping_sub(self.timing.cart) & 0x0fff_ffff
        } else if let Some(next) = payload.spans.get(1) {
            next.source.wrapping_sub(self.timing.cart) & 0x0fff_ffff
        } else {
            self.timing.fetched
        };
        let cost = self.timing.reads(self.stop) + self.retired + beats + 12;
        self.retired += beats + 12;
        Some(Stream {
            end: self.time(cost),
            span: beats * RCP,
            total: beats,
            left: beats,
            ..Stream::default()
        })
    }

    pub(super) fn rebase(&mut self, old: u64, new: u64) {
        self.end = new + self.end.saturating_sub(old);
    }
}

impl Traffic {
    pub fn buffer_rom(&mut self, timing: Timing) {
        let clock = &mut self.streams[Cartridge as usize];
        let mut window = Window::new(*clock, &self.rom, timing);
        if let Some(head) = window.schedule(&self.rom) {
            *clock = head;
            self.window = Some(window);
            self.refresh();
        }
    }

    pub(super) fn advance_rom(&mut self) {
        let Some(window) = self.window.as_mut() else {
            return;
        };
        if let Some(next) = window.schedule(&self.rom) {
            self.streams[Cartridge as usize] = next;
        } else {
            self.window = None;
        }
    }

    pub fn rom_cursor(&self, ticks: u64) -> Option<(u32, u32)> {
        let window = self.window.as_ref()?;
        let part = self.rom.spans.front()?;
        let burst = self.streams[Cartridge as usize];
        let prior = window.retired - burst.total - 12;
        let mut lo = window.start >> 1;
        let mut hi = window.stop >> 1;
        // Halfword fetch progress includes a new page's address setup.
        // The destination is always the first byte not yet granted by RI.
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            if window.time(prior + window.timing.reads(mid * 2)) <= ticks {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        Some((
            part.target & 0xff_fffe,
            window.timing.cart.wrapping_add(lo * 2),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Port, Span};
    use super::*;
    const TIMING: Timing = Timing {
        cart: 0x1000_07fa,
        fetched: 398,
        page: 2048,
        setup: 40,
        halfword: 16,
    };

    fn staged(port: &Port) -> Traffic {
        let mut t = Traffic::default();
        t.rom.stage(TIMING.cart, 0x7fa, 6);
        t.rom.stage(TIMING.cart + 8, 0x800, 390);
        t.request(port, Cartridge, 0, 7800, 7800, t.rom.grants() * 8);
        t.buffer_rom(TIMING);
        t
    }

    #[test]
    fn page_setup_masks_and_stalled_buffer() {
        let p = Port::default();
        let mut t = staged(&p);
        assert_eq!((TIMING.reads(6), TIMING.reads(8)), (88, 144));
        assert_eq!(t.rom_cursor(0), Some((0x7fa, TIMING.cart)));
        let end = p.slot_end(t.next.unwrap());
        t.through(&p, end, true);
        assert_eq!(t.rom_cursor(end), Some((0x7fa, TIMING.cart + 8)));
        t.through(&p, end + RCP, false);
        assert_eq!(t.rom_cursor(end + RCP), Some((0x800, TIMING.cart + 8)));
        assert_eq!(t.served[Cartridge as usize], 1);
        t.through(&p, 8100, false);
        assert_eq!(t.served[Cartridge as usize], 50);
        assert_eq!(
            t.ready.into_iter().collect::<Vec<_>>(),
            [
                (
                    Cartridge,
                    Span {
                        source: TIMING.cart,
                        target: 0x7fa,
                        length: 6
                    }
                ),
                (
                    Cartridge,
                    Span {
                        source: TIMING.cart + 8,
                        target: 0x800,
                        length: 390
                    }
                )
            ]
        );
        assert!(t.window.is_none());
    }

    #[test]
    fn rebased_stream_keeps_each_buffer_deadline() {
        for old in [113, 513, 2789, 3527, 7433] {
            let mut p = Port::default();
            let mut t = staged(&p);
            let oracle = Port::default();
            let mut control = staged(&oracle);
            t.catch_up(&p, old);
            t.rebase(old, 2);
            p.rebase(old, 2);
            for at in (old..8101).step_by(7) {
                let now = at - old + 2;
                t.catch_up(&p, now);
                control.catch_up(&oracle, at);
                assert_eq!(t.rom_cursor(now), control.rom_cursor(at), "{old} at {at}");
                assert_eq!(t.served, control.served);
            }
            assert_eq!(t.ready, control.ready);
        }
    }

    #[test]
    fn cancellation_drops_later_buffers_only() {
        let port = Port::default();
        let mut t = staged(&port);
        t.request(&port, Cartridge, 1800, 0, 0, 0);
        t.rom.clear();
        assert_eq!(t.rom_cursor(1800), None);
        t.through(&port, 8100, false);
        assert_eq!(t.served[Cartridge as usize], 1);
        assert_eq!(t.ready.len(), 1);
        assert_eq!(t.ready[0].1.length, 6);
    }
}
