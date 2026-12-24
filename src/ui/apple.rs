//! Synchronous boundary for the Swift player. Each helper owns one SDL window,
//! one emulator and a GameController session for its entire lifetime.
use crate::{Args, ui};
use clap::Parser;
use std::ffi::{CStr, c_char};

#[derive(Debug, Clone, Copy)]
pub struct Callbacks {
    pub driver: u32,
    pub read_pad: extern "C" fn(u32) -> u32,
    pub rumble: extern "C" fn(u32, u32),
    command: extern "C" fn() -> i32,
}

impl Callbacks {
    pub fn dispatch_command(self) {
        let code = (self.command)();
        if code != 0 {
            let mut event = sdl3_sys::events::SDL_Event::default();
            event.user.r#type = u32::from(sdl3_sys::events::SDL_EVENT_USER);
            event.user.code = code;
            unsafe { sdl3_sys::events::SDL_PushEvent(&mut event) };
        }
    }
}

#[derive(Debug, serde::Deserialize)]
pub struct Settings {
    upscale: u32,
    crt: bool,
    vsync: bool,
    widescreen: bool,
    fullscreen: bool,
    integer_scaling: bool,
    ssaa: bool,
    overclock: bool,
    rewind: bool,
    volume: f32,
    players: usize,
}

#[derive(Debug)]
pub struct Session {
    callbacks: Callbacks,
    settings: Settings,
}

impl Session {
    pub fn configure(self, ui: &mut ui::Ui) {
        let settings = self.settings;
        ui.apple = Some(self.callbacks);
        ui.audio.gain = settings.volume.clamp(0., 2.);
        ui.config.session_only();
        ui.config.video = ui::config::Video {
            upscale: settings.upscale,
            crt: settings.crt,
            vsync: settings.vsync,
            widescreen: settings.widescreen,
            fullscreen: settings.fullscreen,
            integer_scaling: settings.integer_scaling,
            ssaa: settings.ssaa && settings.upscale > 1,
        };
        ui.config.emulation.overclock = settings.overclock;
        ui.config.emulation.rewind = settings.rewind;
        ui.config.input.controller_enabled = std::array::from_fn(|i| i < settings.players);
        ui.config.input.emulate_vru = false;
        ui.config
            .input
            .input_profiles
            .insert("default".into(), ui::input_profile::get_default_profile());
        ui.config.input.input_profile_binding[0] = "default".into();
    }
}

// An invalid test root must never fall back to the user's real saves.
pub fn test_root() -> Option<&'static std::path::Path> {
    static ROOT: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    ROOT.get_or_init(|| {
        let path = std::fs::canonicalize(std::env::var_os("CARTELLO_TEST_DATA")?).ok()?;
        let tmp = std::env::temp_dir().canonicalize().ok()?;
        (path != tmp && path.starts_with(tmp) && path.join(".cartello-test").is_file())
            .then_some(path)
    })
    .as_deref()
}

// Keep the native ABI, the SDL loader and the pipeline cache on one allowlist.
pub fn driver_files(driver: u32) -> Option<(&'static str, &'static str)> {
    match driver {
        #[cfg(all(feature = "kosmickrisp", target_arch = "aarch64"))]
        28 => Some(("libvulkan.1.dylib", "kosmickrisp-pipelines.bin")),
        #[cfg(feature = "internal-moltenvk")]
        14 => Some(("libMoltenVK.dylib", "moltenvk-pipelines.bin")),
        _ => None,
    }
}

/// # Safety
/// The Swift helper passes two NUL-terminated UTF-8 strings and three callbacks
/// valid until this function returns. Called once, on the main thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cartello_play_v2(
    path: *const c_char,
    settings: *const c_char,
    driver: u32,
    read_pad: extern "C" fn(u32) -> u32,
    rumble: extern "C" fn(u32, u32),
    command: extern "C" fn() -> i32,
) -> i32 {
    if driver_files(driver).is_none() {
        return 2;
    }
    let Ok(path) = unsafe { CStr::from_ptr(path) }.to_str() else {
        return 2;
    };
    let Ok(settings) =
        serde_json::from_slice::<Settings>(unsafe { CStr::from_ptr(settings) }.to_bytes())
    else {
        return 2;
    };
    if !matches!(settings.upscale, 1 | 2 | 4 | 8) || !(1..=4).contains(&settings.players) {
        return 2;
    }
    let mut args = Args::parse_from(["Cartello", "--", path]);
    if std::env::var_os("CARTELLO_TEST_DATA").is_some() {
        if test_root().is_none() {
            return 2;
        }
        args.rng_seed = Some(64);
        args.disable_expansion_pak = Some(std::env::var_os("CARTELLO_TEST_4MB").is_some());
    }
    args.apple = Some(Session {
        callbacks: Callbacks {
            driver,
            read_pad,
            rumble,
            command,
        },
        settings,
    });
    let (close, runtime) = crate::create_runtime();
    let _guard = runtime.enter();
    let result = crate::run(args, 2);
    let _ = close.send(());
    match result {
        Ok(()) => 0,
        Err(e) => {
            if let Some(failure) = e
                .get_ref()
                .and_then(|error| error.downcast_ref::<ui::video::GraphicsFailure>())
            {
                println!("CARTELLO_V1 ERROR {}", failure.stage);
                return failure.status;
            }
            eprintln!("{e}");
            1
        }
    }
}
