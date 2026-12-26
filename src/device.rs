#![allow(non_camel_case_types)]
#![allow(improper_ctypes)]

#[derive(Copy, Clone)]
#[repr(transparent)]
pub struct __m128i(std::arch::aarch64::int64x2_t);
// Single copy of the ARM compatibility bindings, also used by the NEON reference tests.
mod simd {
    use super::__m128i;
    include!(concat!(env!("OUT_DIR"), "/simd_bindings.rs"));
}
use neon::_mm_setzero_si128;

const N64_EXTENSIONS_UNCOMPRESSED: [&str; 4] = ["n64", "v64", "z64", "bin"];

use rand::{Rng, SeedableRng};

#[cfg(feature = "netplay")]
use crate::netplay;
#[cfg(feature = "achievements")]
use crate::retroachievements;
use crate::{cheats, ui};
use std::io::Read;

#[path = "compat/neon.rs"]
mod neon;

pub mod ai;
#[cfg(any(test, cartello_native))]
pub mod bus;
pub mod cache;
pub mod cart;
pub mod controller;
pub mod cop0;
pub mod cop1;
pub mod cop2;
pub mod cpu;
pub mod cpu_instructions;
pub mod events;
pub mod exceptions;
pub mod fpu_instructions;
pub mod is_viewer;
pub mod memory;
pub mod mi;
pub mod pi;
pub mod pif;
pub mod rdp;
pub mod rdram;
pub mod ri;
pub mod rsp_cpu;
pub mod rsp_interface;
pub mod rsp_su_instructions;
pub mod rsp_vu_instructions;
pub mod si;
pub mod tlb;
pub mod unmapped;
pub mod vi;

pub fn run_game(
    device: &mut Device,
    rom_contents: &[u8],
    game_settings: ui::GameSettings,
    #[cfg(feature = "achievements")] ra_config: retroachievements::RAConfig,
    #[cfg(feature = "netplay")] netplay_config: Option<netplay::NetplayConfig>,
) -> std::io::Result<()> {
    device.cpu.overclock = game_settings.overclock;
    if game_settings.disable_expansion_pak {
        device.rdram.size = 0x400000;
    }
    if let Some(slot) = game_settings.load_savestate_slot {
        device.ui.storage.save_state_slot = slot;
        device.ui.savestate.load_state = true;
    }

    cart::rom::init(device, rom_contents); // cart needs to come before rdram
    ui::storage::init(&mut device.ui, &device.cart.rom)?;

    // rdram pointer is shared with parallel-rdp and retroachievements
    rdram::init(device)?;

    #[cfg(feature = "netplay")]
    let online = netplay_config.is_some();
    #[cfg(not(feature = "netplay"))]
    let online = false;
    ui::video::init(device, online)?;
    println!("CARTELLO_V1 RUNNING");
    ui::audio::init(device);
    ui::input::init(&mut device.ui);

    #[cfg(feature = "netplay")]
    // must be after video init
    if let Some(netplay_config) = &netplay_config {
        device.netplay = netplay::init(
            device,
            netplay_config,
            cart::rom::is_system_pal(rom_contents),
        );
        if device.netplay.is_none() {
            ui::audio::close(&mut device.ui);
            ui::video::close(&device.ui);
            return Ok(());
        }
    }

    init_rng_rtc(device, game_settings.rng_seed);
    if device.ui.apple.is_some() && ui::apple::test_root().is_some() {
        device.cart.rtc_timestamp = 1_700_000_000;
    }

    // must be after video init
    #[cfg(feature = "achievements")]
    let (discord_watch_tx, discord_handle) = if ra_config.enabled && !device.online() {
        retroachievements::load_game(rom_contents, rom_contents.len(), ra_config.rich_presence)
    } else {
        (None, None)
    };

    mi::init(device);
    pif::init(device);
    if pif::vru_enabled(device) {
        controller::vru::init(device);
    }
    memory::init(device);
    cache::init(device);
    rsp_interface::init(device);
    rdp::init(device);
    cpu::init(device);
    vi::init(device);

    ui::storage::load_saves(device).inspect_err(|_| println!("CARTELLO_V1 ERROR save-read"))?;
    ui::storage::format_saves(device);

    if !online && !crate::hardcore_enabled() {
        cheats::init(device, &ui::storage::get_game_crc(rom_contents));
    }

    cpu::run(device);
    if device.ui.apple.is_some() && ui::apple::test_root().is_some() {
        println!(
            "CARTELLO_V1 AUDIO_EMPTY {}",
            device.ui.audio.starvation_count
        );
        if let Some(stats) = &device.ui.audio.queue_stats {
            println!(
                "CARTELLO_V1 AUDIO_QUEUE {} {} {} {} {} {}",
                stats.submissions,
                stats.initial_empty,
                stats.later_empty,
                stats.overruns,
                stats.total_us,
                stats.peak_us
            );
        }
    }

    #[cfg(feature = "achievements")]
    retroachievements::unload_game(discord_watch_tx, discord_handle);

    let saved = if device.ui.video.graphics_failed {
        device.ui.storage.writer.finish()
    } else {
        ui::storage::flush_saves(device)
    };
    if !saved {
        println!("CARTELLO_V1 SAVE failed");
    }

    #[cfg(feature = "netplay")]
    if let Some(netplay) = &mut device.netplay {
        netplay::close(netplay);
    }

    ui::audio::close(&mut device.ui);
    ui::video::close(&device.ui);
    if device.ui.video.graphics_failed {
        return Err(ui::video::failure("present"));
    }
    Ok(())
}

fn set_rng() -> rand::rngs::Xoshiro256PlusPlus {
    rand::rngs::Xoshiro256PlusPlus::try_from_rng(&mut rand::rngs::SysRng).unwrap()
}

pub(crate) fn init_rng_rtc(device: &mut Device, fixed_rng_seed: Option<u64>) {
    let rng_seed = fixed_rng_seed.unwrap_or_else(|| set_rng().next_u64());
    #[cfg(feature = "netplay")]
    let mut rng_seed = rng_seed;
    #[cfg(feature = "netplay")]
    if let Some(netplay) = &mut device.netplay {
        if netplay.player_number == 0 {
            netplay::send_rng(netplay, rng_seed);
        } else {
            rng_seed = netplay::receive_rng(netplay);
        }
    }
    device.rng = rand::rngs::Xoshiro256PlusPlus::seed_from_u64(rng_seed);

    device.cart.rtc_timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    #[cfg(feature = "netplay")]
    if let Some(netplay) = &mut device.netplay {
        if netplay.player_number == 0 {
            netplay::send_rtc(netplay, device.cart.rtc_timestamp);
        } else {
            device.cart.rtc_timestamp = netplay::receive_rtc(netplay);
        }
    }
}

fn swap_rom(mut contents: Vec<u8>) -> Option<Vec<u8>> {
    // The boot ROM and cartridge setup read through offset 0xfff.
    if contents.len() < 0x1000 {
        return None;
    }
    match contents.first_chunk::<4>()? {
        [0x80, 0x37, 0x12, 0x40] => (),
        [0x37, 0x80, 0x40, 0x12] if contents.len().is_multiple_of(2) => {
            for pair in contents.as_chunks_mut::<2>().0 {
                pair.reverse();
            }
        }
        [0x40, 0x12, 0x37, 0x80] if contents.len().is_multiple_of(4) => {
            for word in contents.as_chunks_mut::<4>().0 {
                word.reverse();
            }
        }
        _ => return None,
    }
    Some(contents)
}

#[cfg(test)]
mod rom_tests {
    use super::swap_rom;

    #[test]
    fn byte_orders_reuse_allocation_and_reject_truncation() {
        let mut rom = (0..0x1000).map(|x| x as u8).collect::<Vec<_>>();
        rom[..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
        for width in [1, 2, 4] {
            let mut raw = rom.clone();
            raw.chunks_exact_mut(width).for_each(<[u8]>::reverse);
            let allocation = raw.as_ptr();
            if width > 1 {
                let mut broken = raw.clone();
                broken.push(1);
                assert!(swap_rom(broken).is_none());
            }
            let converted = swap_rom(raw).unwrap();
            assert_eq!(converted.as_ptr(), allocation);
            assert_eq!(converted, rom);
        }
        assert!(swap_rom(rom[..0xfff].to_vec()).is_none());
        assert!(swap_rom(vec![0; 0x1000]).is_none());
    }
}

const MAX_ROM: u64 = 256 * 1024 * 1024;
const MAX_ARCHIVE: u64 = 512 * 1024 * 1024;
const MAX_ENTRIES: usize = 4096;

pub fn bounded_read(reader: impl Read, limit: u64) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    Ok(bytes)
}

fn rom_member(path: &std::path::Path) -> bool {
    path.extension().is_some_and(|ext| {
        N64_EXTENSIONS_UNCOMPRESSED
            .iter()
            .any(|s| ext.eq_ignore_ascii_case(s))
    })
}

fn member(reader: impl Read, size: u64) -> std::io::Result<Vec<u8>> {
    if !(4096..=MAX_ROM).contains(&size) {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let data = bounded_read(reader, size)?;
    if data.len() as u64 != size {
        return Err(std::io::ErrorKind::UnexpectedEof.into());
    }
    Ok(data)
}

pub fn get_rom_contents(file_path: &std::path::Path) -> Option<Vec<u8>> {
    let input = std::fs::File::open(file_path).ok()?;
    let info = input.metadata().ok()?;
    if !info.is_file() || info.len() > MAX_ARCHIVE {
        return None;
    }
    let extension = file_path.extension().unwrap_or_default();
    if extension.eq_ignore_ascii_case("zip") {
        let mut archive = zip::ZipArchive::new(input).ok()?;
        if archive.len() > MAX_ENTRIES {
            return None;
        }
        for i in 0..archive.len() {
            let file = archive.by_index(i).ok()?;
            if file.is_file() && file.enclosed_name().as_deref().is_some_and(rom_member) {
                let size = file.size();
                return swap_rom(member(file, size).ok()?);
            }
        }
        None
    } else if extension.eq_ignore_ascii_case("7z") {
        use sevenz_rust2::{ArchiveReader, EntryDecision, Password};
        let mut archive =
            ArchiveReader::new_with_memory_limit(input, Password::empty(), 256 * 1024).ok()?;
        if archive.archive().files.len() > MAX_ENTRIES {
            return None;
        }
        let mut budget = MAX_ARCHIVE;
        let mut selected = None;
        archive
            .for_each_entries_with_decision(|entry, reader| {
                budget = budget
                    .checked_sub(entry.size())
                    .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidData))?;
                if !entry.is_directory() && rom_member(std::path::Path::new(entry.name())) {
                    selected = Some(member(reader, entry.size())?);
                    return Ok(EntryDecision::Stop);
                }
                Ok(EntryDecision::Continue)
            })
            .ok()?;
        swap_rom(selected?)
    } else {
        swap_rom(member(input, info.len()).ok()?)
    }
}

#[test]
fn bounded_inputs_reject_bad_lengths_and_accept_mixed_case() {
    assert!(bounded_read(&[1u8; 4][..], 3).is_err());
    assert_eq!(bounded_read(&[1u8; 4][..], 4).unwrap(), [1; 4]);
    assert!(member(std::io::empty(), MAX_ROM + 1).is_err());
    assert!(member(&[0u8; 4095][..], 4096).is_err());
    assert!(rom_member(std::path::Path::new("Folder/Test.z64")));
    assert!(rom_member(std::path::Path::new("Folder/Test.BiN")));
    assert!(!rom_member(std::path::Path::new("file.z64.bak")));
}

#[derive(serde::Serialize, serde_derive::Deserialize)]
pub struct Device {
    #[cfg(cartello_native)]
    #[serde(skip)]
    pub native: Box<crate::native::Session>,
    #[cfg(feature = "netplay")]
    #[serde(skip)]
    pub netplay: Option<netplay::Netplay>,
    #[serde(skip)]
    pub bk2_playback: Option<controller::bk2::Playback>,
    #[serde(skip)]
    pub ui: ui::Ui,
    pub byte_swap: usize,
    pub cpu: cpu::Cpu,
    pub pif: pif::Pif,
    pub cart: cart::Cart,
    pub memory: memory::Memory,
    pub rsp: rsp_interface::Rsp,
    pub rdp: rdp::Rdp,
    pub rdram: rdram::Rdram,
    pub mi: mi::Mi,
    pub pi: pi::Pi,
    pub vi: vi::Vi,
    pub ai: ai::Ai,
    pub si: si::Si,
    pub ri: ri::Ri,
    pub rng: rand::rngs::Xoshiro256PlusPlus,
    pub vru: controller::vru::Vru,
    pub transferpaks: [controller::transferpak::TransferPak; 4],
    pub cheats: cheats::Cheats,
}

pub fn zero_m128i() -> __m128i {
    unsafe { _mm_setzero_si128() }
}

impl Device {
    pub fn online(&self) -> bool {
        #[cfg(feature = "netplay")]
        return self.netplay.is_some();
        #[cfg(not(feature = "netplay"))]
        false
    }

    pub fn owns_saves(&self) -> bool {
        #[cfg(feature = "netplay")]
        return self.netplay.as_ref().is_none_or(|n| n.player_number == 0);
        #[cfg(not(feature = "netplay"))]
        true
    }

    pub fn in_rollback(&self) -> bool {
        #[cfg(feature = "netplay")]
        return netplay::in_rollback(self.netplay.as_ref());
        #[cfg(not(feature = "netplay"))]
        false
    }

    pub fn clone_state(&mut self, device: &Device) {
        self.rng.clone_from(&device.rng);
        self.cpu.clone_from(&device.cpu);
        self.pif.clone_from(&device.pif);
        self.cart.clone_state_from(&device.cart);
        self.memory.clone_from(&device.memory);
        self.rsp.clone_from(&device.rsp);
        self.rdp.clone_from(&device.rdp);
        self.rdram.clone_state_from(&device.rdram);
        self.mi.clone_from(&device.mi);
        self.pi.clone_from(&device.pi);
        self.vi.clone_from(&device.vi);
        self.ai.clone_from(&device.ai);
        self.si.clone_from(&device.si);
        self.ri.clone_from(&device.ri);
        self.vru.clone_from(&device.vru);
        for (dst, src) in self.transferpaks.iter_mut().zip(device.transferpaks.iter()) {
            dst.clone_state_from(src);
        }
        self.cheats.clone_from(&device.cheats);
    }

    pub fn new(with_ui: bool) -> Box<Device> {
        Box::new(Device {
            #[cfg(cartello_native)]
            native: Box::default(),
            #[cfg(feature = "netplay")]
            netplay: None,
            bk2_playback: None,
            ui: if with_ui {
                ui::Ui::new()
            } else {
                ui::Ui::default()
            },
            // Apple silicon stores the emulated big-endian words little-endian.
            byte_swap: 3,
            cpu: cpu::Cpu {
                interlock: cpu::Interlock::default(),
                fetch: cache::Fetch::default(),
                cop0: cop0::Cop0 {
                    wired_delay: 0,
                    count_forward: None,
                    regs: [0; cop0::COP0_REGS_COUNT],
                    reg_write_masks: [0; cop0::COP0_REGS_COUNT],
                    reg_latch: 0,
                    is_event: false,
                    instrs: [cop0::reserved; 32],
                    instrs2: [cop0::reserved; 64],
                    tlb_lut_w: tlb::LegacyMap::default(),
                    tlb_lut_r: tlb::LegacyMap::default(),
                    translations: tlb::Translations::default(),
                    tlb_entries: [tlb::TlbEntry {
                        mask: 0,
                        vpn2: 0,
                        region: 0,
                        g: 0,
                        asid: 0,
                        pfn_even: 0,
                        c_even: 0,
                        d_even: 0,
                        v_even: 0,
                        pfn_odd: 0,
                        c_odd: 0,
                        d_odd: 0,
                        v_odd: 0,
                        start_even: 0,
                        end_even: 0,
                        phys_even: 0,
                        start_odd: 0,
                        end_odd: 0,
                        phys_odd: 0,
                    }; 32],
                },
                cop1: cop1::Cop1 {
                    fcr0: 0,
                    fcr31: 0,
                    fgr: [0; 32],
                    instrs: [cop1::unimplemented; 32],
                    b_instrs: [cop1::unimplemented; 32],
                    s_instrs: [cop1::unimplemented; 64],
                    d_instrs: [cop1::unimplemented; 64],
                    w_instrs: [cop1::unimplemented; 64],
                    l_instrs: [cop1::unimplemented; 64],
                },
                cop2: cop2::Cop2 {
                    instrs: [cop2::reserved; 32],
                    reg_latch: 0,
                },
                branch_state: cpu::BranchState {
                    origin: None,
                    state: cpu::State::Step,
                    pc: 0,
                },
                gpr: [0; 32],
                clock_rate: 0,
                pc: 0xffff_ffff_bfc0_0000,
                pc_phys: 0,
                llbit: false,
                overclock: false,
                lo: 0,
                hi: 0,
                running: false,
                instrs: [cop0::reserved; 64],
                special_instrs: [cop0::reserved; 64],
                regimm_instrs: [cop0::reserved; 32],
                events: [events::Event {
                    enabled: false,
                    count: u64::MAX,
                }; events::EVENT_TYPE_COUNT],
                next_event_count: u64::MAX,
                next_event: events::EVENT_TYPE_NONE,
            },
            pif: pif::Pif {
                rom: [0; 1984],
                ram: [0; 64],
                channels: [pif::PifChannel {
                    header: None,
                    process: None,
                    pak_type: controller::PakType::None,
                    change_pak: controller::PakType::None,
                }; 5],
            },
            cart: cart::Cart {
                rom: Vec::new(),
                is_viewer_buffer: vec![0; 0xFFFF],
                pal: false,
                latch: 0,
                cic_seed: 0,
                rtc_timestamp: 0,
                rtc: cart::AfRtc { control: 0x0200 },
                sc64: cart::sc64::Sc64 {
                    regs: [0; cart::sc64::SC64_REGS_COUNT],
                    regs_locked: true,
                    cfg: [0; cart::sc64::SC64_CFG_COUNT],
                    sector: 0,
                    buffer: vec![0; 8192],
                    writeback_sector: vec![0; 256],
                    usb_buffer: vec![],
                    usb_read_type: 0,
                    usb_read_size: 0,
                    usb_next_read: 0,
                },
                flashram: cart::sram::Flashram {
                    mode: cart::sram::FlashramMode::ReadArray,
                    erase_setup: cart::sram::FlashramEraseSetup::None,
                    page_buf: [0xff; cart::sram::FLASHRAM_PAGE_SIZE],
                },
            },
            memory: memory::Memory {
                writes: memory::WriteBuffer::default(),
                memory_map_read: [unmapped::read_mem; 0x2000],
                memory_map_write: [unmapped::write_mem; 0x2000],
                icache: [cache::ICache {
                    valid: false,
                    index: 0,
                    tag: 0,
                    words: [0; 8],
                    instruction: [cop0::reserved; 8],
                    dependencies: Default::default(),
                }; 512],
                dcache: [cache::DCache {
                    valid: false,
                    dirty: false,
                    tag: 0,
                    index: 0,
                    words: [0; 4],
                }; 512],
            },
            rdram: rdram::Rdram {
                mem: Default::default(),
                size: 0x800000,
                regs: [[0; rdram::RDRAM_REGS_COUNT]; 4],
            },
            rsp: rsp_interface::Rsp {
                cpu: rsp_cpu::Cpu {
                    instructions: [rsp_cpu::Instructions {
                        func: rsp_su_instructions::reserved,
                        opcode: 0,
                        instruction_type: rsp_cpu::InstructionType::Su,
                    }; 0x1000 / 4],
                    last_instruction_type: rsp_cpu::InstructionType::Su,
                    instruction_type: rsp_cpu::InstructionType::Su,
                    pipeline_full: false,
                    branch_state: rsp_cpu::BranchState {
                        state: cpu::State::Step,
                        pc: 0,
                    },
                    broken: false,
                    running: false,
                    sync_point: false,
                    cycle_counter: 0,
                    gpr: [0; 32],
                    vpr: unsafe { [_mm_setzero_si128(); 32] },
                    reciprocals: [0; 512],
                    inverse_square_roots: [0; 512],
                    divdp: false,
                    divin: 0,
                    divout: 0,
                    shuffle: unsafe { [_mm_setzero_si128(); 16] },
                    vcol: unsafe { _mm_setzero_si128() },
                    vcoh: unsafe { _mm_setzero_si128() },
                    vccl: unsafe { _mm_setzero_si128() },
                    vcch: unsafe { _mm_setzero_si128() },
                    vce: unsafe { _mm_setzero_si128() },
                    accl: unsafe { _mm_setzero_si128() },
                    accm: unsafe { _mm_setzero_si128() },
                    acch: unsafe { _mm_setzero_si128() },
                    special_instrs: [rsp_su_instructions::reserved; 64],
                    regimm_instrs: [rsp_su_instructions::reserved; 32],
                    cop0_instrs: [rsp_su_instructions::reserved; 32],
                    cop2_instrs: [rsp_su_instructions::reserved; 16],
                    lwc2_instrs: [rsp_su_instructions::reserved; 32],
                    swc2_instrs: [rsp_su_instructions::reserved; 32],
                    instrs: [rsp_su_instructions::reserved; 64],
                    vec_instrs: [rsp_vu_instructions::reserved; 64],
                },
                regs: [0; rsp_interface::SP_REGS_COUNT],
                regs2: [0; rsp_interface::SP_REGS2_COUNT],
                mem: [0; 0x2000],
                last_status_value: None,
                run_after_dma: false,
                pending_status: 0,
                fifo: [rsp_interface::RspDma {
                    dir: rsp_interface::DmaDir::None,
                    length: 0,
                    memaddr: 0,
                    dramaddr: 0,
                }; 2],
            },
            rdp: rdp::Rdp {
                regs_dpc: [0; rdp::DPC_REGS_COUNT],
                regs_dps: [0; rdp::DPS_REGS_COUNT],
                wait_frozen: false,
                last_status_value: 0,
            },
            mi: mi::Mi {
                regs: [0; mi::MI_REGS_COUNT],
            },
            pi: pi::Pi {
                regs: [0; pi::PI_REGS_COUNT],
            },
            ai: ai::Ai {
                regs: [0; ai::AI_REGS_COUNT],
                last_read: 0,
                freq: 33600,
                delayed_carry: false,
                fifo: [ai::AiDma {
                    address: 0,
                    length: 0,
                    duration: 0,
                }; 2],
            },
            si: si::Si {
                regs: [0; si::SI_REGS_COUNT],
                transfer: None,
            },
            ri: ri::Ri {
                regs: [0; ri::RI_REGS_COUNT],
                ram_init: false,
            },
            vi: vi::Vi::default(),
            vru: controller::vru::Vru {
                status: 0,
                voice_state: 0,
                load_offset: 0,
                voice_init: 0,
                word_buffer: [0; 40],
                words: Vec::new(),
                talking: false,
            },
            rng: set_rng(),
            transferpaks: [
                controller::transferpak::TransferPak::default(),
                controller::transferpak::TransferPak::default(),
                controller::transferpak::TransferPak::default(),
                controller::transferpak::TransferPak::default(),
            ],
            cheats: cheats::Cheats {
                cheats: vec![],
                boot: true,
                enabled: false,
            },
        })
    }
}
