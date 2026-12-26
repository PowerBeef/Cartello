//! Bounded command intake. DPC can advance END in pieces and can address
//! the 4 KiB DMEM ring through XBUS. These two memory sources have different
//! host layouts. Decode commands only after reconstructing guest words.
#[derive(Default)]
pub struct Stream {
    queue: Vec<u64>,
    next: usize,
    state: pipeline::Registers,
}

#[path = "pipeline.rs"]
mod pipeline;
pub use pipeline::Program;
pub const MAX_FACES: usize = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Face {
    pub color: u32,
    pub edges: [u64; 4],
    pub z: u32,
    pub rgba: [u32; 16],
    pub stw: [u32; 16],
    pub depth: [u32; 4],
}

#[path = "texture.rs"]
mod texture;
pub use texture::{Layout, Tile, Transfer, Upload};

#[derive(Debug, Copy, Clone, PartialEq)]
pub enum Pass<'a> {
    Program(&'a Program),
    Flat,
    Hidden,
    Display([u32; 7]),
    Depth(usize),
}

// RDP attributes are transmitted in two groups. Each group holds the
// high halves of two four-component vectors, followed by the low halves.
fn coefficients(input: &[u64]) -> [u32; 16] {
    std::array::from_fn(|i| {
        let start = (i / 8) * 4 + ((i / 4) & 1);
        let shift = 48 - 16 * (i % 4);
        let half = |n: usize| ((input[n] >> shift) & 65535) as u32;
        (half(start) << 16) | half(start + 2)
    })
}

fn triangle(input: &[u64], color: u32, z: u32) -> Result<(Face, &[u64]), &'static str> {
    let head = *input.first().ok_or("missing triangle")?;
    if head >> 59 != 25 || (head & (2 << 56) == 0 && head & 0x003f000000000000 != 0) {
        return Err("unsupported triangle or tile");
    }
    let kind = (head >> 56) as usize & 7;
    let mut rest = input.get(4..).ok_or("truncated edges")?;
    let mut face = Face {
        edges: input[..4].try_into().unwrap(),
        color,
        z,
        ..Default::default()
    };
    for (bit, plane) in [(4, &mut face.rgba), (2, &mut face.stw)] {
        if kind & bit != 0 {
            *plane = coefficients(rest.get(..8).ok_or("truncated plane")?);
            rest = &rest[8..];
        }
    }
    if kind & 1 != 0 {
        let &[a, b, ref tail @ ..] = rest else {
            return Err("truncated depth plane");
        };
        face.depth = [(a >> 32) as u32, a as u32, (b >> 32) as u32, b as u32];
        rest = tail;
    }
    Ok((face, rest))
}

pub enum Batch {
    Program(Vec<Program>),
    Sync,
    Registers,
    Upload(Vec<Transfer>),
    Fill([u64; 6]),
}

pub(crate) fn command_words(op: u64) -> usize {
    match op {
        0xe4 | 0xe5 => 2,
        0xc8..=0xcf => 4 + 8 * (op as usize & 6).count_ones() as usize + 2 * (op as usize & 1),
        _ => 1,
    }
}

impl Stream {
    pub fn empty(&self) -> bool {
        self.queue.is_empty()
    }

    pub fn feed(
        &mut self,
        start: usize,
        end: usize,
        source: &[u8],
        xbus: bool,
    ) -> Result<Option<Batch>, &'static str> {
        if start & 7 != 0 || end & 7 != 0 || end < start || end > 0x1000000 {
            return Err("bad DP range");
        }
        let count = (end - start) / 8;
        // This is a bounded FullSync transaction, not the hardware
        // command FIFO. Advance only over newly available headers, even
        // when the RSP appends a long frame one DMEM burst at a time.
        if (xbus && count >= 32768) || self.queue.len() + count > (1 << 17) {
            return Err("DP FIFO capacity exceeded");
        }
        if (xbus && source.len() < 4096) || (!xbus && end > source.len()) {
            return Err("bad DP source");
        }
        for at in (start..end).step_by(8) {
            let offset = if xbus { at & 4095 } else { at };
            let data = &source[offset..offset + 8];
            let command = if xbus {
                u64::from_be_bytes(data.try_into().unwrap())
            } else {
                let high = u32::from_le_bytes(data[..4].try_into().unwrap());
                let low = u32::from_le_bytes(data[4..].try_into().unwrap());
                (u64::from(high) << 32) | u64::from(low)
            };
            self.queue.push(command);
        }
        // The two high bits are outside the RDP opcode. Parameter words
        // belonging to multiword primitives must never be canonicalized.
        let mut i = self.next;
        while i < self.queue.len() {
            let word = self.queue[i] | (3 << 62);
            // Decode only wired command fields. Guest packet builders can
            // leave address tags and unused Sync arguments in these words.
            let word = match word >> 56 {
                0xc0 => 0xe700000000000000, // NoOp carries no state or operands.
                0xe6..=0xe9 => word & 0xff00_0000_0000_0000,
                0xfd | 0xff => word & 0xfff8_03ff_00ff_ffff,
                // SetPrimDepth has a 15-bit Z at 30:16. The low
                // sixteen bits are the full primitive delta.
                0xee => word & 0xff00_0000_7fff_ffff,
                0xfe => word & 0xff00_0000_00ff_ffff,
                0xf6 => word & 0xffff_ffff_00ff_ffff,
                _ => word,
            };
            self.queue[i] = word;
            match word >> 56 {
                0xff | 0xed | 0xef | 0xf7 | 0xf6 | 0xe7 | 0xf9 | 0xee | 0xfe | 0xfd | 0xe6
                | 0xe8 | 0xf8 | 0xf5 | 0xf4 | 0xf2 | 0xfc | 0xf0 | 0xf3 | 0xec | 0xfa | 0xfb => {
                    i += 1
                }
                op @ (0xe4 | 0xe5 | 0xc8..=0xcf) => i += command_words(op),
                0xe9 if i + 1 == self.queue.len() => {
                    let batch = match self.queue.as_slice() {
                        [_] => Batch::Sync,
                        _ if self.state.only_registers(&self.queue[..i]) => Batch::Registers,
                        [a, b, c, d, e, s] | [a, b, c, d, e, 0xe700000000000000, s]
                            if c >> 32 == 0xef300000
                                && super::Bounds::decode(&[*a, *b, *c, *d, *e, *s]).is_some() =>
                        {
                            let list = [*a, *b, *c, *d, *e, *s];
                            self.state.remember_fill(list);
                            Batch::Fill(list)
                        }
                        _ => match self.state.transfers(&self.queue[..i])? {
                            Some(loads) => Batch::Upload(loads),
                            None => Batch::Program(self.state.programs(&self.queue[..i])?),
                        },
                    };
                    self.queue.clear();
                    self.next = 0;
                    return Ok(Some(batch));
                }
                opcode => {
                    if std::env::var_os("CARTELLO_TEST_EDGES").is_some() {
                        println!("DP unsupported={opcode:02x} at={i}/{}", self.queue.len());
                    }
                    return Err("unsupported DP command");
                }
            }
        }
        self.next = i;
        Ok(None)
    }
}

#[test]
fn dmem_wrap_incremental_end_and_rejection() {
    let mut fifo = Stream::default();
    let mut mem = [0u8; 4096];
    for (i, cmd) in super::LIST.into_iter().enumerate() {
        let start = (4080 + i * 8) & 4095;
        mem[start..start + 8].copy_from_slice(&(cmd & !(3 << 62)).to_be_bytes());
    }
    assert!(fifo.feed(4080, 4088, &mem, true).unwrap().is_none());
    assert!(!fifo.empty());
    let Some(Batch::Fill(words)) = fifo.feed(4088, 4080 + 48, &mem, true).unwrap() else {
        panic!()
    };
    assert_eq!(words, super::LIST);
    assert!(fifo.empty());
    assert!(fifo.feed(0, 8, &[], false).is_err());
    assert!(fifo.feed(8, 0, &mem, true).is_err());
    assert!(fifo.feed(0, 7, &mem, true).is_err());
    assert!(fifo.feed(0, 0x40000, &mem, true).is_err());
    assert!(fifo.feed(0, 8, &[0; 8], false).unwrap().is_none());
    let mut unknown = [0; 8];
    unknown[3] = 1;
    assert!(fifo.feed(0, 8, &unknown, false).is_err());
}

#[test]
fn split_triangle_stream_preserves_order_parameters_and_state() {
    const PIPE: u64 = 0xe700000000000000;
    const SYNC: u64 = 0xe900000000000000;
    let mut list = super::LIST[..5].to_vec();
    list[0] |= 1 << 51;
    list.extend([PIPE, list[0], 0xef000000804c0200, 0xf900000012345678]);
    let face = [0xc880030001c00080, SYNC, PIPE, 0x1234, PIPE];
    list.extend(face);
    list.extend(face);
    list.push(0xf9000000abcdef01);
    list.extend(face);
    list.push(SYNC);
    let bytes = |list: &[u64]| {
        list.iter()
            .flat_map(|v| v.to_be_bytes())
            .chain(std::iter::repeat(0))
            .take(4096)
            .collect::<Vec<_>>()
    };
    let mem = bytes(&list);
    let end = list.len() * 8;
    for split in (8..end).step_by(8) {
        let mut stream = Stream::default();
        assert!(stream.feed(0, split, &mem, true).unwrap().is_none());
        let Some(Batch::Program(program)) = stream.feed(split, end, &mem, true).unwrap() else {
            panic!()
        };
        assert!(stream.empty());
        assert_eq!(program.len(), 1);
        let faces: Vec<_> = program[0].draws.iter().map(|d| d.face).collect();
        assert_eq!(faces.len(), 3);
        assert_eq!(faces[0], faces[1]);
        assert_eq!(faces[0].color, 0x12345678);
        assert_eq!(faces[2].color, 0xabcdef01);
        assert_eq!(faces[2].edges, face[..4]);
    }
    let mut missing = list.clone();
    missing.remove(8);
    assert!(
        Stream::default()
            .feed(0, end - 8, &bytes(&missing), true)
            .is_err()
    );
    list.pop();
    for _ in 3..MAX_FACES {
        list.extend(face);
    }
    list.push(SYNC);
    assert!(
        Stream::default()
            .feed(0, list.len() * 8, &bytes(&list), true)
            .unwrap()
            .is_some()
    );
    list.pop();
    list.extend(face);
    list.push(SYNC);
    let Some(Batch::Program(passes)) = Stream::default()
        .feed(0, list.len() * 8, &bytes(&list), true)
        .unwrap()
    else {
        panic!("missing second draw pass");
    };
    assert_eq!(passes.len(), 2);
    assert_eq!(passes[0].draws.len(), MAX_FACES);
    assert!(passes[1].preserve);
    assert_eq!(
        passes[1].draws[0].face,
        passes[0].draws.last().unwrap().face
    );
}

#[test]
fn tile_separates_dma_bounds_from_render_windows_and_fractional_edges() {
    let mut words = [
        0xfcfffffffffcf279,
        0xfd10000700180000,
        0xf510040007000000,
        0xe600000000000000,
        0xf40000000701c01c,
        0xe700000000000000,
        0xf510040000000000,
        0xf20000000001c01c,
        0xe406004000040020,
        0x0000000004000400,
        0xe700000000000000,
    ];
    // Exercise the command path used by real draws, including the full
    // 10.2 setup instead of validating an idealized fixed macro sequence.
    let parse = |w: &[u64]| test_program(0xef000cf000000200, w);
    let result = parse(&words).unwrap();
    assert_eq!(&result.draws[0].params[..6], &[8, 8, 16, 8, 24, 16]);
    assert_eq!(result.draws[0].uploads.len(), 1);
    assert!(parse(&words[..9]).is_err());
    assert!(parse(&words[..10]).is_ok()); // PipeSync is not part of E4.
    for (index, mask) in [(6, 1), (6, 4 << 4), (7, 4), (8, 1), (8, 1 << 46), (9, 1)] {
        let mut altered = words;
        altered[index] ^= mask;
        assert!(parse(&altered).is_ok());
    }
    // An overlapping load is legal. Its last destination must still fit.
    for pitch in [0, 1] {
        let mut altered = words;
        altered[2] = (altered[2] & !(511 << 41)) | (pitch << 41);
        let draw = &parse(&altered).unwrap().draws[0];
        assert!(
            matches!(draw.uploads[0], Transfer::Rows { pitch: line, .. } if line == pitch as usize)
        );
    }
    for (index, mask) in [(1, 1 << 51), (2, 511 << 32), (4, 1 << 24), (7, 1 << 24)] {
        let mut altered = words;
        altered[index] ^= mask;
        assert!(parse(&altered).is_err(), "command {index} xor {mask:x}");
    }
    words[4] = 0xf40000000701c400;
    assert!(parse(&words).is_err());
}

#[test]
fn reject_missing_depth_and_preserve_delta() {
    let mut list = [
        0xfe00000000180000,
        0xee00000068000001,
        0xf900000012345678,
        0xc880030001c00080,
        0,
        0,
        0,
        0xe700000000000000,
    ];
    let mode = 0xef000000804c0234;
    let program = test_program(mode, &list).unwrap();
    assert_eq!(program.depth, Some(0x60000));
    assert_eq!(program.draws[0].face.z, 0x34000);
    assert!(test_program(mode, &list[1..]).is_err());
    list[1] += 1;
    assert_eq!(test_program(mode, &list).unwrap().draws[0].params[57], 2);
    list[1] = list[2];
    assert!(test_program(mode, &list).is_err());
    assert!(test_program(0xef000000804c0008, &list[2..]).is_ok());
}

#[cfg(test)]
fn test_program(mode: u64, body: &[u64]) -> Result<Program, &'static str> {
    let mut words = super::LIST[..5].to_vec();
    words[0] |= 1 << 51;
    words.push(mode);
    words.extend_from_slice(body);
    pipeline::Registers::default().decode(&words)
}

#[test]
fn fifo_preserves_all_plane_words_and_rejects_truncation() {
    let mut commands = vec![
        0xcf80030001c00080,
        0x00c00000fffe0000,
        0x0020000000000000,
        0x0070000000010000,
    ];
    // These are data, even when the high byte looks like FullSync.
    let pair = [
        0xe900ffff00007fff,
        0x0001000200030004,
        0x0001234500006789,
        0xfffe000011112222,
    ];
    commands.extend(pair.repeat(4));
    commands.extend([0x1000000000100000, 0x0004000000040000, 0xe700000000000000]);
    for len in 0..commands.len() - 1 {
        assert!(triangle(&commands[..len], 0, 0).is_err());
    }
    let (f, tail) = triangle(&commands, 0, 0).unwrap();
    assert_eq!(tail, &[0xe700000000000000]);
    assert_eq!(f.rgba[0], 0xe9000001);
    assert_eq!(f.rgba[1], 0xffff2345);
    assert_eq!(f.rgba[4], 0x0001fffe);
    assert_eq!(f.stw, f.rgba);
    assert_eq!(f.depth, [0x10000000, 0x100000, 0x40000, 0x40000]);
    let bytes: Vec<_> = commands
        .iter()
        .flat_map(|v| [(*v >> 32) as u32, *v as u32])
        .flat_map(u32::to_le_bytes)
        .collect();
    let mut fifo = Stream::default();
    for pos in (0..bytes.len()).step_by(8) {
        assert!(fifo.feed(pos, pos + 8, &bytes, false).unwrap().is_none());
    }
    assert_eq!(fifo.queue, commands);
}

#[test]
fn combiner_requires_both_constants_and_available_inputs() {
    let mode = 0xef100c0000000200;
    let mut words = [
        0xfa000073c37135bd,
        0xfb0000002854ba35,
        0xfc11fe0af5fff378,
        0xf510040000080200,
        0xf20000000001c01c,
        0xe406004000040020,
        0x0000000004000400,
        0xe700000000000000,
    ];
    assert!(test_program(mode, &words).is_ok());
    assert!(test_program(mode, &words[1..]).is_err());
    for i in 0..words.len() - 1 {
        assert!(test_program(mode, &words[..i]).is_err())
    }
    // Absent TEXEL1, random color noise, LOD, shade on a rectangle, key center.
    for mask in [3 << 52, 6 << 52, 14 << 47, 5 << 52, 9 << 28] {
        words[2] ^= mask;
        assert!(test_program(mode, &words).is_err());
        words[2] ^= mask;
    }
}

#[test]
fn draw_registers_are_snapshotted_and_bad_lists_roll_back() {
    let mut state = pipeline::Registers::default();
    let mut list = super::LIST[..5].to_vec();
    list[0] |= 1 << 51;
    let tri = [0xc880030001c00080, 0, 0, 0];
    list.extend([0xef000000804c0200, 0xf90000000a0b0c40]);
    list.extend(tri);
    list.push(0xf900000055667788);
    list.extend(tri);
    let program = state.decode(&list).unwrap();
    assert!(!program.preserve);
    assert_eq!(program.draws.len(), 2);
    assert_eq!(program.draws[0].face.color, 0x0a0b0c40);
    assert_eq!(program.draws[1].face.color, 0x55667788);
    assert!(state.decode(&[0xf9000000ffffffff, tri[0]]).is_err());
    assert!(state.decode(&tri.repeat(MAX_FACES + 1)).is_err());
    let next = state.decode(&tri).unwrap();
    assert!(next.preserve);
    assert_eq!(next.draws[0].face.color, 0x55667788);
    assert_eq!(
        state.decode(&tri.repeat(MAX_FACES)).unwrap().draws.len(),
        MAX_FACES
    );
}

#[test]
fn a_rejected_late_load_cannot_commit_earlier_tmem_writes() {
    let load = [
        0xfd10000700180000,
        0xf510040007000000,
        0xe600000000000000,
        0xf40000000701c01c,
        0xe700000000000000,
    ];
    let mut body = vec![0xfcfffffffffcf279];
    body.extend(load);
    body.extend(load);
    body[6] = 0xfd10000700100000; // second transfer aliases the output image
    body.extend([
        0xf510040000000000,
        0xf20000000001c01c,
        0xe406004000040020,
        0x0000000004000400,
    ]);
    let mode = 0xef000c0000000200;
    let program = test_program(mode, &body).unwrap();
    let faces = [program.draws[0].face];
    let mut g = super::Graphics::default();
    let ram = vec![u32::MAX; 1 << 20];
    assert!(
        super::Pending::draw(
            &ram,
            &program.target,
            &faces,
            Pass::Program(&program),
            1,
            &mut g
        )
        .is_none()
    );
    assert!(!g.changed && g.written == [0; 8] && g.tmem.iter().all(|&v| v == 0));
    body.remove(11); // absent render descriptor
    assert!(test_program(mode, &body).is_err());
}

#[test]
fn partial_overwrite_of_either_bank_preserves_unmodified_octbytes() {
    let ram = [0xabcdef12; 128];
    let split = Layout {
        fmt: 3,
        base: 0,
        width: 8,
        height: 8,
    };
    let upload = |layout| Upload {
        accumulator: None,
        source: 0,
        layout,
    };
    for base in [15, 271] {
        let mut g = super::Graphics::default();
        g.load(&ram, upload(split)).unwrap();
        let other = Layout {
            fmt: 2,
            base: 64,
            width: 4,
            height: 1,
        };
        g.load(&ram, upload(other)).unwrap();
        let before = g.tmem;
        g.load(&[0xabc12345, 0xdef45678], upload(Layout { base, ..other }))
            .unwrap();
        let at = 2 * base as usize;
        assert_ne!(before, g.tmem);
        assert_eq!(&g.tmem[at..at + 2], &[0xabc12345, 0xdef45678]);
        assert_eq!(g.tmem[..at], before[..at]);
        assert_eq!(g.tmem[at + 2..], before[at + 2..]);
        for i in 0..512 {
            assert_eq!(g.known(i), i < 16 || i == 64 || (256..272).contains(&i));
        }
    }
}

#[test]
fn rejecting_a_late_target_keeps_the_previous_register_file() {
    let mut regs = pipeline::Registers::default();
    let mut initial = super::LIST[..5].to_vec();
    initial.extend([0xef000000804c0200, 0xf900000012345678]);
    let shape = [
        0xc880030001c00080,
        0xff18013f00200000,
        0xfe00000000200000,
        0,
    ];
    initial.extend(shape);
    assert_eq!(regs.programs(&initial).unwrap().len(), 1);
    let mut bad = vec![0xf9000000aabbccdd];
    bad.extend(shape);
    bad.extend([0xff18013f00200000, shape[0]]);
    assert!(regs.programs(&bad).is_err());
    let p = regs.programs(&shape).unwrap();
    assert_eq!(p[0].target[0], initial[0]);
    assert_eq!(p[0].draws[0].face.color, 0x12345678);
}

#[test]
fn continuation_budget_is_per_image_and_split_only_at_commands() {
    let mut state = pipeline::Registers::default();
    let mut list = super::LIST[..5].to_vec();
    list.extend([0xef000000804c0200, 0xf900000055667788]);
    let n = MAX_FACES * 100 + 1;
    list.extend([0xc880030001c00080, 0, 0, 0].repeat(n));
    let passes = state.programs(&list).unwrap();
    assert_eq!(passes.len(), 101);
    assert!(passes.windows(2).all(|w| w[0].continues(&w[1])));
    assert_eq!(passes.iter().map(|p| p.draws.len()).sum::<usize>(), n);
    let repeated = super::LIST[..5].repeat(97);
    assert!(state.programs(&repeated).is_err());
}

#[test]
fn clipped_clear_then_rebind_and_wire_fields() {
    let mut state = pipeline::Registers::default();
    let mut list = super::LIST[..5].to_vec();
    list[4] = 0xf600000000000000 | (31 << 46) | (31 << 34) | (8 << 14) | 16;
    let passes = state.programs(&list).unwrap();
    let (_, r) = super::Bounds::decode(&passes[0].target).unwrap();
    assert_eq!((r.left, r.top, r.right, r.bottom), (8, 4, 32, 32));
    let mut input = super::LIST.clone();
    input[0] |= 0x80000000;
    input[4] |= 0x01000000;
    input[5] |= 0x40003000;
    let bytes: Vec<_> = input
        .iter()
        .flat_map(|v| v.to_be_bytes())
        .chain(std::iter::repeat(0))
        .take(4096)
        .collect();
    let Some(Batch::Fill(commands)) = Stream::default().feed(0, 48, &bytes, true).unwrap() else {
        panic!()
    };
    assert_eq!(commands, super::LIST);
}

#[test]
fn binding_without_a_draw_carries_scissor_and_rejects_bad_images() {
    let mut regs = pipeline::Registers::default();
    let image = super::LIST[0];
    assert!(regs.only_registers(&[image, super::LIST[1]]));
    assert!(!regs.only_registers(&[image | 1]));
    // A detached color target and closed scissor are inert. A later
    // clear targeting that format must still fail transactionally.
    let detached = 0xff48000000000000;
    assert!(regs.only_registers(&[detached, 0xed00000000004000]));
    assert!(regs.programs(&super::LIST[1..5]).is_err());
    assert!(regs.only_registers(&[image, super::LIST[1]]));
    let mut input = super::LIST.clone();
    input[1] |= 1 << 24;
    assert_eq!(super::Bounds::decode(&input).unwrap().1.field, 0);
    let passes = regs
        .programs(&[
            0xef000000804c0200,
            0xf900000012345678,
            0xc880030001c00080,
            0,
            0,
            0,
        ])
        .unwrap();
    assert!(passes[0].preserve);
    assert_eq!(passes[0].target[0], image);
    let mut list = super::LIST[..5].to_vec();
    list[4] = 0xf600000000000000 | (127 << 46) | (63 << 34);
    list.push(0xfe00000000200000);
    let result = regs.programs(&list).unwrap();
    assert_eq!(result[0].target[4], list[4]);
    assert!(result[0].draws.is_empty());
}

#[test]
fn field_skip_without_a_surviving_scanline_is_state_only() {
    let mut regs = pipeline::Registers::default();
    let mut list = super::LIST;
    list[1] |= 0x03000000;
    list[4] = 0xf600000000000000;
    assert!(regs.only_registers(&list[..5]));
    list[1] ^= 0x01000000;
    assert!(!regs.only_registers(&list[..5]));
}
