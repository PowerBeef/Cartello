//! Frozen v1 Apple arm64 renderer envelope. Never reinterpret bytes as a C++
//! object. Keep unknown fields and padding intact on a checked edit.
const FIFO: usize = 0x40000;
const DEVICE: usize = FIFO + 80;
const TMEM: usize = 4096;
const SNAPSHOT: usize = 480;
const RENDERER: usize = 76;

fn u32le(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap())
}

pub struct Renderer<'a> {
    original: &'a [u8],
    pub commands: &'a [u8],
    pub busy_until: u64,
    pub tmem: &'a [u8],
    pub hidden: &'a [u8],
    pub tiles: &'a [u8],
    pub framebuffer: u32,
    pub width: u32,
    pub format: u32,
    pub fill: u32,
}

impl<'a> Renderer<'a> {
    pub fn decode(data: &'a [u8], mib: usize) -> Option<Self> {
        if !matches!(mib, 4 | 8) || data.len() != DEVICE + TMEM + (mib << 19) + SNAPSHOT {
            return None;
        }
        let cursor = u32le(data, FIFO) as usize;
        let end = u32le(data, FIFO + 4) as usize;
        if cursor > end || end >= FIFO / 8 {
            return None;
        }
        let header = &data[FIFO..DEVICE];
        let pos = data.len() - SNAPSHOT;
        let state = &data[pos..];
        let render = &state[RENDERER..];
        let format = u32le(render, 392);
        let width = u32le(render, 384);
        if u32le(header, 32) > 1
            || u32le(header, 36) > 1
            || u32le(header, 40) > 3
            || u32le(header, 56) > 0xffffff
            || u32le(header, 60) > 0xffffff
            || u32le(header, 64) > 3
            || u32le(header, 68) > 1024
            || u32le(header, 72) > 3
            || header[76] > 1
            || header[77] > 1
            || state[72] > 7
            || state[73] > 3
            || [374, 396, 397].iter().any(|&i| render[i] > 1)
            || width > 1024
            || format > 4
            || u32le(render, 376) > 0xffffff
            || u32le(render, 380) > 0xffffff
        {
            return None;
        }
        Some(Self {
            original: data,
            commands: &data[cursor * 8..end * 8],
            busy_until: u64::from_le_bytes(header[48..56].try_into().unwrap()),
            tmem: &data[DEVICE..DEVICE + TMEM],
            hidden: &data[DEVICE + TMEM..pos],
            tiles: &render[..256],
            framebuffer: u32le(render, 376),
            width,
            format,
            fill: u32le(render, 336),
        })
    }

    // A checked edit can replace only explicitly represented fields. The
    // command FIFO, flags, descriptors and all opaque bytes remain untouched.
    pub fn encode(&self, busy: u64, tmem: &[u8], hidden: &[u8]) -> Option<Vec<u8>> {
        if tmem.len() != TMEM || hidden.len() != self.hidden.len() {
            return None;
        }
        let mut data = self.original.to_vec();
        data[FIFO + 48..FIFO + 56].copy_from_slice(&busy.to_le_bytes());
        data[DEVICE..DEVICE + TMEM].copy_from_slice(tmem);
        data[DEVICE + TMEM..DEVICE + TMEM + hidden.len()].copy_from_slice(hidden);
        Some(data)
    }
}

#[cfg(test)]
pub fn fixture(mb: usize, member: &str) -> Vec<u8> {
    std::fs::read(format!("{mb}-{member}")).unwrap()
}

#[test]
fn preserves_partial_fifo_padding_hidden_and_tiles() {
    for mb in [4, 8] {
        let mut raw = fixture(mb, "rdp_state");
        raw[FIFO..FIFO + 4].copy_from_slice(&1u32.to_le_bytes());
        raw[FIFO + 4..FIFO + 8].copy_from_slice(&2u32.to_le_bytes());
        raw[8..16].copy_from_slice(&0x0123456789abcdefu64.to_le_bytes());
        raw[FIFO + 44] = 0xaf;
        let r = Renderer::decode(&raw, mb).unwrap();
        assert_eq!(r.commands, 0x0123456789abcdefu64.to_le_bytes());
        assert_eq!(r.tiles.len(), 8 * 32);
        assert_eq!(r.fill, 0xf80107c1);
        assert_eq!((r.framebuffer, r.width, r.format), (0x100000, 320, 2));
        assert_eq!(r.encode(r.busy_until, r.tmem, r.hidden).unwrap(), raw);
        let mut tmem = r.tmem.to_vec();
        let mut hidden = r.hidden.to_vec();
        tmem[4095] ^= 0xff;
        hidden[0] ^= 3;
        let changed = r.encode(u64::MAX, &tmem, &hidden).unwrap();
        let decoded = Renderer::decode(&changed, mb).unwrap();
        assert_eq!(decoded.busy_until, u64::MAX);
        assert_eq!(decoded.tmem, tmem);
        assert_eq!(decoded.hidden, hidden);
        assert_eq!(decoded.encode(r.busy_until, r.tmem, r.hidden).unwrap(), raw);
        assert!(r.encode(0, &[], r.hidden).is_none());
    }
}

#[test]
fn malformed_renderer_is_rejected() {
    let mut data = fixture(4, "rdp_state");
    assert!(Renderer::decode(&data, 8).is_none());
    for end in [0, FIFO, DEVICE, data.len() - 1] {
        assert!(Renderer::decode(&data[..end], 4).is_none());
    }
    for offset in [
        FIFO,
        FIFO + 6,
        FIFO + 40,
        FIFO + 76,
        data.len() - 30,
        data.len() - 12,
        data.len() - 7,
    ] {
        let old = data[offset];
        data[offset] = 255;
        assert!(Renderer::decode(&data, 4).is_none(), "offset {offset}");
        data[offset] = old;
    }
    data.push(0);
    assert!(Renderer::decode(&data, 4).is_none());
}

// Only for a complete, quiescent integer fill. Recreate the v1 FIFO,
// fixed-point scissors and default tile fields. No host objects are encoded.
#[cfg(cartello_native)]
pub fn fill_state(list: &[u64; 6], mib: usize, busy: u64) -> Vec<u8> {
    assert!(matches!(mib, 4 | 8));
    let pos = DEVICE + TMEM + (mib << 19);
    let mut raw = vec![0; pos + SNAPSHOT];
    raw[DEVICE + TMEM..pos].fill(3);
    for (cmd, dst) in list.iter().zip(raw.chunks_exact_mut(8)) {
        dst[..4].copy_from_slice(&((*cmd >> 32) as u32).to_le_bytes());
        dst[4..].copy_from_slice(&(*cmd as u32).to_le_bytes());
    }
    let image = list[0] as u32 & 0xffffff;
    let size = (list[0] >> 51) as u32 & 3;
    let width = ((list[0] >> 32) as u32 & 1023) + 1;
    let coord = |shift: u32| (list[1] >> shift) as u32 & 4095;
    raw[FIFO + 48..FIFO + 56].copy_from_slice(&busy.to_le_bytes());
    let mut put =
        |offset: usize, value: u32| raw[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    for (i, shift) in [44, 32, 12, 0].into_iter().enumerate() {
        put(FIFO + 8 + 4 * i, coord(shift) / 4);
        put(pos + 4 * i, coord(shift));
        put(pos + 332 + 4 * i, coord(shift));
    }
    put(FIFO + 24, (list[4] >> 46) as u32 & 1023);
    put(FIFO + 28, (list[4] >> 34) as u32 & 1023);
    put(FIFO + 40, 3);
    put(FIFO + 60, image);
    put(FIFO + 64, size);
    put(FIFO + 68, width);
    for base in [pos, pos + 332] {
        put(base + 32, 4096);
        put(base + 56, 256);
    }
    for tile in 0..8 {
        put(pos + 100 + tile * 32, 512);
    }
    put(pos + 412, list[3] as u32);
    put(pos + 452, image);
    put(pos + 460, width);
    put(pos + 468, if size == 2 { 2 } else { 4 });
    put(pos + 476, 1);
    Renderer::decode(&raw, mib).unwrap();
    raw
}

#[cfg(cartello_native)]
pub fn rebase(data: &mut [u8], old: u64, new: u64) {
    let time = &mut data[FIFO + 48..FIFO + 56];
    let remaining = u64::from_le_bytes(time[..].try_into().unwrap()).saturating_sub(old);
    time.copy_from_slice(&new.saturating_add(remaining).to_le_bytes());
}
