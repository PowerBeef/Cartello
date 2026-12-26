#![allow(non_snake_case)]
#![allow(non_camel_case_types)]
// The generated enum also includes messages reserved for the optional netplay client.
#[allow(dead_code)]
mod bindings {
    include!(concat!(env!("OUT_DIR"), "/parallel_bindings.rs"));
}
use crate::{device, ui};
pub use bindings::*;
use std::time::{Duration, Instant};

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

    #[cfg(cartello_profile)]
    {
        device.ui.video.cadence = Cadence::open();
        device.ui.video.behavior = BehaviorTrace::open();
    }
    device.ui.video.sample_start = Some(std::time::Instant::now());
    println!("CARTELLO_V1 INITIALIZED");
    Ok(())
}

// Local profile instrumentation. Keep it outside the serialized machine.
#[cfg(cartello_profile)]
pub struct BehaviorTrace {
    out: std::io::BufWriter<std::fs::File>,
    fields: u64,
    polls: u64,
    samples: u64,
    audio: u64,
    limit: u64,
}

#[cfg(cartello_profile)]
impl BehaviorTrace {
    pub(crate) fn open() -> Option<Self> {
        let limit = std::env::var("CARTELLO_TEST_BEHAVIOR").ok()?.parse().ok()?;
        if !(2..=108000).contains(&limit) {
            return None;
        }
        let path = ui::apple::test_root()?.join("behavior.txt");
        Some(Self {
            out: std::io::BufWriter::new(std::fs::File::create_new(path).ok()?),
            fields: 0,
            polls: 0,
            samples: 0,
            audio: 0,
            limit,
        })
    }

    pub fn poll(&mut self, channel: usize, reply: [u8; 4]) {
        use std::io::Write;
        if self.fields >= self.limit {
            return;
        }
        self.polls += 1;
        if channel != 0 || self.polls > 1_000_000 {
            self.limit = 0;
            let _ = writeln!(self.out, "INVALID");
            return;
        }
        let _ = writeln!(
            self.out,
            "P {} {} {:08x}",
            self.fields,
            self.polls,
            u32::from_le_bytes(reply)
        );
    }

    pub fn sample(&mut self, memory: &[u8], address: usize, length: usize) {
        if self.fields >= self.limit {
            return;
        }
        let source = memory.get(address..).unwrap_or_default();
        for index in 0..length / 4 {
            let offset = index * 4;
            let word = source
                .get(offset..offset + 4)
                .map_or(0, |data| u32::from_le_bytes(data.try_into().unwrap()));
            self.audio = self.audio.wrapping_mul(1_099_511_628_211) ^ u64::from(word);
            self.samples += 1;
        }
    }

    #[cfg(cartello_native)]
    pub fn flush_probe(&mut self) {
        use std::io::Write;
        self.out.flush().expect("incomplete private trace");
    }

    pub fn field(&mut self, regs: &[u32]) {
        use std::io::Write;
        if self.fields < self.limit {
            let _ = writeln!(
                self.out,
                "V {} {} {} {} {} {} {:016x}",
                self.fields,
                regs[1] & 0xff_ffff,
                regs[2] & 0xfff,
                regs[0] & 3,
                (regs[0] >> 6) & 1,
                self.samples,
                self.audio
            );
            self.samples = 0;
            self.audio = 0;
            self.fields += 1;
            if self.fields == self.limit {
                let _ = self.out.flush();
            }
        }
    }
}

// VI filters can change a scanout even when the game reuses its front
// buffer. Sample the same VI_ORIGIN transitions as the FPS counter, once
// per completed field. No pixels, addresses or paths enter this trace.
#[cfg(cartello_profile)]
pub(super) struct Cadence {
    out: std::io::BufWriter<std::fs::File>,
    field: u64,
    previous: u32,
}

#[cfg(cartello_profile)]
impl Cadence {
    fn open() -> Option<Self> {
        use std::io::Write;
        if std::env::var("CARTELLO_TEST_CADENCE").as_deref() != Ok("1") {
            return None;
        }
        let root = ui::apple::test_root()?;
        let mut out =
            std::io::BufWriter::new(std::fs::File::create_new(root.join("cadence.csv")).ok()?);
        writeln!(out, "field,origin_changes").ok()?;
        Some(Self {
            out,
            field: 0,
            previous: 0,
        })
    }

    fn record(&mut self, frames: u32, reset: bool) {
        use std::io::Write;
        let _ = writeln!(self.out, "{},{}", self.field, frames - self.previous);
        self.field += 1;
        self.previous = if reset { 0 } else { frames };
    }
}

// Both counters are written by the emulation thread. Keep the overlay update
// there too, so it never races renderer shutdown or queues one message per VI.
pub fn record_field(video: &mut ui::Video) {
    video.fields += 1;
    let now = std::time::Instant::now();
    let start = video.sample_start.get_or_insert(now);
    let elapsed = now.duration_since(*start).as_secs_f64();
    #[cfg(cartello_profile)]
    if let Some(trace) = &mut video.cadence {
        trace.record(video.frames, elapsed >= 1.0);
    }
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
            sdl3_sys::mouse::SDL_ShowCursor();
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

fn should_hide_cursor(
    last_activity: &mut Option<Instant>,
    flags: sdl3_sys::video::SDL_WindowFlags,
    moved: bool,
    now: Instant,
) -> bool {
    use sdl3_sys::video::*;
    let focused = SDL_WINDOW_FULLSCREEN | SDL_WINDOW_INPUT_FOCUS | SDL_WINDOW_MOUSE_FOCUS;
    let obscured = SDL_WINDOW_HIDDEN | SDL_WINDOW_MINIMIZED | SDL_WINDOW_OCCLUDED;
    if flags & focused != focused || flags & obscured != 0 {
        *last_activity = None;
        return false;
    }
    if moved {
        *last_activity = Some(now);
    }
    now.duration_since(*last_activity.get_or_insert(now)) >= Duration::from_secs(3)
}

// Both playing and paused sessions poll here on the player’s main thread.
// Use the live window flags, since macOS can switch Spaces independently.
fn poll_window(video: &mut ui::Video) -> CALL_BACK {
    let mut callback = unsafe { rdp_check_callback() };
    let flags = unsafe { sdl3_sys::video::SDL_GetWindowFlags(video.window) };
    callback.paused |= flags & sdl3_sys::video::SDL_WINDOW_MINIMIZED != 0;
    let visible = !should_hide_cursor(
        &mut video.last_cursor_activity,
        if callback.paused {
            sdl3_sys::video::SDL_WindowFlags::default()
        } else {
            flags
        },
        callback.mouse_moved,
        Instant::now(),
    );
    unsafe {
        if visible != sdl3_sys::mouse::SDL_CursorVisible() {
            if visible {
                sdl3_sys::mouse::SDL_ShowCursor();
            } else {
                sdl3_sys::mouse::SDL_HideCursor();
            }
        }
    }
    callback
}

fn apply_controls(ui: &mut ui::Ui, callback: &CALL_BACK) {
    if ui.storage.save_state_slot != callback.save_state_slot {
        if !callback.paused {
            onscreen_message(
                &format!("Switching savestate slot to {}", callback.save_state_slot),
                ui::video::MESSAGE_LENGTH_MESSAGE_VERY_SHORT,
            );
        }
        ui.storage.save_state_slot = callback.save_state_slot;
        ui.storage
            .paths
            .savestate_file_path
            .set_extension(format!("state{}", callback.save_state_slot));
    }
    if callback.lower_volume {
        ui::audio::lower_audio_volume(ui);
    } else if callback.raise_volume {
        ui::audio::raise_audio_volume(ui);
    }
}

// Paused actions run at the same field boundary as normal manual saves.
// No guest instructions run while navigating the menu.
pub fn pause_loop(device: &mut device::Device, frame_time: f64) {
    // Emulated time stops in the menu. Commit now and keep Retry available
    // if the volume is temporarily unavailable.
    if !device.online() {
        ui::storage::flush_saves(device);
    }
    let mut result = 0;
    let mut slot = None;
    let mut modified = 0;
    while device.cpu.running {
        std::thread::sleep(Duration::from_secs_f64(frame_time));
        unsafe { sdl3_sys::events::SDL_PumpEvents() };
        #[cfg(feature = "achievements")]
        crate::retroachievements::do_idle();

        let ui = &mut device.ui;
        let state = unsafe { rdp_peek_callback() };
        if !state.emu_running {
            device.cpu.running = false;
            break;
        }
        let menu = state.paused.then(|| {
            if slot != Some(state.save_state_slot) || result != 0 {
                slot = Some(state.save_state_slot);
                modified = ui
                    .storage
                    .paths
                    .savestate_file_path
                    .with_extension(format!("state{}", state.save_state_slot))
                    .metadata()
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |duration| duration.as_secs().max(1) as i64);
            }
            ui::apple::MenuState {
                key: state.menu_key,
                volume: ui.audio.gain,
                slot: state.save_state_slot,
                modified,
                result,
                fast_forward: !state.enable_speedlimiter,
                frame_rate: state.frame_rate,
                cheat_id: ui.storage.cheat_id.as_ptr(),
            }
        });
        result = 0;
        if let Some(apple) = ui.apple {
            apple.dispatch_command(device, menu.as_ref());
        }
        let ui = &mut device.ui;
        let callback = poll_window(&mut ui.video);
        device.cpu.running = callback.emu_running;
        if !device.cpu.running {
            break;
        }
        apply_controls(ui, &callback);
        ui.speed_limiter.enabled = callback.enable_speedlimiter;
        if device.bk2_playback.is_none() {
            if callback.save_state {
                result = if crate::savestates::save_paused(device) {
                    1
                } else {
                    -1
                };
            } else if callback.load_state || (callback.load_rewind && ui.config.emulation.rewind) {
                if crate::savestates::load_savestate(device, callback.load_rewind, None) {
                    if callback.paused {
                        ui::apple::send_event(6);
                    }
                    break;
                }
                result = -2;
            }
        }
        if !callback.paused || callback.frame_advance {
            break;
        }
    }
    // A Return or arrow used to dismiss the menu must not reach the guest.
    unsafe { sdl3_sys::keyboard::SDL_ResetKeyboard() };
}

pub fn check_callback(device: &mut device::Device) -> (bool, bool) {
    if let Some(apple) = device.ui.apple {
        apple.dispatch_command(device, None);
    }
    let mut speed_limiter_toggled = false;
    let callback = poll_window(&mut device.ui.video);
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

    apply_controls(&mut device.ui, &callback);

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
    #[cfg(not(cartello_native))]
    unsafe {
        rdp_check_rdram(address, length, false)
    }
}

// emulated write: wait if the RDP has queued reads or writes to this range
pub fn check_rdram_write(address: u32, length: u32) {
    #[cfg(not(cartello_native))]
    unsafe {
        rdp_check_rdram(address, length, true)
    }
}

pub fn onscreen_message(message: &str, milliseconds: MESSAGE_LENGTH) {
    #[cfg(cartello_native)]
    eprintln!("{message}");
    #[cfg(not(cartello_native))]
    unsafe {
        let c_message = std::ffi::CString::new(message).unwrap();
        rdp_onscreen_message(c_message.as_ptr(), milliseconds)
    };
}

#[cfg(test)]
mod tests {
    use super::{Duration, Instant, should_hide_cursor};
    use sdl3_sys::video::*;

    #[test]
    fn movement_reveals_cursor_and_restarts_full_idle_period() {
        let flags = SDL_WINDOW_FULLSCREEN | SDL_WINDOW_INPUT_FOCUS | SDL_WINDOW_MOUSE_FOCUS;
        let start = Instant::now();
        let mut last = None;
        let mut hidden = |ms, moved| {
            should_hide_cursor(&mut last, flags, moved, start + Duration::from_millis(ms))
        };
        assert!(!hidden(0, false));
        assert!(!hidden(2999, false));
        assert!(hidden(3000, false));
        assert!(hidden(4200, false));
        assert!(!hidden(4201, true));
        assert!(!hidden(7000, true));
        assert!(!hidden(9999, false));
        assert!(hidden(10000, false));
    }

    #[test]
    fn leaving_fullscreen_or_losing_focus_restores_cursor_and_resets_idle_time() {
        let focused = SDL_WINDOW_INPUT_FOCUS | SDL_WINDOW_MOUSE_FOCUS;
        let active = focused | SDL_WINDOW_FULLSCREEN;
        for inactive in [
            focused,
            SDL_WINDOW_FULLSCREEN | SDL_WINDOW_INPUT_FOCUS,
            SDL_WINDOW_FULLSCREEN | SDL_WINDOW_MOUSE_FOCUS,
            active | SDL_WINDOW_HIDDEN,
            active | SDL_WINDOW_MINIMIZED,
            active | SDL_WINDOW_OCCLUDED,
        ] {
            let start = Instant::now();
            let mut last = None;
            let mut hidden = |s, flags| {
                should_hide_cursor(&mut last, flags, false, start + Duration::from_secs(s))
            };
            assert!(!hidden(0, active));
            assert!(hidden(3, active));
            assert!(!hidden(4, inactive));
            assert!(!hidden(30, inactive));
            assert!(!hidden(31, active));
            assert!(hidden(34, active));
        }
    }
}
