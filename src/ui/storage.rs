#[cfg(feature = "netplay")]
use crate::netplay;
use crate::{device, ui};
use std::io::Read;
use std::io::Write;

// Only transient writer state lives here. Never serialize retries in a game state.
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub fn replace_file(
    path: &Path,
    write: impl FnOnce(&mut std::fs::File) -> io::Result<()>,
) -> io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let previous = match path.symlink_metadata() {
        Ok(meta) if meta.is_file() && !meta.permissions().readonly() => Some(meta.permissions()),
        Ok(_) => return Err(io::ErrorKind::PermissionDenied.into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let (temp, mut file) = loop {
        let name = format!(
            ".cartello-{}-{}.tmp",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let temp = parent.join(name);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)
        {
            Ok(file) => break (temp, file),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    struct Staging(PathBuf);
    impl Drop for Staging {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let staging = Staging(temp);
    write(&mut file)?;
    if let Some(mode) = previous {
        file.set_permissions(mode)?;
    }
    file.sync_all()?;
    drop(file);
    std::fs::rename(&staging.0, path)?;
    // Some filesystems don't support syncing a directory. The rename committed.
    let _ = std::fs::File::open(parent).and_then(|dir| dir.sync_all());
    Ok(())
}

// One entry per failed destination, replaced only by a newer request for that
// same cartridge, accessory or slot. Only the serial worker touches this map.
#[derive(Default)]
pub struct Pending(std::collections::BTreeMap<PathBuf, Vec<u8>>);

impl Pending {
    pub fn save(&mut self, path: PathBuf, data: Vec<u8>) -> bool {
        if let Err(e) = replace_file(&path, |file| file.write_all(&data)) {
            eprintln!("Save was not committed: {e}");
            if self.0.is_empty() {
                println!("CARTELLO_V1 SAVE pending");
            }
            self.0.insert(path, data);
            false
        } else {
            if self.0.remove(&path).is_some() && self.0.is_empty() {
                println!("CARTELLO_V1 SAVE recovered");
            }
            true
        }
    }

    fn retry(&mut self) {
        if self.0.is_empty() {
            return;
        }
        self.0
            .retain(|path, bytes| replace_file(path, |file| file.write_all(bytes)).is_err());
        println!(
            "CARTELLO_V1 SAVE {}",
            if self.0.is_empty() {
                "recovered"
            } else {
                "pending"
            }
        );
    }
}

type WriteTask = Box<dyn FnOnce(&mut Pending) + Send>;

#[derive(Default)]
pub struct SaveWriter {
    pending: Pending,
    worker: Option<(
        std::sync::mpsc::SyncSender<WriteTask>,
        std::thread::JoinHandle<Pending>,
    )>,
}

impl SaveWriter {
    pub fn enqueue(&mut self, write: impl FnOnce(&mut Pending) + Send + 'static) {
        let (sender, _) = self.worker.get_or_insert_with(|| {
            let (sender, receiver) = std::sync::mpsc::sync_channel::<WriteTask>(4);
            let mut pending = std::mem::take(&mut self.pending);
            let thread = std::thread::spawn(move || {
                for write in receiver {
                    write(&mut pending);
                }
                pending.retry();
                pending
            });
            (sender, thread)
        });
        if let Err(error) = sender.send(Box::new(write)) {
            error.0(&mut self.pending);
        }
    }

    pub fn retry(&mut self) {
        self.enqueue(Pending::retry);
    }

    pub fn finish(&mut self) -> bool {
        if let Some((sender, thread)) = self.worker.take() {
            drop(sender);
            match thread.join() {
                Ok(pending) => self.pending = pending,
                Err(_) => {
                    println!("CARTELLO_V1 SAVE failed");
                    return false;
                }
            }
        } else {
            self.pending.retry();
        }
        self.pending.0.is_empty()
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum SaveTypes {
    Eeprom4k,
    Eeprom16k,
    Sram,
    Sram768k,
    Sram1m,
    Flash,
    Mempak,
    Sdcard,
    Romsave,
}

#[derive(Default)]
pub struct Paths {
    pub eep_file_path: std::path::PathBuf,
    pub sra_file_path: std::path::PathBuf,
    pub fla_file_path: std::path::PathBuf,
    pub pak_file_path: std::path::PathBuf,
    pub sdcard_file_path: std::path::PathBuf,
    pub romsave_file_path: std::path::PathBuf,
    pub savestate_file_path: std::path::PathBuf,
}

// Keep write_pending in the legacy wire format, even for offline restores.
#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct Save {
    pub data: Vec<u8>,
    pub write_pending: bool,
}

#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct RomSave {
    #[serde(serialize_with = "crate::savestates::serialize_sorted_map")]
    pub data: rustc_hash::FxHashMap<u32, u8>,
    pub write_pending: bool,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct Saves {
    pub eeprom: Save,
    pub sram: Save,
    pub flash: Save,
    pub mempak: Save,
    pub sdcard: Save,
    pub romsave: RomSave,
    pub write_to_disk: bool,
}

impl Save {
    fn copy_from(&mut self, other: &Save) {
        let Save {
            data,
            write_pending,
        } = other;
        self.data.clone_from(data);
        self.write_pending = *write_pending;
    }
}

impl RomSave {
    fn copy_from(&mut self, other: &RomSave) {
        let RomSave {
            data,
            write_pending,
        } = other;
        self.data.clone_from(data);
        self.write_pending = *write_pending;
    }
}

impl Saves {
    // Restore the cartridge seen by the guest, but never replay old disk writes.
    // An explicit write by the game will make that medium dirty again.
    pub fn clear_pending(&mut self) {
        self.eeprom.write_pending = false;
        self.sram.write_pending = false;
        self.flash.write_pending = false;
        self.mempak.write_pending = false;
        self.sdcard.write_pending = false;
        self.romsave.write_pending = false;
    }

    /// Copy `other` into `self`, reusing `self`'s buffers. A derived `clone_from` would
    /// allocate new ones on every savestate snapshot/load.
    pub fn copy_from(&mut self, other: &Saves) {
        // Destructure so adding a field forces this to be updated.
        let Saves {
            eeprom,
            sram,
            flash,
            mempak,
            sdcard,
            romsave,
            write_to_disk,
        } = other;
        self.eeprom.copy_from(eeprom);
        self.sram.copy_from(sram);
        self.flash.copy_from(flash);
        self.mempak.copy_from(mempak);
        self.sdcard.copy_from(sdcard);
        self.romsave.copy_from(romsave);
        self.write_to_disk = *write_to_disk;
    }
}

fn get_save_type(game_id: &str) -> Vec<SaveTypes> {
    match game_id {
        "NB7" | // Banjo-Tooie [Banjo to Kazooie no Daiboken 2 (J)]
        "NGT" | // City Tour GrandPrix - Zen Nihon GT Senshuken
        "NFU" | // Conker's Bad Fur Day
        "NCW" | // Cruis'n World
        "NCZ" | // Custom Robo V2
        "ND6" | // Densha de Go! 64
        "NDO" | // Donkey Kong 64
        "ND2" | // Doraemon 2: Nobita to Hikari no Shinden
        "N3D" | // Doraemon 3: Nobita no Machi SOS!
        "NMX" | // Excitebike 64
        "NGC" | // GT 64: Championship Edition
        "NIM" | // Ide Yosuke no Mahjong Juku
        "NNB" | // Kobe Bryant in NBA Courtside
        "NMV" | // Mario Party 3
        "NM8" | // Mario Tennis
        "NEV" | // Neon Genesis Evangelion
        "NPP" | // Parlor! Pro 64: Pachinko Jikki Simulation Game
        "NUB" | // PD Ultraman Battle Collection 64
        "NPD" | // Perfect Dark
        "NRZ" | // Ridge Racer 64
        "NR7" | // Robot Poncots 64: 7tsu no Umi no Caramel
        "NEP" | // Star Wars Episode I: Racer
        "NYS"   // Yoshi's Story
        => {
            vec![SaveTypes::Eeprom16k]
        }
        "NCC" | // Command & Conquer
        "NDA" | // Derby Stallion 64
        "NAF" | // Doubutsu no Mori
        "NJF" | // Jet Force Gemini [Star Twins (J)]
        "NKJ" | // Ken Griffey Jr.'s Slugfest
        "NZS" | // Legend of Zelda: Majora's Mask [Zelda no Densetsu - Mujura no Kamen (J)]
        "NM6" | // Mega Man 64
        "NCK" | // NBA Courtside 2 featuring Kobe Bryant
        "NMQ" | // Paper Mario
        "NPN" | // Pokemon Puzzle League
        "NPF" | // Pokemon Snap [Pocket Monsters Snap (J)]
        "NPO" | // Pokemon Stadium
        "CP2" | // Pocket Monsters Stadium 2 (J)
        "NP3" | // Pokemon Stadium 2 [Pocket Monsters Stadium - Kin Gin (J)]
        "NRH" | // Rockman Dash - Hagane no Boukenshin (J)
        "NSQ" | // StarCraft 64
        "NT9" | // Tigger's Honey Hunt
        "NW4" | // WWF No Mercy
        "NDP"   // Dinosaur Planet (Unlicensed)
        =>{
            vec![SaveTypes::Flash]
        }
        "CDZ" // Dezaemon 3D
        => {vec![SaveTypes::Sram768k]}
        "NPQ" // Powerpuff Girls: Chemical X Traction
        => {vec![]}
        _ => {
            vec![SaveTypes::Eeprom4k, SaveTypes::Sram]
        }
    }
}

pub fn get_game_crc(rom: &[u8]) -> String {
    let crc1 = format!(
        "{:08X}",
        u32::from_be_bytes(rom[0x10..0x14].try_into().unwrap())
    );
    let crc2 = format!(
        "{:08X}",
        u32::from_be_bytes(rom[0x14..0x18].try_into().unwrap())
    );
    let country_code = format!("{:02X}", &rom[0x3E]);

    format!("{crc1}-{crc2}-C:{country_code}")
}

pub fn get_game_name(rom: &[u8]) -> String {
    let header_value = std::str::from_utf8(&rom[0x20..0x34]);
    if let Ok(header_value) = header_value {
        let re = regex::Regex::new(r"[^a-zA-Z0-9_ -]").unwrap();
        re.replace_all(header_value, "").trim().replace('\0', "")
    } else {
        String::new()
    }
}

pub fn init(ui: &mut ui::Ui, rom: &[u8]) -> io::Result<()> {
    ui.storage.save_type = if &rom[0x3C..0x3E] == b"ED" {
        match rom[0x3F] >> 4 {
            0 => vec![],
            1 => vec![SaveTypes::Eeprom4k],
            2 => vec![SaveTypes::Eeprom16k],
            3 => vec![SaveTypes::Sram],
            4 => vec![SaveTypes::Sram768k],
            5 => vec![SaveTypes::Flash],
            6 => vec![SaveTypes::Sram1m],
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Unsupported cartridge save type",
                ));
            }
        }
    } else {
        get_save_type(&ui.game_id)
    };

    let saves_path = ui.dirs.data_dir.join("saves");

    let states_path = ui.dirs.data_dir.join("states");

    let game_name = get_game_name(rom);

    let prefix = if game_name.is_empty() {
        &ui.game_id
    } else {
        &game_name
    };

    ui.storage.paths.eep_file_path.clone_from(&saves_path);
    ui.storage
        .paths
        .eep_file_path
        .push(format!("{}-{}.eep", prefix, ui.game_hash));

    ui.storage.paths.sra_file_path.clone_from(&saves_path);
    ui.storage
        .paths
        .sra_file_path
        .push(format!("{}-{}.sra", prefix, ui.game_hash));

    ui.storage.paths.fla_file_path.clone_from(&saves_path);
    ui.storage
        .paths
        .fla_file_path
        .push(format!("{}-{}.fla", prefix, ui.game_hash));

    ui.storage.paths.pak_file_path.clone_from(&saves_path);
    ui.storage
        .paths
        .pak_file_path
        .push(format!("{}-{}.mpk", prefix, ui.game_hash));

    ui.storage.paths.sdcard_file_path.clone_from(&saves_path);
    ui.storage
        .paths
        .sdcard_file_path
        .push(format!("{}-{}.img", prefix, ui.game_hash));

    ui.storage.paths.romsave_file_path.clone_from(&saves_path);
    ui.storage
        .paths
        .romsave_file_path
        .push(format!("{}-{}.romsave", prefix, ui.game_hash));

    ui.storage
        .paths
        .savestate_file_path
        .clone_from(&states_path);
    ui.storage.paths.savestate_file_path.push(format!(
        "{}-{}.state{}",
        prefix, ui.game_hash, ui.storage.save_state_slot
    ));
    Ok(())
}

fn previous(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    match std::fs::File::open(path) {
        Ok(file) => crate::device::bounded_read(file, limit),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

pub fn load_saves(device: &mut device::Device) -> io::Result<()> {
    let owns_saves = device.owns_saves();
    let ui = &mut device.ui;
    let cic_seed = device.cart.cic_seed;
    if owns_saves {
        // Don't treat unreadable saves as first boot and later replace them with blanks.
        let paths = &ui.storage.paths;
        let saves = &mut ui.storage.saves;
        saves.eeprom.data = previous(&paths.eep_file_path, 1024 * 1024)?;
        saves.sram.data = previous(&paths.sra_file_path, 1024 * 1024)?;
        saves.flash.data = previous(&paths.fla_file_path, 1024 * 1024)?;
        saves.mempak.data = previous(&paths.pak_file_path, 1024 * 1024)?;
        saves.sdcard.data = previous(&paths.sdcard_file_path, 256 * 1024 * 1024)?;
        if device::cart::rom::romsave_persists(cic_seed)
            && let bytes = previous(&paths.romsave_file_path, 256 * 1024 * 1024)?
            && !bytes.is_empty()
        {
            saves.romsave.data = postcard::from_bytes(&bytes).map_err(io::Error::other)?;
        }
    }

    #[cfg(feature = "netplay")]
    if let Some(netplay) = &mut device.netplay {
        if netplay.player_number == 0 {
            netplay::send_save(netplay, "eep", &ui.storage.saves.eeprom.data);
            netplay::send_save(netplay, "sra", &ui.storage.saves.sram.data);
            netplay::send_save(netplay, "fla", &ui.storage.saves.flash.data);
            netplay::send_save(netplay, "mpk", &ui.storage.saves.mempak.data);

            let mut compressed_sd = Vec::new();
            if !ui.storage.saves.sdcard.data.is_empty()
                && let Ok(file_data) = compress_file(&[(&ui.storage.saves.sdcard.data, "save")])
            {
                compressed_sd = file_data;
            }
            netplay::send_save(netplay, "img", &compressed_sd);

            let mut compressed_romsave = Vec::new();
            if !ui.storage.saves.romsave.data.is_empty()
                && let Ok(file_data) = postcard::to_stdvec(&ui.storage.saves.romsave.data)
                && let Ok(compressed_file_data) = compress_file(&[(&file_data, "save")])
            {
                compressed_romsave = compressed_file_data;
            }
            netplay::send_save(netplay, "rom", &compressed_romsave);
        } else {
            netplay::receive_save(netplay, "eep", &mut ui.storage.saves.eeprom.data);
            netplay::receive_save(netplay, "sra", &mut ui.storage.saves.sram.data);
            netplay::receive_save(netplay, "fla", &mut ui.storage.saves.flash.data);
            netplay::receive_save(netplay, "mpk", &mut ui.storage.saves.mempak.data);

            let mut compressed_sd = Vec::new();
            netplay::receive_save(netplay, "img", &mut compressed_sd);
            if !compressed_sd.is_empty()
                && let Ok(file_data) = decompress_file(&compressed_sd, "save")
            {
                ui.storage.saves.sdcard.data = file_data;
            }

            let mut compressed_romsave = Vec::new();
            netplay::receive_save(netplay, "rom", &mut compressed_romsave);
            if !compressed_romsave.is_empty()
                && let Ok(romsave_bytes) = decompress_file(&compressed_romsave, "save")
                && let Ok(romsave_data) = postcard::from_bytes(&romsave_bytes)
            {
                ui.storage.saves.romsave.data = romsave_data;
            }
        }
    }
    Ok(())
}

pub fn format_saves(device: &mut device::Device) {
    device::cart::format_eeprom(device);
    device::cart::sram::format_sram(device);
    device::cart::sram::format_flash(device);
    device::controller::mempak::format_mempak(device);
}

#[cfg(feature = "netplay")]
fn decompress_file(input: &[u8], name: &str) -> Result<Vec<u8>, zip::result::ZipError> {
    let mut bytes = Vec::new();
    decompress_into(input, name, &mut bytes)?;
    Ok(bytes)
}

pub fn decompress_into(
    input: &[u8],
    name: &str,
    bytes: &mut Vec<u8>,
) -> Result<(), zip::result::ZipError> {
    let mut archive = zip::ZipArchive::new(io::Cursor::new(input))?;
    if archive.len() > 16 {
        return Err(zip::result::ZipError::FileNotFound);
    }
    let file = archive.by_name(name)?;
    let limit = match name {
        "rdp_state" | "ra_state" => 64,
        "device" => 384,
        _ => 256,
    } * 1024
        * 1024;
    let size = file.size();
    if size > limit {
        return Err(io::Error::from(io::ErrorKind::InvalidData).into());
    }
    bytes.clear();
    file.take(size + 1).read_to_end(bytes)?;
    if size != bytes.len() as u64 {
        return Err(io::Error::from(io::ErrorKind::InvalidData).into());
    }
    Ok(())
}

pub fn compress_file(data: &[(&[u8], &str)]) -> Result<Vec<u8>, zip::result::ZipError> {
    let mut compressed_file = Vec::new();
    {
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(&mut compressed_file));
        for item in data {
            writer.start_file(
                item.1,
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Zstd)
                    .compression_level(Some(1)),
            )?;
            writer.write_all(item.0)?;
        }
        writer.finish()?;
    }
    Ok(compressed_file)
}

fn writeback_sdcard(device: &mut device::Device) -> bool {
    let sram_size = device::cart::sram::sram_size(device);
    let storage = &mut device.ui.storage;
    let saves = &mut storage.saves;
    let (medium, length) = if saves.eeprom.write_pending {
        let size = if storage.save_type.contains(&SaveTypes::Eeprom4k) {
            512
        } else {
            2048
        };
        (&mut saves.eeprom, size)
    } else if saves.sram.write_pending {
        (&mut saves.sram, sram_size)
    } else if saves.flash.write_pending {
        (&mut saves.flash, device::cart::sram::FLASHRAM_SIZE)
    } else {
        return true;
    };

    // A truncated image or an incomplete sector table must never leave the
    // first half of a save on the card. Validate everything before copying.
    let card = &mut saves.sdcard;
    let Some(sectors) = device.cart.sc64.writeback_sector.get(..length / 512) else {
        return false;
    };
    if medium.data.len() < length || sectors.iter().any(|&s| s as usize >= card.data.len() / 512) {
        return false;
    }
    for (&sector, bytes) in sectors.iter().zip(medium.data.as_chunks::<512>().0) {
        let offset = sector as usize * 512;
        card.data[offset..offset + 512].copy_from_slice(bytes);
    }
    medium.write_pending = false;
    card.write_pending = true;
    true
}

fn write_saves(device: &mut device::Device) -> bool {
    let mut valid = true;
    if device.owns_saves() {
        if device.ui.storage.saves.write_to_disk {
            if device.ui.storage.saves.eeprom.write_pending {
                write_save(&mut device.ui, SaveTypes::Eeprom16k)
            }
            if device.ui.storage.saves.sram.write_pending {
                write_save(&mut device.ui, SaveTypes::Sram)
            }
            if device.ui.storage.saves.flash.write_pending {
                write_save(&mut device.ui, SaveTypes::Flash)
            }
            if device.ui.storage.saves.romsave.write_pending {
                write_save(&mut device.ui, SaveTypes::Romsave)
            }
        } else {
            valid = writeback_sdcard(device);
        }
        if device.ui.storage.saves.mempak.write_pending {
            write_save(&mut device.ui, SaveTypes::Mempak)
        }
        if device.ui.storage.saves.sdcard.write_pending {
            write_save(&mut device.ui, SaveTypes::Sdcard)
        }
    }
    valid
}

/// Commit dirty media as well as work already queued on the writer.
pub fn flush_saves(device: &mut device::Device) -> bool {
    let valid = write_saves(device);
    device.ui.storage.writer.finish() && valid
}

pub fn save_event(device: &mut device::Device) {
    if !write_saves(device) {
        println!("CARTELLO_V1 SAVE failed");
    }
}

pub fn schedule_save(device: &mut device::Device, save_type: SaveTypes) {
    match save_type {
        SaveTypes::Eeprom4k | SaveTypes::Eeprom16k => {
            device.ui.storage.saves.eeprom.write_pending = true;
        }
        SaveTypes::Sram | SaveTypes::Sram768k | SaveTypes::Sram1m => {
            device.ui.storage.saves.sram.write_pending = true;
        }
        SaveTypes::Flash => {
            device.ui.storage.saves.flash.write_pending = true;
        }
        SaveTypes::Mempak => {
            device.ui.storage.saves.mempak.write_pending = true;
        }
        SaveTypes::Sdcard => {
            device.ui.storage.saves.sdcard.write_pending = true;
        }
        SaveTypes::Romsave => {
            if !device::cart::rom::romsave_persists(device.cart.cic_seed) {
                return;
            }
            device.ui.storage.saves.romsave.write_pending = true;
        }
    }
    // Bound the dirty interval even when a game writes every field.
    if device::events::get_event(device, device::events::EVENT_TYPE_SAVE).is_none() {
        device::events::create_event(
            device,
            device::events::EVENT_TYPE_SAVE,
            device.cpu.clock_rate,
        );
    }
}

fn write_save(ui: &mut ui::Ui, save_type: SaveTypes) {
    let save_path: std::path::PathBuf;
    let save_data: Vec<u8>;
    match save_type {
        SaveTypes::Eeprom4k | SaveTypes::Eeprom16k => {
            save_path = ui.storage.paths.eep_file_path.clone();
            save_data = ui.storage.saves.eeprom.data.clone();
            ui.storage.saves.eeprom.write_pending = false;
        }
        SaveTypes::Sram | SaveTypes::Sram768k | SaveTypes::Sram1m => {
            save_path = ui.storage.paths.sra_file_path.clone();
            save_data = ui.storage.saves.sram.data.clone();
            ui.storage.saves.sram.write_pending = false;
        }
        SaveTypes::Flash => {
            save_path = ui.storage.paths.fla_file_path.clone();
            save_data = ui.storage.saves.flash.data.clone();
            ui.storage.saves.flash.write_pending = false;
        }
        SaveTypes::Mempak => {
            save_path = ui.storage.paths.pak_file_path.clone();
            save_data = ui.storage.saves.mempak.data.clone();
            ui.storage.saves.mempak.write_pending = false;
        }
        SaveTypes::Sdcard => {
            save_path = ui.storage.paths.sdcard_file_path.clone();
            save_data = ui.storage.saves.sdcard.data.clone();
            ui.storage.saves.sdcard.write_pending = false;
        }
        SaveTypes::Romsave => {
            save_path = ui.storage.paths.romsave_file_path.clone();
            if let Ok(rom_save) = postcard::to_stdvec(&ui.storage.saves.romsave.data) {
                save_data = rom_save;
                ui.storage.saves.romsave.write_pending = false;
            } else {
                println!("CARTELLO_V1 SAVE failed");
                return;
            };
        }
    }
    let show_message = ui.apple.is_some();
    ui.storage.writer.enqueue(move |pending| {
        if !pending.save(save_path, save_data) && show_message {
            ui::video::onscreen_message(
                "Save pending. Check disk space, then use Game > Retry Failed Saves.",
                ui::video::MESSAGE_LENGTH_MESSAGE_SHORT,
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh_save_device(dir: &Path) -> Box<device::Device> {
        let mut d = device::Device::new(false);
        d.cpu.clock_rate = 1000;
        d.ui.dirs.data_dir = dir.into();
        d.ui.storage.saves.write_to_disk = true;
        d.ui.game_id = "NTE".into();
        std::fs::create_dir_all(dir.join("saves")).unwrap();
        init(&mut d.ui, &[0; 64]).unwrap();
        format_saves(&mut d);
        d
    }

    #[test]
    fn continuous_writes_keep_first_deadline() {
        let mut d = device::Device::new(false);
        d.cpu.clock_rate = 1000;
        schedule_save(&mut d, SaveTypes::Eeprom4k);
        d.cpu.cop0.regs[device::cop0::COP0_COUNT_REG] = 999;
        schedule_save(&mut d, SaveTypes::Mempak);
        assert_eq!(d.cpu.events[device::events::EVENT_TYPE_SAVE].count, 1000);
        assert!(d.ui.storage.saves.eeprom.write_pending && d.ui.storage.saves.mempak.write_pending);
    }

    #[test]
    fn immediate_load_preserves_recent_cartridge_writes() {
        let dir = sandbox("load");
        let mut d = fresh_save_device(&dir);
        let path = d.ui.storage.paths.eep_file_path.clone();
        std::fs::write(&path, [1; 512]).unwrap();
        d.ui.storage.saves.eeprom.data[0] = 92;
        schedule_save(&mut d, SaveTypes::Eeprom4k);
        // Even a missing state must leave the cartridge write safely on disk.
        assert!(!crate::savestates::load_savestate(&mut d, false, None));
        let saved = std::fs::read(path).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(saved[0], 92);
    }

    fn sandbox(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cartello-{label}-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn missing_volume_blocks_rewind_and_retries_only_the_latest_bytes() {
        let dir = sandbox("disconnect");
        let mut d = fresh_save_device(&dir);
        let path = d.ui.storage.paths.eep_file_path.clone();
        std::fs::write(&path, [1; 512]).unwrap();
        let mounted = dir.join("saves");
        let detached = dir.join("offline");
        std::fs::rename(&mounted, &detached).unwrap();
        for value in [2, 3] {
            d.ui.storage.saves.eeprom.data[0] = value;
            schedule_save(&mut d, SaveTypes::Eeprom4k);
            assert!(!crate::savestates::load_savestate(&mut d, true, None));
            assert_eq!(d.ui.storage.writer.pending.0[&path][0], value);
            assert_eq!(d.ui.storage.saves.eeprom.data[0], value);
        }
        std::fs::rename(detached, mounted).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), [1; 512]);
        d.ui.storage.writer.retry();
        assert!(flush_saves(&mut d));
        assert_eq!(std::fs::read(path).unwrap()[0], 3);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn interrupted_staging_preserves_the_previous_slot() {
        const CHILD: &str = "CARTELLO_TEST_STAGING_CHILD";
        if let Some(temp) = std::env::var_os(CHILD) {
            let dir = PathBuf::from(temp);
            assert_eq!(dir.parent(), Some(std::env::temp_dir().as_path()));
            let slot = dir.join("fixture.state0");
            assert_eq!(std::fs::read(&slot).unwrap(), b"known good");
            replace_file(&slot, |file| {
                file.write_all(b"partial")?;
                file.sync_all()?;
                // Exit without running destructors or renaming the staging file.
                std::process::exit(73);
            })
            .unwrap();
            unreachable!();
        }
        let dir = sandbox("interrupted");
        let slot = dir.join("fixture.state0");
        std::fs::write(&slot, b"known good").unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "ui::storage::tests::interrupted_staging_preserves_the_previous_slot",
            ])
            .env(CHILD, &dir)
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(73));
        assert_eq!(std::fs::read(&slot).unwrap(), b"known good");
        replace_file(&slot, |file| file.write_all(b"new complete state")).unwrap();
        assert_eq!(std::fs::read(&slot).unwrap(), b"new complete state");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn cartridge_and_accessory_writes_survive_reopen() {
        use SaveTypes::*;
        fn medium<'a>(saves: &'a mut Saves, kind: &SaveTypes) -> &'a mut Save {
            match kind {
                Eeprom4k | Eeprom16k => &mut saves.eeprom,
                Flash => &mut saves.flash,
                _ => &mut saves.sram,
            }
        }
        for (kind, size) in [
            (Eeprom4k, 512),
            (Eeprom16k, 2048),
            (Sram, 32768),
            (Sram768k, 98304),
            (Sram1m, 131072),
            (Flash, 131072),
        ] {
            let dir = sandbox("media");
            let mut d = fresh_save_device(&dir);
            d.cart.cic_seed = 0xdd;
            d.ui.storage.save_type = vec![kind];
            format_saves(&mut d);
            let storage = &mut d.ui.storage;
            let media = medium(&mut storage.saves, &storage.save_type[0]);
            media.data[..size].fill(0x5a);
            let expected_bytes = media.data.clone();
            for (i, pak) in storage
                .saves
                .mempak
                .data
                .as_chunks_mut::<32768>()
                .0
                .iter_mut()
                .enumerate()
            {
                pak[32767] = i as u8 + 10;
            }
            storage.saves.sdcard.data = vec![0xab; 1024];
            storage.saves.romsave.data.insert(4, 28);
            let cart_type = storage.save_type[0];
            for kind in [cart_type, Mempak, Sdcard, Romsave] {
                schedule_save(&mut d, kind);
            }
            save_event(&mut d);
            assert!(d.ui.storage.writer.finish());
            let mut reopened = fresh_save_device(&dir);
            reopened.cart.cic_seed = 0xdd;
            load_saves(&mut reopened).unwrap();
            let actual = &mut reopened.ui.storage.saves;
            let expected = &d.ui.storage.saves;
            let restored = medium(actual, &cart_type);
            assert_eq!(restored.data, expected_bytes);
            assert_eq!(actual.mempak.data, expected.mempak.data);
            assert_eq!(actual.sdcard.data, expected.sdcard.data);
            assert_eq!(actual.romsave.data, expected.romsave.data);
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn transfer_pak_preserves_ram_and_both_clock_trailer_sizes() {
        use device::controller::gbcart;
        let dir = sandbox("transfer");
        let path = dir.join("transfer.ram");
        let mut rom = [0; 0x150];
        rom[0x147] = 0x10;
        rom[0x149] = 2;
        let mut cart = gbcart::GbCart::default();
        gbcart::init(&mut cart, &rom, &[0x42; 8192]);
        cart.rtc_regs = [20, 12, 9, 65, 0x40]; // halted
        cart.rtc_regs_latch = [5, 8, 9, 65, 0x40];
        gbcart::save(&mut cart, 0, &path.to_str().unwrap().to_owned());
        let bytes = std::fs::read(path).unwrap();
        assert_eq!(bytes.len(), 8192 + 48);
        for len in [8192 + 44, 8192 + 48] {
            let mut restored = gbcart::GbCart::default();
            gbcart::init(&mut restored, &rom, &bytes[..len]);
            assert_eq!(restored.ram, cart.ram);
            assert_eq!(restored.rtc_regs, cart.rtc_regs);
            assert_eq!(restored.rtc_regs_latch, cart.rtc_regs_latch);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failed_replacement_and_retry_keep_the_last_good_bytes() {
        use std::fs;
        let dir = std::env::temp_dir().join(format!(
            "cartello-write-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let mut writer = SaveWriter::default();
        for extension in ["mpk", "eep", "sra", "fla", "state0", "romsave", "img"] {
            let path = dir.join(format!("fixture.{extension}"));
            fs::write(&path, b"previous").unwrap();
            for code in [io::ErrorKind::StorageFull, io::ErrorKind::Interrupted] {
                let result = replace_file(&path, |file| {
                    file.write_all(b"partial")?;
                    Err(code.into())
                });
                assert_eq!(result.unwrap_err().kind(), code);
                assert_eq!(fs::read(&path).unwrap(), b"previous");
                assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
            }
            let original = path.metadata().unwrap().permissions();
            let mut readonly = original.clone();
            readonly.set_readonly(true);
            fs::set_permissions(&path, readonly).unwrap();
            for n in 1..=3 {
                let p = path.clone();
                writer.enqueue(move |pending| {
                    assert!(!pending.save(p, vec![n]));
                });
            }
            assert!(!writer.finish());
            assert_eq!(fs::read(&path).unwrap(), b"previous");
            fs::set_permissions(&path, original).unwrap();
            writer.retry();
            assert!(writer.finish());
            assert_eq!(fs::read(&path).unwrap(), [3]);
            fs::remove_file(path).unwrap();
        }
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn invalid_writeback_sectors_leave_the_entire_card_unchanged() {
        let dir = sandbox("sectors");
        let mut d = fresh_save_device(&dir);
        d.ui.storage.save_type = vec![SaveTypes::Eeprom16k];
        d.ui.storage.saves.write_to_disk = false;
        d.ui.storage.saves.sdcard.data = vec![0x44; 2048];
        for (i, chunk) in
            d.ui.storage
                .saves
                .eeprom
                .data
                .as_chunks_mut::<512>()
                .0
                .iter_mut()
                .enumerate()
        {
            chunk.fill(i as u8);
        }
        schedule_save(&mut d, SaveTypes::Eeprom16k);
        d.cart.sc64.writeback_sector = vec![1, 2, 3, u32::MAX];
        assert!(!flush_saves(&mut d));
        assert_eq!(d.ui.storage.saves.sdcard.data, [0x44; 2048]);
        assert!(d.ui.storage.saves.eeprom.write_pending);
        assert!(!d.ui.storage.paths.sdcard_file_path.exists());
        d.cart.sc64.writeback_sector[3] = 0;
        assert!(flush_saves(&mut d));
        let disk = std::fs::read(&d.ui.storage.paths.sdcard_file_path).unwrap();
        for (chunk, expected) in disk.as_chunks::<512>().0.iter().zip([3, 0, 1, 2]) {
            assert_eq!(*chunk, [expected; 512]);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn sc64_filesystem_round_trip_without_chrono() {
        let mut disk = vec![0; device::cart::sc64::SDCARD_SIZE];
        fatfs::format_volume(
            io::Cursor::new(&mut disk),
            fatfs::FormatVolumeOptions::new(),
        )
        .unwrap();
        {
            let fs = fatfs::FileSystem::new(io::Cursor::new(&mut disk), fatfs::FsOptions::new())
                .unwrap();
            fs.root_dir()
                .create_file("SAVE.BIN")
                .unwrap()
                .write_all(b"SC64")
                .unwrap();
            fs.unmount().unwrap();
        }
        let fs =
            fatfs::FileSystem::new(io::Cursor::new(&mut disk), fatfs::FsOptions::new()).unwrap();
        let mut content = vec![];
        fs.root_dir()
            .open_file("SAVE.BIN")
            .unwrap()
            .read_to_end(&mut content)
            .unwrap();
        assert_eq!(content, b"SC64");
        let entry = fs.root_dir().iter().next().unwrap().unwrap();
        assert_eq!(entry.modified().date.year, 1980);
    }

    #[test]
    fn pending_writes_finish_in_order_before_exit() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut writer = SaveWriter::default();
        for n in 0..10 {
            let sender = tx.clone();
            writer.enqueue(move |_| sender.send(n).unwrap());
        }
        writer.finish();
        assert_eq!(
            rx.try_iter().collect::<Vec<_>>(),
            (0..10).collect::<Vec<_>>()
        );
    }

    #[test]
    fn cartridge_saves_keep_their_postcard_layout() {
        // Each byte vector is followed by its write-pending flag. The map and
        // write-to-disk flag follow the five cartridge/accessory payloads.
        let legacy = [1, 1, 0, 1, 2, 0, 1, 3, 0, 1, 4, 0, 1, 5, 0, 1, 6, 7, 0, 1];
        let saves: Saves = postcard::from_bytes(&legacy).unwrap();
        assert_eq!(saves.eeprom.data, [1]);
        assert_eq!(saves.sram.data, [2]);
        assert_eq!(saves.flash.data, [3]);
        assert_eq!(saves.mempak.data, [4]);
        assert_eq!(saves.sdcard.data, [5]);
        assert_eq!(saves.romsave.data[&6], 7);
        assert!(saves.write_to_disk);
        assert_eq!(postcard::to_stdvec(&saves).unwrap(), legacy);
    }
}
