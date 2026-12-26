//! Checked texture transfers. All TMEM locations are in 64-bit words.
//! Render formats use the RDP format:3 and size:2 bits without translation.
#[derive(Debug, Copy, Clone, PartialEq, Default)]
pub struct Layout {
    pub fmt: u32,
    pub base: u32,
    pub width: u32,
    pub height: u32,
}

impl Layout {
    pub fn indexed(self) -> bool {
        matches!(self.fmt, 8..=10)
    }
    pub fn split(self) -> bool {
        matches!(self.fmt, 3 | 6)
    }
    fn row(self) -> Option<u32> {
        let per_word = match self.fmt {
            8 | 12 | 16 => 16,
            6 | 9 | 13 | 17 => 8,
            2 | 3 | 10 | 14 => 4,
            _ => return None,
        };
        if self.width == 0 || self.height == 0 || self.width % per_word != 0 {
            return None;
        }
        Some(self.width / per_word)
    }
    // Count resident words using the destination pitch. The source can
    // transfer more than 4 KiB when several rows reuse the same words.
    pub fn pitched(self, pitch: usize) -> Option<usize> {
        let row = self.row()? as usize;
        let limit = if self.indexed() || self.split() {
            256
        } else {
            512
        };
        if self.height > 1024 || (pitch > 511 && self.height > 1) {
            return None;
        }
        let tail = pitch.checked_mul(self.height as usize - 1)?;
        (tail + self.base as usize + row <= limit).then_some(row)
    }
    pub fn row_words(self, pitch: usize) -> Option<usize> {
        Some(self.pitched(pitch)? * if self.split() { 4 } else { 2 })
    }
    pub fn line(self) -> Option<u32> {
        Some(self.pitched(self.row()? as usize)? as u32)
    }
    pub fn words(self) -> Option<usize> {
        Some((self.line()? * self.height * if self.split() { 4 } else { 2 }) as usize)
    }
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Upload {
    pub accumulator: Option<u16>,
    pub source: usize,
    pub layout: Layout,
}

#[derive(Debug, Copy, Clone, PartialEq, Default)]
pub struct Tile {
    pub image: Layout,
    pub second: Option<Layout>,
    pub address: [u32; 2],
    pub flags: u32,
    pub origin: u32,
    pub step: u32,
    pub x: u32,
    pub y: u32,
    pub right: u32,
    pub bottom: u32,
    pub combine: [u32; 2],
    pub primitive: u32,
    pub environment: u32,
    pub lod: u32,
    pub convert: [u32; 4],
}

impl Tile {
    pub fn params(self) -> [u32; 24] {
        let pack = |l: Layout| l.fmt | (l.base << 8);
        let mut v = [0; 24];
        v[..18].copy_from_slice(&[
            self.image.width,
            self.image.height,
            self.x,
            self.y,
            self.right,
            self.bottom,
            self.flags,
            self.origin,
            self.step,
            pack(self.image),
            self.address[0],
            self.second.map_or(0, pack),
            self.address[1],
            self.combine[0],
            self.combine[1],
            self.primitive,
            self.environment,
            self.lod,
        ]);
        v[18..22].copy_from_slice(&self.convert);
        v
    }
}

// An indexed image and a palette are separate transactions. In
// particular a TLUT may be changed after the last image transfer.
#[derive(Debug, Copy, Clone, PartialEq)]
pub enum Transfer {
    Image(Upload),
    Palette {
        // Offset into RDRAM in halfwords. SL may select the low half of a word.
        first: usize,
        base: usize,
        count: usize,
        spacing: usize,
    },
    // Source stride and offset are in bytes. Each destination row
    // begins on an octbyte boundary, even for a partial source row.
    Rows {
        accumulator: Option<u16>,
        source: usize,
        stride: usize,
        pitch: usize,
        offset: usize,
        layout: Layout,
    },
}

impl Transfer {
    // Conservative RDRAM interval in words. Transfer sources never
    // include a second implicit texture or table.
    pub fn source_range(self) -> Option<(usize, usize)> {
        Some(match self {
            Self::Image(load) => (load.source, load.layout.words()?),
            Self::Palette { first, count, .. } => (first / 2, ((first & 1) + count).div_ceil(2)),
            Self::Rows {
                accumulator: _,
                source,
                stride,
                pitch,
                offset,
                layout,
            } => {
                let bytes = layout.row_words(pitch)? * 4;
                let tail = stride.checked_mul(layout.height as usize - 1)?;
                (
                    source,
                    offset.checked_add(tail)?.checked_add(bytes)?.div_ceil(4),
                )
            }
        })
    }
}

// Decode transfers from three independent hardware registers. The
// texture image and loader remain programmed until replaced, including
// across a PipeSync, a FullSync, or a host dispatch boundary.
pub(super) fn dma(image: u64, desc: u64, load: u64) -> Result<Transfer, &'static str> {
    let selector = load & 0x07000000;
    if image >> 56 != 0xfd || desc >> 56 != 0xf5 || desc & 0x07000000 != selector {
        return Err("missing texture image or tile");
    }
    let source = (image as usize & 0xffffff) / 4;
    let base = (desc >> 32 & 511) as u32;
    let fmt = (image >> 51 & 31) as u32;
    let loader = (desc >> 51 & 31) as u32;
    let stride = 1 + ((image >> 32) & 1023) as usize;
    let (left, top) = ((load >> 46 & 1023) as usize, (load >> 34 & 1023) as usize);
    let pitch = ((desc >> 41) & 511) as usize;
    let dimension = |last: usize, first: usize| {
        last.checked_sub(first)
            .map(|n| n + 1)
            .ok_or("inverted load")
    };
    match load >> 56 {
        0xf0 => {
            // SGI RDP command summary, table 10. SetTextureImage
            // selects 16-bit elements. The source and TMEM base are
            // independent, and each entry is replicated across banks.
            if fmt & 3 != 2
                || base < 256
                || image & 1 != 0
                || (load & 0x0000300300003003) != 0
                || top != (load >> 2 & 1023) as usize
            {
                return Err("invalid palette source");
            }
            let first = (image as usize & 0xffffff) / 2 + top * stride + left;
            let spacing = match loader & 3 {
                0 => 1,
                2 => 4,
                _ => return Err("unsupported palette stride"),
            };
            let count = dimension((load >> 14 & 1023) as usize, left)?;
            if base as usize + (count - 1) * spacing >= 512 {
                return Err("palette exceeds TMEM");
            }
            Ok(Transfer::Palette {
                first,
                base: base as usize,
                count,
                spacing,
            })
        }
        0xf3 => {
            if loader & 3 != fmt & 3 || pitch != 0 {
                return Err("unsupported block addressing");
            }
            // LoadBlock walks a single linear span. Its raw S/T fields
            // are integer texels (unlike LoadTile). DXT advances once
            // per octbyte. Do not add a second image stride on a carry.
            let sl = (load >> 44 & 4095) as usize;
            let tl = (load >> 32 & 4095) as usize;
            let count = dimension((load >> 12 & 4095) as usize, sl)? as u32;
            if count > 2048 {
                return Err("oversized block");
            }
            let per_word = match fmt & 3 {
                1 => 8,
                2 => 4,
                3 if fmt == 3 && loader == 3 && count % 4 == 0 => 4,
                _ => return Err("unsupported block format"),
            };
            let layout = Layout {
                fmt: if fmt == 3 {
                    3
                } else if per_word == 8 {
                    17
                } else {
                    2
                },
                base,
                width: count.next_multiple_of(per_word),
                height: 1,
            };
            layout.line().ok_or("oversized block")?;
            let address = (image as usize & 0xffffff) + ((tl * stride + sl) << ((fmt & 3) - 1));
            let source = address / 4;
            let offset = address & 3;
            let accumulator = Some((load & 4095) as u16);
            if offset == 0 {
                Ok(Transfer::Image(Upload {
                    accumulator,
                    source,
                    layout,
                }))
            } else {
                Ok(Transfer::Rows {
                    accumulator,
                    source,
                    stride: 0,
                    pitch: 0,
                    offset,
                    layout,
                })
            }
        }
        0xf4 => {
            let width = dimension((load >> 14 & 1023) as usize, left)?;
            let height = dimension((load >> 2 & 1023) as usize, top)?;
            if loader & 3 != fmt & 3 || fmt & 3 == 0 {
                return Err("unsupported load format");
            }
            let bytes = 1usize << ((fmt & 3) - 1);
            let packed = match loader {
                2 | 3 | 6 | 9 | 13 | 14 | 17 => loader,
                10 | 18 => 2,
                _ => return Err("unknown loader format"),
            };
            let per_word = match packed {
                3 => 4,
                6 => 8,
                _ => 8 / bytes,
            };
            let row = width.div_ceil(per_word);
            // The line field can be zero. Later rows still write all
            // lanes and overwrite the preceding words in order.
            let layout = Layout {
                fmt: packed,
                base,
                width: (row * per_word) as u32,
                height: height as u32,
            };
            layout.pitched(pitch).ok_or("invalid tile pitch")?;
            // A strided sub-rectangle consumes a whole final TMEM word
            // per row. The next source row still follows the image pitch.
            let offset = (image & 3) as usize + (top * stride + left) * bytes;
            if offset == 0 && stride == layout.width as usize && pitch == row {
                Ok(Transfer::Image(Upload {
                    accumulator: None,
                    source,
                    layout,
                }))
            } else {
                Ok(Transfer::Rows {
                    accumulator: None,
                    source,
                    stride: stride * bytes,
                    pitch,
                    offset,
                    layout,
                })
            }
        }
        _ => Err("unknown texture load"),
    }
}

// X/Y are unsigned 10.2. Keep the untouched edges in the face for
// sample coverage and interpolation. This integer box is just a cull.
pub(super) fn rectangle(mut tile: Tile, rect: u64, st: u64, copy: bool) -> Tile {
    let edge = |v: u32| if copy { (v >> 2) + 1 } else { v.div_ceil(4) };
    tile.x = (rect as u32 >> 14) & 1023;
    tile.y = (rect as u32 >> 2) & 1023;
    tile.right = edge((rect >> 44) as u32 & 4095);
    tile.bottom = edge((rect >> 32) as u32 & 4095);
    tile.origin = (st >> 32) as u32;
    tile.step = st as u32;
    tile
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_banks_and_nibbles_stop_at_their_boundaries() {
        for (fmt, width, limit, words) in [
            (3, 4, 256, 4),
            (6, 8, 256, 4),
            (8, 16, 256, 2),
            (9, 8, 256, 2),
            (12, 16, 512, 2),
            (13, 8, 512, 2),
            (14, 4, 512, 2),
            (16, 16, 512, 2),
            (17, 8, 512, 2),
        ] {
            let last = Layout {
                fmt,
                width,
                height: 1,
                base: limit - 1,
            };
            assert_eq!(last.words(), Some(words));
            assert_eq!(Layout { height: 2, ..last }.words(), None);
            assert_eq!(
                Layout {
                    width: width - 1,
                    ..last
                }
                .words(),
                None
            );
            assert_eq!(
                Layout {
                    base: u32::MAX,
                    ..last
                }
                .words(),
                None
            );
        }
    }

    #[test]
    fn block_loader_must_match_its_descriptor_in_every_slot() {
        for slot in 0..8u64 {
            let (image, tile, block) = (
                0xfd10000000180000,
                0xf510000000000000 | (slot << 24),
                0xf3000000003ff000 | (slot << 24),
            );
            let result = dma(image, tile, block).unwrap();
            assert_eq!(result.source_range(), Some((0x180000 / 4, 512)));
            assert!(dma(image, tile, block ^ (1 << 24)).is_err());
            assert!(dma(image, tile ^ (1 << 51), block).is_err());
            let table = 0xf500010000000000 | (slot << 24);
            let lut = 0xf00000000003c000 | (slot << 24);
            assert_eq!(
                dma(image, table, lut),
                Ok(Transfer::Palette {
                    first: 0x180000 / 2,
                    base: 256,
                    count: 16,
                    spacing: 1
                })
            );
            assert!(dma(image, table, lut ^ (1 << 24)).is_err());
        }
    }

    #[test]
    fn dxt_is_independent_of_render_dimensions() {
        for step in [0, 1, 1024, 1025, 2048, 4095] {
            let Transfer::Image(v) = dma(
                0xfd10000000180000,
                0xf510000007000000,
                0xf30000000703f000 | step,
            )
            .unwrap() else {
                panic!()
            };
            assert_eq!(v.layout.words(), Some(32));
            assert_eq!(v.accumulator, Some(step as u16));
        }
        // Round only to the final octbyte, even with a short row.
        assert_eq!(
            dma(0xfd10000000180000, 0xf510000007000000, 0xf30000000703e400)
                .unwrap()
                .source_range(),
            Some((0x180000 / 4, 32))
        );
        assert!(dma(0xfd10000000180000, 0xf510000007000000, 0xf300000007800400).is_err());
    }

    #[test]
    fn palette_range_includes_an_unaligned_first_halfword() {
        let args = |lo: u64, hi: u64| {
            dma(
                0xfd50000000190000,
                0xf50001f006000000,
                0xf000000006000000 | lo << 46 | hi << 14,
            )
        };
        assert_eq!(
            args(5, 20).unwrap().source_range(),
            Some((0x190000 / 4 + 2, 9))
        );
        assert_eq!(
            args(300, 315).unwrap().source_range(),
            Some((0x190000 / 4 + 150, 8))
        );
        assert!(args(5, 21).is_err());
        assert!(args(20, 5).is_err());
    }

    #[test]
    fn block_offsets_use_raw_fields_and_retain_the_final_source_byte() {
        let read = |s: u64, t: u64, sh: u64| {
            dma(
                0xfd10000f00000400,
                0xf510000007000000,
                0xf300000007000400 | (s << 44) | (t << 32) | (sh << 12),
            )
        };
        for (s, t, first, n) in [
            (0, 1, 264, 4),
            (8, 4, 292, 4),
            (3, 1, 265, 5),
            (12, 5, 302, 4),
        ] {
            assert_eq!(read(s, t, s + 7).unwrap().source_range(), Some((first, n)));
        }
        assert!(read(3, 0, 2).is_err());
        assert!(read(4, 0, 2052).is_err());
    }
}
