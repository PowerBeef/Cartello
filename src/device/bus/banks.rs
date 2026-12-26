//! Shadow state for the eight 1 MiB RI banks. Clocks are half CPU cycles.
//! Refresh tracks horizontal sync even while the video output is blank.
use super::RCP;

pub const IPL_REFRESH: u32 = 0x63634;
const ENABLE: u32 = 1 << 17;

#[derive(Default)]
pub struct Banks {
    rows: [u16; 8],
    valid: u8,
    dirty: u8,
    settings: u32,
    period: u64,
    clock: u64,
    last: u64,
    fraction: u64,
    next: u64,
    until: u64,
    pub refreshes: u64,
    pub replacements: u64,
    pub stalls: u64,
}

impl Banks {
    pub fn configure(&mut self, at: u64, settings: u32, period: u64, clock: u64) {
        self.advance(at);
        self.settings = settings & 0x7fffff;
        self.period = period;
        self.clock = clock;
        self.last = at;
        self.fraction = 0;
        self.next = if clock == 0 || period == 0 || settings & ENABLE == 0 {
            u64::MAX
        } else {
            at + period.div_ceil(clock)
        };
        self.until = at;
    }

    pub fn settings(&self) -> u32 {
        self.settings
    }
    pub fn status(&self) -> u32 {
        u32::from(self.valid) | (u32::from(self.dirty) << 8)
    }
    pub fn invalidate(&mut self) {
        self.valid = 0;
        self.dirty = 0xff;
    }

    pub fn rebase(&mut self, old: u64, new: u64) {
        self.advance(old);
        if self.period != 0 && self.next != u64::MAX {
            // Capture sub-line phase before discarding the old origin.
            self.fraction += old.saturating_sub(self.last) * self.clock;
            self.last = new;
            self.next = new + self.next.saturating_sub(old);
        }
        self.until = new + self.until.saturating_sub(old);
    }

    #[inline]
    pub fn advance(&mut self, at: u64) -> bool {
        if at >= self.next && self.period != 0 && self.next != u64::MAX {
            // A sleeping CPU may skip thousands of lines. Only the last
            // refresh can still block access. Earlier ones cleaned all rows.
            let elapsed =
                u128::from(at - self.last) * u128::from(self.clock) + u128::from(self.fraction);
            let count = (elapsed / u128::from(self.period)) as u64;
            self.fraction = (elapsed % u128::from(self.period)) as u64;
            self.last = at;
            self.next = at + (self.period - self.fraction).div_ceil(self.clock);
            self.refreshes += count;
            self.settings ^= ((count & 1) as u32) << 16;
            let dirty = count == 1 && self.dirty & self.valid != 0;
            let delay = ((self.settings >> if dirty { 8 } else { 0 }) & 255) as u64 * RCP;
            // Invalid guest timings must still leave a service opportunity.
            let delay = delay.min((self.period / self.clock).saturating_sub(RCP));
            self.until = at - self.fraction / self.clock + delay;
            self.dirty = 0;
            self.valid = 0;
        }
        at < self.until
    }

    // CPU observations are at the end of an already charged 31-cycle
    // transaction setup. Only the unhidden part extends the data phase.
    pub fn cpu_blocked(&mut self, at: u64) -> bool {
        self.advance(at)
            && self.until - at > super::super::rdram::rdram_calculate_cycles(0) * super::CPU
    }

    // The measured CPU latency already covers a clean row change.
    // Charge one provisional extra slot only for a dirty replacement.
    // SP service is already included in the descriptor's timing envelope.
    pub fn access(&mut self, addr: usize, write: bool, can_retry: bool) -> bool {
        let index = addr >> 20;
        if index >= 8 {
            return true;
        }
        let bit = 1 << index;
        let row = ((addr >> 11) & 511) as u16;
        if self.valid & bit == 0 || self.rows[index] != row {
            if self.valid & self.dirty & bit != 0 {
                self.replacements += 1;
                self.dirty &= !bit;
                if can_retry {
                    return false;
                }
            }
            self.valid |= bit;
            self.dirty &= !bit;
            self.rows[index] = row;
        }
        if write {
            self.dirty |= bit;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rows_are_independent_and_dirty_replacement_costs_one_retry() {
        let mut b = Banks::default();
        assert!(b.access(0, true, true));
        assert!(b.access(2047, false, true));
        assert!(b.access(0x701000, false, true));
        assert!(b.access(0x800000, true, true));
        assert_eq!(b.status(), 0x181);
        assert!(!b.access(2048, false, true));
        assert!(b.access(2048, false, true));
        assert_eq!(b.replacements, 1);
        assert_eq!(b.status(), 0x81);
        b.invalidate();
        assert_eq!(b.status(), 0xff00);
        assert!(b.access(0x100000, false, true));
        assert_eq!(b.status(), 0xfd02);
    }
    #[test]
    fn clean_dirty_disable_and_rewrite_mid_refresh() {
        let mut b = Banks::default();
        b.configure(0, IPL_REFRESH, 300, 1);
        b.access(0, true, false);
        assert!(!b.advance(299));
        assert!(b.advance(300));
        assert_eq!(b.status(), 0);
        assert_eq!(b.settings(), IPL_REFRESH ^ 0x10000);
        b.rebase(310, 0);
        assert!(b.advance(151));
        assert!(!b.advance(152));
        assert!(b.advance(290));
        // 52 RI slots, of which the CPU already pays 31 CPU cycles.
        assert!(b.cpu_blocked(383));
        assert!(!b.cpu_blocked(384));
        assert!(!b.advance(446));
        assert_eq!(b.settings(), IPL_REFRESH);
        b.configure(500, 0, 300, 1);
        b.access(0, true, false);
        assert!(!b.advance(5000));
        assert_eq!(b.status(), 257);
        assert_eq!(b.refreshes, 2);
    }
    #[test]
    fn fractional_hsync_does_not_drift_or_depend_on_polling() {
        let mut b = Banks::default();
        let mut sparse = Banks::default();
        for s in [&mut b, &mut sparse] {
            s.configure(0, IPL_REFRESH, 997, 3);
        }
        for tick in 0u64..80000 {
            if tick == 1300 {
                b.rebase(1300, 0);
            }
            let busy = b.advance(tick.saturating_sub(u64::from(tick >= 1300) * 1300));
            assert_eq!(b.refreshes, tick * 3 / 997);
            if tick % 2907 == 0 {
                assert_eq!(busy, sparse.advance(tick));
                assert_eq!(b.settings(), sparse.settings());
            }
        }
    }
}
