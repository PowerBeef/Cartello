//! Single-owner guest clock. No host time, host pointers or renderer handles
//! participate in the architectural counters.
pub const RATE: u64 = 187_500_000;
pub const CPU: u64 = 2;
pub const RCP: u64 = 3;

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct Clock {
    pub now: u64,
    offset: u32,
    compare: Option<u32>,
    pub ip7: bool,
}

impl Clock {
    pub fn count(&self) -> u32 {
        ((self.now / (CPU * 2)) as u32).wrapping_add(self.offset)
    }

    pub fn write_count(&mut self, count: u32) {
        self.offset = count.wrapping_sub((self.now / (CPU * 2)) as u32);
    }

    pub fn write_compare(&mut self, compare: u32) {
        self.compare = Some(compare);
        self.ip7 = false;
    }

    // A programmed zero acknowledges the timer but cannot be crossed
    // from below in the pinned ares model. Count itself still wraps.
    pub fn timer(&self) -> Option<u64> {
        let delta = self
            .compare
            .filter(|&target| target != 0)?
            .wrapping_sub(self.count());
        let increments = if delta == 0 { 1u64 << 32 } else { delta as u64 };
        (self.now / (CPU * 2) + increments).checked_mul(CPU * 2)
    }

    pub fn advance(&mut self, to: u64) {
        assert!(to >= self.now);
        self.ip7 |= self.timer().is_some_and(|at| at <= to);
        self.now = to;
    }
}

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct Oscillator {
    // Accumulate oscillator edges independently of subsequent DAC dividers.
    fraction: u64,
}

impl Oscillator {
    pub fn advance(&mut self, ticks: u64, frequency: u32) -> u64 {
        assert!(frequency as u64 <= RATE);
        let n = ticks as u128 * frequency as u128 + self.fraction as u128;
        self.fraction = (n % RATE as u128) as u64;
        (n / RATE as u128) as u64
    }
}

#[test]
fn phase_wrap_and_ack() {
    let mut c = Clock::default();
    c.advance(3);
    c.write_compare(0);
    c.write_count(u32::MAX);
    assert_eq!(c.timer(), None);
    c.advance(4);
    assert_eq!(c.count(), 0);
    assert!(!c.ip7);
    c.write_count(u32::MAX);
    c.write_compare(1);
    assert_eq!(c.timer(), Some(12));
    c.advance(11);
    assert!(!c.ip7);
    c.advance(12);
    assert!(c.ip7);
    c.write_count(77);
    assert!(c.ip7);
    c.write_compare(77);
    assert!(!c.ip7);
    c.advance((1 << 34) + 11);
    assert!(!c.ip7);
    c.advance((1 << 34) + 12);
    assert!(c.ip7);
}

#[test]
fn oscillator_partition_is_exact() {
    for hz in [48_681_812, 48_681_818, 49_656_530, 48_628_316] {
        let mut a = Oscillator::default();
        let mut b = a.clone();
        let ticks = RATE * 7200;
        let edges = a.advance(ticks, hz);
        assert_eq!(edges, 7200 * hz as u64);
        let mut split = 0;
        for _ in 0..10001 {
            split += b.advance(ticks / 10001, hz);
        }
        assert_eq!(edges, split + b.advance(ticks % 10001, hz));
        assert_eq!(a, b);
    }
}

// The DAC opens one stereo word on each divider edge. Times are
// half-CPU ticks multiplied by the oscillator frequency. Retaining the
// numerator avoids rounding both hertz and ticks per stereo word.
#[derive(Clone, Copy)]
pub struct Dac {
    period: u128,
    scale: u128,
    edge: u128,
    end: Option<u128>,
}

impl Default for Dac {
    fn default() -> Self {
        Self {
            period: RATE as u128,
            scale: 44100,
            edge: 0,
            end: None,
        }
    }
}

impl Dac {
    fn tick(&self, now: u64) -> u128 {
        u128::from(now) * u128::from(CPU) * self.scale
    }
    fn next(&self, now: u64) -> u128 {
        self.edge
            + self
                .tick(now)
                .saturating_sub(self.edge)
                .div_ceil(self.period)
                * self.period
    }
    pub fn rebase(&mut self, old: u64, new: u64) {
        let a = self.tick(old);
        let b = self.tick(new);
        self.edge = self.next(old) - a + b;
        if let Some(end) = &mut self.end {
            *end = end.saturating_sub(a) + b;
        }
    }
    pub fn divider(&mut self, now: u64, video: u64, divider: u32) {
        // Let the old divider complete its current countdown. Once the
        // video oscillator is selected it stays constant across rate writes.
        let scale = u128::from(video.max(1));
        let pending = self.next(now) - self.tick(now);
        let delay = (pending * scale).div_ceil(self.scale);
        self.scale = scale;
        self.edge = self.tick(now) + delay;
        self.period = u128::from(RATE) * u128::from((divider & 0x3fff) + 1);
    }
    pub fn schedule(&mut self, now: u64, bytes: u64) -> u64 {
        self.edge = self.next(now);
        let final_tick = self.edge + u128::from((bytes / 4).saturating_sub(1)) * self.period;
        self.end = Some(final_tick);
        // A divider edge exactly on a CPU boundary belongs to the
        // following synchronization interval.
        (final_tick / (u128::from(CPU) * self.scale)) as u64 + 1
    }
    pub fn remaining(&self, now: u64) -> Option<u64> {
        let end = self.end?;
        let now = self.tick(now);
        Some(if now > end {
            0
        } else {
            4 * (1 + ((end - now) / self.period) as u64)
        })
    }
    pub fn period(&self) -> u64 {
        (self.period / self.scale) as u64
    }
    // A grant fetches two words. The last grant is due at the first
    // word of the last pair. A resumed half-pair has no new fetch.
    pub fn grants(&self, bytes: u64) -> (u64, [u64; 3]) {
        if bytes < 8 {
            return (0, [0, 0, 1]);
        }
        let last = self.end.unwrap() - self.period;
        // Reverse index i is due at floor((last - 2*i*period) / scale).
        // Keep the fractional part as a division bias so we can use u64
        // for the bounded delta and need no wide divides in the bus loop.
        let bias = self.scale - 1 - last % self.scale;
        (
            (last / self.scale) as u64 + 1,
            [(2 * self.period) as u64, bias as u64, self.scale as u64],
        )
    }
    pub fn stop(&mut self) {
        self.end = None;
    }
}

#[test]
fn dac_edges_are_independent_of_read_size_and_count_rewrites() {
    let mut dac = Dac::default();
    dac.divider(0, 48_681_812, 2207);
    let end = dac.schedule(1, 16);
    let at = |k: u64| (k * 93_750_000 * 2208) / 48_681_812 + 1;
    assert_eq!(end, at(4));
    for k in 1..=4 {
        assert_eq!(dac.remaining(at(k) - 1), Some((5 - k) * 4));
        assert_eq!(dac.remaining(at(k)), Some((4 - k) * 4));
    }
    dac.rebase(at(2), 1);
    assert_eq!(dac.remaining(1), Some(8));
    assert_eq!(dac.remaining(end - at(2)), Some(4));
    assert_eq!(dac.remaining(end - at(2) + 1), Some(0));
    dac.stop();
    assert_eq!(dac.remaining(end), None);
}

#[test]
fn divider_keeps_fractional_edges_across_long_descriptors_and_rate_changes() {
    for hz in [48_681_812u64, 48_681_818, 49_656_530] {
        for divider in [1, 2, 1104, 1521, 2208, 16384] {
            let mut dac = Dac::default();
            dac.divider(0, hz, divider - 1);
            let words = 0x3fff8u64 / 4;
            let cpu = |k: u64| k * 93_750_000 * u64::from(divider) / hz + 1;
            let end = dac.schedule(0, words * 4);
            assert_eq!(end, cpu(words - 1));
            for k in [0, 1, 25, words / 3, words - 2, words - 1] {
                assert_eq!(dac.remaining(cpu(k) - 1), Some((words - k) * 4));
                assert_eq!(dac.remaining(cpu(k)), Some((words - k - 1) * 4));
            }
            let (last, [step, bias, scale]) = dac.grants(words * 4);
            assert_eq!(last - 1, (words - 2) * RATE * u64::from(divider) / hz);
            for i in 0..words / 2 {
                assert_eq!(
                    last - 1 - (i * step + bias) / scale,
                    (words - 2 - 2 * i) * RATE * u64::from(divider) / hz
                );
            }
            dac.divider(end, hz, 1);
            let next = dac.schedule(end, 8);
            assert_eq!(next, (words * u64::from(divider) + 2) * 93_750_000 / hz + 1);
        }
    }
}
