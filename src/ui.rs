pub mod apple;
pub mod audio;
pub mod config;
pub mod input;
pub mod input_profile;
pub mod storage;
#[cfg(feature = "dev-usb")]
pub mod usb;
pub mod video;

use crate::savestates;

#[cfg(any(feature = "netplay", feature = "achievements"))]
pub fn install_default_crypto_provider() {
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        rustls::crypto::aws_lc_rs::default_provider()
            .install_default()
            .expect("Failed to install default rustls crypto provider");
    }
}

#[cfg(feature = "achievements")]
pub static WEB_CLIENT: std::sync::LazyLock<reqwest::Client> = std::sync::LazyLock::new(|| {
    install_default_crypto_provider();
    reqwest::Client::builder()
        .user_agent(concat!("Cartello/", env!("CARGO_PKG_VERSION")))
        .build()
        .unwrap()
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
    pub output_period: f64,
    pub starvation_count: u64,
    pub queue_stats: Option<audio::QueueStats>,
    pub fields_to_hold: u8,
    pub primary_buffer: Vec<i16>,
    pub silence_buffer: Vec<u8>,
}

unsafe impl Send for Audio {}
unsafe impl Sync for Audio {}

#[derive(Default)]
pub struct Input {
    pub keyboard_state: *const bool,
    pub previous_pads: [u32; 4],
}

unsafe impl Send for Input {}
unsafe impl Sync for Input {}

#[derive(Default)]
pub struct Storage {
    pub save_type: Vec<storage::SaveTypes>,
    pub paths: storage::Paths,
    pub saves: storage::Saves,
    pub writer: storage::SaveWriter,
    pub save_state_slot: u32,
    pub cheat_id: std::ffi::CString,
}

#[derive(Default)]
pub struct Video {
    pub window: *mut sdl3_sys::video::SDL_Window,
    pub fullscreen: bool,
    pub widescreen: bool,
    #[cfg(cartello_profile)]
    cadence: Option<video::Cadence>,
    #[cfg(cartello_profile)]
    pub behavior: Option<video::BehaviorTrace>,
    pub frames: u32,
    pub fields: u32,
    pub sample_start: Option<std::time::Instant>,
    pub(super) last_cursor_activity: Option<std::time::Instant>,
    pub graphics_failed: bool,
}

unsafe impl Send for Video {}
unsafe impl Sync for Video {}

#[cfg(feature = "dev-usb")]
#[derive(Default)]
pub struct Usb {
    pub usb_tx: Option<tokio::sync::mpsc::UnboundedSender<usb::UsbData>>,
    pub cart_rx: Option<tokio::sync::mpsc::UnboundedReceiver<usb::UsbData>>,
}

#[derive(Clone)]
pub struct GameSettings {
    pub overclock: bool,
    pub disable_expansion_pak: bool,
    pub load_savestate_slot: Option<u32>,
    pub rng_seed: Option<u64>,
}

pub struct SpeedLimiter {
    pub frame_counter: u64,
    pub enabled: bool,
    pub next_pace_deadline: Option<std::time::Instant>,
}

impl Default for SpeedLimiter {
    fn default() -> Self {
        Self {
            frame_counter: 0,
            enabled: true,
            next_pace_deadline: None,
        }
    }
}

#[derive(Default)]
pub struct Ui {
    pub apple: Option<apple::Callbacks>,
    pub dirs: Dirs,
    pub config: config::Config,
    pub game_id: String,
    pub game_hash: String,
    pub audio: Audio,
    pub input: Input,
    pub storage: Storage,
    pub video: Video,
    #[cfg(feature = "dev-usb")]
    pub usb: Usb,
    pub speed_limiter: SpeedLimiter,
    pub savestate: savestates::Savestate,
}

pub fn sdl_hints() {
    unsafe {
        sdl3_sys::everything::SDL_SetHint(
            sdl3_sys::everything::SDL_HINT_APP_ID,
            c"io.github.powerbeef.cartello".as_ptr(),
        );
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

pub fn sdl_close() {
    unsafe {
        sdl3_ttf_sys::ttf::TTF_Quit();
        sdl3_sys::init::SDL_Quit();
    }
}

pub fn get_dirs() -> Dirs {
    if let Some(path) = apple::test_root() {
        return Dirs {
            config_dir: path.join("config"),
            data_dir: path.join("data"),
            cache_dir: path.join("cache"),
        };
    }
    // Honor bundles with a pre-existing portable save directory.
    let exe = std::env::current_exe().unwrap();
    let directory = exe.parent().unwrap();
    if directory.join("portable.txt").exists() {
        let root = directory.join("portable_data");
        return Dirs {
            config_dir: root.join("config"),
            data_dir: root.join("data"),
            cache_dir: root.join("cache"),
        };
    }
    Dirs {
        config_dir: dirs::config_dir().unwrap().join("Cartello"),
        data_dir: dirs::data_dir().unwrap().join("Cartello"),
        cache_dir: dirs::cache_dir().unwrap().join("Cartello"),
    }
}

impl Ui {
    pub fn new() -> Ui {
        let dirs = get_dirs();

        Ui {
            config: config::Config::load(&dirs.config_dir),
            storage: Storage {
                saves: storage::Saves {
                    write_to_disk: true,
                    ..Default::default()
                },
                ..Default::default()
            },
            audio: Audio {
                gain: 1.0,
                frequency_ratio: 1.0,
                ..Default::default()
            },
            dirs,
            ..Default::default()
        }
    }
}
