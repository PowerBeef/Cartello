//! Per-line VI source and register latches. No host callbacks own guest RAM.
use super::*;
// VI_WIDTH is a 12-bit source pitch, independent of the 640 display samples.
// Each row has a register record and offset followed, in a separate region,
// by its four source rows. A pitch change never relocates earlier records.
const DISPLAY: usize = 640;
const HEADER: usize = 9;
#[derive(Default)]
pub struct Lines {
    pub row: usize,
    height: usize,
    image: Vec<u32>,
    open: bool,
}
impl Lines {
    pub fn begin(&mut self, pal: bool) {
        self.row = 0;
        self.open = false;
        self.height = if pal { 288 } else { 240 };
        self.image.clear();
        self.image.resize(HEADER * self.height, 0);
    }
    pub fn closed(&self) -> bool {
        !self.open
    }
    pub fn height(&self) -> usize {
        self.height
    }
    // Fetch the vertical support of the two interpolation taps, including
    // the rows used by the coverage and dither filters. Horizontal pitch
    // and origin may change independently on every line.
    pub fn sample(
        &mut self,
        regs: &[u32; 14],
        field: u32,
        ram: &[u32],
        g: &Graphics,
    ) -> Option<()> {
        let y = self.row;
        if y >= self.height {
            return None;
        }
        self.row += 1;
        self.open |= regs[9] >> 16 & 1023 != regs[9] & 1023;
        let size = regs[0] & 3;
        let width = (regs[2] & 4095) as usize;
        let base = (regs[1] & 0xffffff) as i64;
        let top = (((regs[10] >> 16) & 1023) as i32 - if regs[6] >= 600 { 45 } else { 35 }) >> 1;
        let bottom = ((regs[10] & 1023) as i32 - if regs[6] >= 600 { 45 } else { 35 }) >> 1;
        if size < 2 || width == 0 || regs[9] == 0 || (y as i32) < top || (y as i32) >= bottom {
            return Some(());
        }
        if base % (if size == 2 { 2 } else { 4 }) != 0 {
            return None;
        }
        let sy = (((y as i32 - top) as u32 * (regs[13] & 4095) + ((regs[13] >> 16) & 4095)) >> 10)
            as i64;
        let start = self.image.len();
        self.image[y * HEADER..(y + 1) * HEADER].copy_from_slice(&[
            regs[9],
            regs[10],
            regs[12],
            regs[13],
            regs[0],
            regs[6],
            field,
            width as u32,
            start as u32,
        ]);
        self.image.resize(start + 4 * width, 0);
        for (idx, out) in self.image[start..].chunks_exact_mut(width).enumerate() {
            let start = (sy + idx as i64 - 1) * width as i64;
            if size == 3 {
                let first = base / 4 + start;
                for (x, v) in out.iter_mut().enumerate() {
                    *v = ram.get((first + x as i64) as usize).copied().unwrap_or(0);
                }
            } else {
                let first = base / 2 + start;
                for (x, v) in out.iter_mut().enumerate() {
                    let lane = (first + x as i64) as usize;
                    let value = ram.get(lane / 2).copied().unwrap_or(0) >> (16 * (1 - lane % 2));
                    let hidden = g.hidden.get(lane ^ 1).copied().unwrap_or(0) & 3;
                    *v = ((value & 0xf800) << 16)
                        | ((value & 0x7c0) << 13)
                        | ((value & 0x3e) << 10)
                        | ((value & 1) << 7)
                        | (u32::from(hidden) << 5);
                }
            }
        }
        Some(())
    }
    pub fn finish(&self) -> Option<Vec<u8>> {
        if self.row != self.height() || !matches!(self.height(), 240 | 288) {
            return None;
        }
        let p = Parameters {
            bounds: Bounds {
                width: DISPLAY as u32,
                height: self.height() as u32,
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
                field: 0,
                fill: 0,
                size: 3,
            },
            count: 0,
            mode: 12,
            tile: [0; 24],
            faces: [[0; 120]; stream::MAX_FACES],
        };
        let path = CString::new(std::env::var("CARTELLO_TEST_METALLIB").ok()?).ok()?;
        let handle = NonNull::new(unsafe {
            cartello_fill(path.as_ptr(), &p, self.image.as_ptr(), self.image.len())
        })?;
        let mut out = vec![0; p.bounds.pixels() * 4];
        unsafe { cartello_retire(handle.as_ptr(), null_mut(), 0, out.as_mut_ptr(), out.len()) }
            .then_some(out)
    }
}
