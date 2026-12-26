use crate::device::{self, memory::AccessType};

mod legacy;
pub use legacy::LegacyMap;

// Host memoization only. All three paths consult the same 32 VR4300
// entries. A data load cannot evict code at the same index, and a read
// never authorizes a store. The privilege checks precede this lookup.
const SLOTS: usize = 16;

#[derive(Clone, Copy)]
struct Page {
    tag: u64,
    frame: u32, // EntryLo.PFN is 20 bits, even in extended addressing mode.
    cached: bool,
}

impl Default for Page {
    fn default() -> Self {
        // Tags contain at most 52 virtual page bits and 8 ASID bits.
        Self {
            tag: u64::MAX,
            frame: 0,
            cached: false,
        }
    }
}

#[derive(Clone, Default)]
pub struct Translations {
    fetch: [Page; SLOTS],
    load: [Page; SLOTS],
    store: [Page; SLOTS],
}

impl Translations {
    #[inline]
    fn slot(&mut self, access: AccessType, page: u64) -> &mut Page {
        let bank = match access {
            AccessType::Fetch => &mut self.fetch,
            AccessType::Read => &mut self.load,
            AccessType::Write => &mut self.store,
        };
        &mut bank[page as usize % SLOTS]
    }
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
    use device::cop0::*;
    let cp0 = &mut device.cpu.cop0;
    let Some(e) = cp0.tlb_entries.get(index as usize) else {
        return;
    };
    let lo = |pfn: u64, c: u8, d: u8, v: u8| {
        (pfn << 6) | u64::from((c << 3) | (d << 2) | (v << 1) | e.g)
    };
    cp0.regs[COP0_PAGEMASK_REG] = e.mask << 13;
    cp0.regs[COP0_ENTRYHI_REG] = (u64::from(e.region) << 62) | (e.vpn2 << 13) | u64::from(e.asid);
    cp0.regs[COP0_ENTRYLO0_REG] = lo(e.pfn_even, e.c_even, e.d_even, e.v_even);
    cp0.regs[COP0_ENTRYLO1_REG] = lo(e.pfn_odd, e.c_odd, e.d_odd, e.v_odd);
}

pub fn write(device: &mut device::Device, index: u64) {
    let cp0 = &mut device.cpu.cop0;
    let Some(entry) = cp0.tlb_entries.get_mut(index as usize) else {
        return;
    };
    let next = TlbEntry::from_registers(&cp0.regs);
    legacy::update(&mut cp0.tlb_lut_r, &mut cp0.tlb_lut_w, entry, false);
    *entry = next;
    legacy::update(&mut cp0.tlb_lut_r, &mut cp0.tlb_lut_w, entry, true);
    // Either half can change size, ASID, global coverage or permissions.
    cp0.translations = Translations::default();
}

impl TlbEntry {
    fn from_registers(regs: &[u64; device::cop0::COP0_REGS_COUNT]) -> Self {
        use device::cop0::*;
        let hi = regs[COP0_ENTRYHI_REG];
        let even = regs[COP0_ENTRYLO0_REG];
        let odd = regs[COP0_ENTRYLO1_REG];
        // The VR4300 replicates the high bit of each PageMask pair.
        let pairs = (regs[COP0_PAGEMASK_REG] >> 13) & 0xaaa;
        let mask = pairs | (pairs >> 1);
        let vpn2 = (hi >> 13) & 0x7ff_ffff & !mask;
        let pfn_even = (even >> 6) & 0xfffff;
        let pfn_odd = (odd >> 6) & 0xfffff;
        // The final six fields retain the older low-word save layout.
        let size = (mask + 1) << 12;
        let start_even = (vpn2 << 13) & 0xffff_ffff;
        let start_odd = start_even + size;
        Self {
            mask,
            vpn2,
            region: (hi >> 62) as u8,
            g: (even & odd & 1) as u8,
            asid: hi as u8,
            pfn_even,
            c_even: ((even >> 3) & 7) as u8,
            d_even: ((even >> 2) & 1) as u8,
            v_even: ((even >> 1) & 1) as u8,
            pfn_odd,
            c_odd: ((odd >> 3) & 7) as u8,
            d_odd: ((odd >> 2) & 1) as u8,
            v_odd: ((odd >> 1) & 1) as u8,
            start_even,
            end_even: start_odd - 1,
            phys_even: pfn_even << 12,
            start_odd,
            end_odd: start_odd + size - 1,
            phys_odd: pfn_odd << 12,
        }
    }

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

#[inline]
pub(super) fn get_physical_address(
    device: &mut device::Device,
    address: u64,
    access_type: AccessType,
) -> (u64, bool, bool) {
    let asid = device.cpu.cop0.regs[device::cop0::COP0_ENTRYHI_REG] as u8;
    if let Some((physical, cached)) = lookup(device, address, access_type) {
        return (physical, cached, false);
    }
    walk(
        device,
        address,
        access_type,
        asid,
        ((address >> 12) << 8) | u64::from(asid),
    )
}

// Probing an already-authorized access never fills a translation or raises a
// fault. A read entry is not proof of write permission, even on the same page.
#[inline]
pub(super) fn lookup(
    device: &device::Device,
    address: u64,
    access: AccessType,
) -> Option<(u64, bool)> {
    let cp0 = &device.cpu.cop0;
    let asid = cp0.regs[device::cop0::COP0_ENTRYHI_REG] as u8;
    let page = address >> 12;
    let bank = &cp0.translations;
    let entries = match access {
        AccessType::Fetch => &bank.fetch,
        AccessType::Read => &bank.load,
        AccessType::Write => &bank.store,
    };
    let entry = entries[page as usize % SLOTS];
    (entry.tag == ((page << 8) | u64::from(asid)))
        .then_some((u64::from(entry.frame) | (address & 0xfff), entry.cached))
}

fn walk(
    device: &mut device::Device,
    address: u64,
    access_type: AccessType,
    asid: u8,
    tag: u64,
) -> (u64, bool, bool) {
    use device::exceptions::TlbFault;
    let cp0 = &mut device.cpu.cop0;
    let store = access_type == AccessType::Write;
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
    // A large page is cached in 4 KiB slices, after selecting the correct
    // even/odd half and applying the page mask to the frame number.
    *cp0.translations.slot(access_type, address >> 12) = Page {
        tag,
        frame: (physical & !0xfff) as u32,
        cached,
    };
    (physical, cached, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use device::cop0::*;
    use device::memory::{
        AccessType::{Fetch, Read, Write},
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
    fn fetch_load_and_store_share_mappings_but_keep_independent_permissions() {
        let mut d = device::Device::new(false);
        d.cpu.cop0.regs[COP0_STATUS_REG] = KX;
        let data = VA + 0x1_0000;
        install(&mut d, 30, VA | 7, (0xfffff << 6) | VALID, 0);
        install(&mut d, 31, data | 7, (5 << 6) | VALID | DIRTY, 0);
        let before = postcard::to_stdvec(&d.cpu.cop0).unwrap();
        for _ in 0..3 {
            for (address, access, page) in [
                (VA, Fetch, 0xffff_f000),
                (data, Read, 0x5000),
                (data, Write, 0x5000),
            ] {
                assert_eq!(
                    translate_address(&mut d, address + 4, access),
                    (page + 4, Some(address + 4), false)
                );
            }
        }
        let bank = &d.cpu.cop0.translations;
        assert_eq!(bank.fetch[0].frame, 0xffff_f000);
        assert_eq!(bank.load[0].frame, 0x5000);
        assert_eq!(bank.store[0].frame, 0x5000);
        assert_eq!(postcard::to_stdvec(&d.cpu.cop0).unwrap(), before);
        assert!(translate_address(&mut d, VA, Write).2);
        assert_eq!(d.cpu.cop0.regs[COP0_CAUSE_REG], COP0_CAUSE_EXCCODE_MOD);

        // Reload the old CPU into a populated spare, just like a disk load.
        install(&mut d, 30, VA | 7, (6 << 6) | VALID | UNCACHED, 0);
        assert_eq!(translate_address(&mut d, VA, Fetch), (0x6000, None, false));
        let mut decoder = postcard::Deserializer::from_bytes(&before);
        serde::Deserialize::deserialize_in_place(&mut decoder, &mut d.cpu.cop0).unwrap();
        assert_eq!(
            translate_address(&mut d, VA, Fetch),
            (0xffff_f000, Some(VA), false)
        );
    }

    #[test]
    fn chain_fetch_requires_current_executable_mapping_and_resident_tag() {
        use device::memory::resident_instruction as probe;
        let mut d = device::Device::new(false);
        let pc = 0x0040_0020;
        let direct = 0xffff_ffff_8000_3020;
        let slot = device::cache::icache_line(pc);
        d.memory.icache[slot].tag = 0x3000;
        d.memory.icache[slot].valid = true;
        install(&mut d, 1, 0x0040_0002, (3 << 6) | VALID, 0);
        assert_eq!(probe(&d, pc), None);
        assert_eq!(translate_address(&mut d, pc, Read).0, 0x3020);
        assert_eq!(probe(&d, pc), None);
        assert_eq!(translate_address(&mut d, pc, Fetch).0, 0x3020);
        assert_eq!(probe(&d, pc), Some(0x3020));
        assert_eq!(probe(&d, pc + 1), None);
        d.cpu.cop0.regs[COP0_ENTRYHI_REG] ^= 1;
        assert_eq!(probe(&d, pc), None);
        d.cpu.cop0.regs[COP0_ENTRYHI_REG] ^= 1;
        d.cpu.cop0.regs[COP0_STATUS_REG] = 0x10 | (1 << 25);
        assert_eq!(probe(&d, pc), None);
        d.cpu.cop0.regs[COP0_STATUS_REG] = 0;
        install(&mut d, 1, 0x0040_0002, (5 << 6) | VALID, 0);
        assert_eq!(probe(&d, pc), None);
        assert_eq!(translate_address(&mut d, pc, Fetch).0, 0x5020);
        assert_eq!(probe(&d, pc), None);
        let index = device::cache::icache_line(direct);
        d.memory.icache[index].tag = 0x3000;
        d.memory.icache[index].valid = true;
        assert_eq!(probe(&d, direct), Some(0x3020));
        assert_eq!(probe(&d, direct | 0x2000_0000), None);
        d.cpu.cop0.regs[COP0_STATUS_REG] = 0x10;
        assert_eq!(probe(&d, direct), None);
        assert_eq!(d.cpu.cop0.regs[COP0_CAUSE_REG], 0);
    }

    #[test]
    fn resident_data_checks_permissions_aliases_rewrites_and_reverse_lanes() {
        use device::memory::resident_data as probe;
        let mut d = device::Device::new(false);
        d.rdram.size = 4 << 20;
        let va = 0x0040_0000;
        let direct = 0xffff_ffff_8000_3000;
        let index = device::cache::dcache_line(va);
        d.memory.dcache[index].valid = true;
        d.memory.dcache[index].tag = 0x3000;
        let page = (3 << 6) | VALID;
        install(&mut d, 1, va | 2, page, 0);
        assert_eq!(probe(&d, va, 4, Read), None);
        assert_eq!(translate_address(&mut d, va, Read).0, 0x3000);
        assert_eq!(probe(&d, va, 4, Read), Some((index, 0x3000, true)));
        assert_eq!(probe(&d, va, 4, Write), None);
        assert_eq!(probe(&d, va + 1, 4, Read), None);
        assert_eq!(probe(&d, va, 4, Fetch), None);
        d.cpu.cop0.regs[COP0_ENTRYHI_REG] ^= 1;
        assert_eq!(probe(&d, va, 4, Read), None);
        install(&mut d, 1, va | 2, page | DIRTY, 0);
        assert_eq!(probe(&d, va, 4, Read), None);
        assert_eq!(translate_address(&mut d, va, Write).0, 0x3000);
        assert_eq!(probe(&d, va, 4, Write), Some((index, 0x3000, true)));
        d.cpu.cop0.regs[COP0_STATUS_REG] = 0x10 | (1 << 25);
        for width in [1, 2, 4, 8] {
            assert_eq!(
                probe(&d, va, width, Write),
                Some((index, 0x3000 + (8 - width), true))
            );
        }
        assert_eq!(probe(&d, direct, 4, Read), None);
        d.cpu.cop0.regs[COP0_STATUS_REG] = 0;
        install(&mut d, 1, va | 2, page | UNCACHED, 0);
        assert_eq!(translate_address(&mut d, va, Read).1, None);
        assert_eq!(probe(&d, va, 4, Read), None);
        let line = device::cache::dcache_line(direct);
        d.memory.dcache[line].tag = 0x3000;
        d.memory.dcache[line].valid = true;
        assert_eq!(probe(&d, direct, 4, Read), Some((line, 0x3000, false)));
        assert_eq!(probe(&d, direct | 0x2000_0000, 4, Read), None);
        d.memory.dcache[line].tag = 0x5000;
        assert_eq!(probe(&d, direct, 4, Read), None);
        assert_eq!(d.cpu.cop0.regs[COP0_CAUSE_REG], 0);
    }

    #[test]
    fn translated_fetch_rechecks_mode_lanes_asid_and_fault_address() {
        use device::memory::translate_aligned;
        let mut d = device::Device::new(false);
        let fetch = |d: &mut device::Device, pc| translate_aligned::<4>(d, pc, Fetch);
        let user = 0x10 | (1 << 5);
        install(
            &mut d,
            0,
            VA | 3,
            (8 << 6) | VALID,
            (9 << 6) | VALID | UNCACHED,
        );
        install(&mut d, 1, VA | 4, (11 << 6) | VALID, 0);
        d.cpu.cop0.regs[COP0_STATUS_REG] = user;
        assert_eq!(fetch(&mut d, VA), (0xb000, Some(VA), false));
        d.cpu.cop0.regs[COP0_ENTRYHI_REG] = 3;
        assert_eq!(fetch(&mut d, VA + 0xffc), (0x8ffc, Some(VA + 0xffc), false));
        assert_eq!(fetch(&mut d, VA + 0x1000), (0x9000, None, false));
        d.cpu.cop0.regs[COP0_STATUS_REG] |= 1 << 25;
        assert_eq!(fetch(&mut d, VA + 0xffc), (0x8ff8, Some(VA + 0xffc), false));
        assert!(fetch(&mut d, VA + 2).2);
        assert_eq!(d.cpu.cop0.regs[COP0_CAUSE_REG], COP0_CAUSE_EXCCODE_ADEL);
        assert_eq!(d.cpu.cop0.regs[COP0_BADVADDR_REG], VA + 2);

        let supervisor = VA | (1 << 62);
        install(&mut d, 2, supervisor | 3, (13 << 6) | VALID, 0);
        d.cpu.cop0.regs[COP0_STATUS_REG] = KX;
        assert_eq!(fetch(&mut d, supervisor), (0xd000, Some(supervisor), false));
        d.cpu.cop0.regs[COP0_STATUS_REG] = user;
        assert!(fetch(&mut d, supervisor).2);
        assert_eq!(d.cpu.cop0.regs[COP0_CAUSE_REG], COP0_CAUSE_EXCCODE_ADEL);
        d.cpu.cop0.regs[COP0_STATUS_REG] = user;
        d.cpu.cop0.regs[COP0_ENTRYHI_REG] = 99;
        assert!(fetch(&mut d, VA).2);
        assert_eq!(d.cpu.cop0.regs[COP0_CAUSE_REG], COP0_CAUSE_EXCCODE_TLBL);
        assert_eq!(d.cpu.cop0.regs[COP0_BADVADDR_REG], VA);
    }

    #[test]
    fn legacy_readers_see_the_same_pages_after_aliases_and_overwrites() {
        use super::legacy::TlbLut;
        use std::collections::BTreeMap;
        #[derive(serde::Serialize, serde::Deserialize)]
        struct PreviousCop0 {
            latch: u64,
            regs: [u64; COP0_REGS_COUNT],
            masks: [u64; COP0_REGS_COUNT],
            reads: BTreeMap<u64, TlbLut>,
            writes: BTreeMap<u64, TlbLut>,
            entries: [TlbEntry; 32],
            is_event: bool,
        }
        let mut d = device::Device::new(false);
        let mut reads = BTreeMap::new();
        let mut writes = BTreeMap::new();
        // Large page, new ASID over the middle, high-word alias, clear
        // a clean mapping, then overwrite both halves with another size.
        for (slot, hi, mask, even, odd) in [
            (9, VA | 7, 15, 0x8006, 0xc016),
            (2, VA | 0x2009, 0, 0x1012, 0x1042),
            (8, 0x0040_8003, 3, 0x2406, 0x3006),
            (2, VA | 0x2009, 0, 0, 0),
            (4, VA | 1, 3, 0x4206, 0x8012),
            (9, VA | 3, 3, 0xc012, 0),
            (8, VA | 0x8007, 3, 0, 0),
        ] {
            // Model the previous low-word maps with individual 4 KiB updates.
            let old = d.cpu.cop0.tlb_entries[slot];
            for (first, valid, dirty) in [
                (old.start_even, old.v_even, old.d_even),
                (old.start_odd, old.v_odd, old.d_odd),
            ] {
                if valid == 0 {
                    continue;
                }
                for i in 0..=old.mask {
                    let key = (first >> 12) + i;
                    reads.remove(&key);
                    if dirty != 0 {
                        writes.remove(&key);
                    }
                }
            }
            d.cpu.cop0.regs[COP0_PAGEMASK_REG] = mask << 13;
            install(&mut d, slot as u64, hi, even, odd);
            for (half, lo) in [even, odd].into_iter().enumerate() {
                if lo & VALID == 0 {
                    continue;
                }
                let first = ((hi & 0xffff_e000) >> 12) + half as u64 * (mask + 1);
                for i in 0..=mask {
                    let lut = TlbLut {
                        address: 0x8000_0fff | (((lo >> 6) + i) << 12),
                        cached: (lo >> 3) & 7 != 2,
                    };
                    reads.insert(first + i, lut);
                    if lo & DIRTY != 0 {
                        writes.insert(first + i, lut);
                    }
                }
            }
            let bytes = postcard::to_stdvec(&d.cpu.cop0).unwrap();
            let mut previous: PreviousCop0 = postcard::from_bytes(&bytes).unwrap();
            previous.reads = reads.clone();
            previous.writes = writes.clone();
            let legacy = postcard::to_stdvec(&previous).unwrap();
            assert_eq!(bytes, legacy);
            d.cpu.cop0 = postcard::from_bytes(&legacy).unwrap();
            assert_eq!(postcard::to_stdvec(&d.cpu.cop0).unwrap(), legacy);
        }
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
