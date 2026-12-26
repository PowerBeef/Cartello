//! Compatibility for saves that store separate low-32-bit page maps.
//! Current translation uses only the 32 architectural TLB entries. Visiting
//! those entries in index order cannot reconstruct which overlapping ASID
//! or region was written last. Preserve those edits here as page ranges
//! and expand them into the original sorted maps only on serialization.

use super::TlbEntry;
use serde::{Deserialize, Deserializer, Serialize, Serializer, ser::SerializeMap};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Serialize, Deserialize)]
pub(super) struct TlbLut {
    pub address: u64,
    pub cached: bool,
}

#[derive(Clone, Copy)]
struct Span {
    start: u64,
    end: u64, // exclusive, in 4 KiB pages
    first: TlbLut,
}

impl Span {
    fn at(self, page: u64) -> TlbLut {
        TlbLut {
            address: self.first.address.wrapping_add((page - self.start) << 12),
            cached: self.first.cached,
        }
    }
}

#[derive(Clone, Default)]
pub struct LegacyMap {
    // Sorted, nonoverlapping spans. A 16 MiB page needs one span instead
    // of 4096 live hash entries, including in rewind snapshots.
    spans: Vec<Span>,
}

impl LegacyMap {
    fn replace(&mut self, start: u64, end: u64, value: Option<TlbLut>) {
        let lo = self.spans.partition_point(|s| s.end <= start);
        let hi = self.spans.partition_point(|s| s.start < end);
        let new = value.map(|first| Span { start, end, first });
        if lo == hi {
            if let Some(span) = new {
                self.spans.insert(lo, span);
            }
            return;
        }
        // A rewrite of one mapping usually replaces an entire span.
        if hi == lo + 1 && self.spans[lo].start == start && self.spans[lo].end == end {
            if let Some(span) = new {
                self.spans[lo] = span;
            } else {
                self.spans.remove(lo);
            }
            return;
        }
        let left = self.spans[lo];
        let right = self.spans[hi - 1];
        let prefix = (left.start < start).then_some(Span { end: start, ..left });
        let suffix = (end < right.end).then(|| Span {
            start: end,
            end: right.end,
            first: right.at(end),
        });
        self.spans
            .splice(lo..hi, [prefix, new, suffix].into_iter().flatten());
    }
}

impl Serialize for LegacyMap {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let len = self.spans.iter().map(|s| (s.end - s.start) as usize).sum();
        let mut map = serializer.serialize_map(Some(len))?;
        for span in &self.spans {
            for page in span.start..span.end {
                map.serialize_entry(&page, &span.at(page))?;
            }
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for LegacyMap {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // Older archives can present the keys in arbitrary order.
        let pages = BTreeMap::<u64, TlbLut>::deserialize(deserializer)?;
        let mut map = Self::default();
        for (page, value) in pages {
            let end = page
                .checked_add(1)
                .ok_or_else(|| serde::de::Error::custom("Invalid TLB page"))?;
            if let Some(last) = map.spans.last_mut()
                && last.end == page
                && last.first.cached == value.cached
                && last.at(page).address == value.address
            {
                last.end = end;
            } else {
                map.spans.push(Span {
                    start: page,
                    end,
                    first: value,
                });
            }
        }
        Ok(map)
    }
}

pub(super) fn update(reads: &mut LegacyMap, writes: &mut LegacyMap, e: &TlbEntry, install: bool) {
    for (start, end, phys, cca, valid, dirty) in [
        (
            e.start_even,
            e.end_even,
            e.phys_even,
            e.c_even,
            e.v_even,
            e.d_even,
        ),
        (
            e.start_odd,
            e.end_odd,
            e.phys_odd,
            e.c_odd,
            e.v_odd,
            e.d_odd,
        ),
    ] {
        if valid == 0 || start >= end {
            continue;
        }
        // The old unmap removed valid pages even if the old map declined
        // to install the corresponding physical range.
        if install && ((start >= 0x8000_0000 && end < 0xc000_0000) || phys >= 0x2000_0000) {
            continue;
        }
        let value = install.then_some(TlbLut {
            address: 0x8000_0000 | phys.wrapping_add(0xfff),
            cached: cca != 2,
        });
        let first = start >> 12;
        let limit = first + (end - start).div_ceil(4096);
        reads.replace(first, limit, value);
        if dirty != 0 {
            writes.replace(first, limit, value);
        }
    }
}

#[test]
fn overlapping_ranges_match_per_page_edits_and_unordered_disk_input() {
    use rand::{RngExt, SeedableRng, rngs::StdRng};
    let mut rng = StdRng::seed_from_u64(4300);
    let mut map = LegacyMap::default();
    let mut pages = BTreeMap::new();
    for i in 0..1000 {
        let start = rng.random_range(0..256);
        let end = start + rng.random_range(1..=64);
        let value = (i % 3 != 0).then_some(TlbLut {
            address: 0x8000_0fff + i * 4096,
            cached: i & 1 == 0,
        });
        map.replace(start, end, value);
        for page in start..end {
            if let Some(mut entry) = value {
                entry.address += (page - start) * 4096;
                pages.insert(page, entry);
            } else {
                pages.remove(&page);
            }
        }
        let bytes = postcard::to_stdvec(&map).unwrap();
        assert_eq!(bytes, postcard::to_stdvec(&pages).unwrap());
        if i % 17 == 0 {
            let unordered: rustc_hash::FxHashMap<_, _> = pages.clone().into_iter().collect();
            map = postcard::from_bytes(&postcard::to_stdvec(&unordered).unwrap()).unwrap();
            assert_eq!(postcard::to_stdvec(&map).unwrap(), bytes);
        }
    }
}
