#[cfg(feature = "achievements")]
use crate::retroachievements;
use crate::{cheats, device, ui};
use device::__m128i;
use serde::de::{Deserialize, Deserializer, SeqAccess, Visitor};
use serde::ser::{Serialize, SerializeSeq, Serializer};

struct M128iArrayVisitor<const N: usize>;

impl<'de, const N: usize> Visitor<'de> for M128iArrayVisitor<N> {
    type Value = [__m128i; N];

    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        formatter.write_str(&format!("an array of {N} 128-bit integers"))
    }

    fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let mut arr: [__m128i; N] = [device::zero_m128i(); N];
        for (index, item) in arr.iter_mut().enumerate() {
            match seq.next_element::<u128>()? {
                Some(value) => *item = unsafe { std::mem::transmute::<u128, __m128i>(value) },
                None => return Err(serde::de::Error::invalid_length(index, &self)),
            }
        }
        Ok(arr)
    }
}

pub fn deserialize_m128i_array<'de, D, const N: usize>(
    deserializer: D,
) -> Result<[__m128i; N], D::Error>
where
    D: serde::Deserializer<'de>,
{
    deserializer.deserialize_seq(M128iArrayVisitor)
}

pub fn serialize_m128i<S>(data: &__m128i, serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    let bytes: u128 = unsafe { std::mem::transmute(*data) };
    bytes.serialize(serializer)
}

pub fn deserialize_m128i<'de, D>(deserializer: D) -> Result<__m128i, D::Error>
where
    D: Deserializer<'de>,
{
    let bytes = u128::deserialize(deserializer)?;
    Ok(unsafe { std::mem::transmute::<u128, __m128i>(bytes) })
}

/// Serialize an `FxHashMap` in sorted-key order so the output is deterministic regardless
/// of the insertion history of modified cartridge bytes.
pub fn serialize_sorted_map<S, K, V>(
    map: &rustc_hash::FxHashMap<K, V>,
    serializer: S,
) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
    K: serde::Serialize + Ord,
    V: serde::Serialize,
{
    use serde::ser::SerializeMap;
    let mut entries: Vec<(&K, &V)> = map.iter().collect();
    entries.sort_by(|a, b| a.0.cmp(b.0));
    let mut map_ser = serializer.serialize_map(Some(entries.len()))?;
    for (k, v) in entries {
        map_ser.serialize_entry(k, v)?;
    }
    map_ser.end()
}

pub fn serialize_m128i_array<S>(value: &[__m128i], serializer: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    let mut seq = serializer.serialize_seq(Some(value.len()))?;

    for item in value {
        let bytes: u128 = unsafe { std::mem::transmute(*item) };
        seq.serialize_element(&bytes)?;
    }

    seq.end()
}

#[derive(Default)]
pub struct Savestate {
    // Opaque progress from an existing state must survive a save or rewind
    // when the achievements service is absent or inactive.
    preserved_progress: Vec<u8>,
    // A single spare snapshot shared with the serial writer. Take ownership
    // before use so compression cannot race the next capture or load.
    spare: std::sync::Arc<std::sync::Mutex<Option<SavestateData>>>,
    pub save_state: bool,
    pub load_state: bool,
    pub load_rewind: bool,
    pub last_rewind_saved: f64,
    pub rewind_pool: std::collections::BTreeMap<i32, SavestateData>,
}

impl Savestate {
    fn take_spare(&self) -> SavestateData {
        self.spare
            .lock()
            .unwrap()
            .take()
            .unwrap_or_else(SavestateData::new)
    }

    fn capture_progress(&self, output: &mut Vec<u8>) {
        #[cfg(feature = "achievements")]
        {
            let size = retroachievements::state_size();
            if size != 0 {
                output.resize(size, 0);
                retroachievements::save_state(output.as_mut_ptr(), size);
                return;
            }
        }
        output.clone_from(&self.preserved_progress);
    }

    fn restore_progress(&mut self, data: &[u8]) {
        self.preserved_progress.clear();
        self.preserved_progress.extend_from_slice(data);
        #[cfg(feature = "achievements")]
        if retroachievements::state_size() != 0 {
            let ptr = if data.is_empty() {
                std::ptr::null()
            } else {
                data.as_ptr()
            };
            retroachievements::load_state(ptr, data.len());
        }
    }
}

const REWIND_POOL_SIZE: usize = 30;

pub struct SavestateData {
    device: Box<device::Device>,
    saves: ui::storage::Saves,
    rdp_state: Vec<u8>,
    ra_state: Vec<u8>,
    encoded: Vec<u8>,
}

impl SavestateData {
    // Decode only into an isolated snapshot. A partial or corrupt archive is
    // discarded without mutating the live device or the next capture.
    fn read_slot(&mut self, path: &std::path::Path) -> Option<()> {
        let archive =
            device::bounded_read(std::fs::File::open(path).ok()?, 512 * 1024 * 1024).ok()?;
        ui::storage::decompress_into(&archive, "device", &mut self.encoded).ok()?;
        let mut decoder = postcard::Deserializer::from_bytes(&self.encoded);
        device::Device::deserialize_in_place(&mut decoder, &mut self.device).ok()?;
        ui::storage::decompress_into(&archive, "saves", &mut self.encoded).ok()?;
        self.saves = postcard::from_bytes(&self.encoded).ok()?;
        ui::storage::decompress_into(&archive, "rdp_state", &mut self.rdp_state).ok()?;
        #[cfg(cartello_native)]
        crate::native::validate_renderer(&self.rdp_state, self.device.rdram.size)?;
        #[cfg(not(cartello_native))]
        if self.rdp_state.len() < ui::video::state_size() {
            return None;
        }
        ui::storage::decompress_into(&archive, "ra_state", &mut self.ra_state).ok()?;
        Some(())
    }

    fn recycle(self, spare: &std::sync::Mutex<Option<Self>>) {
        // Avoid keeping unusually large custom or SD-card snapshots alive.
        if self.encoded.capacity() <= 32 * 1024 * 1024
            && self.saves.sdcard.data.is_empty()
            && self.rdp_state.capacity() <= 16 * 1024 * 1024
            && self.ra_state.capacity() <= 1024 * 1024
        {
            *spare.lock().unwrap() = Some(self);
        }
    }

    fn new() -> SavestateData {
        SavestateData {
            device: device::Device::new(false),
            saves: ui::storage::Saves::default(),
            rdp_state: Vec::new(),
            ra_state: Vec::new(),
            encoded: Vec::new(),
        }
    }
}

// Disk states predate non-sequential delay slots. PC - 4 must reconstruct
// the branch origin. Rewind clones the entire pipeline directly.
pub fn can_save(device: &device::Device) -> bool {
    !device::cpu::in_delay_slot(device)
        || device
            .cpu
            .branch_state
            .origin
            .is_none_or(|pc| pc.wrapping_add(4) == device.cpu.pc)
}

pub fn process_savestates(device: &mut device::Device) {
    if device.ui.savestate.save_state && !can_save(device) {
        return;
    }

    let save_rewind = if !device.online()
        && device.ui.config.emulation.rewind
        && device.vi.elapsed_time - device.ui.savestate.last_rewind_saved > 1.0
    {
        device.ui.savestate.last_rewind_saved = device.vi.elapsed_time;
        true
    } else {
        false
    };

    if device.ui.savestate.save_state || save_rewind {
        create_savestate(device, !device.ui.savestate.save_state, None);
        device.ui.savestate.save_state = false;
    } else if device.ui.savestate.load_state || device.ui.savestate.load_rewind {
        load_savestate(device, device.ui.savestate.load_rewind, None);
        device.ui.savestate.load_state = false;
        device.ui.savestate.load_rewind = false;
    }
}

pub fn create_savestate(device: &mut device::Device, rewind: bool, rewind_frame: Option<i32>) {
    capture_state(device, rewind, rewind_frame, None);
}

// The menu stays open until the serial writer reports this exact request.
// Keep ordinary saves asynchronous and share the same atomic replacement path.
pub fn save_paused(device: &mut device::Device) -> bool {
    let (send, receive) = std::sync::mpsc::channel();
    capture_state(device, false, None, Some(send));
    receive.recv().unwrap_or(false)
}

fn capture_state(
    device: &mut device::Device,
    rewind: bool,
    rewind_frame: Option<i32>,
    completion: Option<std::sync::mpsc::Sender<bool>>,
) {
    ui::video::idle();

    // Rewind snapshots reuse the buffers of the pool entry they replace or evict.
    let rewind_key = rewind.then(|| {
        let pool = &device.ui.savestate.rewind_pool;
        rewind_frame.unwrap_or_else(|| pool.keys().last().map_or(0, |key| key + 1))
    });
    let mut state = if let Some(key) = rewind_key {
        let pool = &mut device.ui.savestate.rewind_pool;
        pool.remove(&key)
            .or_else(|| {
                if pool.len() >= REWIND_POOL_SIZE {
                    pool.pop_first().map(|(_, state)| state)
                } else {
                    None
                }
            })
            .unwrap_or_else(SavestateData::new)
    } else {
        device.ui.savestate.take_spare()
    };

    state.rdp_state.resize(ui::video::state_size(), 0);
    ui::video::save_state(state.rdp_state.as_mut_ptr());

    device.ui.savestate.capture_progress(&mut state.ra_state);

    state.device.clone_state(device);
    state.saves.copy_from(&device.ui.storage.saves);

    if let Some(key) = rewind_key {
        device.ui.savestate.rewind_pool.insert(key, state);
        return;
    }

    let save_path = device.ui.storage.paths.savestate_file_path.clone();
    let save_state_slot = device.ui.storage.save_state_slot;

    let spare = device.ui.savestate.spare.clone();
    #[cfg(not(cartello_native))]
    device.ui.storage.writer.enqueue(move |pending| {
        state.encoded.clear();
        let compressed_file = if postcard::to_io(&state.device, &mut state.encoded).is_ok()
            && let Ok(saves_data) = postcard::to_stdvec(&state.saves)
            && let Ok(compressed_file) = ui::storage::compress_file(&[
                (&state.encoded, "device"),
                (&saves_data, "saves"),
                (&state.rdp_state, "rdp_state"),
                (&state.ra_state, "ra_state"),
            ]) {
            Some(compressed_file)
        } else {
            None
        };
        let error = if let Some(compressed_file) = compressed_file {
            !pending.save(save_path, compressed_file)
        } else {
            println!("CARTELLO_V1 SAVE failed");
            eprintln!("Error compressing savestate");
            true
        };

        state.recycle(&spare);
        if let Some(completion) = completion {
            let _ = completion.send(!error);
        } else if error {
            ui::video::onscreen_message(
                &format!("Failed to create savestate in slot {}", save_state_slot),
                ui::video::MESSAGE_LENGTH_MESSAGE_SHORT,
            );
        } else {
            ui::video::onscreen_message(
                &format!("Savestate created in slot {}", save_state_slot),
                ui::video::MESSAGE_LENGTH_MESSAGE_VERY_SHORT,
            );
        }
    });
}

pub fn load_savestate(
    device: &mut device::Device,
    rewind: bool,
    rewind_frame: Option<i32>,
) -> bool {
    if crate::hardcore_enabled() {
        ui::video::onscreen_message(
            "Cannot load savestate in RA hardcore mode",
            ui::video::MESSAGE_LENGTH_MESSAGE_SHORT,
        );
        return false;
    }

    let rollback = rewind && rewind_frame.is_some();
    // The state replaces cartridge RAM too. Leave the running game intact if
    // its newest writes cannot be committed. Rollback is entirely in memory.
    if !rollback && !ui::storage::flush_saves(device) {
        if device.ui.apple.is_some() {
            println!("CARTELLO_V1 LOAD failed");
        }
        return false;
    }
    let loaded = if rewind && let Some(rewind_frame) = rewind_frame {
        // Keep the entry: GGRS does not re-save the frame it rolls back to, and may
        // roll back to the same frame again (e.g. late inputs from another player).
        if let Some(state) = device.ui.savestate.rewind_pool.remove(&rewind_frame) {
            let loaded = apply_state(device, &state, false);
            device.ui.savestate.rewind_pool.insert(rewind_frame, state);
            loaded
        } else {
            false
        }
    } else if rewind {
        device
            .ui
            .savestate
            .rewind_pool
            .pop_last()
            .is_some_and(|(_, state)| apply_state(device, &state, true))
    } else {
        let mut state = device.ui.savestate.take_spare();
        let loaded = state
            .read_slot(&device.ui.storage.paths.savestate_file_path)
            .is_some()
            && apply_state(device, &state, true);
        if loaded {
            state.recycle(&device.ui.savestate.spare);
        }
        loaded
    };

    if device.ui.apple.is_some() && !rewind && !rollback {
        println!("CARTELLO_V1 LOAD {}", if loaded { "ok" } else { "failed" });
    }
    if loaded {
        if rollback {
            ui::audio::update_freq(device);
        } else {
            ui::audio::reset_game_audio(device);
        }
        if !rewind {
            // Don't rewind into the discarded timeline after a slot load.
            device.ui.savestate.rewind_pool.clear();
            ui::video::onscreen_message(
                &format!(
                    "Savestate loaded from slot {}",
                    device.ui.storage.save_state_slot
                ),
                ui::video::MESSAGE_LENGTH_MESSAGE_VERY_SHORT,
            );
        }
    } else {
        let (message, length) = if !rewind {
            (
                format!(
                    "Failed to load savestate from slot {}",
                    device.ui.storage.save_state_slot
                ),
                ui::video::MESSAGE_LENGTH_MESSAGE_VERY_SHORT,
            )
        } else if !device.online() {
            (
                "Failed to rewind".to_string(),
                ui::video::MESSAGE_LENGTH_MESSAGE_VERY_SHORT,
            )
        } else {
            (
                "Failed to rollback".to_string(),
                ui::video::MESSAGE_LENGTH_MESSAGE_SHORT,
            )
        };
        ui::video::onscreen_message(&message, length);
    }
    loaded
}

/// Restore emulator state from `state`. The ROMs are not part of the savestate and are kept.
///
/// `offline` must be false for netplay rollback loads: the state was saved after cheats
/// already ran for that frame, and re-applying them only on the peer that rolls back would
/// make its RAM diverge from peers that did not roll back.
fn apply_state(device: &mut device::Device, state: &SavestateData, offline: bool) -> bool {
    if device.rdram.size != state.device.rdram.size
        || device.rdram.mem.len() != state.device.rdram.mem.len()
    {
        return false;
    }

    #[cfg(not(cartello_native))]
    ui::video::idle();

    device.ui.savestate.last_rewind_saved = state.device.vi.elapsed_time;

    // clone_from keeps the RDRAM allocation (same size), so its address does not change.
    // Keep the serialized layout for older players. Loading or rewinding an
    // offline game must not reactivate codes the player has since disabled.
    let active = offline.then(|| std::mem::take(&mut device.cheats));
    device.clone_state(&state.device);
    // Older players cleared r0 on the next issue, after a possible save.
    device.cpu.gpr[0] = 0;
    if let Some(active) = active {
        device.cheats = active;
    }
    device.ui.storage.saves.copy_from(&state.saves);
    if offline {
        device.ui.storage.saves.clear_pending();
    }

    device::memory::init(device);
    if device.mi.regs[device::mi::MI_INIT_MODE_REG] & device::mi::MI_INIT_MODE != 0 {
        device::rdram::set_write_handler(device, device::rdram::write_mem_repeat);
    }
    device::cpu::map_instructions(device);
    device::cop0::map_instructions(device);
    device::cop1::map_instructions(device);
    device::cop2::map_instructions(device);
    device::rsp_cpu::map_instructions(device);

    let mut mem_addr = 0x1000;
    while mem_addr < 0x2000 {
        let data = u32::from_be_bytes(device.rsp.mem[mem_addr..mem_addr + 4].try_into().unwrap());
        device.rsp.cpu.instructions[(mem_addr & 0xFFF) / 4] =
            device::rsp_cpu::decode_opcode(device, data);
        mem_addr += 4;
    }

    for line_index in 0..512 {
        device::cache::decode_line(device, line_index);
    }

    device::pif::connect_pif_channels(device);

    #[cfg(cartello_native)]
    {
        device.native.restore(&state.rdp_state);
        // Only the future portion of continuous clients can consume slots.
        device::vi::refresh_clock(device);
        device::vi::reserve_video(device);
        device::ai::reserve_audio(device);
    }
    #[cfg(not(cartello_native))]
    ui::video::load_state(device, state.rdp_state.as_ptr(), state.rdp_state.len());

    device.ui.savestate.restore_progress(&state.ra_state);

    if offline && device.cheats.enabled {
        cheats::execute_cheats(device);
    }

    true
}

pub fn default_instruction() -> fn(&mut device::Device, u32) {
    device::cop0::reserved
}

pub fn default_instructions<const N: usize>() -> [fn(&mut device::Device, u32); N]
where
    [fn(&mut device::Device, u32); N]: Sized,
{
    [device::cop0::reserved; N]
}

pub fn default_memory_read()
-> [fn(&mut device::Device, u64, device::memory::AccessSize) -> u32; 0x2000] {
    [device::unmapped::read_mem; 0x2000]
}

pub fn default_memory_write() -> [fn(&mut device::Device, u64, u32, u32); 0x2000] {
    [device::unmapped::write_mem; 0x2000]
}

#[cfg(all(test, not(feature = "achievements")))]
#[test]
fn offline_state_preserves_opaque_achievement_progress() {
    let mut session = Savestate::default();
    let mut buffer = Vec::new();
    for bytes in [&[0, 0xFE, 0xFF, 0x80][..], &[42], &[]] {
        session.restore_progress(bytes);
        session.capture_progress(&mut buffer);
        assert_eq!(buffer, bytes);
    }
}

// Synchronous disk boundary for the isolated native worker. Reuse the public
// slot reader and restore path, including rebuilt caches and PIF connections.
#[cfg(cartello_native)]
pub fn native_load(d: &mut device::Device, path: &std::path::Path) -> bool {
    let mut stage = SavestateData::new();
    stage.read_slot(path).is_some()
        && device::events::get_event(&stage.device, device::events::EVENT_TYPE_DP).is_none()
        && apply_state(d, &stage, true)
}

#[cfg(cartello_native)]
pub fn native_save(d: &device::Device, path: &std::path::Path) {
    use std::io::Write;
    assert!(can_save(d));
    let mut progress = Vec::new();
    d.ui.savestate.capture_progress(&mut progress);
    let archive = ui::storage::compress_file(&[
        (&postcard::to_stdvec(d).unwrap(), "device"),
        (&postcard::to_stdvec(&d.ui.storage.saves).unwrap(), "saves"),
        (&d.native.renderer(), "rdp_state"),
        (&progress, "ra_state"),
    ])
    .unwrap();
    std::fs::File::create_new(path)
        .unwrap()
        .write_all(&archive)
        .unwrap();
}
