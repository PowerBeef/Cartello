use crate::device;
use crate::ui;

const BYTES_PER_FRAME: usize = 4; // Stereo, signed 16-bit samples.
const TARGET_FRAMES: f64 = 2.0;
const MAX_FRAMES: f64 = 12.0;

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
    update_freq(device);
}

fn reset_stream(audio: &mut ui::Audio) {
    audio.primary_buffer.clear();
    audio.fields_to_hold = 1;
    unsafe {
        sdl3_sys::audio::SDL_ClearAudioStream(audio.audio_stream);
        sdl3_sys::audio::SDL_SetAudioStreamFrequencyRatio(audio.audio_stream, 1.0);
    }
    audio.frequency_ratio = 1.0;
}

pub fn init_game_audio(device: &mut device::Device) {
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
    let target_bytes =
        (bytes_per_video_frame * TARGET_FRAMES) as usize / BYTES_PER_FRAME * BYTES_PER_FRAME;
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
        if queued >= 0 && available >= 0 {
            let queued_frames = queued as f64 / bytes_per_video_frame;
            // Resampling retains input bytes even after all playable output is consumed.
            let starved = available == 0;
            audio.starvation_count += u64::from(starved);
            // Test the existing backlog: a large arriving DMA block alone is
            // not evidence that playback has fallen behind.
            let overrun = queued_frames > MAX_FRAMES;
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
                sdl3_sys::audio::SDL_PutAudioStreamData(
                    stream,
                    audio.silence_buffer.as_ptr().cast(),
                    padding as i32,
                );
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
    }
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
