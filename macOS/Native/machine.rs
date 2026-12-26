//! Isolated vertical test of a restricted DP command stream and guest visibility.
//! Command completion times are injected, pending measured bus arbitration.
pub(crate) mod clock;
mod scanlines;
pub use scanlines::Lines;
pub mod legacy;
mod sp;
pub mod stream;
use self::clock::{Clock, RCP};
use std::ffi::{CString, c_char, c_void};
use std::ptr::{NonNull, null_mut};

#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct Bounds {
    width: u32,
    height: u32,
    left: u32,
    top: u32,
    right: u32,
    bottom: u32,
    fill: u32,
    size: u32,
    // SetScissor bit 25 enables the field test and bit 24 selects odd.
    field: u32,
}

// Keep the hot overlap check on the small Bounds. Only the Metal submission
// needs the complete immutable array. Faces carry color, edges and Z.
#[repr(C)]
struct Parameters {
    bounds: Bounds,
    count: u32,
    mode: u32,
    tile: [u32; 24],
    faces: [[u32; 120]; stream::MAX_FACES],
}

const _: () = assert!(size_of::<Parameters>() == 7820);

unsafe extern "C" {
    fn cartello_fill(
        path: *const c_char,
        params: &Parameters,
        input: *const u32,
        words: usize,
    ) -> *mut c_void;
    fn cartello_retire(
        handle: *mut c_void,
        words: *mut u32,
        count: usize,
        rgba: *mut u8,
        length: usize,
    ) -> bool;
}

impl Bounds {
    // Only one integer RGBA fill followed by FullSync.
    // Reject all other DP state until there is a tested implementation.
    fn decode(list: &[u64]) -> Option<(usize, Self)> {
        let &[image, scissor, modes, color, fill, sync] = list else {
            return None;
        };
        if image & !0x0018_03ff_00ff_fff8 != 0xff00_0000_0000_0000
            || scissor & !0x00ff_cffc_03ff_fffc != 0xed00_0000_0000_0000
            || modes != 0xef30_0000_0000_0000
            || color >> 32 != 0xf7000000
            || fill & !0x00ff_cffc_00ff_cffc != 0xf600_0000_0000_0000
            || sync != 0xe900_0000_0000_0000
        {
            return None;
        }
        let size = ((image >> 51) & 3) as u32;
        if size < 2 {
            return None;
        }
        let width = ((image >> 32) as u32 & 0x3ff) + 1;
        let pair = |v: u32| ((v >> 14) & 1023, (v >> 2) & 1023);
        let (x0, y0) = pair((scissor >> 32) as u32);
        let (x1, y1) = pair(scissor as u32);
        let (x2, y2) = pair(fill as u32);
        let (x3, y3) = pair((fill >> 32) as u32);
        let left = x0.max(x2);
        let top = y0.max(y2);
        // The integer fill fixture includes the horizontal scissor endpoint.
        let right = (x1 + 1).min(x3 + 1);
        let bottom = y1.min(y3 + 1);
        if right > width || left >= right || top >= bottom {
            return None;
        }
        let height = y3 + 1;
        Some((
            (image as usize & 0xffffff) / 4,
            Self {
                width,
                height,
                left,
                top,
                right,
                bottom,
                field: if scissor & 0x0200_0000 == 0 {
                    0
                } else {
                    ((scissor >> 24) & 3) as u32
                },
                fill: color as u32,
                size,
            },
        ))
    }

    fn covers(self, y: u32) -> bool {
        self.field & 2 == 0 || y & 1 == self.field & 1
    }
    fn rows(self) -> u32 {
        let count = self.bottom - self.top;
        if self.field & 2 == 0 {
            count
        } else {
            (count + u32::from(self.covers(self.top))) / 2
        }
    }

    fn pixels(self) -> usize {
        (self.width * self.height) as usize
    }
    fn words(self) -> usize {
        if self.size == 2 {
            self.pixels().div_ceil(2)
        } else {
            self.pixels()
        }
    }
}

/// Guest pipeline storage. Metal gets a private snapshot per submission.
/// TMEM has 512 octbytes, with reversed word lanes on odd rows.
#[derive(Clone)]
pub struct Graphics {
    tmem: [u32; 1024],
    hidden: Vec<u8>,
    // Physical octbytes survive reinterpreting a tile, unequal pitches,
    // aliasing one half of a split image, and partial palette writes.
    written: [u64; 8],
    palette_valid: bool,
    pub changed: bool,
}

impl Default for Graphics {
    fn default() -> Self {
        Self {
            tmem: [0; 1024],
            hidden: Vec::new(),
            written: [0; 8],
            palette_valid: false,
            changed: false,
        }
    }
}

impl Graphics {
    // Nintendo programming manual, Hidden Bits (fig. 15.5.3). Non-RDP
    // masters replicate bit zero of each written halfword. The bus and
    // SIMD stores use little-endian words, hence the reversed halfword
    // index for a guest byte address. Only update lanes actually written.
    fn coverage(&mut self, bytes: usize) -> &mut [u8] {
        if self.hidden.is_empty() {
            // Same initial coverage as the v1 renderer. Allocate only on
            // the first write and never treat a store as a new RDP list.
            self.hidden.resize(bytes / 2, 3);
        }
        &mut self.hidden
    }

    #[inline]
    pub fn store_word(&mut self, bytes: usize, at: usize, value: u32, mask: u32) {
        let lane = at / 2;
        if at & 3 != 0 || at.saturating_add(4) > bytes {
            return;
        }
        let Some(pair) = self.coverage(bytes).get_mut(lane..lane + 2) else {
            return;
        };
        if mask & 0xffff != 0 {
            pair[0] = (value as u8 & 1) * 3;
        }
        if mask >> 16 != 0 {
            pair[1] = ((value >> 16) as u8 & 1) * 3;
        }
    }

    pub fn store_span(&mut self, ram: &[u8], start: usize, count: usize) {
        if count == 0 || start >= ram.len() {
            return;
        }
        let end = start.saturating_add(count).min(ram.len());
        let plane = self.coverage(ram.len());
        for logical in start / 2..end.div_ceil(2) {
            let lane = logical ^ 1;
            if let (Some(dst), Some(lsb)) = (plane.get_mut(lane), ram.get(lane * 2)) {
                *dst = (lsb & 1) * 3;
            }
        }
    }

    pub fn snapshot(&self, state: &[u8]) -> Option<Vec<u8>> {
        let r = [4, 8]
            .into_iter()
            .find_map(|m| legacy::Renderer::decode(state, m))?;
        if self.hidden.is_empty() {
            return Some(state.to_vec());
        }
        r.encode(r.busy_until, r.tmem, &self.hidden)
    }

    fn mark(&mut self, word: usize) {
        self.written[word / 64] |= 1u64 << (word % 64);
    }
    fn known(&self, word: usize) -> bool {
        self.written[word / 64] & (1u64 << (word % 64)) != 0
    }
    pub fn restore(&mut self, bytes: &[u8]) {
        *self = Self::default();
        if let Some(r) = [4, 8]
            .into_iter()
            .find_map(|m| legacy::Renderer::decode(bytes, m))
        {
            for (word, chunk) in self.tmem.iter_mut().zip(r.tmem.chunks_exact(4)) {
                *word = u32::from_le_bytes(chunk.try_into().unwrap());
            }
            self.written.fill(u64::MAX);
            self.palette_valid = true;
            self.hidden.extend_from_slice(r.hidden);
        }
    }

    // The transaction budget applies to traffic, not resident TMEM.
    // Reject an oversized group before copying any repeated rows.
    fn check_uploads<'a>(loads: impl Iterator<Item = &'a stream::Transfer>) -> Option<()> {
        let mut available = 32usize << 20;
        for &load in loads {
            use stream::Transfer::*;
            let bytes = match load {
                Palette { count, .. } => count.checked_mul(2)?,
                Image(u) => u.layout.words()? * 4,
                Rows { layout, pitch, .. } => layout.row_words(pitch)? * 4 * layout.height as usize,
            };
            available = available.checked_sub(bytes)?;
        }
        Some(())
    }

    pub fn transfers(&mut self, ram: &[u32], loads: Vec<stream::Transfer>) -> Option<usize> {
        Self::check_uploads(loads.iter())?;
        // Validate a sequence transactionally, without cloning the
        // multi-megabyte hidden coverage plane or publishing partial loads.
        let mut staged = Graphics {
            tmem: self.tmem,
            written: self.written,
            palette_valid: self.palette_valid,
            ..Default::default()
        };
        let mut bytes = 0;
        for load in loads {
            bytes += staged.transfer(ram, load)?;
        }
        self.tmem = staged.tmem;
        self.written = staged.written;
        self.palette_valid = staged.palette_valid;
        self.changed = true;
        Some(bytes)
    }

    fn transfer(&mut self, ram: &[u32], transfer: stream::Transfer) -> Option<usize> {
        use stream::Transfer::*;
        match transfer {
            Image(load) => self.load(ram, load),
            Palette {
                first,
                base,
                count,
                spacing,
            } => {
                if base < 256
                    || count == 0
                    || !matches!(spacing, 1 | 4)
                    || base + (count - 1) * spacing >= 512
                {
                    return None;
                }
                let data = ram.get(first / 2..(first.checked_add(count)?).div_ceil(2))?;
                for i in 0..count {
                    let entry = i + (first & 1);
                    let pair = (data[entry / 2] >> (16 * (1 - entry % 2)) & 65535) * 0x10001;
                    let first = 2 * (base + i * spacing);
                    self.tmem[first..first + 2].fill(pair);
                    self.mark(first / 2);
                }
                self.palette_valid = true;
                self.changed = true;
                Some(2 * count)
            }
            Rows {
                accumulator,
                source,
                pitch,
                stride,
                offset,
                layout,
            } => {
                let (_, words) = transfer.source_range()?;
                let src = ram.get(source..source.checked_add(words)?)?;
                let row = layout.row_words(pitch)?;
                if layout.fmt & 3 == 0
                    || row > 1024
                    || (accumulator.is_some() && layout.height != 1)
                {
                    return None;
                }
                // Stream one row at a time. Aligned loads borrow RDRAM
                // directly. An unaligned source can cross a word boundary.
                let mut scratch = [0u32; 1024];
                for y in 0..layout.height as usize {
                    let at = offset + y * stride;
                    let start = at / 4;
                    let shift = 8 * (at & 3);
                    let data = if shift == 0 {
                        &src[start..start + row]
                    } else {
                        for (out, words) in scratch[..row].iter_mut().zip(src[start..].windows(2)) {
                            *out = (words[0] << shift) | (words[1] >> (32 - shift));
                        }
                        &scratch[..row]
                    };
                    self.load_row(data, layout, y, pitch, accumulator);
                }
                Some(row * 4 * layout.height as usize)
            }
        }
    }

    pub fn load(&mut self, ram: &[u32], load: stream::Upload) -> Option<usize> {
        let layout = load.layout;
        let pitch = layout.line()? as usize;
        let n = layout.words()?;
        if layout.fmt & 3 == 0 || (load.accumulator.is_some() && layout.height != 1) {
            return None;
        }
        let src = ram.get(load.source..load.source.checked_add(n)?)?;
        for (y, row) in src.chunks_exact(n / layout.height as usize).enumerate() {
            self.load_row(row, layout, y, pitch, load.accumulator);
        }
        Some(n * 4)
    }

    fn load_row(
        &mut self,
        src: &[u32],
        layout: stream::Layout,
        y: usize,
        pitch: usize,
        accumulator: Option<u16>,
    ) {
        let first = layout.base as usize + y * pitch;
        let base = first * 2;
        let lane = |i: usize| accumulator.map_or(y & 1, |step| (i * usize::from(step) >> 11) & 1);
        if layout.split() {
            // RG and BA occupy opposite banks. For YUV the same two banks
            // hold chroma pairs and luma bytes respectively.
            for (i, pair) in src.chunks_exact(2).enumerate() {
                let index = base + (i ^ lane(i));
                let (a, b) = (pair[0], pair[1]);
                (self.tmem[index], self.tmem[index + 512]) = if layout.fmt == 3 {
                    ((a & 0xffff0000) | (b >> 16), (a << 16) | (b & 0xffff))
                } else {
                    let unzip = |v: u32| ((v >> 16) & 0xff00) | ((v >> 8) & 255);
                    (
                        (unzip(a) << 16) | unzip(b),
                        (unzip(a << 8) << 16) | unzip(b << 8),
                    )
                };
            }
        } else {
            // DXT advances once per octbyte. A T transition swaps lanes.
            for (i, &word) in src.iter().enumerate() {
                self.tmem[base + (i ^ lane(i / 2))] = word;
            }
        }
        for w in first..first + src.len() / if layout.split() { 4 } else { 2 } {
            self.mark(w);
            if layout.split() {
                self.mark(w + 256);
            }
        }
        self.changed = true;
    }
}

#[test]
fn overlapping_rows_validate_both_ends_before_writing() {
    let layout = stream::Layout {
        fmt: 2,
        base: 0,
        width: 128,
        height: 20,
    };
    let load = |pitch, offset| stream::Transfer::Rows {
        accumulator: None,
        source: 1,
        stride: 8,
        pitch,
        offset,
        layout,
    };
    assert_eq!(layout.words(), None);
    assert_eq!(load(25, 0).source_range(), Some((1, 102)));
    assert_eq!(load(26, 0).source_range(), None);
    assert_eq!(load(0, 1).source_range(), Some((1, 103)));
    let mut g = Graphics::default();
    let ram: Vec<u32> = (0..104).map(|i| 0x41000000 + i).collect();
    assert_eq!(g.transfer(&ram, load(25, 0)), Some(5120));
    // Last row starts on word 475 and has the odd-row lane exchange.
    assert_eq!(g.tmem[950..952], [ram[40], ram[39]]);
    assert_eq!(g.tmem[1013], ram[101]);
    assert_eq!(g.tmem[1014], 0);
    let before = g.tmem;
    assert_eq!(g.transfer(&ram[..103], load(0, 1)), None);
    assert_eq!(g.tmem, before);
    assert_eq!(g.transfer(&ram, load(0, 1)), Some(5120));
    assert_eq!(g.tmem[0], ram[40] << 8 | 0x41);
    assert_eq!(g.tmem[1], ram[39] << 8 | 0x41);
}

// Intermediate render targets remain invisible until the entire list
// retires. Each region contains only its own guest words and hidden bits.
struct Region {
    start: usize,
    words: Vec<u32>,
    hidden: Vec<u8>,
}

pub struct Pending {
    earlier: Vec<Region>,
    packed: bool,
    at: u64,
    start: usize,
    rect: Bounds,
    depth: Option<usize>,
    extra: usize,
    transferred: usize,
    surfaces: Option<u64>,
    handle: Option<NonNull<c_void>>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        if let Some(h) = self.handle.take() {
            // The isolated worker must exit on a lost GPU. Never reuse its memory.
            assert!(unsafe { cartello_retire(h.as_ptr(), null_mut(), 0, null_mut(), 0) });
        }
    }
}

impl Pending {
    pub fn texture_bytes(&self) -> u64 {
        self.transferred as u64
    }

    pub fn traffic_bytes(&self) -> u64 {
        let r = &self.rect;
        let color =
            u64::from(r.right - r.left) * u64::from(r.rows()) * if r.size == 2 { 2 } else { 4 };
        let surfaces = self.surfaces.unwrap_or_else(|| {
            color
                + if self.depth.is_some() {
                    4 * r.pixels() as u64
                } else {
                    0
                }
        });
        surfaces + self.texture_bytes()
    }

    /// The RI stream can serve at most one octbyte per RCP tick. Keep
    /// enough time for texture uploads even when color and Z saturate it.
    pub fn reserve_window(&mut self, now: u64) -> (u64, u64) {
        let bytes = self.traffic_bytes();
        let transfer = (bytes.div_ceil(8) * 3).div_ceil(2);
        self.at = self.at.max(now + transfer);
        (self.at - now, bytes)
    }

    pub fn latency(list: &[u64]) -> Option<u64> {
        let (_, r) = Bounds::decode(list)?;
        Some((u64::from(r.right - r.left) * u64::from(r.rows()) * 3).div_ceil(2))
    }
    pub fn submit(ram: &[u32], list: &[u64], at: u64) -> Option<Self> {
        let (start, rect) = Bounds::decode(list)?;
        Self::launch(ram, start, rect, &[], stream::Pass::Flat, at, None)
    }

    // The target-wide estimate cannot cover arbitrary rectangle overdraw.
    // Count each active depth direction once per target, and reserve the
    // IM_RD span reads independently of both depth and texture loads. A
    // host dispatch boundary neither invents a clear nor cancels work.
    fn budget(programs: &[stream::Program]) -> Option<(u64, u64)> {
        let (mut clocks, mut traffic, mut ticks, mut depth) = (0u64, 0u64, 0u64, 0u32);
        for (i, p) in programs.iter().enumerate() {
            let (_, b) = Bounds::decode(&p.target)?;
            let lanes = if b.size == 2 { 4 } else { 2 };
            if !p.preserve {
                ticks += u64::from((b.right - b.left).div_ceil(lanes)) * u64::from(b.rows());
            }
            let (rectangles, reads) = p.rectangles(lanes);
            ticks += rectangles;
            traffic += 8 * reads;
            for draw in &p.draws {
                depth |= draw.params[48] & 0x30;
            }
            if programs.get(i + 1).is_none_or(|next| !p.continues(next)) {
                let lower = (ticks * 3).div_ceil(2);
                let surface = u64::from(b.right - b.left) * u64::from(b.rows());
                clocks = clocks.checked_add(lower.max((surface * 3).div_ceil(2)))?;
                // The current writeback still reserves one color plane.
                // Z_CMP reads and Z_UPD writes are separate 16-bit paths.
                // Rejected writes and triangles remain volume estimates.
                traffic += surface * (8 / u64::from(lanes))
                    + 2 * u64::from(depth.count_ones()) * b.pixels() as u64;
                ticks = 0;
                depth = 0;
            }
        }
        Some((clocks, traffic))
    }

    pub fn ordered(
        ram: &[u32],
        programs: &[stream::Program],
        now: u64,
        graphics: &mut Graphics,
    ) -> Option<Self> {
        let (last, prior) = programs.split_last()?;
        Graphics::check_uploads(programs.iter().flat_map(|p| {
            p.leading
                .iter()
                .chain(p.draws.iter().flat_map(|d| &d.uploads))
                .chain(&p.trailing)
        }))?;
        let render = |image: &[u32], p: &stream::Program, at: u64, g: &mut Graphics| {
            let mut before = 0;
            for &load in &p.leading {
                before += g.transfer(image, load)?;
            }
            let mut pending = if p.draws.is_empty() {
                Self::submit(image, &p.target, at)?
            } else {
                let faces: Vec<_> = p.draws.iter().map(|d| d.face).collect();
                Self::draw(image, &p.target, &faces, stream::Pass::Program(p), at, g)?
            };
            pending.transferred += before;
            for &load in &p.trailing {
                {
                    let (start, count) = load.source_range()?;
                    if pending.overlaps(start * 4, count * 4) {
                        return None;
                    }
                }
                pending.transferred += g.transfer(image, load)?;
            }
            Some(pending)
        };
        // The face limit is a host encoding constraint. A continued
        // batch covering the same image must not pay for another clear,
        // nor reserve a full framebuffer on the guest bus each time.
        let continued = |i: usize| {
            let p = &programs[i];
            let next = &programs[i + 1];
            p.continues(next)
        };
        let (duration, surfaces) = Self::budget(programs)?;
        let at = now.checked_add(duration)?;
        if prior.is_empty() && last.leading.is_empty() && last.trailing.is_empty() {
            let mut pending = render(ram, last, at, graphics)?;
            pending.surfaces = Some(surfaces);
            return Some(pending);
        }
        // Only lists that switch images need a private RDRAM copy. This
        // handles overlapping targets and render-to-texture feedback.
        let mut local = ram.to_vec();
        let mut staged = graphics.clone();
        let mut earlier = Vec::new();
        let mut traffic = 0;
        let mut uploads = 0;
        for (i, p) in prior.iter().enumerate() {
            let pending = render(&local, p, at, &mut staged)?;
            uploads += pending.texture_bytes();
            traffic += if continued(i) {
                pending.transferred as u64
            } else {
                pending.traffic_bytes()
            };
            if traffic > 32 << 20 {
                return None;
            }
            let (start, r, z) = (pending.start, pending.rect, pending.depth);
            pending.retire_into(&mut local, Some(&mut staged));
            if continued(i) {
                // The next dispatch inherits every word, including
                // hidden coverage and depth, from this private copy.
                continue;
            }
            let mut remember = |start: usize, count: usize, hidden: bool| {
                earlier.push(Region {
                    start,
                    words: local[start..start + count].to_vec(),
                    hidden: if hidden {
                        staged.hidden[2 * start..2 * (start + count)].to_vec()
                    } else {
                        Vec::new()
                    },
                });
            };
            remember(start, r.words(), r.size == 2);
            if let Some(z) = z {
                remember(z, r.pixels().div_ceil(2), true);
            }
        }
        let mut pending = render(&local, last, at, &mut staged)?;
        pending.earlier = earlier;
        pending.transferred += uploads as usize;
        pending.surfaces = Some(surfaces);
        graphics.tmem = staged.tmem;
        graphics.written = staged.written;
        graphics.palette_valid = staged.palette_valid;
        graphics.changed = true;
        Some(pending)
    }

    pub fn draw(
        ram: &[u32],
        clear: &[u64; 6],
        faces: &[stream::Face],
        pass: stream::Pass,
        at: u64,
        graphics: &mut Graphics,
    ) -> Option<Self> {
        let (start, r) = Bounds::decode(clear)?;
        // This pass owns the complete clear and all covered pixels. A
        // partial clear needs a separate write mask before it is safe.
        if (r.size != 3
            && !(matches!(pass, stream::Pass::Program(_) | stream::Pass::Hidden) && r.size == 2))
            || (r.left, r.top, r.right, r.bottom) != (0, 0, r.width, r.height)
            || r.field & 2 != 0
            || (faces.is_empty())
            || faces.len() > stream::MAX_FACES
            || (!matches!(pass, stream::Pass::Program(_))
                && faces.iter().any(|f| f.edges[0] >> 59 != 25))
        {
            return None;
        }
        Self::launch(ram, start, r, faces, pass, at, Some(graphics))
    }

    fn launch(
        ram: &[u32],
        start: usize,
        rect: Bounds,
        faces: &[stream::Face],
        pass: stream::Pass,
        at: u64,
        graphics: Option<&mut Graphics>,
    ) -> Option<Self> {
        let mut transferred = 0;
        let mut params = Parameters {
            bounds: rect,
            count: faces.len() as u32,
            mode: 0,
            tile: [0; 24],
            faces: [[0; 120]; stream::MAX_FACES],
        };
        for (dst, face) in params.faces.iter_mut().zip(faces) {
            dst[0] = face.color;
            dst[9] = face.z;
            dst[10..26].copy_from_slice(&face.rgba);
            dst[26..42].copy_from_slice(&face.stw);
            dst[42..46].copy_from_slice(&face.depth);
            for (chunk, edge) in dst[1..].chunks_exact_mut(2).zip(face.edges) {
                chunk[0] = (edge >> 32) as u32;
                chunk[1] = edge as u32;
            }
        }
        let color = ram.get(start..start + rect.words())?;
        let mut storage = Vec::new();
        let mut staged = None;
        let depth = match pass {
            stream::Pass::Depth(z) => Some(z),
            stream::Pass::Program(p) => p.depth,
            _ => None,
        };
        // Extra planes share the immutable submission, never a writable
        // alias of the guest. Each depth lane belongs to exactly one thread.
        let input = |offset: usize, n: usize| {
            if offset < start + color.len() && start < offset + n {
                return None;
            }
            ram.get(offset..offset + n)
        };
        if let Some(offset) = depth {
            let z = input(offset, rect.pixels().div_ceil(2))?;
            let hidden = &graphics.as_deref()?.hidden;
            storage.reserve_exact(2 * color.len());
            storage.extend_from_slice(color);
            for i in 0..rect.pixels() {
                let value = (z[i / 2] >> (16 * (1 - i % 2))) & 65535;
                let low = hidden.get(offset * 2 + (i ^ 1)).copied().unwrap_or(0);
                storage.push(value | (u32::from(low & 3) << 16));
            }
        }
        let data = match pass {
            stream::Pass::Flat => color,
            stream::Pass::Display(vi) => {
                params.mode = 7;
                params.tile[..vi.len()].copy_from_slice(&vi);
                if rect.size == 2 {
                    let hidden = &graphics.as_deref()?.hidden;
                    let zeros;
                    let extra = if hidden.is_empty() {
                        zeros = vec![0; rect.pixels()];
                        zeros.as_slice()
                    } else {
                        hidden.get(start * 2..start * 2 + rect.pixels())?
                    };
                    storage.reserve_exact(color.len() + extra.len() / 4);
                    storage.extend_from_slice(color);
                    storage.extend(
                        extra
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .copied()
                            .map(u32::from_le_bytes),
                    );
                    &storage[..]
                } else {
                    color
                }
            }
            stream::Pass::Hidden if rect.size == 3 => {
                params.mode = 9;
                color
            }
            stream::Pass::Hidden => {
                params.mode = 6;
                storage.extend_from_slice(color);
                storage.resize(color.len() + rect.pixels(), 0);
                &storage[..]
            }
            stream::Pass::Depth(_) => {
                params.mode = 2;
                &storage[..]
            }
            stream::Pass::Program(program) => {
                let active = graphics.as_deref()?;
                let mut snapshot = Graphics {
                    tmem: active.tmem,
                    written: active.written,
                    palette_valid: active.palette_valid,
                    ..Graphics::default()
                };
                params.mode = 10 + u32::from(depth.is_some());
                params.tile[0] = u32::from(program.preserve);
                if depth.is_none() {
                    storage.extend_from_slice(color);
                }
                if rect.size == 2 {
                    // Coverage is independent of depth. Keep the two low
                    // bits in guest lane order, including across rebinds.
                    storage.extend((0..rect.pixels()).map(|i| {
                        u32::from(active.hidden.get(start * 2 + (i ^ 1)).copied().unwrap_or(0) & 3)
                    }));
                }
                let mut view = None;
                let mut versions = 0;
                if faces.len() != program.draws.len() {
                    return None;
                }
                for (ordinal, (dst, draw)) in
                    params.faces.iter_mut().zip(&program.draws).enumerate()
                {
                    dst[48..].copy_from_slice(&draw.params);
                    for &load in &draw.uploads {
                        // A first texture upload can sample an existing
                        // target before any writes. Program::ordered
                        // isolates feedback from earlier draws and clears.
                        let source = |offset: usize, n: usize| {
                            if ordinal == 0 && program.preserve {
                                ram.get(offset..offset.checked_add(n)?)?;
                                return Some(());
                            }
                            if input(offset, n).is_none() {
                                if std::env::var_os("CARTELLO_TEST_EDGES").is_some() {
                                    println!(
                                        "DP texture range={offset}+{n} framebuffer={start}+{}",
                                        color.len()
                                    );
                                }
                                return None;
                            }
                            if depth.is_some_and(|z| {
                                offset < z + rect.pixels().div_ceil(2) && z < offset + n
                            }) {
                                return None;
                            }
                            Some(())
                        };
                        let (offset, count) = load.source_range()?;
                        source(offset, count)?;
                        transferred += snapshot.transfer(ram, load)?;
                        view = None;
                    }
                    if !draw.levels.is_empty() {
                        if draw.levels.iter().any(|(layout, _)| {
                            let lookup = layout.indexed() && draw.params[6] & 2 != 0;
                            if lookup && !snapshot.palette_valid {
                                return true;
                            }
                            let base = layout.base as usize;
                            if layout.split() {
                                !snapshot.known(base & 255) || !snapshot.known(256 + (base & 255))
                            } else {
                                !snapshot.known(if lookup { base & 255 } else { base })
                            }
                        }) {
                            if std::env::var_os("CARTELLO_TEST_EDGES").is_some() {
                                println!(
                                    "DP uninitialized levels={:?} palette={}",
                                    draw.levels, snapshot.palette_valid
                                );
                            }
                            return None;
                        }
                        // Later uploads cannot retroactively affect earlier draws.
                        dst[104] = *view.get_or_insert_with(|| {
                            let index = versions;
                            versions += 1;
                            storage.extend_from_slice(&snapshot.tmem);
                            index
                        });
                        dst[109] = draw.levels.len() as u32;
                    }
                }
                params.tile[1] = versions;
                if snapshot.changed {
                    staged = Some(snapshot)
                }
                &storage[..]
            }
        };
        let path = CString::new(std::env::var("CARTELLO_TEST_METALLIB").ok()?).ok()?;
        // Metal copies the validated input span synchronously. No host allocation
        // reachable by the GPU aliases guest RDRAM.
        let handle = NonNull::new(unsafe {
            cartello_fill(path.as_ptr(), &params, data.as_ptr(), data.len())
        })?;
        if let Some(next) = staged {
            let active = graphics?;
            active.tmem = next.tmem;
            active.written = next.written;
            active.palette_valid = next.palette_valid;
            active.changed = true;
        }
        Some(Self {
            earlier: vec![],
            packed: rect.size == 2 && params.mode >= 10,
            at,
            start,
            rect,
            depth,
            extra: data.len() - color.len(),
            transferred,
            surfaces: None,
            handle: Some(handle),
        })
    }

    // Check complete host words, since both RGBA5551 lanes share one
    // backing word. Iterate only rows intersecting the requested range.
    pub fn overlaps(&self, address: usize, length: usize) -> bool {
        let r = self.rect;
        let base = self.start * 4;
        let limit = address.saturating_add(length);
        if length != 0
            && self
                .earlier
                .iter()
                .any(|r| address < 4 * (r.start + r.words.len()) && limit > 4 * r.start)
        {
            return true;
        }
        if length != 0
            && self
                .depth
                .is_some_and(|z| address < 4 * (z + r.pixels().div_ceil(2)) && limit > z * 4)
        {
            return true;
        }
        if length == 0 || limit <= base || address >= base + 4 * r.words() {
            return false;
        }
        let lanes = if r.size == 2 { 2 } else { 1 };
        let lo = (address.saturating_sub(base) / 4) * lanes;
        let hi = (limit - base).min(4 * r.words()).div_ceil(4) * lanes;
        let width = r.width as usize;
        let first = (lo / width).max(r.top as usize);
        let last = hi.div_ceil(width).min(r.bottom as usize);
        (first..last).any(|y| {
            r.covers(y as u32)
                && lo < y * width + r.right as usize
                && hi > y * width + r.left as usize
        })
    }

    pub fn retire(self, ram: &mut [u32]) -> Vec<u8> {
        self.retire_into(ram, None)
    }

    pub fn retire_into(mut self, ram: &mut [u32], graphics: Option<&mut Graphics>) -> Vec<u8> {
        let r = self.rect;
        let mut words = vec![0; r.words() + self.extra];
        let mut pixels = vec![0; 4 * r.pixels()];
        // Both outputs are sized from the exact dimensions used for submission.
        let h = self.handle.take().unwrap();
        assert!(unsafe {
            cartello_retire(
                h.as_ptr(),
                words.as_mut_ptr(),
                words.len(),
                pixels.as_mut_ptr(),
                pixels.len(),
            )
        });
        let mut graphics = graphics;
        for region in &self.earlier {
            let start = region.start;
            ram[start..start + region.words.len()].copy_from_slice(&region.words);
            if !region.hidden.is_empty()
                && let Some(g) = graphics.as_deref_mut()
            {
                g.hidden.resize(ram.len() * 2, 0);
                g.hidden[start * 2..start * 2 + region.hidden.len()]
                    .copy_from_slice(&region.hidden);
                g.changed = true;
            }
        }
        // Flat fill writes replicate the low bit into the two hidden
        // coverage bits. Preserve clipped pixels and a spare final lane.
        if !self.packed
            && r.size == 2
            && self.extra == 0
            && let Some(g) = graphics.as_deref_mut()
        {
            g.hidden.resize(ram.len() * 2, 0);
            for y in (r.top..r.bottom).filter(|&y| r.covers(y)) {
                for x in r.left..r.right {
                    let i = (y * r.width + x) as usize;
                    g.hidden[self.start * 2 + (i ^ 1)] =
                        (((words[i / 2] >> (16 * (1 - i % 2))) & 1) * 3) as u8;
                }
            }
            g.changed = true;
        }
        if self.packed
            && let Some(g) = graphics.as_deref_mut()
        {
            g.hidden.resize(ram.len() * 2, 0);
            let base = r.words() + usize::from(self.depth.is_some()) * r.pixels();
            for i in 0..r.pixels() {
                g.hidden[self.start * 2 + (i ^ 1)] = (words[base + i] & 3) as u8;
            }
            g.changed = true;
        }
        if let Some(graphics) = graphics
            && (self.depth.is_some() || (!self.packed && r.size == 2 && self.extra != 0))
        {
            let first = self.depth.unwrap_or(self.start) * 2;
            graphics.hidden.resize(ram.len() * 2, 0);
            for (i, &value) in words[r.words()..][..r.pixels()].iter().enumerate() {
                graphics.hidden[first + (i ^ 1)] = ((value >> 16) & 3) as u8;
            }
            graphics.changed = true;
        }
        if let Some(z) = self.depth {
            for (i, pair) in words[r.words()..][..r.pixels()].chunks(2).enumerate() {
                let lo = pair.get(1).copied().unwrap_or(ram[z + i]) & 65535;
                ram[z + i] = (pair[0] << 16) | lo;
            }
        }
        // Merge only written lanes. Unrelated writes between submission and
        // retirement, including the adjacent halfword, must survive.
        for y in (r.top..r.bottom).filter(|&y| r.covers(y)) {
            for x in r.left..r.right {
                let i = (y * r.width + x) as usize;
                let (j, mask) = if r.size == 2 {
                    (i / 2, 0xffff << (16 * (1 - i % 2)))
                } else {
                    (i, u32::MAX)
                };
                let dst = &mut ram[self.start + j];
                *dst = (*dst & !mask) | (words[j] & mask);
            }
        }
        pixels
    }
}

fn scan(ram: &[u32], start: usize, rect: Bounds) -> Option<Vec<u8>> {
    let pending = Pending::launch(ram, start, rect, &[], stream::Pass::Flat, 0, None)?;
    present(pending, rect.pixels())
}

fn present(mut pending: Pending, count: usize) -> Option<Vec<u8>> {
    let mut pixels = vec![0; count * 4];
    let handle = pending.handle.take()?;
    unsafe {
        cartello_retire(
            handle.as_ptr(),
            null_mut(),
            0,
            pixels.as_mut_ptr(),
            pixels.len(),
        )
    }
    .then_some(pixels)
}

// Submit one guard row from guest memory on either side. The raw tap
// remains a separate 320x240 capture, independent of the display window.
pub fn display(ram: &[u32], regs: &[u32], field: u32, graphics: &mut Graphics) -> Option<Vec<u8>> {
    if regs.len() < 14
        || regs[0] & !0x1035f != 0
        || regs[0] & 2 == 0
        || regs[2] != 320
        || regs[1] & 3 != 0
        || !matches!((regs[6], regs[0] & 64), (525 | 625, 0) | (524 | 624, 64))
    {
        return None;
    }
    let rect = Bounds {
        width: 320,
        height: 242,
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
        field: 0,
        fill: 0,
        size: regs[0] & 3,
    };
    let vi = [
        regs[9], regs[10], regs[12], regs[13], regs[0], regs[6], field,
    ];
    let pending = Pending::launch(
        ram,
        ((regs[1] & 0xffffff) as usize / 4).checked_sub(if rect.size == 2 { 160 } else { 320 })?,
        rect,
        &[],
        stream::Pass::Display(vi),
        0,
        Some(graphics),
    )?;
    present(pending, 640 * if regs[6] >= 600 { 288 } else { 240 })
}

pub fn scanout(ram: &[u32], origin: usize, size: u32) -> Option<Vec<u8>> {
    if origin & 3 != 0 || !matches!(size, 2 | 3) {
        return None;
    }
    scan(
        ram,
        origin / 4,
        Bounds {
            width: 320,
            height: 240,
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
            field: 0,
            fill: 0,
            size,
        },
    )
}

struct Machine {
    rdram: Vec<u32>,
    clock: Clock,
    pending: Option<Pending>,
    sp: sp::Sp,
    dp_irq: bool,
}

impl Machine {
    fn new(mib: usize) -> Self {
        assert!(matches!(mib, 4 | 8));
        Self {
            rdram: vec![0x11223344; mib << 18],
            clock: Clock::default(),
            pending: None,
            sp: sp::Sp::default(),
            dp_irq: false,
        }
    }

    fn submit(&mut self, list: &[u64], at: u64) -> Option<()> {
        if self.pending.is_some() || at <= self.clock.now {
            return None;
        }
        self.pending = Some(Pending::submit(&self.rdram, list, at)?);
        Some(())
    }

    fn advance(&mut self, to: u64) -> Option<Vec<u8>> {
        let mut output = None;
        while let Some(t) = self.sp.deadline().filter(|&at| at <= to) {
            // Explicit provisional priority on equal ticks. Clock latches
            // first, DP becomes visible, SP reads, then CPU can resume.
            if let Some(pixels) = self.publish_until(t) {
                output = Some(pixels);
            }
            self.sp.beat(t, &mut self.rdram);
        }
        self.publish_until(to).or(output)
    }

    fn publish_until(&mut self, to: u64) -> Option<Vec<u8>> {
        if self.pending.as_ref().is_none_or(|p| p.at > to) {
            self.clock.advance(to);
            return None;
        }
        let p = self.pending.take().unwrap();
        self.clock.advance(p.at);
        let pixels = p.retire(&mut self.rdram);
        self.dp_irq = true;
        self.clock.advance(to);
        Some(pixels) // VI of the submission snapshot. Live re-scan below.
    }

    // Trigger a separate unfiltered VI pass after CPU/DMA modifications.
    fn scan(&self, list: &[u64]) -> Option<Vec<u8>> {
        let (start, mut rect) = Bounds::decode(list)?;
        rect.right = rect.left;
        scan(&self.rdram, start, rect)
    }
}

const START: usize = 0x100000 / 4;
const LIST: [u64; 6] = [
    0xff10013f00100000,
    0xed000000005003c0,
    0xef30000000000000,
    0xf7000000f80107c1,
    0xf64fc3bc00000000,
    0xe900000000000000,
];

#[test]
fn full_sync_visible_only_on_guest_deadline() {
    for size in [4, 8] {
        let mut m = Machine::new(size);
        let at = 100 * RCP;
        m.submit(&LIST, at).unwrap();
        assert!(m.submit(&LIST, at + 1).is_none());
        m.clock.write_count(u32::MAX);
        m.clock.write_compare(1);
        std::thread::sleep(std::time::Duration::from_millis(25));
        assert_eq!(m.clock.now, 0);
        assert!(m.advance(at - 1).is_none());
        assert!(m.clock.ip7 && !m.dp_irq);
        assert_eq!(m.rdram[START], 0x11223344);
        let pixels = m.advance(at).unwrap();
        assert!(m.dp_irq);
        assert!(
            pixels
                .chunks_exact(8)
                .all(|p| p == [255, 0, 0, 255, 0, 255, 0, 255])
        );
        assert!(
            m.rdram[START..START + 38400]
                .iter()
                .all(|&v| v == 0xf80107c1)
        );
        assert_eq!(m.rdram[START + 38400], 0x11223344);
        // CPU updates a word after completion. New VI must see that update.
        m.rdram[START] = 0x003fffff;
        assert_eq!(
            m.scan(&LIST).unwrap()[..8],
            [0, 0, 255, 255, 255, 255, 255, 255]
        );
    }
}

#[test]
fn clipped_32_and_reset() {
    let mut list = LIST;
    list[0] = 0xff18013f00100000;
    list[1] = 0xed040020004c03a0;
    list[3] = 0xf70000003699cbff;
    let mut m = Machine::new(4);
    m.submit(&list, 30).unwrap();
    m.pending = None; // reset drains without publishing
    assert!(m.advance(32).is_none());
    assert!(!m.dp_irq && m.rdram.iter().all(|&w| w == 0x11223344));
    m.submit(&list, 60).unwrap();
    let pixels = m.advance(61).unwrap();
    for (i, p) in pixels.chunks_exact(4).enumerate() {
        let inside = (16..=304).contains(&(i % 320)) && (8..232).contains(&(i / 320));
        let word: u32 = if inside { 0x3699cbff } else { 0x11223344 };
        assert_eq!(m.rdram[START + i], word);
        assert_eq!(p, (word | 255).to_be_bytes());
    }
}

#[test]
fn packed_odd_rows_and_concurrent_write() {
    let mut list = LIST;
    list[0] = 0xff10000200100000;
    list[1] = 0xed0040000000c00c;
    list[4] = 0xf600800800000000;
    let mut m = Machine::new(4);
    m.submit(&list, 90).unwrap();
    m.rdram[START] = 0xaabbccdd;
    m.rdram[START + 5] = 0x12345678;
    m.advance(90).unwrap();
    assert_eq!(
        m.rdram[START..START + 6],
        [
            0xaabb07c1, 0xf8013344, 0xf80107c1, 0x112207c1, 0xf8013344, 0x12345678
        ]
    );
}

#[test]
fn reject_unsupported_commands_and_bounds() {
    let mut m = Machine::new(4);
    for (i, bits) in [
        (0, 0x500000),
        (0, 0x2ffff8),
        (0, 1),
        (1, 1),
        (2, 0x10000),
        (4, 0x0800000000000000),
        (5, 1),
    ] {
        let mut list = LIST;
        list[i] ^= bits;
        assert!(m.submit(&list, 99).is_none());
    }
    assert!(m.submit(&LIST[..5], 99).is_none());
    assert!(m.submit(&LIST, 0).is_none());
}

// The fixture harness passes a digest-verified, extracted RAM span. The
// general device reader remains separate from this renderer exercise.
#[test]
fn restore_verified_synthetic_ram_with_inflight_gpu_work() {
    for mb in [4, 8] {
        let mut current = Machine::new(mb);
        current.submit(&LIST, 700).unwrap();
        let raw = legacy::fixture(mb, "rdp_state");
        let data = legacy::fixture(mb, "rdram");
        let restore = |current: &mut Machine, bytes: &[u8]| -> Option<()> {
            let r = legacy::Renderer::decode(bytes, mb)?;
            if !r.commands.is_empty()
                || r.framebuffer != 0x100000
                || r.width != 320
                || r.format != 2
            {
                return None;
            }
            if data.len() != mb << 20 {
                return None;
            }
            let mut fresh = Machine::new(mb);
            for (dst, src) in fresh.rdram.iter_mut().zip(data.chunks_exact(4)) {
                *dst = u32::from_le_bytes(src.try_into().unwrap());
            }
            // Only now drain old work. A rejected restore leaves the old deadline intact.
            *current = fresh;
            Some(())
        };
        assert!(restore(&mut current, &raw[..100]).is_none());
        assert!(current.pending.is_some());
        restore(&mut current, &raw).unwrap();
        assert!(current.advance(900).is_none());
        assert!(!current.dp_irq);
        let frame = current.scan(&LIST).unwrap();
        assert!(
            frame
                .chunks_exact(8)
                .all(|p| p == [0, 255, 0, 255, 255, 0, 0, 255])
        );
    }
}

#[test]
fn same_tick_dp_before_sp_and_timer() {
    use sp::Direction::ToSp;
    let mut m = Machine::new(4);
    m.submit(&LIST, 60).unwrap();
    m.clock.write_compare(15);
    assert!(m.sp.issue(0, 57, ToSp, 0, 0x100000, 7));
    assert!(m.sp.issue(0, 60, ToSp, 8, 0x100000, 7));
    m.advance(58);
    assert_eq!(m.sp.banks[0][0..4], 0x11223344u32.to_be_bytes());
    assert!(!m.clock.ip7 && !m.dp_irq);
    m.advance(90);
    assert_eq!(m.sp.banks[0][8..12], 0xf80107c1u32.to_be_bytes());
    assert!(m.clock.ip7 && m.dp_irq && m.sp.deadline().is_none());
}

#[test]
fn coverage_ranges_handle_strides_and_word_lanes() {
    let mut list = LIST;
    list[1] = 0xed040020004c03a0;
    for size in [2, 3] {
        if size == 3 {
            list[0] = 0xff18013f00100000;
        }
        let (start, rect) = Bounds::decode(&list).unwrap();
        let p = Pending {
            earlier: Vec::new(),
            packed: false,
            at: 0,
            start,
            rect,
            depth: None,
            extra: 0,
            transferred: 0,
            surfaces: None,
            handle: None,
        };
        let bpp = if size == 2 { 2 } else { 4 };
        let first = start * 4 + (8 * 320 + 16) * bpp;
        let last = start * 4 + (231 * 320 + 304) * bpp;
        assert!(!p.overlaps(start * 4, first - start * 4));
        assert!(p.overlaps(first - 1, 2));
        assert!(p.overlaps(first, 1));
        assert!(!p.overlaps(first, 0));
        assert!(!p.overlaps(first + 290 * bpp, 20 * bpp));
        assert!(p.overlaps(last, 1));
        assert!(!p.overlaps(last + 4, usize::MAX));
        assert!(!p.overlaps(usize::MAX, 4));
    }
}

#[test]
fn hidden_coverage_and_depth_have_distinct_word_lanes() {
    let mut ram = vec![0u32; 1 << 20];
    let mut graphics = Graphics::default();
    let mut face = stream::Face {
        edges: [
            0xcc80030001c00080,
            0x00c00000fffe0000,
            0x0020000000000000,
            0x0070000000010000,
        ],
        ..Default::default()
    };
    let p = Pending::draw(&ram, &LIST, &[face], stream::Pass::Hidden, 1, &mut graphics).unwrap();
    assert_eq!(p.traffic_bytes(), 153600);
    p.retire_into(&mut ram, Some(&mut graphics));
    let i = 320 * 32 + 112;
    // 2 covered samples at the sloped edge, 8 in the interior and
    // the fill's high coverage bit in the adjacent untouched lane.
    let bits = |j: usize| graphics.hidden[0x80000 + (j ^ 1)];
    assert_eq!((bits(i - 1), bits(i), bits(i + 1)), (3, 1, 3));
    assert_eq!(ram[0x40000 + i / 2] & 0xffff, 0x07c1);
    assert!(graphics.changed);
    face.edges[0] |= 1 << 56;
    face.depth = [0x10000000, 0x100000, 0x40000, 0x40000];
    let mut list = LIST;
    list[0] = 0xff18013f00100000;
    let z = 0x60000;
    ram[z..z + 38400].fill(0xfffcfffc);
    graphics.hidden[z * 2 + 1] = 2;
    let p = Pending::draw(
        &ram,
        &list,
        &[face],
        stream::Pass::Depth(z),
        2,
        &mut graphics,
    )
    .unwrap();
    assert_eq!(p.traffic_bytes(), 614400);
    p.retire_into(&mut ram, Some(&mut graphics));
    assert_eq!(graphics.hidden[z * 2 + 1], 2);
    let pixel = 320 * 112 + 48;
    assert_eq!(ram[z + pixel / 2], 0x09210929);
    // Exponent five is split across the visible word and hidden bits.
    assert_eq!(graphics.hidden[z * 2 + (pixel ^ 1)], 1);
}

#[test]
fn tmem_banks_and_v1_restore() {
    let mut g = Graphics::default();
    let ram = [
        0x12345678, 0xabcdef01, 0x03020100, 0x40506070, 0x8090a0b0, 0xc0d0e0f0,
    ];
    let load = stream::Upload {
        accumulator: None,
        source: 2,
        layout: stream::Layout {
            fmt: 9,
            base: 0,
            width: 8,
            height: 2,
        },
    };
    let table = |count, spacing| stream::Transfer::Palette {
        first: 0,
        base: 256,
        count,
        spacing,
    };
    assert_eq!(
        g.transfers(&ram, vec![table(4, 1), stream::Transfer::Image(load)]),
        Some(24)
    );
    assert_eq!(&g.tmem[..4], &[ram[2], ram[3], ram[5], ram[4]]);
    assert_eq!(
        &g.tmem[512..516],
        &[0x12341234, 0x12341234, 0x56785678, 0x56785678]
    );
    let old = g.tmem;
    assert!(g.transfers(&ram, vec![table(65, 4)]).is_none());
    assert_eq!(old, g.tmem);
    for mb in [4, 8] {
        let raw = legacy::fixture(mb, "rdp_state");
        let snapshot = legacy::Renderer::decode(&raw, mb).unwrap();
        let mut copy = snapshot.tmem.to_vec();
        copy[4088..4092].copy_from_slice(&0x11223344u32.to_le_bytes());
        let encoded = snapshot
            .encode(snapshot.busy_until, &copy, snapshot.hidden)
            .unwrap();
        g.restore(&encoded);
        // No active descriptor is reconstructed, but the archive supplies
        // every physical octbyte. Compare all bytes, including both banks.
        assert!(!g.changed && g.written == [u64::MAX; 8]);
        assert_eq!(
            g.tmem
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .collect::<Vec<_>>(),
            copy
        );
        assert_eq!(g.tmem[1022], 0x11223344);
        assert_eq!(g.hidden, snapshot.hidden);
        g.restore(&encoded[..1]);
        assert!(!g.changed && g.written == [0; 8] && !g.palette_valid && g.hidden.is_empty());
        assert!(g.tmem.iter().all(|&v| v == 0));
    }
}

#[test]
fn display_rejects_missing_timing_and_bad_spans() {
    let mut g = Graphics::default();
    let mut vi = [0u32; 14];
    vi[0] = 0x203;
    vi[6] = 525;
    vi[2] = 320;
    assert!(display(&[0; 4], &vi, 0, &mut g).is_none());
    vi[0] |= 64;
    assert!(display(&vec![0; 320 * 240], &vi, 0, &mut g).is_none());
    assert!(display(&[], &[], 0, &mut g).is_none());
}

#[test]
fn texture_and_depth_require_the_full_transfer_window() {
    let mut list = LIST;
    list[0] = 0xff18013f00100000;
    let (start, rect) = Bounds::decode(&list).unwrap();
    let at = Pending::latency(&list).unwrap();
    let mut p = Pending {
        earlier: Vec::new(),
        packed: false,
        at: at + 7,
        start,
        rect,
        depth: Some(0x60000),
        extra: 0,
        transferred: 128,
        surfaces: None,
        handle: None,
    };
    assert_eq!(p.reserve_window(7), (at + 24, 614528));
    assert_eq!(p.at, 7 + at + 24);
    assert_eq!(p.reserve_window(7), (at + 24, 614528));
}

#[test]
fn coverage_writes_touch_only_selected_halfwords_and_survive_v1() {
    let mut g = Graphics::default();
    let mut ram = [0u8; 12];
    g.store_word(12, 4, 0x00ab_00aa, u32::MAX);
    assert_eq!(g.hidden, [3, 3, 0, 3, 3, 3]);
    g.store_word(12, 4, 0, 0xffff_0000);
    g.store_word(12, 4, 1, 0xffff);
    assert_eq!(g.hidden, [3, 3, 3, 0, 3, 3]);
    ram[4..8].copy_from_slice(&0x0041_0040u32.to_ne_bytes());
    g.store_span(&ram, 2, 6);
    assert_eq!(g.hidden, [0, 3, 0, 3, 3, 3]);
    g.store_span(&ram, 10, 99);
    assert_eq!(g.hidden, [0, 3, 0, 3, 0, 3]);
    for mb in [4, 8] {
        let state = legacy::fixture(mb, "rdp_state");
        g.restore(&state);
        let mut expected = g.hidden.clone();
        assert_eq!(g.snapshot(&state).unwrap(), state);
        g.store_word(mb << 20, 12, 0xf801_1234, u32::MAX);
        expected[6..8].copy_from_slice(&[0, 3]);
        let updated = g.snapshot(&state).unwrap();
        let original = legacy::Renderer::decode(&state, mb).unwrap();
        assert_eq!(
            updated,
            original
                .encode(original.busy_until, original.tmem, &expected)
                .unwrap()
        );
        g.restore(&updated);
        assert_eq!(g.hidden, expected);
    }
}

#[test]
fn repeated_row_budget_uses_traffic_not_address_span() {
    let transfer = stream::Transfer::Rows {
        accumulator: None,
        source: 0,
        stride: 4,
        offset: 0,
        pitch: 0,
        layout: stream::Layout {
            fmt: 3,
            base: 0,
            width: 1024,
            height: 1024,
        },
    };
    assert_eq!(transfer.source_range(), Some((0, 2047)));
    assert!(Graphics::check_uploads([transfer; 8].iter()).is_some());
    assert!(Graphics::check_uploads([transfer; 9].iter()).is_none());
}

#[test]
fn span_service_is_independent_of_host_dispatch_limits() {
    fn measure(cmds: &[u64]) -> (u64, u64) {
        let wire: Vec<_> = cmds
            .iter()
            .copied()
            .chain([LIST[5]])
            .flat_map(|n| n.to_be_bytes())
            .collect();
        let mut fifo = stream::Stream::default();
        let mut mem = [0; 4096];
        mem[..wire.len()].copy_from_slice(&wire);
        let Some(stream::Batch::Program(groups)) = fifo.feed(0, wire.len(), &mem, true).unwrap()
        else {
            panic!("expected a raster program")
        };
        Pending::budget(&groups).unwrap()
    }
    let image = LIST[0];
    let clip = LIST[1];
    let rect = 0xf65003c000000000;
    let prim = 0xfa00000000ff00ff;
    let combine = 0xfcfffffffffdf6fb;
    let one = 0xef000cf000000204;
    let two = one | (1u64 << 52);
    let mut words = vec![image, clip, two | 64, prim, combine];
    let surface = 320 * 240 * 2u64;
    for count in 1..=34 {
        words.push(rect);
        assert_eq!(
            measure(&words),
            (count * 320 * 240 * 3, (count + 1) * surface)
        );
    }
    // Keep odd rows of a 16x5 clipped interior. No image reads on
    // discarded lines. Count only the 2 active rows of 16 pixels.
    let clipped = 0xed01000003050014;
    let clipped_cmd = [image, clip, one | 64, prim, combine, clipped, rect];
    let (_, bytes) = measure(&clipped_cmd);
    assert_eq!(bytes, 320 * 5 * 2 + 16 * 2 * 2);
    // Neither an inactive Z register nor two opcodes sharing that
    // register should add an extra read or write direction.
    for mask in [0, 16, 32, 48] {
        let cmd = [
            image,
            clip,
            one | mask,
            prim,
            combine,
            0xfe00000000180000,
            0xee0000007fff0000,
            rect,
            rect,
        ];
        assert_eq!(
            measure(&cmd),
            (230400, surface * (1 + mask.count_ones() as u64))
        );
    }
}
