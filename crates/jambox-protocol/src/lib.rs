//! Versioned, allocation-friendly wire types for jambox clients.
//!
//! The transport is newline-delimited JSON for commissioning compatibility.
//! Semantics matter more than the encoding: edges are reliable and ordered,
//! while native clients coalesce `TouchPhase::Move` before writing them.

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: u16 = 1;
/// Columns in one live master-mix scope frame (min/max pair per column).
pub const SCOPE_COLUMNS: usize = 192;
/// Points in one three-signal wave frame (left, right, and low-passed sub).
pub const WAVE_VIZ_POINTS: usize = 256;
pub const NATIVE_FEATURES: &[&str] = &[
    "touch_sessions",
    "disconnect_release",
    "sample_clock_repeat",
    "runtime_diagnostics",
    "audio_reopen",
    "audio_devices",
    "midi_ports",
    "channel_map",
    "arp",
    "stereo",
    "ui_actions",
];

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TouchPhase {
    Down,
    Move,
    Up,
    Cancel,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RepeatPhase {
    Down,
    Up,
    Cancel,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RepeatDivision {
    Quarter,
    Eighth,
    EighthTriplet,
    Sixteenth,
    QuarterTriplet,
    Half,
    Whole,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Request {
    Hello {
        protocol: u16,
        client: String,
        #[serde(default)]
        realtime_owner: bool,
    },
    NoteOn {
        channel: u8,
        note: u8,
        velocity: u8,
    },
    NoteOff {
        channel: u8,
        note: u8,
    },
    AllNotesOff,
    Panic,
    Synth {
        param: String,
        value: f32,
        /// When set, drum_* params apply to that kit model index (0..15).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        drum: Option<u8>,
    },
    Fx {
        target: FxTargetSpec,
        param: String,
        value: f32,
    },
    /// EP-style punch-in pad. `slot` 0..7, `amount` 0 = off.
    /// `source` 0 keys, 1 drums, 2 mic, 3 SEQ clip voice. Missing → keys.
    PunchFx {
        #[serde(default)]
        source: u8,
        slot: u8,
        amount: f32,
    },
    /// Freeze recent audio on that bus into a loop until released.
    PunchLock {
        #[serde(default)]
        source: u8,
        locked: bool,
    },
    PunchGrab {
        #[serde(default)]
        source: u8,
        active: bool,
    },
    PunchBufferPrio {
        mode: u8,
    },
    /// Idle punch-history ring. Armed buffer FX still records.
    PunchHistory {
        enabled: bool,
    },
    /// Mix pre-punch (dry) audio alongside the wet FX chain.
    PunchDry {
        enabled: bool,
    },
    /// Copy capture to the headphones with no synth, punch, or bus FX.
    InputBypass {
        enabled: bool,
    },
    PunchRptMode {
        mode: u8,
    },
    /// 0 = beat divisions, 1 = smooth span of the capture.
    PunchGrid {
        mode: u8,
    },
    /// When true, Bank A pad notes arm punch FX instead of playing drums.
    PunchPads {
        armed: bool,
    },
    MorphPair {
        a: u16,
        b: u16,
    },
    Tempo {
        bpm: f32,
    },
    BeatsPerBar {
        beats: u8,
    },
    ClipLoad {
        slot: u8,
        #[serde(default)]
        length_ticks: u32,
        #[serde(default)]
        mode: Option<String>,
        /// Brightness captured when the take was written. Live tone does not follow.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tone: Option<f32>,
        /// Morph + voice FX snapshot. Locked clips ignore live FOLLOW / FM.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        voice: Option<WireClipVoice>,
        events: Vec<WireClipEvent>,
    },
    ClipClear {
        slot: u8,
    },
    ClipMode {
        slot: u8,
        mode: String,
    },
    ClipLaunch {
        slot: u8,
        #[serde(default)]
        quantize: Option<String>,
    },
    ClipStop {
        slot: u8,
        #[serde(default)]
        quantize: Option<String>,
    },
    StopAllClips,
    /// Per-slot mix trim (phrase pads 0..15, SEQ/songs on slot 16). 0..2, unity 1.0.
    ClipGain {
        slot: u8,
        value: f32,
    },
    /// Decode and play a short Library preview (control thread decodes).
    TrackPreview {
        path: String,
        #[serde(default = "default_preview_secs")]
        max_secs: f32,
    },
    TrackPreviewStop,
    /// Decode a library track into a DJ deck's RAM (engine worker thread).
    /// An empty `path` ejects the deck.
    DjLoad {
        deck: u8,
        path: String,
        #[serde(default)]
        title: String,
    },
    /// DJ pad edge: `button` is `play` / `cue` / `sync` / `loop`.
    DjPad {
        deck: u8,
        button: String,
        down: bool,
    },
    /// DJ knob, 0..1: `xfade`, `master`, or per deck `level` / `filter` / `tempo`.
    DjParam {
        param: String,
        #[serde(default)]
        deck: u8,
        value: f32,
    },
    /// Loop length as a power of two in beats (−5 = 1/32 … 3 = 8 beats).
    DjLoopLen {
        deck: u8,
        exp: i8,
    },
    /// Move the playhead to `pos` (0..1 of the track); exits any loop.
    DjSeek {
        deck: u8,
        pos: f32,
    },
    /// Move TEMPO by `delta` of fader travel from its current value (touch
    /// drag); ends continuous sync.
    DjTempoNudge {
        deck: u8,
        delta: f32,
    },
    /// Track titles, BPM, and waveform overviews (changes rarely; see `info_gen`).
    DjInfo,
    Status,
    Midi {
        kind: String,
        #[serde(default)]
        channel: u8,
        #[serde(default)]
        note: Option<u8>,
        #[serde(default)]
        velocity: Option<u8>,
        #[serde(default)]
        control: Option<u8>,
        #[serde(default)]
        value: Option<u16>,
    },
    KnobMap {
        mode: String,
        #[serde(default)]
        fx_kind: Option<String>,
        #[serde(default)]
        fx_index: u16,
    },
    /// One KAOSS contact. Native clients guarantee that down/up/cancel are
    /// reliable edges and coalesce move updates by gesture ID.
    Touch {
        gesture: u32,
        phase: TouchPhase,
        x: f32,
        y: f32,
        #[serde(default)]
        channel: u8,
        #[serde(default = "default_velocity")]
        velocity: u8,
    },
    /// A sample-clocked drum repeat owned by one contact.
    Repeat {
        gesture: u32,
        phase: RepeatPhase,
        note: u8,
        #[serde(default = "default_drum_channel")]
        channel: u8,
        #[serde(default = "default_velocity")]
        velocity: u8,
        #[serde(default = "default_repeat_division")]
        division: RepeatDivision,
    },
    /// Rebuild the engine KAOSS note lattice.
    KaossScale {
        #[serde(default)]
        scale_index: u8,
        #[serde(default)]
        key: u8,
        #[serde(default = "default_kaoss_root")]
        root_midi: u8,
        #[serde(default = "default_kaoss_octaves")]
        octaves: u8,
    },
    /// Direct MIDI to the engine's USB/DIN out path (not inject-in).
    MidiEmit {
        kind: String, // "note_on" | "note_off" | "cc"
        channel: u8,
        #[serde(default)]
        note: Option<u8>,
        #[serde(default)]
        velocity: Option<u8>,
        #[serde(default)]
        control: Option<u8>,
        #[serde(default)]
        value: Option<u16>,
    },
    /// Local / Usb / Both for clip playback MIDI+audio and for documenting kaoss
    /// (kaoss routing is mostly UI-driven via MidiEmit + Touch).
    EmitMode {
        target: String, // "clips" | "kaoss"
        mode: String,   // "local" | "usb" | "both"
    },
    /// Drop and reopen the ALSA/cpal output stream without resetting engine state.
    /// Used after a headphone jack swap leaves the PCM open but silent.
    AudioReopen,
    /// List live audio output/input devices and the filters / connected cards.
    AudioDevices,
    /// Change audio output and/or capture name filters and reopen streams.
    /// Empty `output` = AUTO ranked play device. Empty `input` = AUTO capture
    /// (USB mic if present, else HiFiBerry line-in). Omitted fields stay as-is.
    AudioSelect {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        input: Option<String>,
    },
    /// List live MIDI ports and the filters the engine is watching.
    MidiPorts,
    /// Change IN/OUT name filters. Empty input = every class-compliant USB MIDI
    /// device. Empty output = first hardware port.
    /// Omitted fields stay as they are.
    MidiSelect {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        input: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output: Option<String>,
    },
    /// Live 1:N channel remap. `bits[in] == 0` is identity for that input.
    ChannelMap {
        bits: [u16; 16],
    },
    /// Force incoming keyboard note-ons to velocity 127 (MPK workaround).
    /// Applies to every channel, including drum pads.
    FullVel {
        on: bool,
    },
    /// Scale mode: snap keybed notes (not drum pads) to the nearest note in a
    /// scale. `mask` bit `i` = semitone `i` above `root` is in the scale.
    /// Missing fields → C major.
    ScaleLock {
        on: bool,
        #[serde(default)]
        root: u8,
        #[serde(default = "default_scale_mask")]
        mask: u16,
    },
    /// Kaoss Y range: ± bend semitones and the velocity span bottom→top.
    KaossYRange {
        #[serde(default = "default_y_bend")]
        bend_semis: u8,
        #[serde(default = "default_y_vel_min")]
        vel_min: u8,
        #[serde(default = "default_y_vel_max")]
        vel_max: u8,
    },
    /// Remap stick / aftertouch destinations. Missing fields keep the last value.
    MidiAssign {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stick_x: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stick_y: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        aftertouch: Option<String>,
        /// `"bipolar"` (full range, rest = neutral) or `"distance"` (rest = 0,
        /// either direction raises it). Missing keeps the last value.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stick_x_range: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stick_y_range: Option<String>,
    },
    /// Per kit-voice note-repeat map for hardware pads. `slots[i]`: 0 = off,
    /// 1 = 1/4, 2 = 1/8, 3 = 1/8T, 4 = 1/16, 5 = legacy (→ 1/8), 6 = 1/2, 7 = 1.
    /// `latch` keeps the
    /// grid running after the pad is released.
    DrumRepeat {
        slots: [u8; 16],
        latch: bool,
    },
    /// SEQ loop-start sine click (playback only; not recorded in clips).
    SeqCueBeep {
        enabled: bool,
    },
    /// Enable and configure the key-relative arpeggiator.
    /// `capture` false = latched playback continues; live notes do not reseed/retarget.
    SetArp {
        enabled: bool,
        latch: bool,
        order: String,
        division: String,
        #[serde(default = "default_arp_octaves")]
        octaves: u8,
        #[serde(default = "default_arp_gate")]
        gate: u8,
        #[serde(default = "default_arp_capture")]
        capture: bool,
    },
    SetArpStep {
        index: u8,
        interval: i8,
    },
    SetArpLen {
        len: u8,
    },
    /// Latest master-mix oscilloscope frame. One in flight; the engine does not queue these.
    /// `wave` also returns left, right, and sub traces. `sub_hz` updates the
    /// sub low-pass when it is above zero; zero leaves the current cutoff.
    /// Left and right are the actual mix channels.
    Scope {
        #[serde(default)]
        wave: bool,
        #[serde(default)]
        sub_hz: f32,
    },
    /// Fan-out UI automation (lab harness). Engine relays to every connected
    /// client; pidi-native handles `seq_rec` / `seq_clear` / `seq_dump` / …
    Ui { action: String },
}

fn default_preview_secs() -> f32 {
    30.0
}

const fn default_velocity() -> u8 {
    110
}

const fn default_drum_channel() -> u8 {
    9
}

const fn default_repeat_division() -> RepeatDivision {
    RepeatDivision::Quarter
}

const fn default_kaoss_root() -> u8 {
    48
}

const fn default_kaoss_octaves() -> u8 {
    2
}

const fn default_arp_octaves() -> u8 {
    1
}

const fn default_arp_gate() -> u8 {
    90
}

const fn default_arp_capture() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FxTargetSpec {
    Voice { index: u16 },
    Drum { index: u8 },
    DrumGroup,
    Bus,
    Clip { slot: u8 },
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WireClipEvent {
    pub tick: u32,
    pub on: bool,
    pub channel: u8,
    pub note: u8,
    #[serde(default)]
    pub velocity: u8,
    /// "down" / "move" / "up" for a Kaoss gesture. Absent = MIDI note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub touch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f32>,
}

impl WireClipEvent {
    pub fn midi(tick: u32, on: bool, channel: u8, note: u8, velocity: u8) -> Self {
        Self {
            tick,
            on,
            channel,
            note,
            velocity,
            ..Self::default()
        }
    }

    pub fn gesture(tick: u32, phase: &str, owner: u8, x: f32, y: f32, mode: u8) -> Self {
        Self {
            tick,
            on: phase != "up",
            channel: owner,
            note: mode,
            velocity: 0,
            touch: Some(phase.into()),
            x: Some(x),
            y: Some(y),
        }
    }
}

/// Morph + voice-insert snapshot carried on `clip_load`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Default)]
pub struct WireClipVoice {
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub fm: bool,
    #[serde(default)]
    pub morph_a: u16,
    #[serde(default)]
    pub morph_b: u16,
    #[serde(default)]
    pub morph: f32,
    #[serde(default)]
    pub drive: f32,
    #[serde(default)]
    pub delay_mix: f32,
    #[serde(default)]
    pub reverb_mix: f32,
    #[serde(default)]
    pub flanger_mix: f32,
    #[serde(default)]
    pub chorus_mix: f32,
    #[serde(default)]
    pub phaser_mix: f32,
    /// DRIFT slider captured with the take. Absent follows the live slider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_drift: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Response {
    Ok,
    Hello(HelloReply),
    Error { message: String },
    Status(StatusReply),
    Midi(MidiNotice),
    MidiPorts(MidiPortsReply),
    AudioDevices(AudioDevicesReply),
    Scope(ScopeReply),
    DjInfo(DjInfoReply),
    /// Relayed UI automation action (see [`Request::Ui`]).
    Ui {
        action: String,
    },
}

/// Live ALSA/cpal devices for the Settings OUT / IN pickers.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct AudioDevicesReply {
    pub outputs: Vec<String>,
    #[serde(default)]
    pub inputs: Vec<String>,
    #[serde(default)]
    pub output_filter: String,
    #[serde(default)]
    pub input_filter: String,
    #[serde(default)]
    pub output_connected: String,
    #[serde(default)]
    pub input_connected: String,
}

/// One triggered view of the master mix. Each column is the min and max sample
/// that landed in that pixel, so a peak between pixels is not dropped.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct ScopeReply {
    pub rate: u32,
    /// Lowest sample in each column, −32767..32767. Length is [`SCOPE_COLUMNS`].
    #[serde(default)]
    pub min: Vec<i16>,
    /// Highest sample in each column.
    #[serde(default)]
    pub max: Vec<i16>,
    /// Recent left-mix samples, oldest first. Length is [`WAVE_VIZ_POINTS`]
    /// when the request asked for the wave view; otherwise empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<i16>,
    /// Recent right-mix samples, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub right: Vec<i16>,
    /// Recent sub samples: the bus summed, then low-passed. Oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sub: Vec<i16>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct MidiPortsReply {
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    #[serde(default)]
    pub input_filter: String,
    #[serde(default)]
    pub output_filter: String,
    #[serde(default)]
    pub input_connected: String,
    #[serde(default)]
    pub output_connected: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct ClipperEngineUiMeta {
    pub name: String,
    pub clipper_index: u8,
    pub ported: bool,
    #[serde(default)]
    pub param_labels: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct UiMetadataReply {
    #[serde(default)]
    pub note_names: Vec<String>,
    #[serde(default)]
    pub kaoss_scale_labels: Vec<String>,
    #[serde(default)]
    pub kaoss_scale_curated: Vec<bool>,
    #[serde(default)]
    pub br_page_labels: Vec<String>,
    #[serde(default)]
    pub br_slider_labels: Vec<Vec<String>>,
    #[serde(default)]
    pub clipper_engines: Vec<ClipperEngineUiMeta>,
}

impl UiMetadataReply {
    pub fn is_empty(&self) -> bool { self.note_names.is_empty() }
    pub fn note_name(&self, pc: usize) -> &str { self.note_names.get(pc % 12).map(|s| s.as_str()).unwrap_or("?") }
    pub fn kaoss_scale_label(&self, i: usize) -> &str { self.kaoss_scale_labels.get(i).map(|s| s.as_str()).unwrap_or("?") }
    pub fn kaoss_scale_count(&self, show_all: bool) -> usize {
        if show_all { self.kaoss_scale_labels.len() } else { self.kaoss_scale_curated.iter().filter(|c| **c).count().max(1) }
    }
    pub fn kaoss_scale_label_at(&self, show_all: bool, pick: usize) -> String {
        if show_all { return self.kaoss_scale_label(pick).to_string(); }
        let mut cur = 0usize;
        for (i, f) in self.kaoss_scale_curated.iter().enumerate() {
            if *f { if cur == pick { return self.kaoss_scale_label(i).to_string(); } cur += 1; }
        }
        self.kaoss_scale_labels.first().cloned().unwrap_or_else(|| "?".into())
    }
    pub fn br_page_label(&self, page: usize) -> &str { self.br_page_labels.get(page).map(|s| s.as_str()).unwrap_or("") }
    pub fn br_slider_label(&self, page: usize, slider: usize) -> &str {
        self.br_slider_labels.get(page).and_then(|r| r.get(slider)).map(|s| s.as_str()).unwrap_or("")
    }
    pub fn clipper_engine(&self, idx: usize) -> Option<&ClipperEngineUiMeta> { self.clipper_engines.get(idx) }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HelloReply {
    pub protocol: u16,
    pub engine: String,
    pub features: Vec<String>,
    #[serde(default, skip_serializing_if = "UiMetadataReply::is_empty")]
    pub ui: UiMetadataReply,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MidiNotice {
    pub kind: String,
    pub channel: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub velocity: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub control: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<u16>,
    /// Live controller profile id (`mpk-mini`, `smk-37-elite`, …).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controller: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default)]
pub struct StatusReply {
    pub position: u64,
    pub bpm: f32,
    pub active_voices: u16,
    pub active_drums: u16,
    pub active_repeats: u16,
    pub playing_clips: u16,
    pub peak: f32,
    pub callback_frames: u32,
    pub callback_micros: u32,
    pub callback_peak_micros: u32,
    pub xruns: u64,
    pub command_drops: u64,
    pub emergency_releases: u64,
    pub touch_overwrites: u64,
    #[serde(default)]
    pub arp_enabled: bool,
    #[serde(default)]
    pub arp_latched: bool,
    #[serde(default)]
    pub arp_root: u8,
    #[serde(default)]
    pub arp_step: u8,
    /// Authored interval count. 0 means the engine has not reported a pattern yet.
    #[serde(default)]
    pub arp_len: u8,
    /// Intervals from the root, press order. Only the first `arp_len` entries count.
    #[serde(default)]
    pub arp_steps: [i8; 16],
    /// BR bus peak before the limiter (linear; >1 ≈ 0 dBFS clip).
    #[serde(default)]
    pub br_pre_limit_peak: f32,
    /// BR bus peak after the limiter.
    #[serde(default)]
    pub br_out_peak: f32,
    #[serde(default)]
    pub dj: DjStatusReply,
    /// A Library track preview is playing (PREVIEW shows STOP).
    #[serde(default)]
    pub preview_playing: bool,
}

/// Slow-changing per-deck facts. Re-fetch when [`DjStatusReply::info_gen`] moves.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct DjDeckInfo {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub title: String,
    /// Detected tempo; 0 when the track has no beat grid.
    #[serde(default)]
    pub bpm: f32,
    #[serde(default)]
    pub duration_sec: f32,
    /// Peak per waveform column, 0..255.
    #[serde(default)]
    pub overview: Vec<u8>,
    #[serde(default)]
    pub loading: bool,
    #[serde(default)]
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct DjInfoReply {
    pub gen: u32,
    #[serde(default)]
    pub decks: Vec<DjDeckInfo>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq)]
pub struct DjDeckStatusReply {
    #[serde(default)]
    pub loaded: bool,
    #[serde(default)]
    pub playing: bool,
    #[serde(default)]
    pub position_sec: f32,
    #[serde(default)]
    pub duration_sec: f32,
    #[serde(default)]
    pub cue_sec: f32,
    /// Tempo after varispeed; 0 without a beat grid.
    #[serde(default)]
    pub bpm: f32,
    /// The track's own detected tempo; 0 without a beat grid.
    #[serde(default)]
    pub track_bpm: f32,
    /// Beats since the grid origin (fractional). Meaningful only with a grid.
    #[serde(default)]
    pub beat: f32,
    #[serde(default)]
    pub tempo_pct: f32,
    #[serde(default)]
    pub level: f32,
    #[serde(default)]
    pub filter: f32,
    #[serde(default)]
    pub tempo: f32,
    #[serde(default)]
    pub synced: bool,
    #[serde(default)]
    pub loop_active: bool,
    /// LOOP held long enough that its release will set the loop end.
    #[serde(default)]
    pub loop_capturing: bool,
    /// The running loop was captured by holding LOOP (free length).
    #[serde(default)]
    pub loop_captured: bool,
    #[serde(default)]
    pub loop_beats: f32,
    #[serde(default)]
    pub loop_exp: i8,
    #[serde(default)]
    pub loop_start_sec: f32,
    #[serde(default)]
    pub loop_end_sec: f32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq)]
pub struct DjStatusReply {
    /// Bumps whenever a deck's [`DjDeckInfo`] changes.
    #[serde(default)]
    pub info_gen: u32,
    #[serde(default)]
    pub crossfader: f32,
    #[serde(default)]
    pub master: f32,
    #[serde(default)]
    pub decks: [DjDeckStatusReply; 2],
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dj_requests_round_trip() {
        let json = serde_json::to_string(&Request::DjPad {
            deck: 1,
            button: "loop".into(),
            down: true,
        })
        .unwrap();
        assert_eq!(json, r#"{"cmd":"dj_pad","deck":1,"button":"loop","down":true}"#);
        let decoded: Request =
            serde_json::from_str(r#"{"cmd":"dj_param","param":"xfade","value":0.25}"#).unwrap();
        assert!(matches!(decoded, Request::DjParam { deck: 0, value, .. } if value == 0.25));
        let decoded: Request =
            serde_json::from_str(r#"{"cmd":"dj_loop_len","deck":0,"exp":-4}"#).unwrap();
        assert!(matches!(decoded, Request::DjLoopLen { deck: 0, exp: -4 }));
        let decoded: Request =
            serde_json::from_str(r#"{"cmd":"dj_seek","deck":1,"pos":0.5}"#).unwrap();
        assert!(matches!(decoded, Request::DjSeek { deck: 1, pos } if pos == 0.5));
        let decoded: Request =
            serde_json::from_str(r#"{"cmd":"dj_tempo_nudge","deck":0,"delta":-0.25}"#).unwrap();
        assert!(matches!(decoded, Request::DjTempoNudge { deck: 0, delta } if delta == -0.25));
    }

    #[test]
    fn status_without_dj_still_parses() {
        let reply: StatusReply = serde_json::from_str(
            r#"{"position":0,"bpm":120,"active_voices":0,"active_drums":0,
            "active_repeats":0,"playing_clips":0,"peak":0,"callback_frames":0,
            "callback_micros":0,"callback_peak_micros":0,"xruns":0,"command_drops":0,
            "emergency_releases":0,"touch_overwrites":0}"#,
        )
        .unwrap();
        assert_eq!(reply.dj, DjStatusReply::default());
    }

    #[test]
    fn dj_info_round_trips() {
        let reply = Response::DjInfo(DjInfoReply {
            gen: 3,
            decks: vec![DjDeckInfo {
                title: "A".into(),
                bpm: 128.0,
                overview: vec![1, 2, 3],
                ..DjDeckInfo::default()
            }],
        });
        let json = serde_json::to_string(&reply).unwrap();
        let back: Response = serde_json::from_str(&json).unwrap();
        assert!(
            matches!(back, Response::DjInfo(info) if info.gen == 3 && info.decks[0].bpm == 128.0)
        );
    }

    #[test]
    fn touch_round_trips_with_a_stable_gesture() {
        let request = Request::Touch {
            gesture: 42,
            phase: TouchPhase::Move,
            x: 0.25,
            y: 0.75,
            channel: 0,
            velocity: 100,
        };
        let json = serde_json::to_string(&request).unwrap();
        let decoded: Request = serde_json::from_str(&json).unwrap();
        assert!(matches!(
            decoded,
            Request::Touch {
                gesture: 42,
                phase: TouchPhase::Move,
                ..
            }
        ));
    }

    #[test]
    fn repeat_defaults_to_quarter_note_drum_lane() {
        let decoded: Request =
            serde_json::from_str(r#"{"cmd":"repeat","gesture":7,"phase":"down","note":36}"#)
                .unwrap();
        assert!(matches!(
            decoded,
            Request::Repeat {
                division: RepeatDivision::Quarter,
                channel: 9,
                velocity: 110,
                ..
            }
        ));
    }

    #[test]
    fn quarter_triplet_repeat_round_trips() {
        let request = Request::Repeat {
            gesture: 3,
            phase: RepeatPhase::Down,
            note: 36,
            channel: 9,
            velocity: 110,
            division: RepeatDivision::QuarterTriplet,
        };
        let json = serde_json::to_string(&request).unwrap();
        assert!(json.contains("quarter_triplet"));
        let decoded: Request = serde_json::from_str(&json).unwrap();
        assert!(matches!(
            decoded,
            Request::Repeat {
                division: RepeatDivision::QuarterTriplet,
                ..
            }
        ));
    }

    #[test]
    fn synth_drum_index_round_trips() {
        let request = Request::Synth {
            param: "drum_tone".into(),
            value: 0.7,
            drum: Some(3),
        };
        let json = serde_json::to_string(&request).unwrap();
        assert!(json.contains("\"drum\":3"));
        let decoded: Request = serde_json::from_str(&json).unwrap();
        assert!(matches!(decoded, Request::Synth { drum: Some(3), .. }));
        let legacy: Request =
            serde_json::from_str(r#"{"cmd":"synth","param":"drum_tone","value":0.7}"#).unwrap();
        assert!(matches!(legacy, Request::Synth { drum: None, .. }));
    }

    #[test]
    fn clip_gain_round_trips() {
        let request = Request::ClipGain {
            slot: 16,
            value: 0.5,
        };
        let json = serde_json::to_string(&request).unwrap();
        assert!(json.contains("\"cmd\":\"clip_gain\""));
        let decoded: Request = serde_json::from_str(&json).unwrap();
        assert!(matches!(
            decoded,
            Request::ClipGain {
                slot: 16,
                value,
            } if (value - 0.5).abs() < 1e-6
        ));
    }

    #[test]
    fn midi_ports_round_trips() {
        let request = Request::MidiPorts;
        let json = serde_json::to_string(&request).unwrap();
        assert!(json.contains("midi_ports"));
        let decoded: Request = serde_json::from_str(&json).unwrap();
        assert!(matches!(decoded, Request::MidiPorts));
        let select: Request =
            serde_json::from_str(r#"{"cmd":"midi_select","input":"U2MIDI"}"#).unwrap();
        assert!(matches!(
            select,
            Request::MidiSelect {
                input: Some(ref s),
                output: None
            } if s == "U2MIDI"
        ));
        let mut bits = [0u16; 16];
        bits[0] = 1 << 5;
        let map = Request::ChannelMap { bits };
        let json = serde_json::to_string(&map).unwrap();
        assert!(json.contains("channel_map"));
        let decoded: Request = serde_json::from_str(&json).unwrap();
        assert!(matches!(decoded, Request::ChannelMap { bits: b } if b[0] == 1 << 5));
    }

    #[test]
    fn set_arp_round_trips() {
        let request = Request::SetArp {
            enabled: true,
            latch: true,
            order: "incl_up".into(),
            division: "sixteenth".into(),
            octaves: 2,
            gate: 90,
            capture: true,
        };
        let json = serde_json::to_string(&request).unwrap();
        assert!(json.contains("\"cmd\":\"set_arp\""));
        let decoded: Request = serde_json::from_str(&json).unwrap();
        assert!(matches!(
            decoded,
            Request::SetArp {
                enabled: true,
                latch: true,
                octaves: 2,
                ..
            }
        ));
    }
}

/// C major (ionian) as a 12-bit pitch-class mask: 0,2,4,5,7,9,11.
pub fn default_scale_mask() -> u16 {
    0b1010_1011_0101
}

pub fn default_y_bend() -> u8 {
    12
}
pub fn default_y_vel_min() -> u8 {
    72
}
pub fn default_y_vel_max() -> u8 {
    127
}
