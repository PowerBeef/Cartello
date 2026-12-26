use crate::{cheats, device, savestates, ui};

const VI_STATUS_REG: usize = 0;
const VI_ORIGIN_REG: usize = 1;
//const VI_WIDTH_REG: usize = 2;
const VI_V_INTR_REG: usize = 3;
const VI_CURRENT_REG: usize = 4;
//const VI_BURST_REG: usize = 5;
const VI_V_SYNC_REG: usize = 6;
const VI_H_SYNC_REG: usize = 7;
//const VI_LEAP_REG: usize = 8;
//const VI_H_START_REG: usize = 9;
const VI_V_START_REG: usize = 10;
//const VI_V_BURST_REG: usize = 11;
//const VI_X_SCALE_REG: usize = 12;
//const VI_Y_SCALE_REG: usize = 13;
const VI_REGS_COUNT: usize = 14;
const VI_V_MASK: u32 = 0x3ff;
const VI_TYPE_MASK: u32 = 3;

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Vi {
    pub regs: [u32; VI_REGS_COUNT],
    pub clock: u64,
    // Timing for the current field. A zero half-line count means the VI is off.
    half_lines: u64,
    field_cycles: u64,
    scanout_field: u64,
    pub elapsed_time: f64,
    #[cfg(cartello_native)]
    #[serde(skip)]
    raster: Option<RasterClock>,
}

// Guest half-line deadlines. H_SYNC describes ordinary rows, VI_LEAP
// overrides the second row according to the repeating five-field pattern.
#[cfg(cartello_native)]
#[derive(Clone, Copy, Default)]
struct RasterClock {
    row_ticks: u64,
    leap_ticks: u64,
    rows: u64,
    phase: u64,
    rate: u64,
    first: u64,
}

#[cfg(cartello_native)]
impl RasterClock {
    fn time(&self, rows: u64) -> u64 {
        let rows = rows.min(self.rows);
        match rows {
            0 => 0,
            1 => self.first,
            _ => self.first + ((rows - 2) * self.row_ticks + self.leap_ticks) * self.rate,
        }
    }
    fn row(&self, elapsed: u64, clock: u64) -> u64 {
        let scaled = (elapsed + 1) * clock - 1;
        if scaled < self.first {
            return 0;
        }
        let ticks = (scaled - self.first) / self.rate;
        if ticks < self.leap_ticks {
            1
        } else {
            2 + (ticks - self.leap_ticks) / self.row_ticks
        }
    }
}

impl Vi {
    #[cfg(cartello_native)]
    pub(crate) fn leap_phase(&self) -> u64 {
        self.raster.map_or(0, |t| t.phase)
    }
    // The RI tracks 1 MiB banks. Use the active framebuffer origin for
    // a bank-level contention estimate without tracing individual pixels.
    pub(super) fn scanout_bank(&self) -> Option<u64> {
        (self.regs[VI_STATUS_REG] & VI_TYPE_MASK >= 2)
            .then_some(u64::from(self.regs[VI_ORIGIN_REG] & 0x00ff_ffff) >> 20)
    }

    fn configured_half_lines(&self) -> u64 {
        let v_sync = self.regs[VI_V_SYNC_REG] & VI_V_MASK;
        if self.regs[VI_STATUS_REG] & VI_TYPE_MASK == 0 || v_sync == 0 {
            0
        } else {
            u64::from(v_sync) + 1
        }
    }

    // The reference takes the VI snapshot after incrementing the
    // field bit. Our image is published just before schedule_field.
    #[cfg(cartello_native)]
    pub(crate) fn wrap_parity(&self) -> u32 {
        ((self.scanout_field ^ self.half_lines) & 1) as u32
    }

    pub(crate) fn current_field(&self) -> u64 {
        // The scanline counter alternates fields only with an odd half-line total.
        self.scanout_field & self.half_lines
    }

    fn cycles_at_line(&self, line: u64) -> u64 {
        #[cfg(cartello_native)]
        if let Some(t) = self.raster {
            return t.time(line.div_ceil(2)) / self.clock;
        }
        (line * self.field_cycles).div_ceil(self.half_lines)
    }
}

pub fn frame_time(device: &device::Device) -> f64 {
    device.vi.field_cycles as f64 / device.cpu.clock_rate as f64
}

fn schedule_field(device: &mut device::Device, start: u64) {
    device.vi.elapsed_time +=
        elapsed_field_cycles(device, start) as f64 / device.cpu.clock_rate as f64;

    let vi = &mut device.vi;
    let was_active = vi.half_lines != 0;
    vi.half_lines = vi.configured_half_lines();
    vi.scanout_field = if was_active && vi.half_lines != 0 {
        vi.scanout_field ^ 1
    } else {
        0
    };
    vi.field_cycles = if vi.half_lines == 0 {
        // Keep screen updates and host callbacks running with the VI off.
        device.cpu.clock_rate / if device.cart.pal { 50 } else { 60 }
    } else {
        let h_total = u64::from((vi.regs[VI_H_SYNC_REG] & 0xfff) + 1);
        vi.half_lines * h_total * device.cpu.clock_rate / (2 * vi.clock)
    };
    #[cfg(cartello_native)]
    if device.native.lines.is_some() && vi.half_lines != 0 {
        // Progressive fields do not advance the interlace bit. Use the mode
        // of the field that just finished, including a mid-field V_SYNC write.
        if was_active && vi.half_lines & 1 == 0 {
            vi.scanout_field ^= 1;
        }
        let prev = vi.raster.unwrap_or_default();
        let phase = if was_active { (prev.phase + 1) % 5 } else { 0 };
        let which = (u64::from(vi.regs[VI_H_SYNC_REG]) >> (16 + phase)) & 1;
        let row_ticks = u64::from(vi.regs[VI_H_SYNC_REG] & 4095) + 1;
        let leap = u64::from((vi.regs[8] >> (16 * which)) & 4095);
        let timing = RasterClock {
            row_ticks,
            leap_ticks: if leap == 0 { row_ticks } else { leap },
            rows: (vi.half_lines - vi.current_field()).div_ceil(2),
            phase,
            rate: device.cpu.clock_rate,
            first: if was_active {
                row_ticks * device.cpu.clock_rate + prev.time(prev.rows) % vi.clock
            } else {
                // Inactive VI in ares advances in 0x800-clock intervals.
                // The first increment is on the next edge of that oscillator.
                // Count writes change the epoch, never the oscillator phase.
                let period = 0x800 * device.cpu.clock_rate;
                let scaled = (device.native.epoch + i128::from(start)) * i128::from(vi.clock);
                period - scaled.rem_euclid(i128::from(period)) as u64
            },
        };
        vi.field_cycles = (timing.time(timing.rows) / vi.clock).max(1);
        vi.raster = Some(timing);
    }
    let end = start + vi.field_cycles;
    device::events::create_event_at(device, device::events::EVENT_TYPE_VI_FIELD, end);
    schedule_vertical_interrupt(device, start);
    #[cfg(cartello_native)]
    {
        reserve_video(device);
        if let Some(lines) = device.native.lines.as_mut() {
            lines.begin(device.vi.regs[VI_V_SYNC_REG] >= 600);
            next_scanline(device);
        }
    }
}

#[cfg(cartello_native)]
pub(crate) fn reserve_video(d: &mut device::Device) {
    use crate::native::bus::{Client, request};
    // Approximate source traffic over the visible half-lines. Blanking
    // has no pixel requests. Never charge host presentation or VI taps.
    let v = &d.vi;
    let kind = v.regs[VI_STATUS_REG] & VI_TYPE_MASK;
    let width = u64::from(v.regs[2] & 0xfff);
    let range = v.regs[VI_V_START_REG];
    let first = u64::from((range >> 16) & VI_V_MASK).min(v.half_lines);
    let last = u64::from(range & VI_V_MASK).min(v.half_lines);
    let (end, duration, bytes) = if kind >= 2 && first < last && v.field_cycles != 0 {
        let stop = v.cycles_at_line(last);
        let end = field_end(d).saturating_sub(v.field_cycles - stop);
        (
            end,
            stop - v.cycles_at_line(first),
            width * ((last - first) / 2) * if kind == 2 { 2 } else { 4 },
        )
    } else {
        (0, 0, 0)
    };
    let origin = (v.regs[VI_ORIGIN_REG] & 0xffffff) as usize;
    request(d, Client::Video, end, duration, bytes);
    d.native.bus.traffic.track_reads(Client::Video, origin);
}

fn field_end(device: &device::Device) -> u64 {
    // The scheduler also translates this deadline when the guest writes COUNT.
    device.cpu.events[device::events::EVENT_TYPE_VI_FIELD].count
}

fn elapsed_field_cycles(device: &device::Device, now: u64) -> u64 {
    device
        .vi
        .field_cycles
        .saturating_sub(field_end(device).saturating_sub(now))
}

fn schedule_vertical_interrupt(device: &mut device::Device, earliest: u64) {
    let vi = &device.vi;
    let compare = u64::from(vi.regs[VI_V_INTR_REG] & VI_V_MASK);
    let field = vi.current_field();
    let mut line = compare & !1;
    // An even compare (including the SDKs' line 2) fires one scanline early in odd fields.
    if field == 1 && compare == line {
        line = line.saturating_sub(2);
    }
    if line + field < vi.half_lines {
        let count = field_end(device).saturating_sub(vi.field_cycles - vi.cycles_at_line(line));
        if count >= earliest {
            device::events::create_event_at(device, device::events::EVENT_TYPE_VI_INTERRUPT, count);
            return;
        }
    }
    device::events::remove_event(device, device::events::EVENT_TYPE_VI_INTERRUPT);
}

fn reprogram_vertical_interrupt(device: &mut device::Device, now: u64) {
    // An earlier event can leave an already-matched VI interrupt undispatched.
    if device::events::get_event(device, device::events::EVENT_TYPE_VI_INTERRUPT)
        .is_some_and(|event| event.count <= now)
    {
        vertical_interrupt_event(device);
    }
    schedule_vertical_interrupt(device, now + 1);
}

fn current_line(device: &device::Device) -> u32 {
    let vi = &device.vi;
    if vi.half_lines == 0 {
        return 0;
    }
    let now = device.cpu.cop0.regs[device::cop0::COP0_COUNT_REG];
    let elapsed = elapsed_field_cycles(device, now);
    let field = vi.current_field();
    let line = elapsed * vi.half_lines / vi.field_cycles;
    #[cfg(cartello_native)]
    let line = vi.raster.map_or(line, |t| 2 * t.row(elapsed, vi.clock));
    ((line.min(vi.half_lines - 1 - field) & !1) | field) as u32
}

pub fn read_regs(
    device: &mut device::Device,
    address: u64,
    _access_size: device::memory::AccessSize,
) -> u32 {
    let reg = ((address & 0xffff) >> 2) as usize;
    let value = if reg == VI_CURRENT_REG {
        current_line(device)
    } else {
        device.vi.regs[reg]
    };
    device::cop0::add_cycles(device, 20);
    value
}

pub fn write_regs(device: &mut device::Device, address: u64, value: u32, mask: u32) {
    let reg = ((address & 0xffff) >> 2) as usize;
    #[cfg(cartello_native)]
    if device.native.timing {
        #[cfg(cartello_native)]
        crate::native::edges::event(device, 8, "VI", reg as u32, value, 0);
        device.native.vertical_event(
            device.cpu.cop0.regs[device::cop0::COP0_COUNT_REG],
            reg,
            value,
            current_line(device) >> 1,
        );
    }
    if reg == VI_CURRENT_REG {
        device::mi::clear_rcp_interrupt(device, device::mi::MI_INTR_VI);
        return;
    }

    let old = device.vi.regs[reg];
    device::memory::masked_write_32(&mut device.vi.regs[reg], value, mask);
    let value = device.vi.regs[reg];
    let changed = old ^ value;
    #[cfg(cartello_native)]
    if changed & 0xfff != 0 && reg == VI_H_SYNC_REG {
        crate::native::bus::retire_requests(device);
        refresh_clock(device);
    }
    let now = device.cpu.cop0.regs[device::cop0::COP0_COUNT_REG];
    match reg {
        VI_STATUS_REG | VI_V_SYNC_REG => {
            // Latch timing at the field boundary unless the VI starts or stops.
            let active = device.vi.configured_half_lines() != 0;
            if active != (device.vi.half_lines != 0) {
                schedule_field(device, now);
            }
            #[cfg(cartello_native)]
            if active
                && device.vi.raster.is_some()
                && reg == VI_V_SYNC_REG
                && device.vi.half_lines != device.vi.configured_half_lines()
            {
                retime_field(device, now);
            }
        }
        VI_V_INTR_REG if changed & VI_V_MASK != 0 => {
            reprogram_vertical_interrupt(device, now);
        }
        VI_ORIGIN_REG if changed != 0 && !device.in_rollback() => {
            device.ui.video.frames += 1;
        }
        _ => {}
    }
    #[cfg(cartello_native)]
    if changed != 0
        && matches!(reg, 2 | VI_V_START_REG | VI_ORIGIN_REG)
        && device.vi.half_lines != 0
    {
        // Repoint the bus, retaining every previously sampled row.
        reserve_video(device);
    }
    #[cfg(not(cartello_native))]
    ui::video::set_register(reg as u32, value);
}

// A live change to V_SYNC changes the next wrap, without resetting
// the horizontal oscillator or replaying any lines already scanned.
#[cfg(cartello_native)]
fn retime_field(d: &mut device::Device, now: u64) {
    let elapsed = elapsed_field_cycles(d, now);
    let vi = &mut d.vi;
    let mut clock = vi.raster.unwrap();
    vi.half_lines = vi.configured_half_lines();
    let current = clock.row(elapsed, vi.clock);
    clock.rows = (vi.half_lines - vi.current_field())
        .div_ceil(2)
        .max(current + 1);
    vi.field_cycles = (clock.time(clock.rows) / vi.clock).max(1);
    vi.raster = Some(clock);
    let end = now + vi.field_cycles.saturating_sub(elapsed);
    device::events::create_event_at(d, device::events::EVENT_TYPE_VI_FIELD, end);
    reprogram_vertical_interrupt(d, now);
    reserve_video(d);
    next_scanline(d);
}

#[cfg(cartello_native)]
fn next_scanline(d: &mut device::Device) {
    let vi = &d.vi;
    let lines = d.native.lines.as_ref().unwrap();
    if vi.half_lines == 0 || lines.row >= lines.height() {
        device::events::remove_event(d, device::events::EVENT_TYPE_UPDATE_SCREEN);
        return;
    }
    // Schedule relative to the field origin, never from late host completion.
    let first = if vi.regs[VI_V_SYNC_REG] >= 600 {
        45
    } else {
        35
    };
    let line = first + 2 * lines.row as u64 - vi.current_field();
    let when = field_end(d)
        .saturating_sub(vi.field_cycles - vi.cycles_at_line(line.min(vi.half_lines - 1)));
    device::events::create_event_at(d, device::events::EVENT_TYPE_UPDATE_SCREEN, when);
}

#[cfg(cartello_native)]
pub fn update_screen(device: &mut device::Device) {
    if device.native.lines.is_some() {
        crate::native::sample_line(device);
        next_scanline(device);
    } else {
        crate::native::field(device);
    }
}

#[cfg(not(cartello_native))]
pub fn update_screen(device: &mut device::Device) {
    let in_rollback = device.in_rollback();
    if !in_rollback {
        // Weave serrated output in the renderer even if the guest counter is progressive.
        ui::video::set_register(VI_CURRENT_REG as u32, device.vi.scanout_field as u32);
        ui::video::render_frame();
    }

    let (speed_limiter_toggled, paused) = ui::video::check_callback(device);

    if speed_limiter_toggled || in_rollback {
        reset_pace_deadline(device);
    }

    if !in_rollback && device.ui.speed_limiter.enabled {
        speed_limiter(device);
    }

    if !in_rollback {
        if !ui::video::update_screen() {
            device.ui.video.graphics_failed = true;
            device.cpu.running = false;
            return;
        }
        device::ai::finish_field(device);
        #[cfg(cartello_profile)]
        if let Some(trace) = device.ui.video.behavior.as_mut() {
            trace.field(&device.vi.regs);
        }
        device.ui.speed_limiter.frame_counter += 1;
        ui::video::record_field(&mut device.ui.video);
    }

    // Loading restores CPU state, so don't let a pending load undo a stop.
    if device.cpu.running && !device.online() && device.bk2_playback.is_none() {
        savestates::process_savestates(device);
    }

    #[cfg(feature = "netplay")]
    if device.netplay.is_some() {
        device.netplay.as_mut().unwrap().inputs = crate::netplay::process_requests(device);
        return;
    }
    // Stop at a boundary that can be saved exactly as displayed.
    if paused && device.cpu.running && savestates::can_save(device) {
        if crate::hardcore_enabled() {
            ui::video::onscreen_message(
                "Cannot pause in RA hardcore mode",
                ui::video::MESSAGE_LENGTH_MESSAGE_SHORT,
            );
        } else {
            let seconds = frame_time(device);
            ui::video::pause_loop(device, seconds);
            reset_pace_deadline(device);
        }
    }
}

pub fn field_event(device: &mut device::Device) {
    let start = device.cpu.next_event_count;
    if device.vi.regs[VI_V_SYNC_REG] & VI_V_MASK != 0
        && let Some(playback) = &mut device.bk2_playback
    {
        playback.advance();
    }

    if device.vi.half_lines != 0 {
        if device.cheats.enabled {
            cheats::execute_cheats(device);
        }
        #[cfg(feature = "achievements")]
        crate::retroachievements::do_frame();
    }

    #[cfg(cartello_native)]
    if device.native.lines.is_some() {
        if device.vi.half_lines != 0 {
            crate::native::field(device);
        }
        schedule_field(device, start);
        return;
    }
    schedule_field(device, start);
    // A serrated field ends before the guest can read the new parity and
    // update ORIGIN. Waiting until V_START would display the next buffer.
    #[cfg(cartello_native)]
    if device.vi.regs[VI_STATUS_REG] & 0x40 != 0 && device.vi.half_lines & 1 != 0 {
        update_screen(device);
        return;
    }
    let vi = &device.vi;
    let v_start = u64::from((vi.regs[VI_V_START_REG] >> 16) & VI_V_MASK);
    // Let the vblank handler update the framebuffer before scanout.
    let offset = if v_start < vi.half_lines {
        vi.cycles_at_line(v_start)
    } else {
        0
    };
    device::events::create_event_at(
        device,
        device::events::EVENT_TYPE_UPDATE_SCREEN,
        start + offset,
    );
}

pub fn vertical_interrupt_event(device: &mut device::Device) {
    #[cfg(cartello_native)]
    if device.native.timing {
        device.native.vertical_event(
            device.cpu.cop0.regs[device::cop0::COP0_COUNT_REG],
            16,
            device.vi.regs[VI_V_INTR_REG],
            current_line(device) >> 1,
        );
    }
    device::mi::set_rcp_interrupt(device, device::mi::MI_INTR_VI);
}

#[cfg(cartello_native)]
pub(crate) fn refresh_clock(d: &mut device::Device) {
    let now = d.cpu.cop0.regs[device::cop0::COP0_COUNT_REG] * device::bus::CPU;
    let clocks = u64::from((d.vi.regs[VI_H_SYNC_REG] & 0xfff) + 1);
    let period = clocks * d.cpu.clock_rate * device::bus::CPU;
    d.native.bus.traffic.banks.configure(
        now,
        d.ri.regs[device::ri::RI_REFRESH_REG],
        period,
        d.vi.clock,
    );
}

pub fn init(device: &mut device::Device) {
    // Match the NTSC crystal used by pinned ares. A restored v1
    // device keeps its own serialized oscillator.
    let ntsc = if cfg!(cartello_native) {
        48_681_818
    } else {
        48_681_812
    };
    device.vi.clock = if device.cart.pal { 49_656_530 } else { ntsc };
    device.vi.regs[VI_V_INTR_REG] = VI_V_MASK;
    device.vi.regs[VI_H_SYNC_REG] = 0x7ff;
    #[cfg(cartello_native)]
    refresh_clock(device);
    schedule_field(device, device.cpu.cop0.regs[device::cop0::COP0_COUNT_REG]);
}

fn reset_pace_deadline(device: &mut device::Device) {
    device.ui.speed_limiter.next_pace_deadline = None;
}

fn speed_limiter(device: &mut device::Device) {
    let interval = std::time::Duration::from_secs_f64(frame_time(device));

    #[cfg(feature = "netplay")]
    let mut interval = interval;
    #[cfg(feature = "netplay")]
    if let Some(netplay) = &device.netplay {
        let ahead = netplay.session.frames_ahead();
        if ahead > 0 {
            interval = interval.mul_f64(1.0 + 0.05 * ahead.min(2) as f64);
        } else if ahead < 0 {
            interval = interval.mul_f64(1.0 - 0.05 * (-ahead).min(2) as f64);
        }
    }

    // Pace every field against the guest VI period. Sleeping in groups
    // of two or three produces bursts, particularly for 50 Hz output.
    let deadline = &mut device.ui.speed_limiter.next_pace_deadline;
    if let Some(target) = *deadline
        && let Some(wait) = target.checked_duration_since(std::time::Instant::now())
        && !wait.is_zero()
    {
        std::thread::sleep(wait);
    }
    *deadline = Some(next_deadline(
        *deadline,
        std::time::Instant::now(),
        interval,
    ));
}

fn next_deadline(
    previous: Option<std::time::Instant>,
    now: std::time::Instant,
    interval: std::time::Duration,
) -> std::time::Instant {
    // Don't accumulate wake-up jitter. After a missed field, restart
    // from the actual presentation time instead of replaying a backlog.
    previous
        .map(|t| t + interval)
        .filter(|t| *t > now)
        .unwrap_or(now + interval)
}

#[cfg(test)]
mod tests {
    use super::next_deadline;
    use std::time::{Duration, Instant};

    #[test]
    fn pace_keeps_phase_and_discards_a_backlog() {
        let t = Instant::now();
        let pal = Duration::from_millis(20);
        let ntsc = Duration::from_secs_f64(1.0 / 59.94);
        assert_eq!(next_deadline(None, t, pal), t + pal);
        let late = t + Duration::from_millis(1);
        assert_eq!(next_deadline(Some(t), late, pal), t + pal);
        assert_eq!(next_deadline(Some(t), late, ntsc), t + ntsc);
        assert_eq!(next_deadline(Some(t), t + pal, pal), t + pal * 2);
        let restart = t + Duration::from_secs(5);
        assert_eq!(next_deadline(Some(t), restart, ntsc), restart + ntsc);
    }
}
