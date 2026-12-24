//! Read only the legacy fields the native player still consumes. SwiftUI owns
//! preferences. Never rewrite a user's config or cheat selections when loading them.
use serde::Deserialize;
use std::path::Path;

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Input {
    pub controller_enabled: [bool; 4],
    pub transfer_pak: [bool; 4],
    pub gb_rom_path: [String; 4],
    pub gb_ram_path: [String; 4],
    pub emulate_vru: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Video {
    pub upscale: u32,
    pub ssaa: bool,
    pub integer_scaling: bool,
    pub fullscreen: bool,
    pub widescreen: bool,
    pub vsync: bool,
    pub crt: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Emulation {
    pub overclock: bool,
    pub disable_expansion_pak: bool,
    #[cfg(feature = "dev-usb")]
    pub usb: bool,
    pub rewind: bool,
}

#[derive(Default, Deserialize)]
struct Cheats {
    cheats: rustc_hash::FxHashMap<String, rustc_hash::FxHashMap<String, Option<String>>>,
}

pub fn selected_cheats(
    directory: &Path,
    crc: &str,
) -> rustc_hash::FxHashMap<String, Option<String>> {
    std::fs::read(directory.join("cheats.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Cheats>(&bytes).ok())
        .and_then(|mut settings| settings.cheats.remove(crc))
        .unwrap_or_default()
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Config {
    pub input: Input,
    pub video: Video,
    pub emulation: Emulation,
}

impl Config {
    pub fn load(directory: &Path) -> Self {
        let Ok(bytes) = std::fs::read(directory.join("config.json")) else {
            return Self::default();
        };
        serde_json::from_slice(&bytes).unwrap_or_else(|_| {
            // An older video or emulation schema must not disable Transfer Pak saves.
            let input = serde_json::from_slice::<serde_json::Value>(&bytes)
                .ok()
                .and_then(|mut data| serde_json::from_value(data.get_mut("input")?.take()).ok())
                .unwrap_or_default();
            Self {
                input,
                ..Self::default()
            }
        })
    }
}

#[cfg(test)]
#[test]
fn legacy_settings_preserve_transfer_pak_and_expansion_options() {
    let legacy = br#"{
        "input":{"input_profiles":{},"transfer_pak":[true,false,false,false],
          "gb_rom_path":["cart","","",""],"gb_ram_path":["save","","",""]},
        "emulation":{"disable_expansion_pak":true},"ui":{"recent_roms":[]}
    }"#;
    let config: Config = serde_json::from_slice(legacy).unwrap();
    assert!(config.input.transfer_pak[0]);
    assert_eq!(config.input.gb_ram_path[0], "save");
    assert_eq!(config.input.gb_rom_path[0], "cart");
    assert!(config.emulation.disable_expansion_pak);
}
