#[cfg(target_os = "android")]
pub mod android;
#[cfg(target_os = "macos")]
pub mod apple;
pub mod audio;
#[cfg(feature = "gui")]
pub mod cheats;
pub mod config;
#[cfg(feature = "gui")]
pub mod gui;
pub mod input;
pub mod input_profile;
#[cfg(all(feature = "gui", target_os = "macos"))]
pub mod macos;
#[cfg(feature = "gui")]
pub mod netplay;
#[cfg(feature = "gui")]
pub mod retroachievements;
pub mod storage;
pub mod usb;
pub mod video;
#[cfg(all(feature = "gui", not(target_os = "android")))]
pub mod vru;

use crate::savestates;

pub const APP_ID: &str = "io.github.powerbeef.cartello";

pub fn install_default_crypto_provider() {
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        rustls::crypto::aws_lc_rs::default_provider()
            .install_default()
            .expect("Failed to install default rustls crypto provider");
    }
}

pub static WEB_CLIENT: std::sync::LazyLock<reqwest::Client> = std::sync::LazyLock::new(|| {
    install_default_crypto_provider();

    let mut builder = reqwest::Client::builder();

    builder = builder.user_agent(format!(
        "{}/{}",
        env!("CARGO_PKG_NAME"),
        env!("GIT_DESCRIBE")
    ));

    #[cfg(target_os = "android")]
    {
        let root_store = rustls::RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        let provider = std::sync::Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let tls = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(root_store)
            .with_no_client_auth();
        builder = builder.tls_backend_preconfigured(tls);
    }

    builder.build().unwrap()
});

#[derive(Default, Clone)]
pub struct Dirs {
    pub config_dir: std::path::PathBuf,
    pub data_dir: std::path::PathBuf,
    pub cache_dir: std::path::PathBuf,
}

#[derive(Default)]
pub struct Audio {
    pub audio_stream: *mut sdl3_sys::audio::SDL_AudioStream,
    pub gain: f32,
    pub frequency_ratio: f64,
    pub starvation_count: u64,
    pub primary_buffer: Vec<i16>,
    pub silence_buffer: Vec<u8>,
}

unsafe impl Send for Audio {}
unsafe impl Sync for Audio {}

#[derive(Default)]
pub struct Input {
    pub keyboard_state: *const bool,
    pub controllers: [input::Controllers; 4],
}

unsafe impl Send for Input {}
unsafe impl Sync for Input {}

#[derive(Default)]
pub struct Storage {
    pub save_type: Vec<storage::SaveTypes>,
    pub paths: storage::Paths,
    pub saves: storage::Saves,
    pub save_state_slot: u32,
}

#[derive(Default)]
pub struct Video {
    pub window: *mut sdl3_sys::video::SDL_Window,
    pub fullscreen: bool,
    pub widescreen: bool,
    pub frames: u32,
    pub fields: u32,
    pub sample_start: Option<std::time::Instant>,
    pub graphics_failed: bool,
}

unsafe impl Send for Video {}
unsafe impl Sync for Video {}

#[derive(Default)]
pub struct Usb {
    pub usb_tx: Option<tokio::sync::mpsc::UnboundedSender<usb::UsbData>>,
    pub cart_rx: Option<tokio::sync::mpsc::UnboundedReceiver<usb::UsbData>>,
}

#[derive(Clone)]
pub struct GameSettings {
    pub overclock: bool,
    pub disable_expansion_pak: bool,
    pub cheats: rustc_hash::FxHashMap<String, Option<String>>,
    pub load_savestate_slot: Option<u32>,
    pub rng_seed: Option<u64>,
}

pub struct SpeedLimiter {
    pub limit_freq: u64,
    pub limit_freq_check: std::time::Instant,
    pub frame_counter: u64,
    pub enabled: bool,
    pub min_wait_time: std::time::Duration,
    pub next_pace_deadline: Option<std::time::Instant>,
}

impl Default for SpeedLimiter {
    fn default() -> Self {
        Self {
            limit_freq: 2,
            limit_freq_check: std::time::Instant::now(),
            frame_counter: 0,
            enabled: true,
            min_wait_time: std::time::Duration::from_secs(1),
            next_pace_deadline: None,
        }
    }
}

#[derive(Default)]
pub struct Ui {
    #[cfg(target_os = "macos")]
    pub apple: Option<apple::Callbacks>,
    pub dirs: Dirs,
    pub config: config::Config,
    pub game_id: String,
    pub game_hash: String,
    pub audio: Audio,
    pub input: Input,
    pub storage: Storage,
    pub video: Video,
    pub usb: Usb,
    pub speed_limiter: SpeedLimiter,
    pub savestate: savestates::Savestate,
}

pub fn sdl_hints() {
    unsafe {
        std::env::set_var("__NV_PRIME_RENDER_OFFLOAD", "1");

        let hint = std::ffi::CString::new("1").unwrap();
        sdl3_sys::everything::SDL_SetHint(
            sdl3_sys::everything::SDL_HINT_JOYSTICK_ALLOW_BACKGROUND_EVENTS,
            hint.as_ptr(),
        );
        sdl3_sys::everything::SDL_SetHint(
            sdl3_sys::everything::SDL_HINT_ANDROID_ALLOW_RECREATE_ACTIVITY,
            hint.as_ptr(),
        );
        sdl3_sys::everything::SDL_SetHint(
            sdl3_sys::everything::SDL_HINT_ANDROID_TRAP_BACK_BUTTON,
            hint.as_ptr(),
        );
        let app_id = std::ffi::CString::new(APP_ID).unwrap();
        sdl3_sys::everything::SDL_SetHint(sdl3_sys::everything::SDL_HINT_APP_ID, app_id.as_ptr());
    }
}

pub fn try_sdl_init(flag: sdl3_sys::init::SDL_InitFlags) -> bool {
    unsafe { sdl3_sys::init::SDL_WasInit(flag) != 0 || sdl3_sys::init::SDL_InitSubSystem(flag) }
}

pub fn sdl_init(flag: sdl3_sys::init::SDL_InitFlags) {
    assert!(
        try_sdl_init(flag),
        "Could not initialize SDL subsystem {}",
        u32::from(flag)
    );
}

pub fn try_ttf_init() -> bool {
    unsafe { sdl3_ttf_sys::ttf::TTF_Init() }
}

pub fn ttf_init() {
    assert!(try_ttf_init(), "Could not initialize TTF");
}

pub fn sdl_close() {
    unsafe {
        sdl3_ttf_sys::ttf::TTF_Quit();
        sdl3_sys::init::SDL_Quit();
    }
}

pub fn get_dirs() -> Dirs {
    #[cfg(target_os = "android")]
    return android::get_dirs();

    #[cfg(target_os = "macos")]
    if let Some(path) = apple::test_root() {
        return Dirs {
            config_dir: path.join("config"),
            data_dir: path.join("data"),
            cache_dir: path.join("cache"),
        };
    }
    #[cfg(not(target_os = "android"))]
    {
        let exe_path = std::env::current_exe().unwrap();
        let portable_dir = exe_path.parent();
        let portable = portable_dir.unwrap().join("portable.txt").exists();
        if portable {
            Dirs {
                config_dir: portable_dir.unwrap().join("portable_data").join("config"),
                data_dir: portable_dir.unwrap().join("portable_data").join("data"),
                cache_dir: portable_dir.unwrap().join("portable_data").join("cache"),
            }
        } else {
            let folder = if cfg!(target_os = "macos") {
                "Cartello"
            } else {
                "cartello"
            };
            Dirs {
                config_dir: dirs::config_dir().unwrap().join(folder),
                data_dir: dirs::data_dir().unwrap().join(folder),
                cache_dir: dirs::cache_dir().unwrap().join(folder),
            }
        }
    }
}

impl Ui {
    pub fn new() -> Ui {
        let dirs = get_dirs();

        Ui {
            #[cfg(target_os = "macos")]
            apple: None,
            input: Input {
                controllers: [
                    input::Controllers {
                        game_controller: std::ptr::null_mut(),
                        joystick: std::ptr::null_mut(),
                        guid: sdl3_sys::guid::SDL_GUID::default(),
                        last_key_state: 0,
                    },
                    input::Controllers {
                        game_controller: std::ptr::null_mut(),
                        joystick: std::ptr::null_mut(),
                        guid: sdl3_sys::guid::SDL_GUID::default(),
                        last_key_state: 0,
                    },
                    input::Controllers {
                        game_controller: std::ptr::null_mut(),
                        joystick: std::ptr::null_mut(),
                        guid: sdl3_sys::guid::SDL_GUID::default(),
                        last_key_state: 0,
                    },
                    input::Controllers {
                        game_controller: std::ptr::null_mut(),
                        joystick: std::ptr::null_mut(),
                        guid: sdl3_sys::guid::SDL_GUID::default(),
                        last_key_state: 0,
                    },
                ],
                keyboard_state: std::ptr::null_mut(),
            },
            storage: Storage {
                save_state_slot: 0,
                save_type: vec![],
                paths: storage::Paths {
                    eep_file_path: std::path::PathBuf::new(),
                    fla_file_path: std::path::PathBuf::new(),
                    sra_file_path: std::path::PathBuf::new(),
                    pak_file_path: std::path::PathBuf::new(),
                    sdcard_file_path: std::path::PathBuf::new(),
                    romsave_file_path: std::path::PathBuf::new(),
                    savestate_file_path: std::path::PathBuf::new(),
                },
                saves: storage::Saves {
                    write_to_disk: true,
                    eeprom: storage::Save {
                        data: Vec::new(),
                        write_pending: false,
                    },
                    sram: storage::Save {
                        data: Vec::new(),
                        write_pending: false,
                    },
                    flash: storage::Save {
                        data: Vec::new(),
                        write_pending: false,
                    },
                    mempak: storage::Save {
                        data: Vec::new(),
                        write_pending: false,
                    },
                    sdcard: storage::Save {
                        data: Vec::new(),
                        write_pending: false,
                    },
                    romsave: storage::RomSave {
                        data: rustc_hash::FxHashMap::default(),
                        write_pending: false,
                    },
                },
            },
            config: config::Config::new(),
            game_id: String::new(),
            game_hash: String::new(),
            audio: Audio {
                audio_stream: std::ptr::null_mut(),
                gain: 1.0,
                frequency_ratio: 1.0,
                ..Default::default()
            },
            video: Video::default(),
            usb: Usb {
                usb_tx: None,
                cart_rx: None,
            },
            dirs,
            speed_limiter: SpeedLimiter::default(),
            savestate: savestates::Savestate::default(),
        }
    }
}
