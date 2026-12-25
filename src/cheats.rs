use crate::{device, ui};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

// These two types are part of the original serialized device layout.
#[derive(serde::Serialize, serde::Deserialize, Copy, Clone)]
pub struct DecodedCheat {
    code_type: u8,
    address: u32,
    data: u16,
}

#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct Cheats {
    pub cheats: Vec<Vec<DecodedCheat>>,
    pub boot: bool,
    pub enabled: bool,
}

#[derive(serde::Deserialize)]
struct CheatData {
    data: Vec<String>,
    options: Option<BTreeMap<String, String>>,
}

type Catalog = BTreeMap<String, CheatData>;

#[derive(Default, serde::Deserialize)]
struct Profile {
    selected: BTreeMap<String, Option<String>>,
    #[serde(default)]
    custom: BTreeMap<String, Vec<String>>,
}

fn profile(config: &Path, crc: &str, filename: &str) -> Profile {
    let path = config.join("Cheats").join(filename);
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Profile {
            selected: ui::config::selected_cheats(config, crc)
                .into_iter()
                .collect(),
            ..Default::default()
        },
        // Do not reactivate legacy settings when an override is unreadable.
        Err(_) => Profile::default(),
    }
}

fn catalog_path(filename: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    Some(
        exe.parent()?
            .parent()?
            .join("Resources/Cheats")
            .join(filename),
    )
}

fn selected(config: &Path, crc: &str) -> Vec<Vec<DecodedCheat>> {
    // The identifier is generated from the normalized cartridge, never a filename.
    let filename = format!("{}.json", crc.replace(':', ""));
    let settings = profile(config, crc, &filename);
    if settings.selected.is_empty() {
        return Vec::new();
    }
    let catalog = catalog_path(&filename)
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice::<Catalog>(&bytes).ok())
        .unwrap_or_default();
    decode(&settings, &catalog)
}

pub fn init(device: &mut device::Device, crc: &str) {
    device.ui.storage.cheat_id = std::ffi::CString::new(crc).unwrap();
    reload(device);
    if device.cheats.enabled {
        ui::video::onscreen_message("Cheats enabled", ui::video::MESSAGE_LENGTH_MESSAGE_SHORT);
    }
}

pub fn reload(device: &mut device::Device) {
    let storage = &device.ui.storage;
    if storage.cheat_id.is_empty() || device.online() || crate::hardcore_enabled() {
        return;
    }
    device.cheats.cheats = selected(
        &device.ui.dirs.config_dir,
        storage.cheat_id.to_str().unwrap(),
    );
    device.cheats.enabled = !device.cheats.cheats.is_empty();
}

fn decode(profile: &Profile, catalog: &Catalog) -> Vec<Vec<DecodedCheat>> {
    // A stable order also resolves overlapping writes consistently across launches.
    profile
        .selected
        .iter()
        .filter_map(|(name, option)| {
            if let Some(entry) = catalog.get(name) {
                let value = match (&entry.options, option) {
                    (None, None) => None,
                    (Some(values), Some(key)) => Some(values.get(key)?.as_str()),
                    _ => return None,
                };
                parse(&entry.data, value)
            } else if name.starts_with("Custom\\") && option.is_none() {
                let lines = profile.custom.get(name)?;
                if lines.len() > 128 {
                    return None;
                }
                parse(lines, None)
            } else {
                None
            }
        })
        .collect()
}

// Reject a whole entry on any invalid line. Never let a broken comparison
// turn the following conditional write into an unconditional one.
fn parse(lines: &[String], option: Option<&str>) -> Option<Vec<DecodedCheat>> {
    let mut codes = Vec::with_capacity(lines.len());
    for line in lines {
        let (head, value) = line.split_once(' ')?;
        if head.len() != 8 || !head.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let instruction = u32::from_str_radix(head, 16).ok()?;
        let code_type = (instruction >> 24) as u8;
        let address = instruction & 0x00ff_ffff;
        let replaced;
        let value = if value.contains('?') {
            replaced = value.replace(if value == "????" { "????" } else { "??" }, option?);
            replaced.as_str()
        } else {
            value
        };
        if value.len() != 4 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        match code_type {
            0x50 if address & 0xff00 != 0 => {}
            0x80 | 0x81 | 0x88 | 0x89 | 0xa0 | 0xa1 | 0xd0..=0xd3
                if address + u32::from(code_type & 1) < 0x80_0000 => {}
            _ => return None,
        }
        codes.push(DecodedCheat {
            code_type,
            address,
            data: u16::from_str_radix(value, 16).ok()?,
        });
    }
    for (index, code) in codes.iter().enumerate() {
        if code.code_type == 0x50 {
            let next = codes.get(index + 1)?;
            if !matches!(next.code_type, 0x80 | 0x81 | 0x88 | 0x89 | 0xa0 | 0xa1)
                || next.address + (code.count() - 1) * code.stride() + u32::from(next.code_type & 1)
                    >= 0x80_0000
            {
                return None;
            }
        }
    }
    (!codes.is_empty()).then_some(codes)
}

impl DecodedCheat {
    fn count(self) -> u32 {
        (self.address >> 8) & 0xff
    }
    fn stride(self) -> u32 {
        self.address & 0xff
    }
}

pub fn execute_cheats(device: &mut device::Device) {
    apply(device, false);
    device.cheats.boot = false;
}

pub fn press_button(device: &mut device::Device) {
    if device.cheats.enabled && !device.online() && !crate::hardcore_enabled() {
        apply(device, true);
    }
}

fn apply(device: &mut device::Device, button: bool) {
    let cheats = &device.cheats;
    for codes in &cheats.cheats {
        run(
            &mut device.rdram.mem,
            device.byte_swap,
            codes,
            button,
            cheats.boot,
        );
    }
}

fn run(ram: &mut [u8], swap: usize, codes: &[DecodedCheat], button: bool, boot: bool) {
    let mut valid = true;
    let mut iter = codes.iter().copied();
    while let Some(mut code) = iter.next() {
        if matches!(code.code_type, 0xd0..=0xd3) {
            let index = code.address as usize;
            let half = code.code_type & 1 != 0;
            let value = if half {
                ram.get(index ^ swap)
                    .zip(ram.get((index + 1) ^ swap))
                    .map(|(&hi, &lo)| u16::from_be_bytes([hi, lo]))
            } else {
                ram.get(index ^ swap).map(|&v| u16::from(v))
            };
            let expected = if half { code.data } else { code.data & 0xff };
            valid &= value.is_some_and(|v| (v == expected) != (code.code_type & 2 != 0));
            continue;
        }
        // Consume the repeated write once, with no allocation in the VI loop.
        let (count, stride, delta) = if code.code_type == 0x50 {
            let repeat = code;
            let Some(next) = iter.next() else {
                break;
            };
            code = next;
            (repeat.count(), repeat.stride(), repeat.data)
        } else {
            (1, 0, 0)
        };
        let write = valid
            && match code.code_type {
                0x80 | 0x81 | 0xa0 | 0xa1 => !button,
                0x88 | 0x89 => button,
                0xf0 | 0xf1 => boot && !button,
                _ => false,
            };
        valid = true;
        if !write {
            continue;
        }
        for i in 0..count {
            let index = code.address as usize + (i * stride) as usize;
            let value = code.data.wrapping_add(delta.wrapping_mul(i as u16));
            if code.code_type & 1 == 0 {
                if let Some(byte) = ram.get_mut(index ^ swap) {
                    *byte = value as u8;
                }
            } else if (index ^ swap) < ram.len() && ((index + 1) ^ swap) < ram.len() {
                ram[index ^ swap] = (value >> 8) as u8;
                ram[(index + 1) ^ swap] = value as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_codes_and_all_options_parse() {
        let all: BTreeMap<String, Catalog> =
            serde_json::from_slice(include_bytes!("../data/cheats.json")).unwrap();
        for (key, entries) in all {
            for (name, entry) in entries {
                if key == "36FA35EB-E85E2E36-C:45" && name == "Infinite Turbo\\Player 2" {
                    assert!(parse(&entry.data, None).is_none()); // Out of range, omitted at packaging.
                    continue;
                }
                if let Some(values) = entry.options {
                    for value in values.values() {
                        assert!(
                            parse(&entry.data, Some(value)).is_some(),
                            "{key} {name} {value}"
                        );
                    }
                } else {
                    assert!(parse(&entry.data, None).is_some(), "{key} {name}");
                }
            }
        }
    }

    #[test]
    fn missing_options_and_invalid_codes_fail_closed() {
        let catalog: Catalog = serde_json::from_str(
            r#"{"Example":{"data":["80000004 00??","81000006 1234"],"options":{"Second":"AB"}}}"#,
        )
        .unwrap();
        let mut profile = Profile::default();
        profile.selected.insert("Example".into(), None);
        assert!(decode(&profile, &catalog).is_empty());
        profile
            .selected
            .insert("Example".into(), Some("Second".into()));
        let lines = decode(&profile, &catalog);
        assert_eq!(lines[0][0].data, 0xab);
        assert_eq!(lines[0][1].data, 0x1234);
        for invalid in [
            "50000201 0000",
            "81000000 ?AAA",
            "81000000",
            "817FFFFF 0000",
            "FE000000 0000",
        ] {
            assert!(parse(&[invalid.into()], None).is_none());
        }
    }

    #[test]
    fn repeated_writes_conditions_and_button_are_independent() {
        let mut ram = [0u8; 16];
        let codes = parse(
            &[
                "50000302 0001",
                "81000000 FFFF",
                "D1000000 FFFF",
                "D0000004 0000",
                "88000006 0042",
                "D2000005 0000",
                "80000007 00FF",
                "81000010 1234",
            ]
            .map(String::from),
            None,
        )
        .unwrap();
        run(&mut ram, 3, &codes, false, true);
        assert_eq!(&ram[..8], &[0, 0, 255, 255, 255, 0, 1, 0]);
        ram[3] = 0;
        run(&mut ram, 3, &codes, true, false);
        assert_eq!(ram[5], 0);
        ram[3] = 255;
        run(&mut ram, 3, &codes, true, false);
        assert_eq!(ram[5], 0x42);
    }

    #[test]
    fn explicit_disable_overrides_legacy_without_changing_it() {
        let directory =
            std::env::temp_dir().join(format!("cartello-cheats-{}", std::process::id()));
        std::fs::create_dir(&directory).unwrap();
        let legacy = directory.join("cheats.json");
        let data = br#"{"cheats":{"game":{"Lives":null}}}"#;
        std::fs::write(&legacy, data).unwrap();
        assert!(
            profile(&directory, "game", "game.json")
                .selected
                .contains_key("Lives")
        );
        std::fs::create_dir(directory.join("Cheats")).unwrap();
        for value in [r#"{"selected":{}}"#, "broken"] {
            std::fs::write(directory.join("Cheats/game.json"), value).unwrap();
            assert!(profile(&directory, "game", "game.json").selected.is_empty());
        }
        assert_eq!(std::fs::read(legacy).unwrap(), data);
        std::fs::remove_dir_all(&directory).unwrap();
    }
}
