//! Native bus deadlines. Whole CPU cycles remain the event table's unit.
//! Within a transaction use half cycles to retain the 3:2 clock ratio.
use super::rsp_interface::{DmaDir, RspDma};
pub const CPU: u64 = 2;
pub const RCP: u64 = 3;
pub mod banks;
pub mod traffic;

// Lay the data phase of one SysAD burst against its measured completion.
// Command, wait and turnaround time are already in the caller's latency.
// Restartable data loads instead pin the critical beat to the load latency.
pub fn sysad<const N: usize>(end_cpu: u64) -> [u64; N] {
    const { assert!(matches!(N, 1 | 2 | 4 | 8)) };
    let last = end_cpu * CPU;
    std::array::from_fn(|i| last - (N - 1 - i) as u64 * RCP)
}

// NEC VR4300 §12.2.1, figures 12-1 and 12-2. A data miss returns
// the requested doubleword first, always low address then high address.
// The I-cache always starts at word zero. Writes are sequential too.
pub fn refill_order<const N: usize>(requested: u64) -> [usize; N] {
    const { assert!(matches!(N, 4 | 8)) };
    let first = if N == 4 {
        (requested as usize & 8) >> 2
    } else {
        0
    };
    std::array::from_fn(|i| i ^ first)
}

/// One 64-bit RDRAM service opportunity per RCP clock. The priority
/// policy is provisional. An announced SP beat owns its slot even if a
/// CPU request arrives a half cycle before the SP observer runs.
#[derive(Default)]
pub struct Port {
    phase: u64,
    reserved_until: u64,
}

impl Port {
    pub fn slot_end(&self, at: u64) -> u64 {
        at + RCP - (at + self.phase) % RCP
    }

    pub fn reserve(&mut self, at: u64) {
        self.reserved_until = self.slot_end(at);
    }

    pub fn blocked(&self, at: u64, next_sp: Option<u64>) -> bool {
        at < self.reserved_until || next_sp.is_some_and(|t| t < self.slot_end(at))
    }

    pub fn rebase(&mut self, old: u64, new: u64) {
        self.phase = (self.phase + old % RCP + RCP - new % RCP) % RCP;
        self.reserved_until = new + self.reserved_until.saturating_sub(old);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beat {
    pub sp: usize,
    pub ram: usize,
    pub to_ram: bool,
}

// Time is relative to the final SP event, so changing Count moves the
// origin exactly once. The row envelope uses the existing systembench
// observations. Interpolation inside a row remains a hypothesis.
#[derive(Clone, Copy)]
pub struct Transfer {
    to_ram: bool,
    sp: u32,
    ram: u32,
    length: u32,
    left: u32,
    rows: u32,
    skip: u32,
    row_ticks: u64,
    stride_ticks: u64,
}

impl Transfer {
    pub fn new(dma: RspDma) -> Self {
        let length = ((dma.length & 4095) | 7) + 1;
        let to_ram = dma.dir == DmaDir::Read;
        let first = super::rsp_interface::dma_cycles(dma.dir, 1, length as u64);
        let pair = super::rsp_interface::dma_cycles(dma.dir, 2, length as u64);
        Self {
            to_ram,
            sp: dma.memaddr & 0x1ff8,
            ram: dma.dramaddr & 0xfffff8,
            length,
            left: length,
            rows: ((dma.length >> 12) & 255) + 1,
            skip: (dma.length >> 20) & 0xff8,
            row_ticks: (first - 37) * CPU,
            stride_ticks: (pair - first) * CPU,
        }
    }

    #[cfg(cartello_native)]
    pub fn imem(&self) -> bool {
        self.sp & 0x1000 != 0
    }

    // Skip applies to RDRAM only. The unfinished local region is one
    // circular interval, even for a multirow descriptor.
    pub fn touches(&self, start: u32, bytes: u32) -> bool {
        if self.rows == 0 || bytes == 0 {
            return false;
        }
        let span = self.left + (self.rows - 1) * self.length;
        (start.wrapping_sub(self.sp) & 4095) < span || (self.sp.wrapping_sub(start) & 4095) < bytes
    }

    pub fn registers(&self) -> [u32; 3] {
        [
            self.sp,
            self.ram,
            (self.skip << 20)
                | (self.rows.saturating_sub(1) << 12)
                | (self.left.wrapping_sub(8) & 0xff8),
        ]
    }

    // A smaller time-to-go means a later observation. Do not round each
    // beat independently to an integer number of CPU clocks.
    pub fn remaining(&self) -> Option<u64> {
        if self.rows == 0 {
            return None;
        }
        Some(
            u64::from(self.rows - 1) * self.stride_ticks
                + self.row_ticks * u64::from(self.left - 8) / u64::from(self.length),
        )
    }

    pub fn take_due(&mut self, ticks_left: u64) -> Option<Beat> {
        let remaining = self.remaining()?;
        if ticks_left > remaining {
            return None;
        }
        let beat = Beat {
            sp: self.sp as usize,
            ram: self.ram as usize,
            to_ram: self.to_ram,
        };
        self.sp = (self.sp & 0x1000) | ((self.sp + 8) & 0xfff);
        self.ram = (self.ram + 8) & 0xffffff;
        self.left -= 8;
        if self.left == 0 {
            self.rows -= 1;
            if self.rows > 0 {
                self.left = self.length;
                self.ram = (self.ram + self.skip) & 0xffffff;
            }
        }
        Some(beat)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn transfer(dir: DmaDir, length: u32) -> Transfer {
        Transfer::new(RspDma {
            dir,
            length,
            memaddr: 0x1fff,
            dramaddr: 0xffffff,
        })
    }

    #[test]
    fn local_hazard_tracks_the_unfinished_dmem_interval() {
        let mut d = transfer(DmaDir::Write, 15);
        assert!(d.touches(0xff7, 2) && d.touches(7, 2));
        assert!(!d.touches(8, 4) && !d.touches(0xff4, 4));
        d.take_due(0).unwrap();
        assert!(!d.touches(0xff8, 4) && d.touches(0xffe, 4));
        d.take_due(0).unwrap();
        assert!(!d.touches(0, 4));
        assert!(transfer(DmaDir::Write, (1 << 12) | 2047).touches(0x880, 4));
    }
    #[test]
    fn grant_phase_survives_count_rewrites() {
        for tick in 90..99 {
            for base in [0, 2, 88, 134] {
                let mut port = Port::default();
                port.reserve(tick);
                let expected: [bool; 6] =
                    std::array::from_fn(|i| port.blocked(tick + i as u64, None));
                port.rebase(tick, base);
                for (i, blocked) in expected.into_iter().enumerate() {
                    assert_eq!(port.blocked(base + i as u64, None), blocked);
                    assert_eq!(blocked, i as u64 + tick % RCP < RCP);
                }
            }
        }
    }

    #[test]
    fn data_requests_rotate_by_doubleword_only() {
        for addr in 0x10100..0x10120 {
            let expected = if addr & 8 == 0 {
                [0, 1, 2, 3]
            } else {
                [2, 3, 0, 1]
            };
            assert_eq!(refill_order::<4>(addr), expected);
            assert_eq!(refill_order::<8>(addr), [0, 1, 2, 3, 4, 5, 6, 7]);
        }
    }

    #[test]
    fn sysad_data_phase_and_sp_visibility() {
        assert_eq!(sysad::<1>(32), [64]);
        assert_eq!(sysad::<2>(32), [61, 64]);
        assert_eq!(sysad::<4>(41), [73, 76, 79, 82]);
        assert_eq!(sysad::<8>(40), [59, 62, 65, 68, 71, 74, 77, 80]);
        let mut t = transfer(DmaDir::Write, 15);
        assert_eq!(t.take_due(4), None);
        assert_eq!(
            t.take_due(3),
            Some(Beat {
                sp: 0x1ff8,
                ram: 0xfffff8,
                to_ram: false
            })
        );
        assert_eq!(t.registers(), [0x1000, 0, 0]);
        assert_eq!(t.take_due(1), None);
        assert_eq!(
            t.take_due(0),
            Some(Beat {
                sp: 0x1000,
                ram: 0,
                to_ram: false
            })
        );
        assert_eq!(t.registers(), [0x1008, 8, 0xff8]);
        assert_eq!(t.take_due(0), None);
    }

    #[test]
    fn row_gaps_skip_and_partial_resume() {
        for dir in [DmaDir::Read, DmaDir::Write] {
            for len in [0, 7, 8, 15, 16, 63, 511, 4095] {
                let mut t = transfer(dir, (11 << 20) | (1 << 12) | len);
                let size = (len | 7) + 1;
                let tail = super::super::rsp_interface::dma_cycles(dir, 2, size.into()) * CPU;
                let mut beats = Vec::new();
                for ticks in (0..=tail).rev() {
                    if let Some(b) = t.take_due(ticks) {
                        assert_eq!(b.to_ram, dir == DmaDir::Read);
                        assert!(t.take_due(ticks).is_none());
                        beats.push(b);
                    }
                }
                assert_eq!(beats.len(), size as usize / 4);
                assert_eq!(beats[size as usize / 8].ram, size as usize);
                assert_eq!(t.registers()[1], 2 * size);
                assert_eq!(t.registers()[2], (8 << 20) | 0xff8);
                let mut resumed = transfer(dir, (11 << 20) | (1 << 12) | len);
                let mut observed = Vec::new();
                for left in [tail, tail / 3, 1, 0] {
                    let mut copy = resumed;
                    while let Some(b) = copy.take_due(left) {
                        observed.push(b);
                    }
                    resumed = copy;
                }
                assert_eq!(beats, observed);
            }
        }
    }
}
