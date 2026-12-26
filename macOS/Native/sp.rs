//! One active and one queued SP transfer. Each beat moves two guest words.
//! The caller supplies first-beat deadlines. Beat spacing is provisional.
use super::clock::RCP;

#[derive(Debug, Clone, Copy)]
pub enum Direction {
    ToSp,
    ToRam,
}

#[derive(Debug, Clone, Copy)]
struct Transfer {
    direction: Direction,
    bank: usize,
    sp: usize,
    ram: usize,
    bytes: usize,
    left: usize,
    rows: usize,
    skip: usize,
    at: u64,
}

#[derive(Clone)]
pub struct Sp {
    pub banks: [[u8; 4096]; 2],
    pub imem_version: [u64; 512],
    active: Option<Transfer>,
    next: Option<Transfer>,
}

impl Default for Sp {
    fn default() -> Self {
        Self {
            banks: [[0; 4096]; 2],
            imem_version: [0; 512],
            active: None,
            next: None,
        }
    }
}

impl Sp {
    pub fn deadline(&self) -> Option<u64> {
        self.active.map(|t| t.at)
    }

    pub fn issue(
        &mut self,
        now: u64,
        first: u64,
        direction: Direction,
        sp: u32,
        ram: u32,
        len: u32,
    ) -> bool {
        if first <= now || self.next.is_some() || first > u64::MAX - (1 << 22) {
            return false;
        }
        let bytes = ((len & 4095) | 7) as usize + 1;
        let t = Transfer {
            direction,
            bank: (sp as usize >> 12) & 1,
            sp: (sp as usize) & 4088,
            ram: (ram as usize) & 0xfffff8,
            bytes,
            left: bytes,
            rows: ((len >> 12) & 255) as usize + 1,
            skip: ((len >> 20) & 4088) as usize,
            at: first,
        };
        if self.active.is_some() {
            self.next = Some(t)
        } else {
            self.active = Some(t)
        }
        true
    }

    // Ignore absent RAM on writes, supply zero on reads. This is a test
    // boundary policy until unmapped reads have hardware measurements.
    pub fn beat(&mut self, now: u64, ram: &mut [u32]) {
        let mut t = self.active.take().unwrap();
        assert_eq!(t.at, now);
        for lane in [0, 4] {
            let offset = t.sp + lane;
            let i = (t.ram + lane) / 4;
            let bytes = &mut self.banks[t.bank][offset..offset + 4];
            match t.direction {
                Direction::ToSp => {
                    bytes.copy_from_slice(&ram.get(i).copied().unwrap_or_default().to_be_bytes())
                }
                Direction::ToRam => {
                    if let Some(word) = ram.get_mut(i) {
                        *word = u32::from_be_bytes(bytes.try_into().unwrap());
                    }
                }
            }
        }
        if matches!(t.direction, Direction::ToSp) && t.bank == 1 {
            self.imem_version[t.sp / 8] += 1;
        }
        t.sp = (t.sp + 8) & 4095;
        t.ram = (t.ram + 8) & 0xffffff;
        t.left -= 8;
        if t.left == 0 {
            t.rows -= 1;
            if t.rows == 0 {
                self.active = self.next.take().map(|mut n| {
                    n.at = n.at.max(now + RCP);
                    n
                });
                return;
            }
            t.left = t.bytes;
            t.ram = (t.ram + t.skip) & 0xffffff;
        }
        t.at = now + RCP;
        self.active = Some(t);
    }
}

#[test]
fn partial_dma_wrap_skip_and_restore() {
    let mut state = Sp::default();
    let mut ram = vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
    assert!(state.issue(0, 3, Direction::ToSp, 0x1ffe, 3, (8 << 20) | (1 << 12) | 15));
    assert!(state.issue(0, 6, Direction::ToRam, 0x1008, 0, 7));
    assert!(!state.issue(0, 10, Direction::ToSp, 0, 0, 0));
    state.beat(3, &mut ram);
    assert_eq!(state.banks[1][4088..], [0, 0, 0, 1, 0, 0, 0, 2]);
    assert_eq!(state.banks[1][..8], [0; 8]);
    let saved = state.clone();
    for mut copy in [state, saved] {
        let mut memory = ram.clone();
        for when in [6, 9, 12, 15] {
            assert_eq!(copy.deadline(), Some(when));
            copy.beat(when, &mut memory);
        }
        assert!(copy.deadline().is_none());
        assert_eq!(memory[..2], [7, 8]);
        assert_eq!(copy.banks[0], [0; 4096]);
        assert_eq!(copy.imem_version[..4], [1, 1, 1, 0]);
        assert_eq!(copy.imem_version[511], 1);
    }
}
