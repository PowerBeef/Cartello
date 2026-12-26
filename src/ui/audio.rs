use crate::device;
use crate::ui;

const BYTES_PER_FRAME: usize = 4; // Stereo, signed 16-bit samples.
const TARGET_FRAMES: f64 = 2.0;
const MAX_FRAMES: f64 = 12.0;

// Only collected for marked test sessions. SDL's queued bytes describe the
// source buffer before submission, not output-device or end-to-end latency.
#[derive(Default)]
pub struct QueueStats {
    primed: bool,
    trace: Option<Box<QueueTrace>>,
    pub submissions: u64,
    pub initial_empty: u64,
    pub later_empty: u64,
    pub overruns: u64,
    pub total_us: u64,
    pub peak_us: u64,
}

// Opt in only inside a disposable, marked test session. Never log PCM.
struct QueueTrace {
    out: std::io::BufWriter<std::fs::File>,
    start: std::time::Instant,
    field: u64,
}

impl QueueTrace {
    fn open(root: &std::path::Path) -> Option<Box<Self>> {
        use std::io::Write;
        if std::env::var("CARTELLO_TEST_AUDIO_TRACE").as_deref() != Ok("1") {
            return None;
        }
        let file = std::fs::File::create_new(root.join("audio-queue.csv")).ok()?;
        let mut out = std::io::BufWriter::new(file);
        writeln!(
            out,
            "field,time_us,hz,in_frames,queued_frames,available_bytes,pad_frames,output_period_us"
        )
        .ok()?;
        Some(Box::new(Self {
            out,
            start: std::time::Instant::now(),
            field: 0,
        }))
    }
}

impl QueueStats {
    fn observe(&mut self, empty: bool, overrun: bool, queued_seconds: f64) {
        self.submissions += 1;
        self.initial_empty += u64::from(empty && !self.primed);
        self.later_empty += u64::from(empty && self.primed);
        self.primed = true;
        self.overruns += u64::from(overrun);
        let duration = (queued_seconds * 1_000_000.0).round() as u64;
        self.total_us += duration;
        self.peak_us = self.peak_us.max(duration);
    }
}

#[test]
fn queue_observations_distinguish_seeks_from_empty_playback() {
    let mut stats = QueueStats::default();
    stats.observe(true, false, 0.0);
    stats.observe(false, false, 0.020);
    stats.observe(true, false, 0.001);
    stats.primed = false;
    stats.observe(true, false, 0.0);
    stats.observe(false, true, 0.230);
    assert_eq!(stats.submissions, 5);
    assert_eq!(
        (stats.initial_empty, stats.later_empty, stats.overruns),
        (2, 1, 1)
    );
    assert_eq!((stats.total_us, stats.peak_us), (251_000, 230_000));
}

pub fn init(device: &mut device::Device) {
    ui::sdl_init(sdl3_sys::init::SDL_INIT_AUDIO);
    init_game_audio(device);
}

// Correct clock drift before it causes starvation or excessive latency. Slew at most 0.05% per second of submitted audio.
fn frequency_ratio(current: f64, queued_frames: f64, seconds: f64) -> f64 {
    let target = (1.0 + (queued_frames - TARGET_FRAMES) * 0.001).clamp(0.995, 1.005);
    let step = seconds * 0.0005;
    (current + (target - current).clamp(-step, step)).clamp(0.995, 1.005)
}

// Query outside the stream mutex. A host pull can be larger than an N64
// field (e.g. 1,024 frames at 44.1 kHz). Never use the guest DAC rate here.
fn output_period(stream: *mut sdl3_sys::audio::SDL_AudioStream) -> f64 {
    use sdl3_sys::audio::*;
    if stream.is_null() {
        return 0.0;
    }
    let mut spec = SDL_AudioSpec::default();
    let mut frames = 0;
    unsafe {
        let id = SDL_GetAudioStreamDevice(stream);
        if id.0 != 0
            && SDL_GetAudioDeviceFormat(id, &mut spec, &mut frames)
            && spec.freq > 0
            && frames > 0
        {
            return f64::from(frames) / f64::from(spec.freq);
        }
    }
    0.0
}

// When the first pull lands immediately after submission, up to one full
// host period plus one field can be consumed before the next field arrives.
// Allow 1/4 field for scheduling and resampling. Bound the extra reserve to
// one field. Small buffers, unknown formats and fast-forward keep the old floor.
fn recovery_bytes(rate: u64, field: f64, period: f64) -> usize {
    let reserve =
        (1.25 * field + period).clamp(TARGET_FRAMES * field, (TARGET_FRAMES + 1.0) * field);
    (reserve * rate as f64) as usize * BYTES_PER_FRAME
}

pub fn update_freq(device: &mut device::Device) {
    let stream = device.ui.audio.audio_stream;
    if stream.is_null() {
        return;
    }
    let game_audio_spec = sdl3_sys::audio::SDL_AudioSpec {
        format: sdl3_sys::audio::SDL_AUDIO_S16LE,
        freq: device.ai.freq as i32,
        channels: 2,
    };
    unsafe {
        sdl3_sys::audio::SDL_SetAudioStreamFormat(stream, &game_audio_spec, std::ptr::null());
    }
}

// A user load/rewind changes the audible timeline. Netplay rollback must preserve it.
pub fn reset_game_audio(device: &mut device::Device) {
    reset_stream(&mut device.ui.audio);
    device.ui.audio.output_period = output_period(device.ui.audio.audio_stream);
    update_freq(device);
}

fn reset_stream(audio: &mut ui::Audio) {
    audio.primary_buffer.clear();
    if let Some(stats) = &mut audio.queue_stats {
        stats.primed = false;
    }
    audio.fields_to_hold = 1;
    unsafe {
        sdl3_sys::audio::SDL_ClearAudioStream(audio.audio_stream);
        sdl3_sys::audio::SDL_SetAudioStreamFrequencyRatio(audio.audio_stream, 1.0);
    }
    audio.frequency_ratio = 1.0;
}

pub fn init_game_audio(device: &mut device::Device) {
    device.ui.audio.queue_stats = ui::apple::test_root().map(|root| QueueStats {
        trace: QueueTrace::open(root),
        ..QueueStats::default()
    });
    device.ui.audio.fields_to_hold = 1;
    device.ui.audio.frequency_ratio = 1.0;
    let game_audio_spec = sdl3_sys::audio::SDL_AudioSpec {
        format: sdl3_sys::audio::SDL_AUDIO_S16LE,
        freq: device.ai.freq as i32,
        channels: 2,
    };

    device.ui.audio.audio_stream = unsafe {
        sdl3_sys::audio::SDL_OpenAudioDeviceStream(
            sdl3_sys::audio::SDL_AUDIO_DEVICE_DEFAULT_PLAYBACK,
            &game_audio_spec,
            None,
            std::ptr::null_mut(),
        )
    };
    if device.ui.audio.audio_stream.is_null() {
        panic!("Could not create audio stream");
    }
    device.ui.audio.output_period = output_period(device.ui.audio.audio_stream);
    if !unsafe {
        sdl3_sys::audio::SDL_SetAudioStreamGain(device.ui.audio.audio_stream, device.ui.audio.gain)
    } {
        panic!("Could not initialize audio stream");
    }
    unsafe {
        sdl3_sys::audio::SDL_ResumeAudioStreamDevice(device.ui.audio.audio_stream);
    }
}

pub fn close(ui: &mut ui::Ui) {
    close_game_audio(ui);
}

pub fn close_game_audio(ui: &mut ui::Ui) {
    ui.audio.primary_buffer.clear();
    ui.audio.queue_stats = None;
    unsafe {
        if !ui.audio.audio_stream.is_null() {
            sdl3_sys::audio::SDL_DestroyAudioStream(ui.audio.audio_stream);
            ui.audio.audio_stream = std::ptr::null_mut();
        }
    }
}

pub fn lower_audio_volume(ui: &mut ui::Ui) {
    unsafe {
        ui.audio.gain = sdl3_sys::audio::SDL_GetAudioStreamGain(ui.audio.audio_stream) - 0.05;
        if ui.audio.gain < 0.0 {
            ui.audio.gain = 0.0;
        }
        sdl3_sys::audio::SDL_SetAudioStreamGain(ui.audio.audio_stream, ui.audio.gain);
    }
    ui::video::onscreen_message(
        &format!("Audio volume: {:.0}%", ui.audio.gain * 100.0),
        ui::video::MESSAGE_LENGTH_MESSAGE_VERY_SHORT,
    );
}

pub fn raise_audio_volume(ui: &mut ui::Ui) {
    unsafe {
        ui.audio.gain = sdl3_sys::audio::SDL_GetAudioStreamGain(ui.audio.audio_stream) + 0.05;
        if ui.audio.gain > 2.0 {
            ui.audio.gain = 2.0;
        }
        sdl3_sys::audio::SDL_SetAudioStreamGain(ui.audio.audio_stream, ui.audio.gain);
    }
    ui::video::onscreen_message(
        &format!("Audio volume: {:.0}%", ui.audio.gain * 100.0),
        ui::video::MESSAGE_LENGTH_MESSAGE_VERY_SHORT,
    );
}

pub fn play_audio(device: &mut device::Device, dram_addr: usize, length: u64) {
    if device.ui.audio.audio_stream.is_null() {
        return;
    }

    #[cfg(feature = "netplay")]
    if crate::netplay::replaying_audio(device.netplay.as_ref()) {
        return;
    }

    append_samples(
        &mut device.ui.audio.primary_buffer,
        &device.rdram.mem,
        dram_addr,
        length as usize,
    );
    if device.online() {
        flush(device);
    }
}

#[cfg(cartello_native)]
pub fn play_buffer(device: &mut device::Device, bytes: &[u8]) {
    if !device.ui.audio.audio_stream.is_null() {
        append_samples(&mut device.ui.audio.primary_buffer, bytes, 0, bytes.len());
    }
}

fn append_samples(out: &mut Vec<i16>, rdram: &[u8], address: usize, length: usize) {
    // Each native RDRAM word holds right then left in little-endian byte order.
    // AI addresses and lengths are aligned. Unmapped words read as silence.
    let source = rdram.get(address..).unwrap_or_default();
    let (words, _) = source[..source.len().min(length)].as_chunks::<BYTES_PER_FRAME>();
    let samples = length / BYTES_PER_FRAME * 2;
    let end = out.len() + samples;
    out.reserve(samples);
    for word in words {
        out.push(i16::from_le_bytes([word[2], word[3]]));
        out.push(i16::from_le_bytes([word[0], word[1]]));
    }
    out.resize(end, 0);
}

// Hold the first audio-bearing field after opening or seeking. The next
// field can stall on first presentation. Prime with real game samples.
fn ready_to_submit(audio: &mut ui::Audio) -> bool {
    if audio.primary_buffer.is_empty() {
        return false;
    }
    if audio.fields_to_hold > 0 {
        audio.fields_to_hold -= 1;
        return false;
    }
    true
}

pub fn finish_field(device: &mut device::Device) {
    if let Some(trace) = device
        .ui
        .audio
        .queue_stats
        .as_mut()
        .and_then(|stats| stats.trace.as_mut())
    {
        trace.field += 1;
    }
    if ready_to_submit(&mut device.ui.audio) {
        flush(device);
    }
}

// Netplay and DAC rate changes submit immediately, even during priming.
pub fn flush(device: &mut device::Device) {
    if device.ui.audio.primary_buffer.is_empty() {
        return;
    }
    let frame_time = device::vi::frame_time(device);
    let fast_forward = !device.ui.speed_limiter.enabled && !device.online();
    let audio = &mut device.ui.audio;
    // Fast-forward repeatedly replaces a stale backlog. Give each replacement
    // a full recovery reserve plus the current field, never a tiny DMA tail.
    audio.fields_to_hold = if fast_forward { TARGET_FRAMES as u8 } else { 0 };
    queue_audio(
        audio,
        device.ai.freq,
        frame_time,
        device.ui.speed_limiter.enabled,
    );
    audio.primary_buffer.clear();
}

fn queue_audio(audio: &mut ui::Audio, frequency: u64, frame_time: f64, speed_limited: bool) {
    let bytes_per_second = frequency as f64 * BYTES_PER_FRAME as f64;
    let bytes_per_video_frame = bytes_per_second * frame_time;
    if bytes_per_video_frame <= 0.0 || audio.primary_buffer.is_empty() {
        return;
    }

    let incoming = std::mem::size_of_val(audio.primary_buffer.as_slice());
    let target_bytes = recovery_bytes(
        frequency,
        frame_time,
        if speed_limited {
            audio.output_period
        } else {
            0.0
        },
    );
    // The incoming block contributes to the recovery reserve. Only pad its
    // shortfall, so a full block can restart playback without added silence.
    let padding = target_bytes.saturating_sub(incoming);
    // Prepare reusable silence before locking: the playback thread needs this
    // same mutex to consume audio. Only grow the buffer when necessary.
    if audio.silence_buffer.len() < padding {
        audio.silence_buffer.resize(padding, 0);
    }
    let seconds = incoming as f64 / bytes_per_second;
    let stream = audio.audio_stream;
    unsafe {
        if !sdl3_sys::audio::SDL_LockAudioStream(stream) {
            return;
        }
        let queued = sdl3_sys::audio::SDL_GetAudioStreamQueued(stream);
        let available = sdl3_sys::audio::SDL_GetAudioStreamAvailable(stream);
        let mut inserted = 0;
        if queued >= 0 && available >= 0 {
            let queued_frames = queued as f64 / bytes_per_video_frame;
            // Resampling retains input bytes even after all playable output is consumed.
            let starved = available == 0;
            audio.starvation_count += u64::from(starved);
            // Test the existing backlog: a large arriving DMA block alone is
            // not evidence that playback has fallen behind.
            let overrun = queued_frames > MAX_FRAMES;
            if let Some(stats) = &mut audio.queue_stats {
                stats.observe(starved, overrun, queued as f64 / bytes_per_second);
            }
            if overrun {
                // Prefer current game audio over playing an increasingly stale
                // backlog (particularly after fast-forward or a host stall).
                // Queue current game audio immediately, without silence padding.
                sdl3_sys::audio::SDL_ClearAudioStream(stream);
            }
            if starved && !overrun && padding > 0 {
                // SDL supplies silence while starved. Prime a small reserve on
                // recovery so the next host scheduling jitter needn't starve us
                // again, counting the incoming audio toward that reserve.
                // All padding is aligned to complete stereo frames.
                if sdl3_sys::audio::SDL_PutAudioStreamData(
                    stream,
                    audio.silence_buffer.as_ptr().cast(),
                    padding as i32,
                ) {
                    inserted = padding;
                }
            }
            let ratio = if speed_limited {
                frequency_ratio(
                    audio.frequency_ratio,
                    if overrun {
                        TARGET_FRAMES
                    } else if starved {
                        // Retained resampler input isn't playable audio. An
                        // underrun must slow consumption even if this block
                        // is large enough to need no recovery padding.
                        0.0
                    } else {
                        queued_frames
                    },
                    seconds,
                )
            } else {
                1.0
            };
            audio.frequency_ratio = ratio;
            sdl3_sys::audio::SDL_SetAudioStreamFrequencyRatio(stream, ratio as f32);
            sdl3_sys::audio::SDL_PutAudioStreamData(
                stream,
                audio.primary_buffer.as_ptr().cast(),
                incoming as i32,
            );
        }
        sdl3_sys::audio::SDL_UnlockAudioStream(stream);
        if let Some(trace) = audio
            .queue_stats
            .as_mut()
            .and_then(|stats| stats.trace.as_mut())
        {
            use std::io::Write;
            let _ = writeln!(
                trace.out,
                "{},{},{frequency},{},{},{available},{},{}",
                trace.field,
                trace.start.elapsed().as_micros(),
                incoming / BYTES_PER_FRAME,
                queued / BYTES_PER_FRAME as i32,
                inserted / BYTES_PER_FRAME,
                (audio.output_period * 1_000_000.0).round() as u64
            );
        }
    }
}

#[test]
fn reserve_covers_output_pull_phase_and_stays_bounded() {
    for rate in [22047, 26896, 32006] {
        for field in [1.0 / 59.83, 1.0 / 50.0] {
            let lower = recovery_bytes(rate, field, 0.0);
            assert_eq!(
                lower,
                (2.0 * field * rate as f64) as usize * BYTES_PER_FRAME
            );
            assert_eq!(lower, recovery_bytes(rate, field, 256.0 / 48000.0));
            assert_eq!(
                recovery_bytes(rate, field, 1.0),
                (3.0 * field * rate as f64) as usize * BYTES_PER_FRAME
            );
            for period in [1024.0 / 44100.0, 1024.0 / 48000.0, 512.0 / 48000.0] {
                let bytes = recovery_bytes(rate, field, period);
                assert_eq!(bytes % BYTES_PER_FRAME, 0);
                let reserve = (bytes / BYTES_PER_FRAME) as f64 / rate as f64;
                // A pull immediately after submission is the worst phase.
                // Include two milliseconds of producer jitter and resampler history.
                for index in 1..=120 {
                    let elapsed = f64::from(index) * field + 0.002;
                    let consumed = (1.0 + (elapsed / period).floor()) * period;
                    assert!(reserve + f64::from(index - 1) * field > consumed + 0.001);
                }
            }
        }
    }
}

#[test]
fn recovery_pads_only_an_empty_stream_and_preserves_stereo() {
    use sdl3_sys::audio::*;
    // An unbound conversion stream exercises SDL without opening an output device.
    let spec = SDL_AudioSpec {
        format: SDL_AUDIO_S16LE,
        channels: 2,
        freq: 32000,
    };
    let stream = unsafe { SDL_CreateAudioStream(&spec, &spec) };
    assert!(!stream.is_null());
    let mut audio = ui::Audio {
        audio_stream: stream,
        frequency_ratio: 1.0,
        output_period: 1024.0 / 44100.0,
        queue_stats: Some(QueueStats::default()),
        primary_buffer: vec![1, -2, 3, -4],
        ..Default::default()
    };
    let field = 1.0 / 60.0;
    let bytes = recovery_bytes(32000, field, audio.output_period);
    queue_audio(&mut audio, 32000, field, true);
    audio.primary_buffer = vec![5, -6];
    queue_audio(&mut audio, 32000, field, true);
    let mut samples = vec![0i16; bytes / 2 + 2];
    unsafe {
        SDL_SetAudioStreamFrequencyRatio(stream, 1.0);
        SDL_FlushAudioStream(stream);
        let n = SDL_GetAudioStreamData(stream, samples.as_mut_ptr().cast(), (bytes + 4) as i32);
        SDL_DestroyAudioStream(stream);
        assert_eq!(n, (bytes + 4) as i32);
    }
    let (silence, signal) = samples.split_at(samples.len() - 6);
    assert!(silence.iter().all(|&sample| sample == 0));
    assert_eq!(signal, [1, -2, 3, -4, 5, -6]);
    let stats = audio.queue_stats.unwrap();
    assert_eq!(
        (stats.initial_empty, stats.later_empty, stats.overruns),
        (1, 0, 0)
    );
}

#[test]
fn partial_transfers_append_stereo_frames_in_order() {
    let source = [1, 2, 3, 4, 0, 128, 255, 255, 0, 0, 1, 0, 2, 0, 3, 0];
    let mut split = Vec::new();
    append_samples(&mut split, &source, 0, 8);
    append_samples(&mut split, &source, 8, 8);
    assert_eq!(split, [0x403, 0x201, -1, i16::MIN, 1, 0, 3, 2]);
    let mut whole = Vec::new();
    append_samples(&mut whole, &source, 0, 16);
    assert_eq!(split, whole);
    append_samples(&mut split, &source, 16, 8);
    assert_eq!(&split[8..], &[0; 4]);
}

#[test]
fn priming_starts_on_real_samples_and_releases_even_a_short_tail() {
    let mut audio = ui::Audio {
        fields_to_hold: 1,
        ..Default::default()
    };
    assert!(!ready_to_submit(&mut audio));
    audio.primary_buffer.extend([1, 2]);
    assert!(!ready_to_submit(&mut audio));
    assert!(ready_to_submit(&mut audio));
    assert_eq!(audio.primary_buffer, [1, 2]);
    audio.fields_to_hold = TARGET_FRAMES as u8;
    assert!(!ready_to_submit(&mut audio));
    assert!(!ready_to_submit(&mut audio));
    assert!(ready_to_submit(&mut audio));
}
