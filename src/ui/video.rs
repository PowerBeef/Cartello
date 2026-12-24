#![allow(non_snake_case)]
#![allow(non_camel_case_types)]
// The generated enum also includes messages reserved for the optional netplay client.
#[allow(dead_code)]
mod bindings {
    include!(concat!(env!("OUT_DIR"), "/parallel_bindings.rs"));
}
use crate::{device, ui};
pub use bindings::*;

const PAL_WIDESCREEN_WIDTH: i32 = 512;
const PAL_STANDARD_WIDTH: i32 = 384;
const PAL_HEIGHT: i32 = 288;
const NTSC_WIDESCREEN_WIDTH: i32 = 426;
const NTSC_STANDARD_WIDTH: i32 = 320;
const NTSC_HEIGHT: i32 = 240;

fn build_gfx_info(device: &mut device::Device, netplay: bool) -> GFX_INFO {
    GFX_INFO {
        RDRAM: device.rdram.mem.as_mut_ptr(),
        DMEM: device.rsp.mem.as_mut_ptr(),
        RDRAM_SIZE: device.rdram.size,
        DPC_CURRENT_REG: &mut device.rdp.regs_dpc[device::rdp::DPC_CURRENT_REG],
        DPC_START_REG: &mut device.rdp.regs_dpc[device::rdp::DPC_START_REG],
        DPC_END_REG: &mut device.rdp.regs_dpc[device::rdp::DPC_END_REG],
        DPC_STATUS_REG: &mut device.rdp.regs_dpc[device::rdp::DPC_STATUS_REG],
        PAL: device.cart.pal,
        fullscreen: device.ui.video.fullscreen,
        widescreen: device.ui.video.widescreen,
        vsync: if !netplay {
            device.ui.config.video.vsync
        } else {
            false
        },
        integer_scaling: device.ui.config.video.integer_scaling,
        upscale: device.ui.config.video.upscale,
        ssaa: device.ui.config.video.ssaa,
        crt: device.ui.config.video.crt,
        expected_driver: device.ui.apple.map_or(0, |a| a.driver),
    }
}

#[derive(Debug)]
pub struct GraphicsFailure {
    pub stage: String,
    pub status: i32,
}

impl std::fmt::Display for GraphicsFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Graphics error {} at {}", self.status, self.stage)
    }
}

impl std::error::Error for GraphicsFailure {}

pub fn failure(stage: &str) -> std::io::Error {
    let status = match stage {
        "driver" | "loader" => 20,
        "identity" | "storage" | "alignment" => 21,
        "present" => 23,
        _ => 22,
    };
    std::io::Error::other(GraphicsFailure {
        stage: stage.into(),
        status,
    })
}

fn sdl_failure(stage: &str) -> std::io::Error {
    let message = sdl3_sys::error::SDL_GetError();
    if !message.is_null() {
        eprintln!(
            "{stage}: {}",
            unsafe { std::ffi::CStr::from_ptr(message) }.to_string_lossy()
        );
    }
    failure(stage)
}

fn load_driver(driver: u32) -> std::io::Result<()> {
    let (library, _) = ui::apple::driver_files(driver).ok_or_else(|| failure("driver"))?;
    let path = std::env::current_exe().map_err(|_| failure("driver"))?;
    let path = path
        .parent()
        .and_then(|p| p.parent())
        .ok_or_else(|| failure("driver"))?
        .join("Frameworks")
        .join(library);
    let path = std::ffi::CString::new(path.as_os_str().as_encoded_bytes())
        .map_err(|_| failure("driver"))?;
    if !unsafe { sdl3_sys::vulkan::SDL_Vulkan_LoadLibrary(path.as_ptr()) } {
        return Err(sdl_failure("driver"));
    }
    Ok(())
}

pub fn init(device: &mut device::Device, netplay: bool) -> std::io::Result<()> {
    if !ui::try_sdl_init(sdl3_sys::init::SDL_INIT_VIDEO) {
        return Err(sdl_failure("video"));
    }
    if !ui::try_ttf_init() {
        return Err(sdl_failure("font"));
    }
    let session = device.ui.apple.ok_or_else(|| failure("driver"))?;
    load_driver(session.driver)?;
    if let Err(error) = create_window(device, netplay) {
        destroy_window(&device.ui);
        return Err(error);
    }
    Ok(())
}

fn create_window(device: &mut device::Device, netplay: bool) -> std::io::Result<()> {
    let window_title = std::ffi::CString::new("Cartello").unwrap();

    let mut flags = sdl3_sys::video::SDL_WINDOW_VULKAN
        | sdl3_sys::video::SDL_WINDOW_RESIZABLE
        | sdl3_sys::video::SDL_WINDOW_INPUT_FOCUS
        | sdl3_sys::video::SDL_WINDOW_HIGH_PIXEL_DENSITY;
    if device.ui.video.fullscreen {
        flags |= sdl3_sys::video::SDL_WINDOW_FULLSCREEN;
    }

    // Cocoa points are independent of the internal rendering resolution.
    let scale = 2;
    let (window_width, window_height) = if device.cart.pal {
        (
            if device.ui.video.widescreen {
                PAL_WIDESCREEN_WIDTH * scale
            } else {
                PAL_STANDARD_WIDTH * scale
            },
            PAL_HEIGHT * scale,
        )
    } else {
        (
            if device.ui.video.widescreen {
                NTSC_WIDESCREEN_WIDTH * scale
            } else {
                NTSC_STANDARD_WIDTH * scale
            },
            NTSC_HEIGHT * scale,
        )
    };

    device.ui.video.window = unsafe {
        sdl3_sys::video::SDL_CreateWindow(window_title.as_ptr(), window_width, window_height, flags)
    };
    if device.ui.video.window.is_null() {
        return Err(sdl_failure("window"));
    }
    if !unsafe { sdl3_sys::video::SDL_ShowWindow(device.ui.video.window) } {
        return Err(sdl_failure("show"));
    }
    unsafe {
        sdl3_sys::everything::SDL_HideCursor();
    }

    let gfx_info = build_gfx_info(device, netplay);
    let cache_path = device.ui.apple.and_then(|session| {
        let (_, name) = ui::apple::driver_files(session.driver)?;
        let path = device.ui.dirs.cache_dir.join(name);
        std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).ok()
    });
    unsafe {
        let font_bytes = include_bytes!("../../data/ui/RobotoMono-Regular.ttf");
        let error = rdp_init(
            device.ui.video.window as *mut std::ffi::c_void,
            gfx_info,
            font_bytes.as_ptr() as *const std::ffi::c_void,
            font_bytes.len(),
            device.ui.storage.save_state_slot,
            device.ui.speed_limiter.enabled,
            cache_path.as_ref().map_or(std::ptr::null(), |p| p.as_ptr()),
        );
        if !error.is_null() {
            return Err(failure(
                std::ffi::CStr::from_ptr(error)
                    .to_str()
                    .unwrap_or("renderer"),
            ));
        }
    }

    device.ui.video.sample_start = Some(std::time::Instant::now());
    println!("CARTELLO_V1 INITIALIZED");
    Ok(())
}

// Both counters are written by the emulation thread. Keep the overlay update
// there too, so it never races renderer shutdown or queues one message per VI.
pub fn record_field(video: &mut ui::Video) {
    video.fields += 1;
    let now = std::time::Instant::now();
    let start = video.sample_start.get_or_insert(now);
    let elapsed = now.duration_since(*start).as_secs_f64();
    if elapsed >= 1.0 {
        let rate = |count: u32| (count as f64 / elapsed).round() as u32;
        unsafe { rdp_set_fps(rate(video.frames), rate(video.fields)) };
        video.frames = 0;
        video.fields = 0;
        *start = now;
    }
}

pub fn close(ui: &ui::Ui) {
    unsafe { rdp_close() };
    destroy_window(ui);
}

fn destroy_window(ui: &ui::Ui) {
    unsafe {
        if !ui.video.window.is_null() {
            sdl3_sys::video::SDL_DestroyWindow(ui.video.window);
        }
        if ui.apple.is_some() {
            sdl3_sys::vulkan::SDL_Vulkan_UnloadLibrary();
        }
    }
}

pub fn update_screen() -> bool {
    unsafe { rdp_update_screen() }
}

pub fn render_frame() {
    unsafe { rdp_render_frame() }
}

pub fn state_size() -> usize {
    unsafe { rdp_state_size() }
}

pub fn save_state(rdp_state: *mut u8) {
    unsafe { rdp_save_state(rdp_state) }
}

pub fn idle() {
    unsafe { rdp_idle() }
}

pub fn load_state(device: &mut device::Device, rdp_state: *const u8, rdp_state_len: usize) {
    let gfx_info = build_gfx_info(device, device.online());
    unsafe {
        rdp_load_state(gfx_info, rdp_state, rdp_state_len);
        for (reg, item) in device.vi.regs.iter().enumerate() {
            rdp_set_vi_register(reg as u32, *item)
        }
    }
}

pub fn pause_loop(ui: &mut ui::Ui, frame_time: f64) {
    let mut paused = true;
    let mut frame_advance = false;
    while paused && !frame_advance {
        std::thread::sleep(std::time::Duration::from_secs_f64(frame_time));
        unsafe { sdl3_sys::events::SDL_PumpEvents() };
        ui::input::get(ui, 0); // to gather hotkey input
        #[cfg(feature = "achievements")]
        crate::retroachievements::do_idle();
        if let Some(apple) = ui.apple {
            apple.dispatch_command();
        }
        let callback = unsafe { rdp_check_callback() };
        // A menu or controller request while paused must still reach the
        // next savestate processing pass.
        ui.savestate.save_state |= callback.save_state;
        ui.savestate.load_state |= callback.load_state;
        ui.savestate.load_rewind |= callback.load_rewind && ui.config.emulation.rewind;
        paused = callback.paused;
        frame_advance = callback.frame_advance;
    }
}

pub fn check_callback(device: &mut device::Device) -> (bool, bool) {
    if let Some(apple) = device.ui.apple {
        apple.dispatch_command();
    }
    let mut speed_limiter_toggled = false;
    let callback = unsafe { rdp_check_callback() };
    device.cpu.running = callback.emu_running;
    if !device.online() && device.bk2_playback.is_none() {
        if callback.save_state {
            device.ui.savestate.save_state = true;
        } else if callback.load_state {
            device.ui.savestate.load_state = true;
        }
        if callback.load_rewind && device.ui.config.emulation.rewind {
            device.ui.savestate.load_rewind = true;
        }
        if callback.reset_game {
            device.cpu.cop0.regs[device::cop0::COP0_CAUSE_REG] |= device::cop0::COP0_CAUSE_IP4;
            device.cpu.cop0.regs[device::cop0::COP0_CAUSE_REG] &=
                !device::cop0::COP0_CAUSE_EXCCODE_MASK;

            device::events::create_event(
                device,
                device::events::EVENT_TYPE_NMI,
                device.cpu.clock_rate, // 1 second
            );
        }
    }
    if !device.online() && device.ui.speed_limiter.enabled != callback.enable_speedlimiter {
        speed_limiter_toggled = true;
        device.ui.speed_limiter.enabled = callback.enable_speedlimiter;
    }

    if device.ui.storage.save_state_slot != callback.save_state_slot {
        onscreen_message(
            &format!("Switching savestate slot to {}", callback.save_state_slot),
            ui::video::MESSAGE_LENGTH_MESSAGE_VERY_SHORT,
        );
        device.ui.storage.save_state_slot = callback.save_state_slot;
        device
            .ui
            .storage
            .paths
            .savestate_file_path
            .set_extension(format!("state{}", callback.save_state_slot));
    }
    if callback.lower_volume {
        ui::audio::lower_audio_volume(&mut device.ui);
    } else if callback.raise_volume {
        ui::audio::raise_audio_volume(&mut device.ui);
    }

    #[cfg(feature = "netplay")]
    if let Some(netplay) = &mut device.netplay {
        if callback.decrease_input_delay {
            crate::netplay::change_input_delay(netplay, netplay.input_delay.saturating_sub(1));
        } else if callback.increase_input_delay {
            crate::netplay::change_input_delay(netplay, netplay.input_delay + 1);
        }
    }
    (speed_limiter_toggled, callback.paused)
}

pub fn set_register(reg: u32, value: u32) {
    unsafe {
        rdp_set_vi_register(reg, value);
    }
}

pub fn process_rdp_list(now: u64) -> u64 {
    unsafe { rdp_process_commands(now) }
}

pub fn translate_rdp_busy_until(old_count: u64, new_count: u64) {
    unsafe { rdp_translate_busy_until(old_count, new_count) }
}

// emulated read: wait if the RDP has queued writes to this range
pub fn check_rdram_read(address: u32, length: u32) {
    unsafe { rdp_check_rdram(address, length, false) }
}

// emulated write: wait if the RDP has queued reads or writes to this range
pub fn check_rdram_write(address: u32, length: u32) {
    unsafe { rdp_check_rdram(address, length, true) }
}

pub fn onscreen_message(message: &str, milliseconds: MESSAGE_LENGTH) {
    unsafe {
        let c_message = std::ffi::CString::new(message).unwrap();
        rdp_onscreen_message(c_message.as_ptr(), milliseconds)
    };
}
