//! Register file and ordered RDP operations. A FullSync ends a transaction,
//! not the lifetime of the texture descriptors or render registers.
use super::Layout;
use super::{Face, MAX_FACES, Tile, Transfer, texture, triangle};
const SYNC: u64 = 0xe900000000000000;
const SHADE: u64 = 0xfcffffff_fffe793c;
const TEXEL: u64 = 0xfcffffff_fffcf279;
const MODULATE: u64 = 0xfc121824_ff33ffff;
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Default)]
pub struct Registers {
    target: Option<[u64; 6]>,
    color_image: Option<u64>,
    texture_image: Option<u64>,
    scissor: u64,
    fill: Option<u64>,
    mode: u64,
    combine: u64,
    depth: Option<usize>,
    z: Option<u32>,
    blend: Option<u32>,
    fog: Option<u32>,
    prim: Option<u64>,
    env: Option<u32>,
    convert: Option<u64>,
    tiles: [[u64; 2]; 8],
    primitive: u32,
}

#[derive(Debug, PartialEq)]
pub struct Draw {
    pub face: Face,
    pub uploads: Vec<Transfer>,
    pub levels: Vec<(Layout, u32)>,
    // The Metal record starts with 48 words of primitive coefficients.
    // These remaining words hold texture controls [0,24), eight mip
    // descriptors [24,48), pixel controls and submission indices [48,64),
    // and each level’s 10.2 lower bounds and upper fractions [64,72).
    pub params: [u32; 72],
}
#[derive(Debug, PartialEq)]
pub struct Program {
    pub target: [u64; 6],
    pub preserve: bool,
    pub leading: Vec<Transfer>,
    pub draws: Vec<Draw>,
    pub trailing: Vec<Transfer>,
    pub depth: Option<usize>,
}

impl Program {
    // Nintendo Programming Manual §12.1 specifies peak rates, not latency.
    // Count only the fully covered integer interior of clipped rectangles.
    // Fractional edge samples and triangle spans are not an extra charge.
    pub fn rectangles(&self, lanes: u32) -> (u64, u64) {
        self.draws
            .iter()
            .map(|draw| {
                let p = &draw.params;
                if !matches!(p[59], 0xe4 | 0xe5 | 0xf6) {
                    return (0, 0);
                }
                let cycle = (p[49] >> 20) & 3;
                let word = draw.face.edges[0];
                let axis = |i: usize, shift: u32| {
                    let lo = ((word as u32 >> shift) & 4095).max(p[52 + i]).div_ceil(4);
                    let hi = ((word >> (32 + shift)) as u32 & 4095).min(p[54 + i]) / 4;
                    if cycle == 2 {
                        // Copy truncates its endpoints and includes the last pixel.
                        (p[2 + i].max(p[52 + i] / 4), p[4 + i].min(p[54 + i] / 4))
                    } else {
                        (lo, hi)
                    }
                };
                let (x0, x1) = axis(0, 12);
                let (y0, y1) = axis(1, 0);
                let width = u64::from(x1.saturating_sub(x0));
                let mut rows = y1.saturating_sub(y0);
                if p[22] & 2 != 0 {
                    rows = (rows + u32::from(y0 & 1 == p[22] & 1)) / 2;
                }
                let ticks = u64::from(rows)
                    * match cycle {
                        0 => width,
                        1 => 2 * width,
                        2 => width.div_ceil(4),
                        _ => unreachable!(),
                    };
                // In copy mode both blender and image reads are bypassed.
                // A row has its own first/last beat. Ignore the fractional
                // fringe, just as for the issue floor above.
                let reads = if cycle != 2 && p[48] & 0x40 != 0 {
                    u64::from(rows) * width.div_ceil(u64::from(lanes))
                } else {
                    0
                };
                (ticks, reads)
            })
            .fold((0, 0), |(n, m), (ticks, reads)| (n + ticks, m + reads))
    }

    // Texture acquisition precedes the draw that consumes it. If its
    // source intersects preceding writes, retire those writes to the
    // private transaction first. This also handles a clear followed by
    // a read of the newly cleared image. No extra FullSync or guest IRQ.
    fn ordered(mut self, out: &mut Vec<Self>) -> Result<()> {
        let (start, r) = super::super::Bounds::decode(&self.target).ok_or("invalid target")?;
        let draws = std::mem::take(&mut self.draws);
        for draw in draws {
            let mut conflict = false;
            if !self.preserve || !self.draws.is_empty() {
                for upload in &draw.uploads {
                    {
                        let (at, n) = upload.source_range().ok_or("bad texture range")?;
                        conflict |= (at < start + r.words() && start < at + n)
                            || self
                                .depth
                                .is_some_and(|z| at < z + r.pixels().div_ceil(2) && z < at + n);
                    }
                }
            }
            if conflict {
                let prefix = std::mem::take(&mut self.draws);
                out.push(Self {
                    target: self.target,
                    preserve: self.preserve,
                    depth: if prefix.is_empty() { None } else { self.depth },
                    draws: prefix,
                    leading: std::mem::take(&mut self.leading),
                    trailing: Vec::new(),
                });
                self.preserve = true;
            }
            self.draws.push(draw);
        }
        out.push(self);
        Ok(())
    }

    pub fn continues(&self, next: &Self) -> bool {
        next.preserve && self.target == next.target && self.depth == next.depth
    }
}

impl Registers {
    // Standalone primitive fixture. FullSync can also commit state-only lists.
    #[cfg(test)]
    pub fn decode(&mut self, words: &[u64]) -> Result<Program> {
        let mut next = self.clone();
        let result = next.parse(words)?;
        if result.draws.is_empty() {
            return Err("missing primitive");
        }
        *self = next;
        Ok(result)
    }

    // One DPC END may change images repeatedly before its single interrupt.
    // Walk complete commands so an edge coefficient can never split a batch.
    pub fn programs(&mut self, words: &[u64]) -> Result<Vec<Program>> {
        let mut next = self.clone();
        let mut programs = Vec::new();
        let (mut begin, mut cursor) = (0, 0);
        let mut image = next.color_image;
        let (mut drawn, mut filled) = (false, false);
        let mut draws = 0;
        let mut mode = next.mode;
        let mut clip = next.scissor;
        let mut split_clear = false;
        while let Some(&word) = words.get(cursor) {
            let op = word >> 56;
            if op == 0xed {
                clip = word;
            }
            if op == 0xef {
                mode = word;
            }
            if op == 0xf6 && mode >> 52 & 3 == 3 && Self::empty_fill(clip, word) {
                cursor += 1;
                continue;
            }
            let shape =
                matches!(op, 0xc8..=0xcf | 0xe4 | 0xe5) || (op == 0xf6 && mode >> 52 & 3 < 2);
            let clear = op == 0xff && words.get(cursor + 2) == Some(&0xef30000000000000);
            if split_clear
                || (op == 0xf6 && !shape && (drawn || filled))
                || (op == 0xff && (drawn || filled) && (Some(word) != image || clear))
                || (op == 0xfe && drawn)
                || ((op == 0xfd || shape) && draws == MAX_FACES)
            {
                // Splitting a run into MAX_FACES dispatches is a host
                // detail. Its command count is bounded by the DPC FIFO.
                programs.push(next.parse(&words[begin..cursor])?);
                begin = cursor;
                drawn = false;
                draws = 0;
                filled = false;
            }
            if op == 0xff {
                image = Some(word);
            }
            // A partial clear has a different write rectangle from later
            // primitives even when SetColorImage has not changed.
            split_clear = op == 0xf6
                && !shape
                && image.is_some_and(|img| {
                    let width = (img >> 32 & 1023) + 1;
                    clip & 0x02000000 != 0
                        || word & 0xffffff != 0
                        || clip >> 32 & 0xffffff != 0
                        || (word >> 46 & 1023) + 1 != width
                        || (clip >> 14 & 1023) + 1 < width
                        || (clip >> 2 & 1023) <= word >> 34 & 1023
                });
            filled |= op == 0xf6 && !shape;
            draws += usize::from(shape);
            drawn |= shape;
            cursor += super::command_words(op);
        }
        if programs.is_empty() || !next.only_registers(&words[begin..]) {
            let p = next.parse(&words[begin..])?;
            if p.preserve && p.draws.is_empty() {
                // A host batch boundary can leave only transfers after
                // the last primitive. Preserve their order at FullSync.
                programs
                    .last_mut()
                    .ok_or("unbound texture transfers")?
                    .trailing
                    .extend(p.trailing);
            } else {
                programs.push(p);
            }
        }
        let mut ordered = Vec::with_capacity(programs.len());
        for p in programs {
            p.ordered(&mut ordered)?;
        }
        let programs = ordered;
        // Bound distinct guest surfaces, not the number of host dispatches
        // used to render a single target. The submitter separately caps
        // aggregate guest traffic and staged image memory.
        if programs
            .windows(2)
            .filter(|w| !w[0].continues(&w[1]))
            .count()
            >= 96
        {
            return Err("too many image changes");
        }
        *self = next;
        Ok(programs)
    }

    // A zero scissor on reset (as in the reference), an explicitly
    // closed window, or a disjoint fill cannot write memory. Preserve
    // state, uploads and the primitive ordinal without binding an image.
    fn empty_fill(clip: u64, word: u64) -> bool {
        if clip == 0 {
            return true;
        }
        if clip >> 56 != 0xed || word & 0x0000_3003_0000_3003 != 0 {
            return false;
        }
        let x = |v: u64| v >> 14 & 1023;
        let y = |v: u64| v >> 2 & 1023;
        let top = y(clip >> 32).max(y(word));
        let bottom = y(clip).min(y(word >> 32) + 1);
        let skip_first = clip & 0x0200_0000 != 0 && (top ^ (clip >> 24)) & 1 != 0;
        x(clip >> 32).max(x(word)) > x(clip).min(x(word >> 32))
            || top + u64::from(skip_first) >= bottom
    }

    fn write(&mut self, word: &u64) -> bool {
        let op = word >> 56;
        match op {
            0xf6 if self.mode >> 52 & 3 == 3 && Self::empty_fill(self.scissor, *word) => {
                self.primitive = self.primitive.wrapping_add(1);
            }
            0xed if word & !0x00ffffff03ffffff == 0xed00000000000000 => self.scissor = *word,
            0xef => self.mode = *word,
            0xfd => self.texture_image = Some(*word),
            // Latching a color-image register does not access memory.
            // Accept all formats here. Bounds::decode checks any active
            // binding before a draw can reach the GPU.
            0xff if word & !0x00f8_03ff_00ff_fff8 == 0xff00_0000_0000_0000 => {
                self.color_image = Some(*word)
            }
            0xf7 if word >> 32 == 0xf7000000 => self.fill = Some(*word),
            0xfc => self.combine = *word,
            0xfa => self.prim = Some(*word),
            0xfb if word >> 32 == 0xfb000000 => self.env = Some(*word as u32),
            0xf9 if word >> 32 == 0xf9000000 => self.blend = Some(*word as u32),
            0xf8 if word >> 32 == 0xf8000000 => self.fog = Some(*word as u32),
            0xec => self.convert = Some(*word),
            0xee if word >> 32 == 0xee000000 && word & 0x80000000 == 0 => {
                self.z = Some(*word as u32)
            }
            0xfe if word & !0xfffff8 == 0xfe00000000000000 => {
                self.depth = Some((*word as usize & 0xffffff) / 4)
            }
            0xe6..=0xe8 if word & 0x00ffffffffffffff == 0 => {}
            0xf5 | 0xf2 => {
                let index = (word >> 24 & 7) as usize;
                self.tiles[index][usize::from(op == 0xf2)] = *word;
            }
            _ => return false,
        }
        true
    }

    pub fn only_registers(&mut self, words: &[u64]) -> bool {
        let mut next = self.clone();
        if !words.iter().all(|w| next.write(w)) {
            return false;
        }
        *self = next;
        true
    }

    fn load(&mut self, w: u64) -> Result<Transfer> {
        let tile = &mut self.tiles[(w >> 24 & 7) as usize];
        let load = texture::dma(
            self.texture_image.ok_or("missing texture image")?,
            tile[0],
            w,
        )?;
        // All load commands write the selected tile's bounds. SetTile
        // changes only the descriptor half and leaves those bounds live.
        tile[1] = 0xf200000000000000 | w & 0x00ffffffffffffff;
        Ok(load)
    }

    pub fn transfers(&mut self, words: &[u64]) -> Result<Option<Vec<Transfer>>> {
        let mut next = self.clone();
        let mut loads = Vec::new();
        for &word in words {
            match word >> 56 {
                0xf0 | 0xf3 | 0xf4 => loads.push(next.load(word)?),
                _ if next.write(&word) => {}
                _ => return Ok(None),
            }
        }
        *self = next;
        Ok(Some(loads))
    }

    pub fn remember_fill(&mut self, list: [u64; 6]) {
        self.color_image = Some(list[0]);
        self.target = (list[1] & 0x0200_0000 == 0).then_some(list);
        self.scissor = list[1];
        self.mode = list[2];
        self.fill = Some(list[3]);
    }

    // SetColorImage has no height. Derive the accessed span from the
    // scissor, and preserve all bytes outside the actual primitives.
    fn bind(&mut self, image: u64, clip: u64) -> Result<[u64; 6]> {
        let width = ((image >> 32) & 1023) + 1;
        let height = (clip & 4095).div_ceil(4);
        if height == 0 || height > 1023 || width > 1023 {
            return Err("invalid image extent");
        }
        let target = [
            image,
            0xed00000000000000 | width << 14 | height << 2,
            0xef30000000000000,
            0xf700000000000000,
            0xf600000000000000 | (width - 1) << 46 | (height - 1) << 34,
            SYNC,
        ];
        super::super::Bounds::decode(&target).ok_or("invalid render image")?;
        self.color_image = Some(image);
        self.target = Some(target);
        Ok(target)
    }

    fn parse(&mut self, words: &[u64]) -> Result<Program> {
        let mut cursor = 0;
        let result = self.consume(words, &mut cursor);
        if result.is_err() && std::env::var_os("CARTELLO_TEST_EDGES").is_some() {
            // Local diagnostic only. Limit output to register state and
            // the failing command header, never coefficient or image data.
            let word = words.get(cursor).copied().unwrap_or(0);
            let index = if word >> 56 < 0xd0 {
                word >> 48 & 7
            } else {
                word >> 24 & 7
            };
            let tile = self.tiles[index as usize];
            if matches!(word >> 56, 0xca | 0xcb | 0xce | 0xcf) {
                println!("DP levels={:016x?}", self.tiles);
            }
            println!(
                "DP at={cursor}/{} word={word:016x} mode={:016x} mux={:016x} clip={:016x} tile={:016x},{:016x}",
                words.len(),
                self.mode,
                self.combine,
                self.scissor,
                tile[0],
                tile[1]
            );
            if matches!(word >> 56, 0xf0 | 0xf3 | 0xf4) {
                println!("DP source={:016x}", self.texture_image.unwrap_or(0));
            }
            if word >> 56 == 0xfd {
                for &w in words.iter().skip(cursor + 1).take(6) {
                    if !matches!(w>>56,0xe6..=0xe8 | 0xf0 | 0xf2..=0xf5 | 0xfd) {
                        break;
                    }
                    println!("DP transfer={w:016x}");
                }
            }
        }
        result
    }
    fn consume(&mut self, mut words: &[u64], cursor: &mut usize) -> Result<Program> {
        let count = words.len();
        let mut preserve = true;
        let mut uploads = Vec::new();
        let mut clipped = None;
        // Render state and the color image are independent registers.
        // State writes may precede or separate the words of a fill.
        let mut image = self.color_image;

        while let Some(&word) = words.first() {
            *cursor = count - words.len();
            match word >> 56 {
                0xff => {
                    image = Some(word);
                    self.color_image = image;
                }
                0xf0 | 0xf3 | 0xf4 => {
                    if uploads.len() >= 1024 {
                        return Err("too many pending loads");
                    }
                    uploads.push(self.load(word)?);
                }
                0xf7 if word >> 32 == 0xf7000000 => self.fill = Some(word),
                0xf6 if self.write(&word) => {}
                0xf6 if (self.mode >> 52) & 3 == 3 => {
                    let target = [
                        image.ok_or("missing image")?,
                        self.scissor,
                        0xef30000000000000,
                        self.fill.ok_or("missing fill color")?,
                        word,
                        SYNC,
                    ];
                    let (_, bounds) =
                        super::super::Bounds::decode(&target).ok_or("invalid target")?;
                    if bounds.field & 2 != 0
                        || (bounds.left, bounds.top, bounds.right, bounds.bottom)
                            != (0, 0, bounds.width, bounds.height)
                    {
                        // The fill clips writes, not the dimensions of the
                        // image the next batch inherits.
                        clipped = Some(target);
                        self.bind(target[0], target[1])?;
                    }
                    if clipped.is_none() {
                        self.target = Some(target);
                    }
                    self.primitive = self.primitive.wrapping_add(1);
                    preserve = false;
                    words = &words[1..];
                    break;
                }
                _ if self.write(&word) => {}
                _ => break,
            }
            words = &words[1..];
        }
        if let Some(img) = image
            && self.target.map(|t| t[0]) != Some(img)
        {
            self.bind(img, self.scissor)?;
        }
        let target = self.target.ok_or("missing framebuffer geometry")?;
        let mut program = Program {
            target,
            preserve,
            // Loads issued before a clear must see the input image.
            leading: if preserve {
                Vec::new()
            } else {
                std::mem::take(&mut uploads)
            },
            draws: Vec::new(),
            trailing: Vec::new(),
            depth: None,
        };
        while let [word, rest @ ..] = words {
            *cursor = count - words.len();
            let op = word >> 56;
            match op {
                0xff if *word == target[0] => {}
                0xf0 | 0xf3 | 0xf4 => {
                    if uploads.len() >= 1024 {
                        return Err("too many pending loads");
                    }
                    uploads.push(self.load(*word)?);
                }
                0xf6 if self.write(word) => {}
                0xc8..=0xcf | 0xe4 | 0xe5 | 0xf6 => {
                    if program.draws.len() >= MAX_FACES {
                        return Err("batch capacity");
                    }
                    let (face, next) = if op == 0xf6 {
                        // In one- and two-cycle modes FillRectangle uses the
                        // regular combiner with no shade or texture coefficients.
                        if self.mode >> 52 & 3 >= 2 {
                            return Err("unsupported rectangle controls");
                        }
                        (
                            Face {
                                edges: [*word, 0, 0, 0],
                                z: self.z.unwrap_or(0) >> 16 << 3,
                                ..Default::default()
                            },
                            rest,
                        )
                    } else if matches!(op, 0xe4 | 0xe5) {
                        let st = *rest.first().ok_or("missing rectangle parameters")?;
                        (
                            Face {
                                edges: [*word, st, 0, 0],
                                z: self.z.unwrap_or(0) >> 16 << 3,
                                ..Default::default()
                            },
                            &rest[1..],
                        )
                    } else {
                        triangle(
                            words,
                            self.blend.unwrap_or(0),
                            self.z.unwrap_or(0) >> 16 << 3,
                        )?
                    };
                    if preserve && (self.scissor & 4095) > (program.target[1] & 4095) {
                        program.target = self.bind(target[0], self.scissor)?;
                    }
                    let draw = self.draw(face, std::mem::take(&mut uploads))?;
                    if draw.params[48] & 0x30 != 0 {
                        let offset = self.depth.ok_or("missing depth target")?;
                        if program
                            .depth
                            .replace(offset)
                            .is_some_and(|old| old != offset)
                        {
                            return Err("multiple depth targets");
                        }
                    }
                    self.primitive = self.primitive.wrapping_add(1);
                    program.draws.push(draw);
                    words = next;
                    continue;
                }
                _ if self.write(word) => {}
                _ => return Err("unsupported state change"),
            }
            words = rest;
        }
        if let Some(clip) = clipped {
            if !program.draws.is_empty() {
                return Err("draw after partial clear");
            }
            program.target = clip;
        }
        if program.draws.is_empty() && preserve && uploads.is_empty() {
            return Err("no consumer for draw state");
        }
        // FullSync commits loads even when the next primitive is in
        // another command list. The last write wins on overlapping rows.
        program.trailing = uploads;
        Ok(program)
    }

    fn draw(&self, face: Face, uploads: Vec<Transfer>) -> Result<Draw> {
        let head = face.edges[0];
        let op = (head >> 56) as u32;
        let rect = matches!(op, 0xe4 | 0xe5 | 0xf6);
        // Preserve 10.2 scissor coordinates for subpixel coverage.
        // Only the backing allocation uses an integer row count.
        let xy = |v: u32| [(v >> 12) & 4095, v & 4095];
        let [left, top] = xy((self.scissor >> 32) as u32);
        let [right, bottom] = xy(self.scissor as u32);
        // Keep the primitive and its ordered uploads. With an explicit
        // empty scissor, no fragment can select a mip level, read depth
        // or run the blender. Do not validate stale, unreachable tiles.
        if self.scissor >> 56 == 0xed && (left >= right || top >= bottom) {
            let mut params = [0; 72];
            params[52..56].copy_from_slice(&[left, top, right, bottom]);
            // Zero is the inactive shader path. The raw opcode remains
            // in face. The host validator must see no texture reference.
            params[63] = self.primitive;
            return Ok(Draw {
                face,
                uploads,
                levels: Vec::new(),
                params,
            });
        }
        let shaded = op < 0xd0 && op & 4 != 0;
        // A full coefficient packet does not imply that its texels
        // participate in the color equation. In particular, SHADE can
        // precede any valid texture setup.
        let mode = self.mode as u32;
        let options = (self.mode >> 32) as u32;
        let cycles = options >> 20 & 3;
        let dynamic = options & 0x10000 != 0;
        let cc = self.combine;
        let copy = cycles == 2;
        // A texture rectangle has no shade coefficients. SHADE reads
        // zero, even when a descriptor is still bound to a stale image.
        // Copy bypasses the combiner entirely.
        let with_st = rect || (op < 0xd0 && op & 2 != 0);
        // Decode both live equations before requiring a tile. Zero
        // shade is an available source for a rectangle. A TEXEL or LOD
        // reference still requires the real sampling path.
        let bypass = with_st
            && cycles < 2
            && self
                .check_mux(shaded || rect, false, cycles == 0, false)
                .is_ok();
        let flat_rect = rect && bypass;
        let textured = with_st && !bypass;
        if copy {
            if op != 0xe4
                || self.scissor & 0x0000_3003_0000_3003 != 0
                || self.target.is_none_or(|t| t[0] >> 51 & 3 != 2)
                || mode & 0x30 != 0
                || dynamic
                || face.edges[1] as u32 >> 16 != 0x1000
            {
                return Err("unsupported copy mode");
            }
        } else if options & !0x009ffcff != 0xef000000
            || cycles > 1
            || mode & 0x8000 != 0
            || (mode & 0x30 != 0
                && (if mode & 4 != 0 {
                    self.z.is_none()
                } else {
                    rect || op & 1 == 0
                }))
            || (mode & 3 == 1 && self.blend.is_none())
        {
            return Err("unsupported pixel controls");
        }
        for shift in [0, 2]
            .into_iter()
            .take(if copy { 0 } else { 1 + cycles as usize })
        {
            let a = (mode >> (30 - shift)) & 3;
            let b = (mode >> (26 - shift)) & 3;
            let c = (mode >> (22 - shift)) & 3;
            if ((a == 2 || c == 2) && self.blend.is_none())
                || ((a == 3 || c == 3 || b == 1) && self.fog.is_none())
            {
                return Err("missing blender constant");
            }
        }
        let mut draw = Draw {
            face,
            uploads,
            levels: Vec::new(),
            params: [0; 72],
        };
        let mut tile = Tile::default();
        if textured {
            if options & 0xc000 == 0x4000
                || (options & 0xc00 != 0xc00 && options & 0xc00 != 0)
                || (rect && op != 0xf6 && options & 0x80000 != 0)
                || (options & 0x60000 == 0x60000)
            {
                return Err("unsupported texture mode");
            }
            tile.flags = ((options >> 13) & 1)
                | ((options >> 14) & 2)
                | ((options >> 17) & 4)
                | ((options >> 11) & 8)
                | (cycles << 4);
            tile.combine = [(cc >> 32) as u32, cc as u32];
            tile.primitive = self.prim.unwrap_or(0) as u32;
            tile.environment = self.env.unwrap_or(0);
            tile.lod = (self.prim.unwrap_or(0) >> 32) as u32 & 255;
            let index = if rect {
                (head >> 24 & 7) as u32
            } else {
                (head >> 48 & 7) as u32
            };
            let max_level = if rect { 0 } else { (head >> 51 & 7) as u32 };
            let levels = if copy {
                1
            } else if cycles == 1 {
                let second = self.check_mux(shaded, !rect, false, true)?;
                if dynamic {
                    if rect && options & 0x60000 != 0 {
                        return Err("unsupported rectangle sharpening or detail");
                    }
                    (1 + max_level + u32::from(options & 0x40000 != 0)).min(8)
                } else {
                    1 + u32::from(second)
                }
            } else {
                if dynamic && rect && options & 0x60000 != 0 {
                    return Err("unsupported rectangle sharpening or detail");
                }
                if cc != TEXEL && !(cc == MODULATE && shaded) {
                    let prefetch = self.check_mux(shaded, !rect, true, true)?;
                    if prefetch && dynamic {
                        return Err("lookahead with LOD");
                    }
                    draw.params[62] = 1 + u32::from(prefetch);
                }
                if dynamic {
                    (1 + max_level + u32::from(options & 0x40000 != 0)).min(8)
                } else {
                    1
                }
            };
            for slot in 0..levels {
                let number = (index + slot) & 7;
                let desc = self.tiles[number as usize];
                // SetTileSize supplies 10.2 bounds. Fetches use a 10.5
                // coordinate relative to the tile, including the low bits.
                let lo = (desc[1] >> 32) as u32 & 0xffffff;
                let hi = desc[1] as u32 & 0xffffff;
                // Clamp windows and physical pitch are independent. A
                // masked, unclamped axis repeats even when its high bound is
                // zero. Keep the actual 10.2 window for clamped axes.
                let extent = |axis: u32, shift: u32| -> u32 {
                    let mask = (axis >> 4) & 15;
                    if mask != 0 && axis & 512 == 0 {
                        1 << mask
                    } else {
                        1 + (((hi >> shift).wrapping_sub(lo >> shift)) & 1023)
                    }
                };
                // Only ten coordinate bits reach the mask logic. The
                // render window may cross the physical end of TMEM.
                // Address reduction happens per fetch in the shader.
                let mut control = desc[0] as u32 & 0xffffff;
                for shift in [4, 14] {
                    let bits = (control >> shift) & 15;
                    control = (control & !(15 << shift)) | (bits.min(10) << shift);
                }
                let width = extent(control, 14);
                let height = extent(control >> 10, 2);
                let raw = (desc[0] >> 51 & 31) as u32;
                // With TLUT active, index size determines the RDRAM
                // view. The wide cases use an index in the high byte
                // of each lower-bank halfword.
                let fmt = if tile.flags & 2 != 0 && raw <= 19 && (raw >> 2) != 1 {
                    8 + (raw & 3).min(2)
                } else {
                    // Without a lookup table the small RGBA encodings
                    // replicate intensity. Non-RGBA wide fetches share
                    // the halfword lanes, repeating their two bytes.
                    match raw {
                        0 | 1 => 16 + raw,
                        11 | 15 | 18 | 19 => 10,
                        _ => raw,
                    }
                };
                let per_word = match fmt {
                    2 | 3 | 10 | 14 => 4,
                    6 | 9 | 13 | 17 => 8,
                    8 | 12 | 16 => 16,
                    _ => return Err("invalid render format"),
                };
                let pitch = (desc[0] >> 41 & 511) as u32 * per_word;
                // Line is a 9-bit TMEM increment, not the image width.
                // A zero increment reuses a row (with odd-row lane swaps).
                if desc[0] >> 56 != 0xf5 || desc[1] >> 56 != 0xf2 {
                    return Err("invalid texture span");
                }
                draw.params[64 + slot as usize] = lo | ((hi >> 12 & 3) << 24) | ((hi & 3) << 26);
                let layout = Layout {
                    fmt,
                    width: pitch,
                    height,
                    base: (desc[0] >> 32 & 511) as u32,
                };
                if (tile.flags & 2 != 0 && !layout.indexed())
                    || (copy && !(fmt == 2 || (layout.indexed() && tile.flags & 2 != 0)))
                {
                    return Err("invalid render tile");
                }
                let address = control;
                if slot == 0 {
                    tile.image = layout;
                    tile.address[0] = address;
                }
                if slot == 1 {
                    tile.second = Some(layout);
                    tile.address[1] = address;
                }
                draw.levels.push((layout, address));
                let i = 24 + slot as usize * 3;
                draw.params[i..i + 3].copy_from_slice(&[
                    layout.fmt | (layout.base << 8) | (layout.width << 17),
                    address,
                    width | (height << 16),
                ]);
            }
            if tile.image.fmt == 6 {
                if options != 0xef000000 || cycles != 0 {
                    return Err("unsupported YUV filtering");
                }
                let convert = self.convert.ok_or("missing conversion")?;
                for (i, k) in tile.convert.iter_mut().enumerate() {
                    let value = (convert >> (45 - 9 * i)) as i32 & 511;
                    *k = (((value ^ 256) - 256) * 2 + 1) as u32;
                }
            } else if (!copy && options & 0xc00 != 0xc00)
                || draw.levels.iter().any(|(l, _)| l.fmt == 6)
            {
                return Err("missing filter controls");
            }
            if rect {
                tile = texture::rectangle(tile, head, face.edges[1], copy);
            }
            draw.params[58] = max_level;
            draw.params[60] = (self.prim.unwrap_or(0) >> 40) as u32 & 31;
        } else if bypass {
            if flat_rect {
                tile = texture::rectangle(tile, head, 0, false);
            }
            if cc != SHADE {
                tile.combine = [(cc >> 32) as u32, cc as u32];
                tile.primitive = self.prim.unwrap_or(0) as u32;
                tile.environment = self.env.unwrap_or(0);
                tile.lod = (self.prim.unwrap_or(0) >> 32) as u32 & 255;
                tile.flags = cycles << 4;
                draw.params[62] = u32::from(cycles == 0);
            }
        } else if shaded && cc != SHADE {
            if self.check_mux(true, false, cycles == 0, false)? {
                return Err("textured shade combiner");
            }
            tile.combine = [(cc >> 32) as u32, cc as u32];
            tile.primitive = self.prim.unwrap_or(0) as u32;
            tile.environment = self.env.unwrap_or(0);
            tile.flags = cycles << 4;
            draw.params[62] = u32::from(cycles == 0);
        } else if !shaded && (mode >> 30 != 2 || self.blend.is_none()) {
            return Err("missing color source");
        }
        draw.params[..24].copy_from_slice(&tile.params());
        draw.params[22] = (self.scissor >> 24) as u32 & 3;
        draw.params[48..56].copy_from_slice(&[
            mode,
            options,
            self.fog.unwrap_or(0),
            self.blend.unwrap_or(0),
            left,
            top,
            right,
            bottom,
        ]);
        draw.params[57] = self.z.unwrap_or(0) & 65535;
        // Select the executing shader path separately from the raw
        // coefficient header, which remains intact in the face.
        draw.params[59] = if flat_rect {
            0xf6
        } else if op == 0xf6 {
            // When a pixel equation actually reads a texel, the absent
            // coefficient packet gives a constant-coordinate rectangle.
            // The wire command and primitive ordinal remain unchanged.
            0xe4
        } else if op < 0xd0 && !textured {
            op & !2
        } else {
            op
        };
        draw.params[63] = self.primitive;
        Ok(draw)
    }

    // TEXEL1 means look-ahead in single-cycle mode. In double-cycle mode
    // the texel inputs exchange places before the last equation.
    fn check_mux(&self, shaded: bool, has_lod: bool, single: bool, texture: bool) -> Result<bool> {
        if self.combine >> 56 != 0xfc {
            return Err("missing two-cycle inputs");
        }
        let h = (self.combine >> 32) as u32;
        let l = self.combine as u32;
        let mut second = false;
        for (cycle, [a, b, c, d, e, f, g, j]) in [
            [
                h >> 20 & 15,
                l >> 28,
                h >> 15 & 31,
                l >> 15 & 7,
                h >> 12 & 7,
                l >> 12 & 7,
                h >> 9 & 7,
                l >> 9 & 7,
            ],
            [
                h >> 5 & 15,
                l >> 24 & 15,
                h & 31,
                l >> 6 & 7,
                l >> 21 & 7,
                l >> 3 & 7,
                l >> 18 & 7,
                l & 7,
            ],
        ]
        .into_iter()
        .enumerate()
        {
            if single && cycle == 0 {
                continue;
            }
            // Alpha multiplier zero means LOD fraction, not COMBINED.
            let uses = |source| {
                [a, b, c, d, e, f, j].contains(&source)
                    || (g != 0 && g == source)
                    || c == source + 7
            };
            second |= if single || cycle == 0 {
                uses(2)
            } else {
                uses(1)
            };
            if (!texture && (uses(1) || uses(2)))
                || a == 7
                || matches!(b, 6 | 7)
                || matches!(c, 6 | 15)
                || ((g == 0 || c == 13) && !has_lod)
                // First-cycle COMBINED has no producer. The reference
                // initializes the single-cycle input to zero. Keep the
                // two-stage precondition strict for its first equation.
                || (!single && cycle == 0 && uses(0))
                || ((uses(3) || c == 14 || g == 6) && self.prim.is_none())
                || (uses(5) && self.env.is_none())
                || (uses(4) && !shaded)
            {
                return Err("unsupported combiner input");
            }
        }

        Ok(second)
    }
}
