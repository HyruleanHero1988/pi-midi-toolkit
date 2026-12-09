//! Audio device wiring: drain rings, render, interleave. Nothing else.
//!
//! The callback body is deliberately boring — every expensive thing (allocating a
//! clip, sending MIDI bytes, writing a log line) happens on another thread.
//!
//! The stream stays up once opened. Mixer unmute is re-applied for a few
//! seconds after open (jack-detect races the first `amixer`). A reopen happens
//! on a stream error or SET → AUDIO.
//!
//! Do not re-list devices while the stream is running. cpal's device listing
//! opens every ALSA plugin (JACK, Pulse, OSS, dmix). On this Pi that pegs a
//! core and returns POLLERR on the live headphone PCM.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, Device, SampleFormat, StreamConfig};
use jambox_core::{
    JamboxEngine, LatestTouch, MidiOutSink, ScheduledCommand, WaveBank, MAX_BLOCK_COMMANDS,
    MAX_RENDER_BLOCK, MAX_TOUCH_VOICES,
};
use tracing::{info, warn};

use crate::bus::{AudioSide, StatusPacket};
use crate::capture::CaptureRing;
use crate::scope::ScopeTap;

/// Conservative first explicit period; architecture primary target is 512.
pub const PREFERRED_BLOCK: u32 = 512;
const SCRATCH_FRAMES: usize = MAX_RENDER_BLOCK;

const HOTPLUG_POLL: Duration = Duration::from_millis(400);
const WATCH_POLL: Duration = Duration::from_millis(200);
const BACKOFF_START: Duration = Duration::from_millis(250);
const BACKOFF_MAX: Duration = Duration::from_secs(4);

const RANK_FILTER: i32 = 1_000;
/// Prefer HiFiBerry / HAT I2S over bcm2835 Headphones when both are present.
const RANK_HIFIBERRY: i32 = 200;
const RANK_ANALOG: i32 = 100;

#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    #[error("no output device available")]
    NoDevice,
    #[error("device config error: {0}")]
    Config(String),
    #[error("stream build failed: {0}")]
    Build(String),
}

/// Ignore brief POLLERR while the callback is still ticking (ms).
/// Reopening scans every ALSA plugin and is the silence people hear as a dropout.
const REOPEN_DEBOUNCE_MS: u64 = 1_500;

/// Shared reopen / liveness flags between IPC, the device callback, and the supervisor.
pub struct AudioHealth {
    last_callback_ms: AtomicU64,
    /// Output stream asked to reopen. Capture uses [`Self::capture_error`] so a
    /// mic glitch does not tear down the headphone stream.
    pub(crate) error: AtomicBool,
    pub(crate) capture_error: AtomicBool,
    /// Bumped by SET → AUDIO so both output and capture supervisors reopen.
    reopen_gen: AtomicU64,
    /// Stall / POLLERR reopens (not intentional SET → AUDIO). Probe uses this.
    stream_reopens: Arc<AtomicU64>,
    /// Live output sample rate (Hz). 0 = output not running.
    /// Capture waits for this and opens at the same rate (HiFiBerry duplex).
    output_sample_rate: AtomicU32,
    /// cpal name of the live output device (e.g. `hw:CARD=sndrpihifiberry,DEV=0`).
    output_device: std::sync::Mutex<String>,
    /// Name substring used by [`pick_output`]. Empty = ranked AUTO.
    /// Changed live from Settings via `audio_select`.
    output_filter: std::sync::Mutex<String>,
    /// Name substring used by capture [`pick_input`]. Empty = AUTO
    /// (USB mic if present, else HiFiBerry line-in).
    input_filter: std::sync::Mutex<String>,
    /// cpal name of the live capture device.
    input_device: std::sync::Mutex<String>,
    /// Device names from the last safe enumeration. Re-listing while hw: play
    /// is up opens soft plugins and breaks duplex — Settings reads these.
    listed_outputs: std::sync::Mutex<Vec<String>>,
    listed_inputs: std::sync::Mutex<Vec<String>>,
}

impl AudioHealth {
    pub fn new() -> Self {
        Self {
            last_callback_ms: AtomicU64::new(0),
            error: AtomicBool::new(false),
            capture_error: AtomicBool::new(false),
            reopen_gen: AtomicU64::new(0),
            stream_reopens: Arc::new(AtomicU64::new(0)),
            output_sample_rate: AtomicU32::new(0),
            output_device: std::sync::Mutex::new(String::new()),
            output_filter: std::sync::Mutex::new(String::new()),
            input_filter: std::sync::Mutex::new(String::new()),
            input_device: std::sync::Mutex::new(String::new()),
            listed_outputs: std::sync::Mutex::new(Vec::new()),
            listed_inputs: std::sync::Mutex::new(Vec::new()),
        }
    }

    pub fn request_reopen(&self) {
        self.reopen_gen.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn reopen_gen(&self) -> u64 {
        self.reopen_gen.load(Ordering::Relaxed)
    }

    pub(crate) fn note_stream_reopen(&self) {
        self.stream_reopens.fetch_add(1, Ordering::Relaxed);
    }

    pub fn stream_reopens(&self) -> u64 {
        self.stream_reopens.load(Ordering::Relaxed)
    }

    pub(crate) fn stream_reopens_counter(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.stream_reopens)
    }

    pub(crate) fn set_output_sample_rate(&self, rate: u32) {
        self.output_sample_rate.store(rate, Ordering::Relaxed);
    }

    pub(crate) fn output_sample_rate(&self) -> u32 {
        self.output_sample_rate.load(Ordering::Relaxed)
    }

    pub(crate) fn set_output_device(&self, name: &str) {
        if let Ok(mut guard) = self.output_device.lock() {
            *guard = name.to_string();
        }
    }

    pub(crate) fn output_device(&self) -> String {
        self.output_device
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn set_output_filter(&self, filter: &str) {
        if let Ok(mut guard) = self.output_filter.lock() {
            *guard = filter.to_string();
        }
    }

    pub fn output_filter(&self) -> String {
        self.output_filter
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn set_input_filter(&self, filter: &str) {
        if let Ok(mut guard) = self.input_filter.lock() {
            *guard = filter.to_string();
        }
    }

    pub fn input_filter(&self) -> String {
        self.input_filter
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn set_input_device(&self, name: &str) {
        if let Ok(mut guard) = self.input_device.lock() {
            *guard = name.to_string();
        }
    }

    pub fn input_device(&self) -> String {
        self.input_device
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn set_listed_outputs(&self, names: Vec<String>) {
        if let Ok(mut guard) = self.listed_outputs.lock() {
            *guard = names;
        }
    }

    pub fn listed_outputs(&self) -> Vec<String> {
        self.listed_outputs
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn set_listed_inputs(&self, names: Vec<String>) {
        if let Ok(mut guard) = self.listed_inputs.lock() {
            *guard = names;
        }
    }

    pub fn listed_inputs(&self) -> Vec<String> {
        self.listed_inputs
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }
}

impl Default for AudioHealth {
    fn default() -> Self {
        Self::new()
    }
}

/// Heap engine + rings. The cpal callback holds a raw pointer at this allocation;
/// the supervisor never moves it while a stream is alive, and never locks it.
struct RenderState {
    audio: AudioSide,
    engine: JamboxEngine,
    scheduled: Vec<ScheduledCommand>,
    midi_out: MidiOutSink,
    mono: Vec<f32>,
    /// Mic / line samples for this output block (drained from [`CaptureRing`]).
    input_l: Vec<f32>,
    input_r: Vec<f32>,
    capture: Arc<CaptureRing>,
    scope: Arc<ScopeTap>,
    /// Shared with [`AudioHealth`]; callback only loads the atomic.
    stream_reopens: Arc<AtomicU64>,
    touch_scratch: [LatestTouch; MAX_TOUCH_VOICES + 3],
    peak_micros: u32,
    xruns: u64,
    sample_rate: u32,
    channels: u16,
}

#[derive(Clone, Copy)]
struct StatePtr(*mut RenderState);
// SAFETY: the supervisor owns the Box for the process lifetime and only
// drops the cpal stream (joining the callback) before touching RenderState
// again. The callback never frees it. Send so cpal can move the closure.
unsafe impl Send for StatePtr {}

impl StatePtr {
    fn as_mut(self) -> &'static mut RenderState {
        // SAFETY: see StatePtr Send comment; stream drop joins the callback
        // before the supervisor reuses the Box.
        unsafe { &mut *self.0 }
    }
}

impl RenderState {
    fn new(
        audio: AudioSide,
        bank: WaveBank,
        sample_rate: u32,
        channels: u16,
        capture: Arc<CaptureRing>,
        scope: Arc<ScopeTap>,
        stream_reopens: Arc<AtomicU64>,
    ) -> Self {
        let mut engine = JamboxEngine::with_bank(sample_rate as f64, bank);
        engine.sync_fx_slots();
        scope.set_rate(sample_rate);
        Self {
            audio,
            engine,
            scheduled: Vec::with_capacity(MAX_BLOCK_COMMANDS),
            midi_out: MidiOutSink::new(),
            mono: vec![0.0; SCRATCH_FRAMES],
            input_l: vec![0.0; SCRATCH_FRAMES],
            input_r: vec![0.0; SCRATCH_FRAMES],
            capture,
            scope,
            stream_reopens,
            touch_scratch: [LatestTouch {
                owner: 0,
                x: 0.0,
                y: 0.0,
                channel: 0,
                velocity: 0,
            }; MAX_TOUCH_VOICES + 3],
            peak_micros: 0,
            xruns: 0,
            sample_rate,
            channels,
        }
    }

    fn prepare_for_device(&mut self, sample_rate: u32, channels: u16) {
        self.engine.set_sample_rate(sample_rate as f64);
        self.sample_rate = sample_rate;
        self.channels = channels;
        self.scope.set_rate(sample_rate);
    }
}

/// HDMI / vc4 names steal the default after an analog unplug; skip them unless
/// they are the only outputs left.
pub fn is_hdmi_output(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.contains("hdmi") || n.contains("vc4") || n.contains("mai pcm")
}

/// bcm2835 analog / headphone jack (the Pi speaker cable).
pub fn is_analog_output(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.contains("headphone") || n.contains("bcm2835") || n.contains("analog")
}

/// HiFiBerry DAC / DAC+ADC (and similar I2S HATs).
pub fn is_hifiberry_output(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.contains("hifiberry") || n.contains("dacplus") || n.contains("sndrpihifiberry")
}

fn filter_names_controller(filter: &str) -> bool {
    let filter = filter.trim();
    !filter.is_empty() && midi_core::port_looks_like_controller_io(filter)
}

/// Higher is better. HDMI names are not ranked here — callers skip them first.
pub fn output_rank(name: &str, filter: &str) -> i32 {
    let n = name.to_ascii_lowercase();
    let mut rank = 1;
    if is_hifiberry_output(name) {
        rank += RANK_HIFIBERRY;
    } else if is_analog_output(name) {
        rank += RANK_ANALOG;
    }
    let filter = filter.trim().to_ascii_lowercase();
    if !filter.is_empty() && n.contains(&filter) {
        rank += RANK_FILTER;
    }
    rank
}

/// Choose a device name the same way [`pick_output`] does (pure, for tests).
pub fn select_output_name<'a>(names: &[&'a str], filter: &str) -> Option<&'a str> {
    let mut best: Option<(i32, &'a str)> = None;
    let mut hdmi: Option<&'a str> = None;
    for name in names {
        if is_hdmi_output(name) {
            if hdmi.is_none() {
                hdmi = Some(*name);
            }
            continue;
        }
        if midi_core::port_looks_like_controller_io(name) && !filter_names_controller(filter) {
            continue;
        }
        let rank = output_rank(name, filter);
        match best {
            None => best = Some((rank, *name)),
            Some((r, _)) if rank > r => best = Some((rank, *name)),
            _ => {}
        }
    }
    best.map(|(_, n)| n).or(hdmi)
}

/// Pick an output device, preferring a name substring (e.g. `headphone`).
/// HDMI is skipped while any analog/USB output exists.
pub fn pick_output(name_filter: &str) -> Result<Device, AudioError> {
    pick_output_tracked(name_filter, None)
}

pub fn pick_output_tracked(
    name_filter: &str,
    health: Option<&AudioHealth>,
) -> Result<Device, AudioError> {
    let host = cpal::default_host();
    let mut named: Vec<(String, Device)> = Vec::new();
    if let Ok(devices) = host.output_devices() {
        for device in devices {
            let name = device.name().unwrap_or_default();
            named.push((name, device));
        }
    }
    if let Some(h) = health {
        h.set_listed_outputs(named.iter().map(|(n, _)| n.clone()).collect());
    }
    let names: Vec<&str> = named.iter().map(|(n, _)| n.as_str()).collect();
    let Some(chosen) = select_output_name(&names, name_filter) else {
        return host.default_output_device().ok_or(AudioError::NoDevice);
    };
    if is_hdmi_output(chosen) {
        warn!(device = %chosen, "audio: only HDMI outputs found");
    } else if !name_filter.trim().is_empty() && output_rank(chosen, name_filter) < RANK_FILTER {
        warn!(
            filter = %name_filter.trim(),
            picked = %chosen,
            "no output device matched filter; using analog/non-HDMI"
        );
    }
    let chosen = chosen.to_string();
    named
        .into_iter()
        .find(|(n, _)| n == &chosen)
        .map(|(_, d)| d)
        .or_else(|| host.default_output_device())
        .ok_or(AudioError::NoDevice)
}

/// List output devices for commissioning.
pub fn list_outputs() -> Vec<String> {
    let host = cpal::default_host();
    let mut out = Vec::new();
    if let Ok(devices) = host.output_devices() {
        for device in devices {
            if let Ok(name) = device.name() {
                out.push(name);
            }
        }
    }
    out
}

pub struct RunningStream {
    _stream: cpal::Stream,
    pub sample_rate: u32,
    pub channels: u16,
    pub buffer_label: String,
}

/// Own the output for the life of `running`. Reopens on SET → AUDIO / `audio_select`.
pub fn spawn_output(
    filter: String,
    audio: AudioSide,
    bank: WaveBank,
    preferred_frames: u32,
    health: Arc<AudioHealth>,
    capture: Arc<CaptureRing>,
    scope: Arc<ScopeTap>,
    running: Arc<AtomicBool>,
) {
    health.set_output_filter(&filter);
    let _ = std::thread::Builder::new()
        .name("jambox-audio-out".into())
        .spawn(move || {
            supervisor(
                audio,
                bank,
                preferred_frames,
                health,
                capture,
                scope,
                running,
            )
        });
}

fn supervisor(
    audio: AudioSide,
    bank: WaveBank,
    preferred_frames: u32,
    health: Arc<AudioHealth>,
    capture: Arc<CaptureRing>,
    scope: Arc<ScopeTap>,
    running: Arc<AtomicBool>,
) {
    let mut pending_audio = Some(audio);
    let mut pending_bank = Some(bank);
    let mut state: Option<Box<RenderState>> = None;
    let mut backoff = BACKOFF_START;
    let mut announced_wait = false;

    {
        let filter = health.output_filter();
        if !filter.trim().is_empty() {
            info!(filter = %filter, "audio: opening output (SET → AUDIO to reopen)");
        } else {
            info!("audio: opening output (SET → AUDIO to reopen)");
        }
    }

    while running.load(Ordering::Relaxed) {
        let filter = health.output_filter();
        let device = match pick_output_tracked(&filter, Some(&health)) {
            Ok(d) => d,
            Err(err) => {
                if !announced_wait {
                    warn!(%err, "audio: no output yet; waiting for a card");
                    announced_wait = true;
                }
                std::thread::sleep(HOTPLUG_POLL);
                continue;
            }
        };
        announced_wait = false;
        restore_mixer();

        let supported = match device.default_output_config() {
            Ok(c) => c,
            Err(err) => {
                warn!(%err, "audio: device config failed");
                std::thread::sleep(backoff);
                backoff = next_backoff(backoff);
                continue;
            }
        };
        let sample_rate = supported.sample_rate().0;
        let channels = supported.channels();

        let render = match state.as_mut() {
            Some(existing) => {
                existing.prepare_for_device(sample_rate, channels);
                existing
            }
            None => {
                state = Some(Box::new(RenderState::new(
                    pending_audio.take().expect("audio side"),
                    pending_bank.take().expect("wave bank"),
                    sample_rate,
                    channels,
                    Arc::clone(&capture),
                    Arc::clone(&scope),
                    health.stream_reopens_counter(),
                )));
                state.as_mut().expect("state just inserted")
            }
        };

        match open_stream(&device, render, &health, preferred_frames) {
            Ok(stream) => {
                let out_name = device.name().unwrap_or_default();
                info!(
                    device = %out_name,
                    sample_rate = stream.sample_rate,
                    channels = stream.channels,
                    buffer = %stream.buffer_label,
                    "audio: running"
                );
                // cpal's ALSA Device opens BOTH playback and capture PCMs at
                // enumerate time. build_output_stream takes playback; the idle
                // capture handle stays held and blocks HiFiBerry line-in duplex.
                // Stream owns playback — drop Device so capture is released.
                drop(device);
                health.set_output_device(&out_name);
                health.set_output_sample_rate(stream.sample_rate);
                backoff = BACKOFF_START;
                watch_stream(&running, &health);
                health.set_output_sample_rate(0);
                health.set_output_device("");
                drop(stream);
                if running.load(Ordering::Relaxed) {
                    info!("audio: reopening output");
                }
            }
            Err(err) => {
                health.set_output_sample_rate(0);
                health.set_output_device("");
                warn!(%err, "audio: stream failed; retrying");
                std::thread::sleep(backoff);
                backoff = next_backoff(backoff);
            }
        }
    }
}

fn watch_stream(running: &AtomicBool, health: &AudioHealth) {
    health.error.store(false, Ordering::Relaxed);
    health.last_callback_ms.store(0, Ordering::Relaxed);
    let start_gen = health.reopen_gen();
    let started = Instant::now();
    let mut mixer_kicks = 0u32;
    let mut last_mixer = Instant::now()
        .checked_sub(Duration::from_secs(2))
        .unwrap_or_else(Instant::now);
    while running.load(Ordering::Relaxed) {
        if health.reopen_gen() != start_gen {
            break;
        }
        if health.error.load(Ordering::Relaxed) {
            let last = health.last_callback_ms.load(Ordering::Relaxed);
            let age = now_ms().saturating_sub(last);
            // A POLLERR while the callback is still running is a glitch (another
            // ALSA open, a late xrun). Reopening scans every plugin and is the
            // silence you hear. Only reopen once the callback has actually stopped.
            if last != 0 && age < REOPEN_DEBOUNCE_MS {
                health.error.store(false, Ordering::Relaxed);
            } else {
                warn!("audio: output stalled — reopening stream");
                health.note_stream_reopen();
                break;
            }
        }
        // Jack-detect often mutes the analog path after the stream is already
        // open. Re-apply the mixer a few times, spaced out — amixer storms on
        // every WATCH_POLL peg a core and show up as periodic dropouts.
        if mixer_kicks < 4
            && started.elapsed() < Duration::from_secs(8)
            && last_mixer.elapsed() >= Duration::from_secs(1)
        {
            restore_mixer();
            mixer_kicks += 1;
            last_mixer = Instant::now();
        }
        std::thread::sleep(WATCH_POLL);
    }
}

fn next_backoff(prev: Duration) -> Duration {
    prev.saturating_mul(2).min(BACKOFF_MAX)
}

fn now_ms() -> u64 {
    static ORIGIN: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    ORIGIN
        .get_or_init(Instant::now)
        .elapsed()
        .as_millis()
        .min(u128::from(u64::MAX)) as u64
}

/// Best-effort analog unmute + safe playback level. Jack-detect / HDMI steal
/// often leaves Headphone muted after a cable pull; bcm2835 PCM also likes to
/// sit at +4 dB which turns soft-limited peaks into cyclic PWM static.
fn restore_mixer() {
    #[cfg(target_os = "linux")]
    {
        use std::process::{Command, Stdio};
        let quiet = |cmd: &mut Command| {
            let _ = cmd
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        };
        // Unmute every card. The default card is often HDMI, so a bare
        // `amixer sset Headphone` never touches the analog jack — which is
        // why sound stays dead until SET → AUDIO after a cable swap.
        for card in 0..4 {
            let card = card.to_string();
            let info = Command::new("amixer").args(["-c", &card, "info"]).output();
            let info = info
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).to_ascii_lowercase())
                .unwrap_or_default();
            if info.is_empty() {
                continue;
            }
            if info.contains("bcm2835") || info.contains("headphone") {
                // Force analog. Auto-route stays on HDMI when the Klipsch aux
                // load does not trip the Pi jack-detect pin.
                quiet(Command::new("amixer").args(["-q", "-c", &card, "cset", "numid=3", "1"]));
            }
            // HiFiBerry DAC2 ADC Pro uses Digital (and Analogue) rather than Headphone.
            let ctrls = if info.contains("hifiberry") || info.contains("dacplus") {
                ["Digital", "Analogue", "PCM", "Master", "Speaker"].as_slice()
            } else {
                ["Headphone", "Headphones", "PCM", "Master", "Speaker"].as_slice()
            };
            for ctrl in ctrls {
                quiet(Command::new("amixer").args(["-q", "-c", &card, "sset", ctrl, "unmute"]));
                for level in ["0dB", "85%"] {
                    let ok = Command::new("amixer")
                        .args(["-q", "-c", &card, "sset", ctrl, level])
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status()
                        .map(|s| s.success())
                        .unwrap_or(false);
                    if ok {
                        break;
                    }
                }
            }
        }
    }
}

/// Probe which explicit period sizes the device will accept, then open for real.
fn open_stream(
    device: &Device,
    state: &mut RenderState,
    health: &Arc<AudioHealth>,
    preferred_frames: u32,
) -> Result<RunningStream, AudioError> {
    let supported = device
        .default_output_config()
        .map_err(|e| AudioError::Config(e.to_string()))?;
    let sample_rate = supported.sample_rate().0;
    let channels = supported.channels();
    let format = supported.sample_format();
    state.prepare_for_device(sample_rate, channels);

    // cpal Fixed sizes often probe OK on bcm2835 Headphones then immediately
    // XRUN/POLLERR at small periods (512). ALSA Default here is ~2200 frames
    // (~50 ms), and under load peak render approaches that → cyclic static.
    // Prefer a large fixed period (~93 ms) so the Pi 2 has headroom; fall back
    // to Default if Fixed is rejected.
    let mut chosen = "alsa-default".to_string();
    let mut config = StreamConfig {
        channels,
        sample_rate: cpal::SampleRate(sample_rate),
        buffer_size: BufferSize::Default,
    };

    let prefer = if preferred_frames > 0 {
        preferred_frames
    } else if device
        .name()
        .map(|n| {
            let l = n.to_ascii_lowercase();
            l.contains("headphone") || l.contains("bcm2835") || l.contains("analog")
        })
        .unwrap_or(false)
    {
        4096
    } else {
        0
    };

    if prefer > 0 {
        let mut candidates = vec![prefer];
        for size in [4096, 3072, 2048, PREFERRED_BLOCK, 1024, 256] {
            if !candidates.contains(&size) {
                candidates.push(size);
            }
        }
        for frames in candidates {
            let trial = StreamConfig {
                channels,
                sample_rate: cpal::SampleRate(sample_rate),
                buffer_size: BufferSize::Fixed(frames),
            };
            if probe_config(device, &trial, format) {
                config = trial;
                chosen = format!("fixed-{frames}");
                break;
            }
            warn!(frames, "audio: fixed period rejected");
        }
    }

    info!(
        device = %device.name().unwrap_or_default(),
        sample_rate,
        channels,
        format = ?format,
        buffer = %chosen,
        "audio: opening output"
    );

    build_stream(device, &config, format, state, Arc::clone(health), chosen)
}

fn probe_config(device: &Device, config: &StreamConfig, format: SampleFormat) -> bool {
    let err_fn = |_err| {};
    let result = match format {
        SampleFormat::F32 => {
            device.build_output_stream(config, |_data: &mut [f32], _| {}, err_fn, None)
        }
        SampleFormat::I16 => {
            device.build_output_stream(config, |_data: &mut [i16], _| {}, err_fn, None)
        }
        SampleFormat::U16 => {
            device.build_output_stream(config, |_data: &mut [u16], _| {}, err_fn, None)
        }
        _ => return false,
    };
    result.is_ok()
}

fn build_stream(
    device: &Device,
    config: &StreamConfig,
    format: SampleFormat,
    state: &mut RenderState,
    health: Arc<AudioHealth>,
    chosen: String,
) -> Result<RunningStream, AudioError> {
    let sample_rate = state.sample_rate;
    let channels = state.channels;
    let ptr = StatePtr(state as *mut RenderState);

    let health_err = Arc::clone(&health);
    let last_log_ms = AtomicU64::new(0);
    let err_fn = move |err| {
        health_err.error.store(true, Ordering::Relaxed);
        // POLLERR can fire every few microseconds; the supervisor reopens once.
        let now = now_ms();
        let prev = last_log_ms.load(Ordering::Relaxed);
        if now.saturating_sub(prev) >= 2_000 {
            last_log_ms.store(now, Ordering::Relaxed);
            warn!(%err, "audio stream error");
        }
    };

    let stream = match format {
        SampleFormat::F32 => {
            let health = Arc::clone(&health);
            device.build_output_stream(
                config,
                move |data: &mut [f32], _| {
                    health.last_callback_ms.store(now_ms(), Ordering::Relaxed);
                    callback_body(data, channels as usize, sample_rate, ptr.as_mut(), |s| s);
                },
                err_fn,
                None,
            )
        }
        SampleFormat::I16 => {
            let health = Arc::clone(&health);
            device.build_output_stream(
                config,
                move |data: &mut [i16], _| {
                    health.last_callback_ms.store(now_ms(), Ordering::Relaxed);
                    callback_body(data, channels as usize, sample_rate, ptr.as_mut(), |s| {
                        (s.clamp(-1.0, 1.0) * 32767.0) as i16
                    });
                },
                err_fn,
                None,
            )
        }
        SampleFormat::U16 => {
            let health = Arc::clone(&health);
            device.build_output_stream(
                config,
                move |data: &mut [u16], _| {
                    health.last_callback_ms.store(now_ms(), Ordering::Relaxed);
                    callback_body(data, channels as usize, sample_rate, ptr.as_mut(), |s| {
                        ((s.clamp(-1.0, 1.0) * 0.5 + 0.5) * 65535.0) as u16
                    });
                },
                err_fn,
                None,
            )
        }
        other => {
            return Err(AudioError::Config(format!(
                "unsupported sample format {other:?}"
            )))
        }
    }
    .map_err(|e| AudioError::Build(e.to_string()))?;

    stream
        .play()
        .map_err(|e| AudioError::Build(e.to_string()))?;

    Ok(RunningStream {
        _stream: stream,
        sample_rate,
        channels,
        buffer_label: chosen,
    })
}

/// Render one device block. `to_sample` is the only format-specific work.
fn callback_body<S: Copy>(
    data: &mut [S],
    channels: usize,
    sample_rate: u32,
    state: &mut RenderState,
    to_sample: impl Fn(f32) -> S,
) {
    let started = Instant::now();
    let frames = data.len() / channels.max(1);
    if frames == 0 {
        return;
    }
    if frames > state.mono.len() {
        let zero = to_sample(0.0);
        data.iter_mut().for_each(|s| *s = zero);
        state.xruns = state.xruns.saturating_add(1);
        publish_status(
            &mut state.audio,
            &state.engine,
            frames as u32,
            0,
            state.peak_micros,
            state.xruns,
            state.stream_reopens.load(Ordering::Relaxed),
        );
        return;
    }

    drain(state);
    // Dry passthrough owns this callback. A second ALSA playback stream
    // reopens every plugin and POLLERRs the headphone device, so the capture
    // ring is copied here and the synth / punch / bus FX render is skipped.
    if state.engine.input_bypass() {
        state
            .engine
            .apply_scheduled(&state.scheduled, &mut state.midi_out);
        for (_frame, event) in state.midi_out.as_slice() {
            let _ = state.audio.midi_out.push(*event);
        }
        state.midi_out.clear();
        state.scheduled.clear();
    }
    if state.engine.input_bypass() {
        let gain = state.engine.input_level();
        let input_l = &mut state.input_l[..frames];
        let input_r = &mut state.input_r[..frames];
        state.capture.pull_resampled(input_l, input_r, sample_rate);
        for i in 0..frames {
            input_l[i] = (input_l[i] * gain).clamp(-1.0, 1.0);
            input_r[i] = (input_r[i] * gain).clamp(-1.0, 1.0);
        }
        state.scope.push_channels(input_l, input_r);
        for (i, frame_out) in data.chunks_mut(channels).enumerate() {
            let l = block_sample(input_l, i);
            let r = block_sample(input_r, i);
            match frame_out.len() {
                0 => {}
                1 => frame_out[0] = to_sample(0.5 * (l + r)),
                _ => {
                    frame_out[0] = to_sample(l);
                    frame_out[1] = to_sample(r);
                    let mid = to_sample(0.5 * (l + r));
                    for slot in frame_out.iter_mut().skip(2) {
                        *slot = mid;
                    }
                }
            }
        }
        let micros = started.elapsed().as_micros().min(u128::from(u32::MAX)) as u32;
        state.peak_micros = state.peak_micros.max(micros);
        let period_micros =
            (frames as u64).saturating_mul(1_000_000) / u64::from(sample_rate.max(1));
        if u64::from(micros) > period_micros && period_micros > 0 {
            state.xruns = state.xruns.saturating_add(1);
        }
        publish_status(
            &mut state.audio,
            &state.engine,
            frames as u32,
            micros,
            state.peak_micros,
            state.xruns,
            state.stream_reopens.load(Ordering::Relaxed),
        );
        return;
    }
    let n_touch = state.audio.latest.snapshot(&mut state.touch_scratch);
    state.engine.sync_touches(&state.touch_scratch[..n_touch]);

    // Drain mic / line into the engine before render so punch-in hears it.
    let input_l = &mut state.input_l[..frames];
    let input_r = &mut state.input_r[..frames];
    state.capture.pull_resampled(input_l, input_r, sample_rate);
    state.engine.set_input_stereo(input_l, input_r);

    let mut offset = 0usize;
    while offset < frames {
        let n = (frames - offset).min(MAX_RENDER_BLOCK);
        let cmds: &[ScheduledCommand] = if offset == 0 { &state.scheduled } else { &[] };
        let block = &mut state.mono[offset..offset + n];
        state.engine.render(block, cmds, &mut state.midi_out);
        for (_frame, event) in state.midi_out.as_slice() {
            let _ = state.audio.midi_out.push(*event);
        }
        offset += n;
    }

    let (left, right) = state.engine.last_stereo();
    state.scope.push_channels(left, right);
    for (i, frame_out) in data.chunks_mut(channels).enumerate() {
        let l = block_sample(left, i);
        let r = block_sample(right, i);
        match frame_out.len() {
            0 => {}
            1 => frame_out[0] = to_sample(0.5 * (l + r)),
            _ => {
                frame_out[0] = to_sample(l);
                frame_out[1] = to_sample(r);
                let mid = to_sample(0.5 * (l + r));
                for slot in frame_out.iter_mut().skip(2) {
                    *slot = mid;
                }
            }
        }
    }

    let micros = started.elapsed().as_micros().min(u128::from(u32::MAX)) as u32;
    state.peak_micros = state.peak_micros.max(micros);
    let period_micros = (frames as u64).saturating_mul(1_000_000) / u64::from(sample_rate.max(1));
    if u64::from(micros) > period_micros && period_micros > 0 {
        state.xruns = state.xruns.saturating_add(1);
    }
    publish_status(
        &mut state.audio,
        &state.engine,
        frames as u32,
        micros,
        state.peak_micros,
        state.xruns,
        state.stream_reopens.load(Ordering::Relaxed),
    );
}

fn publish_status(
    audio: &mut AudioSide,
    engine: &JamboxEngine,
    callback_frames: u32,
    callback_micros: u32,
    callback_peak_micros: u32,
    xruns: u64,
    stream_reopens: u64,
) {
    let _ = audio.status.push(StatusPacket {
        engine: engine.status(),
        callback_frames,
        callback_micros,
        callback_peak_micros,
        xruns,
        stream_reopens,
    });
}

fn block_sample(mono: &[f32], i: usize) -> f32 {
    mono.get(i).copied().unwrap_or(0.0)
}

/// Drain both command rings and any clip swaps. Allocation-free.
fn drain(state: &mut RenderState) {
    state.scheduled.clear();

    while let Ok(update) = state.audio.clips.pop() {
        if let Some(previous) = state.engine.apply_clip_update(
            update.slot as usize,
            update.clip,
            update.mode,
            update.tone,
            update.voice,
        ) {
            let _ = state.audio.garbage.push(previous);
        }
    }

    while let Ok(swap) = state.audio.dj_tracks.pop() {
        if let Some(previous) = state.engine.set_dj_track(swap.deck as usize, swap.track, swap.id) {
            let _ = state.audio.dj_garbage.push(previous);
        }
    }
    while let Ok(preview) = state.audio.previews.pop() {
        match preview {
            crate::bus::PreviewUpdate::Play(pcm) => state.engine.track_preview.load_and_play(pcm),
            crate::bus::PreviewUpdate::Stop => state.engine.track_preview.stop(),
        }
    }

    // Live MIDI first so a played note is never behind a UI knob move.
    while state.scheduled.len() < MAX_BLOCK_COMMANDS {
        match state.audio.midi_commands.pop() {
            Ok(command) => state.scheduled.push(ScheduledCommand::now(command)),
            Err(_) => break,
        }
    }
    while state.scheduled.len() < MAX_BLOCK_COMMANDS {
        match state.audio.control_commands.pop() {
            Ok(command) => state.scheduled.push(ScheduledCommand::now(command)),
            Err(_) => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hdmi_names_are_detected() {
        assert!(is_hdmi_output("vc4-hdmi-0"));
        assert!(is_hdmi_output("MAI PCM i2s-hifi-0"));
        assert!(is_hdmi_output("bcm2835 HDMI 1"));
        assert!(!is_hdmi_output("bcm2835 Headphones"));
        assert!(!is_hdmi_output("USB Audio Device"));
    }

    #[test]
    fn analog_beats_hdmi_even_when_hdmi_is_defaultish() {
        let names = ["vc4-hdmi", "bcm2835 Headphones"];
        assert_eq!(
            select_output_name(&names, "headphone"),
            Some("bcm2835 Headphones")
        );
        assert_eq!(select_output_name(&names, ""), Some("bcm2835 Headphones"));
    }

    #[test]
    fn analog_preferred_over_usb_when_filter_empty() {
        let names = ["USB Audio Device", "bcm2835 Headphones"];
        assert_eq!(select_output_name(&names, ""), Some("bcm2835 Headphones"));
    }

    #[test]
    fn smk_usb_audio_does_not_steal_headphones() {
        let names = ["SMK-37 Elite USB Audio", "bcm2835 Headphones", "vc4-hdmi"];
        assert_eq!(select_output_name(&names, ""), Some("bcm2835 Headphones"));
        assert_eq!(
            select_output_name(&names, "headphone"),
            Some("bcm2835 Headphones")
        );
        assert_eq!(
            select_output_name(&names, "smk"),
            Some("SMK-37 Elite USB Audio"),
            "SET→AUDIO can still pick the Elite card"
        );
    }

    #[test]
    fn headphone_filter_picks_headphones_over_generic_usb() {
        let names = ["USB Audio Device", "bcm2835 Headphones", "vc4-hdmi"];
        assert_eq!(
            select_output_name(&names, "headphone"),
            Some("bcm2835 Headphones")
        );
    }

    #[test]
    fn hdmi_is_last_resort() {
        let names = ["vc4-hdmi-0", "vc4-hdmi-1"];
        assert_eq!(select_output_name(&names, "headphone"), Some("vc4-hdmi-0"));
    }

    #[test]
    fn empty_list_is_none() {
        assert_eq!(select_output_name(&[], "headphone"), None);
    }

    #[test]
    fn reopen_request_bumps_generation() {
        let health = AudioHealth::new();
        let before = health.reopen_gen();
        health.request_reopen();
        assert_ne!(health.reopen_gen(), before);
        health.request_reopen();
        assert_eq!(health.reopen_gen(), before + 2);
    }

    #[test]
    fn stall_reopen_counter_is_separate_from_set_audio() {
        let health = AudioHealth::new();
        assert_eq!(health.stream_reopens(), 0);
        health.request_reopen();
        assert_eq!(health.stream_reopens(), 0, "SET → AUDIO must not look like a stall");
        health.note_stream_reopen();
        health.note_stream_reopen();
        assert_eq!(health.stream_reopens(), 2);
    }
}
