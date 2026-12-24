use crate::device;

#[derive(Copy, Clone, serde::Serialize, serde::Deserialize)]
pub struct TlbLut {
    pub address: u64,
    pub cached: bool,
}

const TLB_CACHE_SIZE: usize = 16;

#[derive(Copy, Clone)]
pub struct TlbCache {
    tags: [u64; TLB_CACHE_SIZE],
    luts: [TlbLut; TLB_CACHE_SIZE],
}

impl Default for TlbCache {
    fn default() -> Self {
        TlbCache {
            tags: [u64::MAX; TLB_CACHE_SIZE],
            luts: [TlbLut {
                address: 0,
                cached: false,
            }; TLB_CACHE_SIZE],
        }
    }
}

fn clear_cache(device: &mut device::Device) {
    device.cpu.cop0.tlb_cache_r = TlbCache::default();
    device.cpu.cop0.tlb_cache_w = TlbCache::default();
}

#[derive(Copy, Clone, serde::Serialize, serde::Deserialize)]
pub struct TlbEntry {
    pub mask: u64,
    pub vpn2: u64,
    pub region: u8,
    pub g: u8,
    pub asid: u8,
    pub pfn_even: u64,
    pub c_even: u8,
    pub d_even: u8,
    pub v_even: u8,
    pub pfn_odd: u64,
    pub c_odd: u8,
    pub d_odd: u8,
    pub v_odd: u8,

    pub start_even: u64,
    pub end_even: u64,
    pub phys_even: u64,
    pub start_odd: u64,
    pub end_odd: u64,
    pub phys_odd: u64,
}

pub fn read(device: &mut device::Device, index: u64) {
    if index > 31 {
        return;
    }
    device.cpu.cop0.regs[device::cop0::COP0_PAGEMASK_REG] =
        device.cpu.cop0.tlb_entries[index as usize].mask << 13;

    device.cpu.cop0.regs[device::cop0::COP0_ENTRYHI_REG] =
        ((device.cpu.cop0.tlb_entries[index as usize].region as u64) << 62)
            | (device.cpu.cop0.tlb_entries[index as usize].vpn2 << 13)
            | (device.cpu.cop0.tlb_entries[index as usize].asid) as u64;

    device.cpu.cop0.regs[device::cop0::COP0_ENTRYLO0_REG] =
        (device.cpu.cop0.tlb_entries[index as usize].pfn_even << 6)
            | (device.cpu.cop0.tlb_entries[index as usize].c_even << 3) as u64
            | (device.cpu.cop0.tlb_entries[index as usize].d_even << 2) as u64
            | (device.cpu.cop0.tlb_entries[index as usize].v_even << 1) as u64
            | (device.cpu.cop0.tlb_entries[index as usize].g) as u64;

    device.cpu.cop0.regs[device::cop0::COP0_ENTRYLO1_REG] =
        (device.cpu.cop0.tlb_entries[index as usize].pfn_odd << 6)
            | (device.cpu.cop0.tlb_entries[index as usize].c_odd << 3) as u64
            | (device.cpu.cop0.tlb_entries[index as usize].d_odd << 2) as u64
            | (device.cpu.cop0.tlb_entries[index as usize].v_odd << 1) as u64
            | (device.cpu.cop0.tlb_entries[index as usize].g) as u64
}

pub fn write(device: &mut device::Device, index: u64) {
    if index > 31 {
        return;
    }
    tlb_unmap(device, index);

    device.cpu.cop0.tlb_entries[index as usize].g = (device.cpu.cop0.regs
        [device::cop0::COP0_ENTRYLO0_REG]
        & device.cpu.cop0.regs[device::cop0::COP0_ENTRYLO1_REG]
        & 1) as u8;

    device.cpu.cop0.tlb_entries[index as usize].pfn_even =
        (device.cpu.cop0.regs[device::cop0::COP0_ENTRYLO0_REG] >> 6) & 0xFFFFF;
    device.cpu.cop0.tlb_entries[index as usize].pfn_odd =
        (device.cpu.cop0.regs[device::cop0::COP0_ENTRYLO1_REG] >> 6) & 0xFFFFF;
    device.cpu.cop0.tlb_entries[index as usize].c_even =
        ((device.cpu.cop0.regs[device::cop0::COP0_ENTRYLO0_REG] >> 3) & 7) as u8;
    device.cpu.cop0.tlb_entries[index as usize].c_odd =
        ((device.cpu.cop0.regs[device::cop0::COP0_ENTRYLO1_REG] >> 3) & 7) as u8;
    device.cpu.cop0.tlb_entries[index as usize].d_even =
        ((device.cpu.cop0.regs[device::cop0::COP0_ENTRYLO0_REG] >> 2) & 1) as u8;
    device.cpu.cop0.tlb_entries[index as usize].d_odd =
        ((device.cpu.cop0.regs[device::cop0::COP0_ENTRYLO1_REG] >> 2) & 1) as u8;
    device.cpu.cop0.tlb_entries[index as usize].v_even =
        ((device.cpu.cop0.regs[device::cop0::COP0_ENTRYLO0_REG] >> 1) & 1) as u8;
    device.cpu.cop0.tlb_entries[index as usize].v_odd =
        ((device.cpu.cop0.regs[device::cop0::COP0_ENTRYLO1_REG] >> 1) & 1) as u8;
    device.cpu.cop0.tlb_entries[index as usize].asid =
        device.cpu.cop0.regs[device::cop0::COP0_ENTRYHI_REG] as u8;

    device.cpu.cop0.tlb_entries[index as usize].mask =
        (device.cpu.cop0.regs[device::cop0::COP0_PAGEMASK_REG] >> 13) & 0xFFF;

    device.cpu.cop0.tlb_entries[index as usize].vpn2 =
        (device.cpu.cop0.regs[device::cop0::COP0_ENTRYHI_REG] >> 13) & 0x7FFFFFF;

    device.cpu.cop0.tlb_entries[index as usize].region =
        (device.cpu.cop0.regs[device::cop0::COP0_ENTRYHI_REG] >> 62) as u8;

    device.cpu.cop0.tlb_entries[index as usize].mask &= 0b101010101010;
    device.cpu.cop0.tlb_entries[index as usize].mask |=
        device.cpu.cop0.tlb_entries[index as usize].mask >> 1;

    device.cpu.cop0.tlb_entries[index as usize].vpn2 &=
        !device.cpu.cop0.tlb_entries[index as usize].mask;

    device.cpu.cop0.tlb_entries[index as usize].start_even =
        (device.cpu.cop0.tlb_entries[index as usize].vpn2 << 13) & 0xFFFFFFFF;
    device.cpu.cop0.tlb_entries[index as usize].end_even =
        device.cpu.cop0.tlb_entries[index as usize].start_even
            + (device.cpu.cop0.tlb_entries[index as usize].mask << 12)
            + 0xFFF;
    device.cpu.cop0.tlb_entries[index as usize].phys_even =
        device.cpu.cop0.tlb_entries[index as usize].pfn_even << 12;

    device.cpu.cop0.tlb_entries[index as usize].start_odd =
        device.cpu.cop0.tlb_entries[index as usize].end_even + 1;
    device.cpu.cop0.tlb_entries[index as usize].end_odd =
        device.cpu.cop0.tlb_entries[index as usize].start_odd
            + (device.cpu.cop0.tlb_entries[index as usize].mask << 12)
            + 0xFFF;
    device.cpu.cop0.tlb_entries[index as usize].phys_odd =
        device.cpu.cop0.tlb_entries[index as usize].pfn_odd << 12;

    tlb_map(device, index);
}

impl TlbEntry {
    fn matches(&self, address: u64, asid: u8) -> bool {
        let vpn2 = (address >> 13) & 0x7ff_ffff;
        self.region == (address >> 62) as u8
            && self.vpn2 == vpn2 & !self.mask
            && (self.g != 0 || self.asid == asid)
    }
}

pub fn probe(device: &mut device::Device) {
    let cp0 = &mut device.cpu.cop0;
    let hi = cp0.regs[device::cop0::COP0_ENTRYHI_REG];
    cp0.regs[device::cop0::COP0_INDEX_REG] = cp0
        .tlb_entries
        .iter()
        .position(|e| e.matches(hi, hi as u8))
        .map_or(0x8000_0000, |pos| pos as u64);
}

// Older state readers consume the low-32-bit maps. Continue maintaining them
// on TLB writes, but only the architectural entries can resolve a live access.
fn tlb_unmap(device: &mut device::Device, index: u64) {
    clear_cache(device);
    let e = &device.cpu.cop0.tlb_entries[index as usize];

    if e.v_even != 0 {
        let mut i = e.start_even;
        while i < e.end_even {
            device.cpu.cop0.tlb_lut_r.remove(&(i >> 12));
            i += 0x1000
        }
        if e.d_even != 0 {
            let mut i = e.start_even;
            while i < e.end_even {
                device.cpu.cop0.tlb_lut_w.remove(&(i >> 12));
                i += 0x1000
            }
        }
    }

    if e.v_odd != 0 {
        let mut i = e.start_odd;
        while i < e.end_odd {
            device.cpu.cop0.tlb_lut_r.remove(&(i >> 12));
            i += 0x1000
        }
        if e.d_odd != 0 {
            let mut i = e.start_odd;
            while i < e.end_odd {
                device.cpu.cop0.tlb_lut_w.remove(&(i >> 12));
                i += 0x1000
            }
        }
    }
}

fn tlb_map(device: &mut device::Device, index: u64) {
    let e = &device.cpu.cop0.tlb_entries[index as usize];

    if e.v_even != 0
        && e.start_even < e.end_even
        && !(e.start_even >= 0x80000000 && e.end_even < 0xC0000000)
        && e.phys_even < 0x20000000
    {
        let mut i = e.start_even;
        while i < e.end_even {
            device.cpu.cop0.tlb_lut_r.insert(
                i >> 12,
                device::tlb::TlbLut {
                    address: 0x80000000 | (e.phys_even + (i - e.start_even) + 0xFFF),
                    cached: e.c_even != 2,
                },
            );
            i += 0x1000
        }
        if e.d_even != 0 {
            let mut i = e.start_even;
            while i < e.end_even {
                device.cpu.cop0.tlb_lut_w.insert(
                    i >> 12,
                    device::tlb::TlbLut {
                        address: 0x80000000 | (e.phys_even + (i - e.start_even) + 0xFFF),
                        cached: e.c_even != 2,
                    },
                );
                i += 0x1000
            }
        }
    }

    if e.v_odd != 0
        && e.start_odd < e.end_odd
        && !(e.start_odd >= 0x80000000 && e.end_odd < 0xC0000000)
        && e.phys_odd < 0x20000000
    {
        let mut i = e.start_odd;
        while i < e.end_odd {
            device.cpu.cop0.tlb_lut_r.insert(
                i >> 12,
                device::tlb::TlbLut {
                    address: 0x80000000 | (e.phys_odd + (i - e.start_odd) + 0xFFF),
                    cached: e.c_odd != 2,
                },
            );
            i += 0x1000
        }
        if e.d_odd != 0 {
            let mut i = e.start_odd;
            while i < e.end_odd {
                device.cpu.cop0.tlb_lut_w.insert(
                    i >> 12,
                    device::tlb::TlbLut {
                        address: 0x80000000 | (e.phys_odd + (i - e.start_odd) + 0xFFF),
                        cached: e.c_odd != 2,
                    },
                );
                i += 0x1000
            }
        }
    }
}

pub fn get_physical_address(
    device: &mut device::Device,
    address: u64,
    access_type: device::memory::AccessType,
) -> (u64, bool, bool) {
    use device::exceptions::TlbFault;
    let cp0 = &mut device.cpu.cop0;
    let store = access_type == device::memory::AccessType::Write;
    let cache = if store {
        &mut cp0.tlb_cache_w
    } else {
        &mut cp0.tlb_cache_r
    };
    let asid = cp0.regs[device::cop0::COP0_ENTRYHI_REG] as u8;
    let page = address >> 12;
    let slot = page as usize % TLB_CACHE_SIZE;
    // All 52 page bits plus the ASID fit below the invalid tag (u64::MAX).
    let tag = (page << 8) | u64::from(asid);
    if cache.tags[slot] == tag {
        let lut = cache.luts[slot];
        return (lut.address | (address & 0xfff), lut.cached, false);
    }

    let Some(e) = cp0.tlb_entries.iter().find(|e| e.matches(address, asid)) else {
        device::exceptions::tlb_exception(device, address, access_type, TlbFault::Miss);
        return (0, false, true);
    };
    let offset = (e.mask << 12) | 0xfff;
    let (pfn, cca, valid, dirty) = if address & (offset + 1) == 0 {
        (e.pfn_even, e.c_even, e.v_even, e.d_even)
    } else {
        (e.pfn_odd, e.c_odd, e.v_odd, e.d_odd)
    };
    if valid == 0 || (store && dirty == 0) {
        let fault = if valid == 0 {
            TlbFault::Invalid
        } else {
            TlbFault::Modification
        };
        device::exceptions::tlb_exception(device, address, access_type, fault);
        return (0, false, true);
    }

    let physical = ((pfn << 12) & !offset) | (address & offset);
    let cached = cca != 2;
    cache.tags[slot] = tag;
    cache.luts[slot] = TlbLut {
        address: physical & !0xfff,
        cached,
    };
    (physical, cached, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use device::cop0::*;
    use device::memory::{
        AccessType::{Read, Write},
        translate_address,
    };

    const VA: u64 = 0x0000_0021_0040_0000;
    const KX: u64 = 1 << 7;
    const UNCACHED: u64 = 2 << 3;
    const VALID: u64 = 2;
    const DIRTY: u64 = 4;

    fn install(d: &mut device::Device, slot: u64, hi: u64, even: u64, odd: u64) {
        let regs = &mut d.cpu.cop0.regs;
        regs[COP0_ENTRYHI_REG] = hi;
        regs[COP0_ENTRYLO0_REG] = even;
        regs[COP0_ENTRYLO1_REG] = odd;
        write(d, slot);
    }

    #[test]
    fn cache_distinguishes_asids_regions_and_rewrites_after_restore() {
        let mut d = device::Device::new(false);
        d.cpu.cop0.regs[COP0_STATUS_REG] = KX;
        let region = VA | (1 << 62);
        let flags = UNCACHED | VALID | DIRTY;
        for (slot, hi) in [VA | 1, VA | 2, region | 2, 0x0040_0002]
            .into_iter()
            .enumerate()
        {
            install(&mut d, slot as u64, hi, ((slot as u64 + 1) << 6) | flags, 0);
        }
        for (asid, address, physical) in [
            (1, VA, 0x1000),
            (2, VA, 0x2000),
            (2, region, 0x3000),
            (2, 0x0040_0000, 0x4000),
            (2, VA, 0x2000),
        ] {
            d.cpu.cop0.regs[COP0_ENTRYHI_REG] = asid;
            assert_eq!(
                translate_address(&mut d, address + 8, Read),
                (physical + 8, None, false)
            );
        }
        let bytes = postcard::to_stdvec(&d.cpu.cop0).unwrap();
        d.cpu.cop0 = postcard::from_bytes(&bytes).unwrap();
        assert_eq!(translate_address(&mut d, VA, Read), (0x2000, None, false));
        install(&mut d, 1, VA | 2, (5 << 6) | flags, 0);
        assert_eq!(translate_address(&mut d, VA, Read), (0x5000, None, false));
        assert_eq!(translate_address(&mut d, VA, Write), (0x5000, None, false));
    }

    #[test]
    fn global_large_pages_probe_and_enforce_each_half() {
        let mut d = device::Device::new(false);
        d.cpu.cop0.regs[COP0_STATUS_REG] = KX;
        d.cpu.cop0.regs[COP0_PAGEMASK_REG] = 3 << 13;
        let valid_global = VALID | 1;
        install(
            &mut d,
            6,
            VA | 7,
            (0x11 << 6) | valid_global,
            (0x20 << 6) | valid_global | UNCACHED | DIRTY,
        );
        d.cpu.cop0.regs[COP0_ENTRYHI_REG] = VA | 0x6009;
        probe(&mut d);
        assert_eq!(d.cpu.cop0.regs[COP0_INDEX_REG], 6);
        assert_eq!(
            translate_address(&mut d, VA + 0x3020, Read),
            (0x13020, Some(VA + 0x3020), false)
        );
        assert_eq!(
            translate_address(&mut d, VA + 0x7020, Write),
            (0x23020, None, false)
        );
        assert!(translate_address(&mut d, VA + 0x3020, Write).2);
        assert_eq!(d.cpu.cop0.regs[COP0_CAUSE_REG], COP0_CAUSE_EXCCODE_MOD);
        assert_eq!(d.cpu.cop0.regs[COP0_ENTRYHI_REG], VA | 0x2009);
        assert_eq!(d.cpu.pc, 0xffff_ffff_8000_0180);
    }

    #[test]
    fn refill_invalid_and_nested_fault_choose_distinct_vectors() {
        let mut d = device::Device::new(false);
        install(&mut d, 3, VA | 7, 0, 0);
        d.cpu.cop0.regs[COP0_STATUS_REG] = KX;
        let other = VA | (1 << 62);
        d.cpu.pc = 0x1000;
        assert!(translate_address(&mut d, other, Read).2);
        assert_eq!(d.cpu.pc, 0xffff_ffff_8000_0080);
        assert_eq!(d.cpu.cop0.regs[COP0_ENTRYHI_REG], other | 7);
        assert_eq!(d.cpu.cop0.regs[COP0_BADVADDR_REG], other);
        assert!(translate_address(&mut d, other, Write).2);
        assert_eq!(d.cpu.pc, 0xffff_ffff_8000_0180);
        assert_eq!(d.cpu.cop0.regs[COP0_EPC_REG], 0x1000);
        d.cpu.cop0.regs[COP0_STATUS_REG] = KX;
        assert!(translate_address(&mut d, VA, Read).2);
        assert_eq!(d.cpu.cop0.regs[COP0_CAUSE_REG], COP0_CAUSE_EXCCODE_TLBL);
        assert_eq!(d.cpu.pc, 0xffff_ffff_8000_0180);
        d.cpu.cop0.regs[COP0_STATUS_REG] = 0;
        assert!(translate_address(&mut d, 0x1000_0000, Write).2);
        assert_eq!(d.cpu.pc, 0xffff_ffff_8000_0000);
        assert_eq!(d.cpu.cop0.regs[COP0_CAUSE_REG], COP0_CAUSE_EXCCODE_TLBS);
    }
}
