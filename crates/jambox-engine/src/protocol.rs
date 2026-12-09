//! Line-delimited JSON control protocol.
//!
//! The UI speaks this over a socket. Parsing happens on the control thread; the
//! audio thread only ever sees the decoded [`Command`] (plain `Copy` data) or a
//! preallocated clip handed over as a `Box`.

use jambox_core::{
    pack_xy, ArpDivision, ArpOrder, Clip, ClipEvent, ClipEventKind, Command, FxParam, FxTarget,
    LaunchMode, Quantize, RepeatDivision, SynthParam,
};
use jambox_protocol::{HelloReply, RepeatDivision as WireRepeatDivision, RepeatPhase, TouchPhase};
use serde::{Deserialize, Serialize};

/// One request from the UI.
#[derive(Debug, Clone, Deserialize)]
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
        #[serde(default)]
        drum: Option<u8>,
    },
    Fx {
        target: FxTargetSpec,
        param: String,
        value: f32,
    },
    PunchFx {
        #[serde(default)]
        source: u8,
        slot: u8,
        amount: f32,
    },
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
    PunchHistory {
        enabled: bool,
    },
    PunchDry {
        enabled: bool,
    },
    InputBypass {
        enabled: bool,
    },
    PunchRptMode {
        mode: u8,
    },
    PunchGrid {
        mode: u8,
    },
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
        #[serde(default)]
        tone: Option<f32>,
        #[serde(default)]
        voice: Option<jambox_protocol::WireClipVoice>,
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
    ClipGain {
        slot: u8,
        value: f32,
    },
    TrackPreview {
        path: String,
        #[serde(default = "default_preview_secs")]
        max_secs: f32,
    },
    TrackPreviewStop,
    DjLoad {
        deck: u8,
        path: String,
        #[serde(default)]
        title: String,
    },
    DjPad {
        deck: u8,
        button: String,
        down: bool,
    },
    DjParam {
        param: String,
        #[serde(default)]
        deck: u8,
        value: f32,
    },
    DjLoopLen {
        deck: u8,
        exp: i8,
    },
    DjSeek {
        deck: u8,
        pos: f32,
    },
    DjTempoNudge {
        deck: u8,
        delta: f32,
    },
    DjInfo,
    Status,
    /// Inject MIDI as if it arrived on the hardware input (touch/KAOSS, tests).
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
    /// Tell ingest which bank hardware knobs currently address.
    KnobMap {
        mode: String,
        #[serde(default)]
        fx_kind: Option<String>,
        #[serde(default)]
        fx_index: u16,
    },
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
    Repeat {
        gesture: u32,
        phase: RepeatPhase,
        note: u8,
        #[serde(default = "default_drum_channel")]
        channel: u8,
        #[serde(default = "default_velocity")]
        velocity: u8,
        #[serde(default = "default_repeat_division")]
        division: WireRepeatDivision,
    },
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
        kind: String,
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
    /// Local / Usb / Both for clip playback and kaoss documentation.
    EmitMode {
        target: String,
        mode: String,
    },
    /// Drop and reopen the ALSA/cpal output stream without resetting engine state.
    AudioReopen,
    /// List live audio outputs + current filter / connected card.
    AudioDevices,
    /// Change audio output and/or capture filter and reopen.
    AudioSelect {
        #[serde(default)]
        output: Option<String>,
        #[serde(default)]
        input: Option<String>,
    },
    /// List live MIDI ports and the filters the engine is watching.
    MidiPorts,
    /// Change IN/OUT name filters. Empty input = every class-compliant USB MIDI device.
    MidiSelect {
        #[serde(default)]
        input: Option<String>,
        #[serde(default)]
        output: Option<String>,
    },
    /// Live 1:N channel remap. `bits[in] == 0` is identity for that input.
    ChannelMap {
        bits: [u16; 16],
    },
    /// Force incoming keyboard note-ons to velocity 127 (MPK workaround).
    FullVel {
        on: bool,
    },
    /// Scale mode: snap keybed notes into `mask` above `root` (C major if missing).
    ScaleLock {
        on: bool,
        #[serde(default)]
        root: u8,
        #[serde(default = "jambox_protocol::default_scale_mask")]
        mask: u16,
    },
    KaossYRange {
        #[serde(default = "jambox_protocol::default_y_bend")]
        bend_semis: u8,
        #[serde(default = "jambox_protocol::default_y_vel_min")]
        vel_min: u8,
        #[serde(default = "jambox_protocol::default_y_vel_max")]
        vel_max: u8,
    },
    MidiAssign {
        #[serde(default)]
        stick_x: Option<String>,
        #[serde(default)]
        stick_y: Option<String>,
        #[serde(default)]
        aftertouch: Option<String>,
        #[serde(default)]
        stick_x_range: Option<String>,
        #[serde(default)]
        stick_y_range: Option<String>,
    },
    DrumRepeat {
        slots: [u8; 16],
        latch: bool,
    },
    SeqCueBeep {
        enabled: bool,
    },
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
    SetLfo {
        index: u8,
        #[serde(default = "default_true")]
        enabled: bool,
        #[serde(default)]
        shape: u8,
        #[serde(default)]
        rate_mode: u8,
        #[serde(default = "default_lfo_rate")]
        rate: f32,
        #[serde(default = "default_lfo_depth")]
        depth: f32,
        #[serde(default)]
        phase: f32,
        #[serde(default = "default_true")]
        bipolar: bool,
        #[serde(default)]
        retrigger: bool,
    },
    SetLfoRoute {
        lfo: u8,
        slot: u8,
        dest: String,
        amount: f32,
    },
    ClearLfoRoute {
        lfo: u8,
        slot: u8,
    },
    /// `wave` also returns left, right, and sub traces. `sub_hz` updates the
    /// sub low-pass when it is above zero; zero leaves the current cutoff.
    /// Left and right are the actual mix channels.
    Scope {
        #[serde(default)]
        wave: bool,
        #[serde(default)]
        sub_hz: f32,
    },
    /// Fan-out UI automation (lab harness). Relayed to every connected client.
    Ui {
        action: String,
    },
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

const fn default_repeat_division() -> WireRepeatDivision {
    WireRepeatDivision::Quarter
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

fn default_true() -> bool {
    true
}

fn default_lfo_rate() -> f32 {
    0.35
}

fn default_lfo_depth() -> f32 {
    0.5
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FxTargetSpec {
    Voice { index: u16 },
    Drum { index: u8 },
    DrumGroup,
    Bus,
    Clip { slot: u8 },
}

impl From<FxTargetSpec> for FxTarget {
    fn from(spec: FxTargetSpec) -> Self {
        match spec {
            FxTargetSpec::Voice { index } => FxTarget::Voice(index),
            FxTargetSpec::Drum { index } => FxTarget::Drum(index),
            FxTargetSpec::DrumGroup => FxTarget::DrumGroup,
            FxTargetSpec::Bus => FxTarget::Bus,
            FxTargetSpec::Clip { slot } => FxTarget::Clip(slot),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct WireClipEvent {
    pub tick: u32,
    /// true = note on, false = note off.
    pub on: bool,
    pub channel: u8,
    pub note: u8,
    #[serde(default)]
    pub velocity: u8,
    #[serde(default)]
    pub touch: Option<String>,
    #[serde(default)]
    pub x: Option<f32>,
    #[serde(default)]
    pub y: Option<f32>,
}

impl From<WireClipEvent> for ClipEvent {
    fn from(e: WireClipEvent) -> Self {
        if let Some(phase) = e.touch.as_deref() {
            let (px, py) = pack_xy(e.x.unwrap_or(0.0), e.y.unwrap_or(0.0));
            let kind = match phase {
                "down" => ClipEventKind::TouchDown {
                    owner: e.channel,
                    x: px,
                    y: py,
                    mode: e.note,
                },
                "move" => ClipEventKind::TouchMove {
                    owner: e.channel,
                    x: px,
                    y: py,
                },
                _ => ClipEventKind::TouchUp { owner: e.channel },
            };
            return ClipEvent { tick: e.tick, kind };
        }
        ClipEvent {
            tick: e.tick,
            kind: if e.on {
                ClipEventKind::NoteOn {
                    channel: e.channel,
                    note: e.note,
                    velocity: e.velocity.max(1),
                }
            } else {
                ClipEventKind::NoteOff {
                    channel: e.channel,
                    note: e.note,
                }
            },
        }
    }
}

/// One reply to the UI.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Response {
    Ok,
    Hello(HelloReply),
    Error {
        message: String,
    },
    Status(StatusReply),
    /// Unsolicited: a MIDI event the engine heard (notes already went to DSP).
    Midi(MidiNotice),
    MidiPorts(jambox_protocol::MidiPortsReply),
    AudioDevices(jambox_protocol::AudioDevicesReply),
    Scope(jambox_protocol::ScopeReply),
    DjInfo(jambox_protocol::DjInfoReply),
    /// Relayed UI automation action (see [`Request::Ui`]).
    Ui { action: String },
}

/// UI-facing MIDI echo. DSP already applied the mapped command.
#[derive(Debug, Clone, Serialize)]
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub controller: Option<String>,
}

impl MidiNotice {
    pub fn with_controller(mut self, id: Option<&str>) -> Self {
        self.controller = id.filter(|s| !s.is_empty()).map(|s| s.to_string());
        self
    }

    pub fn from_event(event: midi_core::MidiEvent) -> Self {
        use midi_core::MidiEvent::*;
        match event {
            NoteOn {
                channel,
                note,
                velocity,
            } => Self {
                kind: "note_on".into(),
                channel,
                note: Some(note),
                velocity: Some(velocity as u16),
                control: None,
                value: None,
                controller: None,
            },
            NoteOff {
                channel,
                note,
                velocity,
            } => Self {
                kind: "note_off".into(),
                channel,
                note: Some(note),
                velocity: Some(velocity as u16),
                control: None,
                value: None,
                controller: None,
            },
            ControlChange {
                channel,
                controller,
                value,
            } => Self {
                kind: "control_change".into(),
                channel,
                note: None,
                velocity: None,
                control: Some(controller),
                value: Some(value as u16),
                controller: None,
            },
            PitchBend { channel, value } => Self {
                kind: "pitch_bend".into(),
                channel,
                note: None,
                velocity: None,
                control: None,
                value: Some(value),
                controller: None,
            },
            PolyPressure {
                channel,
                note,
                pressure,
            } => Self {
                kind: "poly_pressure".into(),
                channel,
                note: Some(note),
                velocity: None,
                control: None,
                value: Some(pressure as u16),
                controller: None,
            },
            ChannelPressure { channel, pressure } => Self {
                kind: "channel_pressure".into(),
                channel,
                note: None,
                velocity: None,
                control: None,
                value: Some(pressure as u16),
                controller: None,
            },
            ProgramChange { channel, program } => Self {
                kind: "program_change".into(),
                channel,
                note: None,
                velocity: None,
                control: None,
                value: Some(program as u16),
                controller: None,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Default)]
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
    /// Audio callback/backend errors or deadline misses.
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
    #[serde(default)]
    pub arp_len: u8,
    #[serde(default)]
    pub arp_steps: [i8; 16],
    #[serde(default)]
    pub br_pre_limit_peak: f32,
    #[serde(default)]
    pub br_out_peak: f32,
    #[serde(default)]
    pub dj: jambox_protocol::DjStatusReply,
    #[serde(default)]
    pub preview_playing: bool,
}

/// What the control thread decides to do with a request.
pub enum Decoded {
    Hello {
        protocol: u16,
        client: String,
        realtime_owner: bool,
    },
    /// Plain command for the audio thread.
    Command(Command),
    /// Clip swap — allocated here, freed here; the audio thread only moves a pointer.
    ClipUpdate {
        slot: u8,
        clip: Option<Box<Clip>>,
        mode: Option<LaunchMode>,
        tone: Option<f32>,
        voice: Option<jambox_core::ClipVoice>,
    },
    /// Answer without touching audio.
    StatusRequest,
    /// Master-mix scope. Read from the lock-free tap; audio is not touched.
    /// `wave` also snapshots left, right, and the low-passed sub.
    Scope {
        wave: bool,
        sub_hz: f32,
    },
    /// Same path as USB MIDI in (notes, CC, bend).
    MidiIn(midi_core::MidiEvent),
    /// UI mode buttons: keys / drums / fx.
    KnobMap {
        mode: String,
        fx_kind: Option<String>,
        fx_index: u16,
    },
    Touch {
        gesture: u32,
        phase: TouchPhase,
        x: f32,
        y: f32,
        channel: u8,
        velocity: u8,
    },
    Repeat {
        gesture: u32,
        phase: RepeatPhase,
        note: u8,
        channel: u8,
        velocity: u8,
        division: RepeatDivision,
    },
    /// Rebuild the host audio device stream (engine + rings stay up).
    AudioReopen,
    AudioDevices,
    AudioSelect {
        output: Option<String>,
        input: Option<String>,
    },
    MidiPorts,
    MidiSelect {
        input: Option<String>,
        output: Option<String>,
    },
    ChannelMap {
        bits: [u16; 16],
    },
    FullVel {
        on: bool,
    },
    ScaleLock {
        on: bool,
        root: u8,
        mask: u16,
    },
    KaossYRange {
        bend_semis: u8,
        vel_min: u8,
        vel_max: u8,
    },
    MidiAssign {
        stick_x: Option<String>,
        stick_y: Option<String>,
        aftertouch: Option<String>,
        stick_x_range: Option<String>,
        stick_y_range: Option<String>,
    },
    /// Bank A pads arm punch FX (true) or play the kit (false).
    PunchPads {
        armed: bool,
    },
    TrackPreview {
        path: String,
        max_secs: f32,
    },
    TrackPreviewStop,
    /// Decode on the DJ loader thread; an empty path ejects.
    DjLoad {
        deck: u8,
        path: String,
        title: String,
    },
    DjInfo,
    DrumRepeat {
        slots: [u8; 16],
        latch: bool,
    },
    /// Relay a UI automation action to every connected client.
    Ui {
        action: String,
    },
}

pub fn parse_quantize(value: Option<&str>) -> Quantize {
    match value.unwrap_or("off") {
        "bar" => Quantize::Bar,
        "beat" => Quantize::Beat,
        _ => Quantize::Off,
    }
}

pub fn parse_mode(value: &str) -> LaunchMode {
    match value {
        "one_shot" | "oneshot" | "one-shot" => LaunchMode::OneShot,
        _ => LaunchMode::Loop,
    }
}

fn clip_voice_from_wire(voice: jambox_protocol::WireClipVoice) -> jambox_core::ClipVoice {
    jambox_core::ClipVoice {
        locked: voice.locked,
        fm: voice.fm,
        morph_a: voice.morph_a,
        morph_b: voice.morph_b,
        morph: voice.morph,
        tone: 1.0,
        drive: voice.drive,
        delay_mix: voice.delay_mix,
        reverb_mix: voice.reverb_mix,
        flanger_mix: voice.flanger_mix,
        chorus_mix: voice.chorus_mix,
        phaser_mix: voice.phaser_mix,
        release_drift: voice.release_drift.map(|v| v.clamp(0.0, 1.0)),
    }
}

fn parse_synth_param(name: &str) -> Option<SynthParam> {
    Some(match name {
        "morph" => SynthParam::Morph,
        "tone" => SynthParam::Tone,
        "level" => SynthParam::Level,
        "attack" => SynthParam::Attack,
        "decay" => SynthParam::Decay,
        "sustain_level" => SynthParam::SustainLevel,
        "release" => SynthParam::Release,
        "release_drift" => SynthParam::ReleaseDrift,
        "vibrato_depth" => SynthParam::VibratoDepth,
        "vibrato_rate" => SynthParam::VibratoRate,
        "vibrato_mod" => SynthParam::VibratoMod,
        "vibrato_always" => SynthParam::VibratoAlways,
        "tone_lfo_rate" => SynthParam::ToneLfoRate,
        "tone_lfo_amount" => SynthParam::ToneLfoAmount,
        "pitch_bend" => SynthParam::PitchBend,
        "drum_pitch" => SynthParam::DrumPitch,
        "drum_decay" => SynthParam::DrumDecay,
        "drum_noise" => SynthParam::DrumNoise,
        "drum_tone" => SynthParam::DrumTone,
        "drum_amp" => SynthParam::DrumAmp,
        "drum_level" => SynthParam::DrumLevel,
        "input_level" => SynthParam::InputLevel,
        "sweep" => SynthParam::Sweep,
        "width" => SynthParam::Width,
        "sustain" => SynthParam::Sustain,
        "fm_enable" => SynthParam::FmEnable,
        "fm_recipe" => SynthParam::FmRecipe,
        "fm_op" => SynthParam::FmOp,
        "fm_connect" => SynthParam::FmConnect,
        "fm_clear" => SynthParam::FmClear,
        "fm_bright" => SynthParam::FmBright,
        "fm_clang" => SynthParam::FmClang,
        "fm_hit" => SynthParam::FmHit,
        "fm_tail" => SynthParam::FmTail,
        "fm_sustain" => SynthParam::FmSustain,
        "fm_width" => SynthParam::FmWidth,
        "fm_mono" => SynthParam::FmMono,
        "fm_glide" => SynthParam::FmGlide,
        "acid_mono" => SynthParam::AcidMono,
        "br_enable" => SynthParam::BrEnable,
        "br_preset" => SynthParam::BrPreset,
        "br_param" => SynthParam::BrParam,
        "space_enable" => SynthParam::SpaceEnable,
        "space_param" => SynthParam::SpaceParam,
        "clipper_enable" => SynthParam::ClipperEnable,
        "clipper_engine" => SynthParam::ClipperEngine,
        "clipper_param" => SynthParam::ClipperParam,
        "keys_backend" => SynthParam::KeysBackend,
        _ => return None,
    })
}

fn midi_event_from_parts(
    kind: &str,
    channel: u8,
    note: Option<u8>,
    velocity: Option<u8>,
    control: Option<u8>,
    value: Option<u16>,
) -> Result<midi_core::MidiEvent, String> {
    let channel = channel & 0x0f;
    match kind {
        "note_on" => Ok(midi_core::MidiEvent::NoteOn {
            channel,
            note: note.unwrap_or(0) & 0x7f,
            velocity: velocity.unwrap_or(0).min(127),
        }),
        "note_off" => Ok(midi_core::MidiEvent::NoteOff {
            channel,
            note: note.unwrap_or(0) & 0x7f,
            velocity: velocity.unwrap_or(0).min(127),
        }),
        "control_change" | "cc" => Ok(midi_core::MidiEvent::ControlChange {
            channel,
            controller: control.unwrap_or(0) & 0x7f,
            value: (value.unwrap_or(0) as u8) & 0x7f,
        }),
        "pitch_bend" | "pitchwheel" => Ok(midi_core::MidiEvent::PitchBend {
            channel,
            value: value.unwrap_or(8192).min(16383),
        }),
        "channel_pressure" | "aftertouch" => Ok(midi_core::MidiEvent::ChannelPressure {
            channel,
            pressure: (value.unwrap_or(0) as u8) & 0x7f,
        }),
        "poly_pressure" | "polytouch" => Ok(midi_core::MidiEvent::PolyPressure {
            channel,
            note: note.unwrap_or(0) & 0x7f,
            pressure: (value.unwrap_or(0) as u8) & 0x7f,
        }),
        "program_change" => Ok(midi_core::MidiEvent::ProgramChange {
            channel,
            program: (value.unwrap_or(0) as u8) & 0x7f,
        }),
        other => Err(format!("unknown midi kind {other}")),
    }
}

fn parse_fx_param(name: &str) -> Option<FxParam> {
    Some(match name {
        "drive" => FxParam::Drive,
        "delay_time" => FxParam::DelayTime,
        "delay_fb" => FxParam::DelayFb,
        "delay_mix" => FxParam::DelayMix,
        "reverb_size" => FxParam::ReverbSize,
        "reverb_mix" => FxParam::ReverbMix,
        "flanger_mix" => FxParam::FlangerMix,
        "flanger_rate" => FxParam::FlangerRate,
        "flanger_depth" => FxParam::FlangerDepth,
        "flanger_fb" => FxParam::FlangerFb,
        "chorus_mix" => FxParam::ChorusMix,
        "chorus_rate" => FxParam::ChorusRate,
        "chorus_depth" => FxParam::ChorusDepth,
        "phaser_mix" => FxParam::PhaserMix,
        "phaser_rate" => FxParam::PhaserRate,
        "phaser_depth" => FxParam::PhaserDepth,
        "phaser_fb" => FxParam::PhaserFb,
        _ => return None,
    })
}

/// Turn a parsed request into work. Allocation happens here, never in audio.
pub fn decode(request: Request) -> Result<Decoded, String> {
    Ok(match request {
        Request::NoteOn {
            channel,
            note,
            velocity,
        } => Decoded::MidiIn(midi_core::MidiEvent::NoteOn {
            channel: channel & 0x0f,
            note: note & 0x7f,
            velocity: velocity.min(127),
        }),
        Request::NoteOff { channel, note } => Decoded::MidiIn(midi_core::MidiEvent::NoteOff {
            channel: channel & 0x0f,
            note: note & 0x7f,
            velocity: 0,
        }),
        Request::Midi {
            kind,
            channel,
            note,
            velocity,
            control,
            value,
        } => Decoded::MidiIn(midi_event_from_parts(
            &kind, channel, note, velocity, control, value,
        )?),
        Request::KnobMap {
            mode,
            fx_kind,
            fx_index,
        } => Decoded::KnobMap {
            mode,
            fx_kind,
            fx_index,
        },
        Request::AllNotesOff => Decoded::Command(Command::AllNotesOff),
        Request::Panic => Decoded::Command(Command::Panic),
        Request::Synth { param, value, drum } => {
            let param =
                parse_synth_param(&param).ok_or_else(|| format!("unknown param {param}"))?;
            if let Some(index) = drum {
                if matches!(
                    param,
                    SynthParam::DrumPitch
                        | SynthParam::DrumDecay
                        | SynthParam::DrumNoise
                        | SynthParam::DrumTone
                        | SynthParam::DrumAmp
                ) {
                    Decoded::Command(Command::SetDrumMacro {
                        model: index,
                        param,
                        value,
                    })
                } else {
                    Decoded::Command(Command::SetSynth { param, value })
                }
            } else {
                Decoded::Command(Command::SetSynth { param, value })
            }
        }
        Request::Fx {
            target,
            param,
            value,
        } => {
            let param =
                parse_fx_param(&param).ok_or_else(|| format!("unknown fx param {param}"))?;
            Decoded::Command(Command::SetFx {
                target: target.into(),
                param,
                value,
            })
        }
        Request::PunchFx {
            source,
            slot,
            amount,
        } => Decoded::Command(Command::SetPunchFx {
            source,
            slot,
            amount,
        }),
        Request::PunchLock { source, locked } => {
            Decoded::Command(Command::SetPunchLock { source, locked })
        }
        Request::PunchGrab { source, active } => {
            Decoded::Command(Command::SetPunchGrab { source, active })
        }
        Request::PunchBufferPrio { mode } => Decoded::Command(Command::SetPunchBufferPrio { mode }),
        Request::PunchHistory { enabled } => Decoded::Command(Command::SetPunchHistory { enabled }),
        Request::PunchDry { enabled } => Decoded::Command(Command::SetPunchDry { enabled }),
        Request::InputBypass { enabled } => Decoded::Command(Command::SetInputBypass { enabled }),
        Request::PunchRptMode { mode } => Decoded::Command(Command::SetPunchRptMode { mode }),
        Request::PunchGrid { mode } => Decoded::Command(Command::SetPunchGrid { mode }),
        Request::PunchPads { armed } => Decoded::PunchPads { armed },
        Request::MorphPair { a, b } => Decoded::Command(Command::SetMorphPair { a, b }),
        Request::Tempo { bpm } => Decoded::Command(Command::SetTempo { bpm }),
        Request::BeatsPerBar { beats } => Decoded::Command(Command::SetBeatsPerBar { beats }),
        Request::ClipLoad {
            slot,
            length_ticks,
            mode,
            tone,
            voice,
            events,
        } => {
            let events: Vec<ClipEvent> = events.into_iter().map(ClipEvent::from).collect();
            Decoded::ClipUpdate {
                slot,
                clip: Some(Box::new(Clip::new(events, length_ticks))),
                mode: mode.as_deref().map(parse_mode),
                tone,
                voice: voice.map(|v| {
                    let mut snapshot = clip_voice_from_wire(v);
                    if let Some(tone) = tone {
                        snapshot.tone = tone;
                    }
                    snapshot
                }),
            }
        }
        Request::ClipClear { slot } => Decoded::ClipUpdate {
            slot,
            clip: None,
            mode: None,
            tone: Some(1.0),
            voice: None,
        },
        Request::ClipMode { slot, mode } => Decoded::Command(Command::SetClipMode {
            slot,
            mode: parse_mode(&mode),
        }),
        Request::ClipLaunch { slot, quantize } => Decoded::Command(Command::LaunchClip {
            slot,
            quantize: parse_quantize(quantize.as_deref()),
        }),
        Request::ClipStop { slot, quantize } => Decoded::Command(Command::StopClip {
            slot,
            quantize: parse_quantize(quantize.as_deref()),
        }),
        Request::StopAllClips => Decoded::Command(Command::StopAllClips),
        Request::ClipGain { slot, value } => Decoded::Command(Command::SetClipGain { slot, value }),
        Request::TrackPreview { path, max_secs } => Decoded::TrackPreview {
            path,
            max_secs: max_secs.clamp(1.0, 120.0),
        },
        Request::TrackPreviewStop => Decoded::TrackPreviewStop,
        Request::DjLoad { deck, path, title } => {
            if deck as usize >= jambox_core::DJ_DECKS {
                return Err(format!("dj deck {deck} out of range"));
            }
            Decoded::DjLoad { deck, path, title }
        }
        Request::DjPad { deck, button, down } => {
            let button = jambox_core::DjButton::parse(&button)
                .ok_or_else(|| format!("unknown dj button {button:?}"))?;
            Decoded::Command(Command::Dj(jambox_core::DjCommand::Pad {
                deck: deck.min(jambox_core::DJ_DECKS as u8 - 1),
                button,
                down,
            }))
        }
        Request::DjParam { param, deck, value } => {
            let param = jambox_core::DjParam::parse(&param, deck)
                .ok_or_else(|| format!("unknown dj param {param:?}"))?;
            Decoded::Command(Command::Dj(jambox_core::DjCommand::Param {
                param,
                value: if value.is_finite() { value.clamp(0.0, 1.0) } else { param.default_value() },
            }))
        }
        Request::DjLoopLen { deck, exp } => Decoded::Command(Command::Dj(
            jambox_core::DjCommand::LoopBase {
                deck: deck.min(jambox_core::DJ_DECKS as u8 - 1),
                exp: exp.clamp(jambox_core::DJ_LOOP_EXP_MIN, jambox_core::DJ_LOOP_EXP_MAX),
            },
        )),
        Request::DjSeek { deck, pos } => {
            Decoded::Command(Command::Dj(jambox_core::DjCommand::Seek {
                deck: deck.min(jambox_core::DJ_DECKS as u8 - 1),
                pos: if pos.is_finite() { pos.clamp(0.0, 1.0) } else { 0.0 },
            }))
        }
        Request::DjTempoNudge { deck, delta } => {
            Decoded::Command(Command::Dj(jambox_core::DjCommand::TempoNudge {
                deck: deck.min(jambox_core::DJ_DECKS as u8 - 1),
                delta: if delta.is_finite() { delta.clamp(-1.0, 1.0) } else { 0.0 },
            }))
        }
        Request::DjInfo => Decoded::DjInfo,
        Request::Status => Decoded::StatusRequest,
        Request::Scope { wave, sub_hz } => Decoded::Scope { wave, sub_hz },
        Request::KaossScale {
            scale_index,
            key,
            root_midi,
            octaves,
        } => Decoded::Command(Command::SetKaossScale {
            scale_index,
            key,
            root_midi,
            octaves,
        }),
        Request::MidiEmit {
            kind,
            channel,
            note,
            velocity,
            control,
            value,
        } => {
            let ev = midi_event_from_parts(&kind, channel, note, velocity, control, value)?;
            let mut buf = [0u8; 3];
            let n = ev.encode(&mut buf);
            Decoded::Command(Command::MidiEmit {
                status: buf[0],
                d1: if n > 1 { buf[1] } else { 0 },
                d2: if n > 2 { buf[2] } else { 0 },
            })
        }
        Request::EmitMode { target, mode } => {
            let target = match target.to_ascii_lowercase().as_str() {
                "kaoss" => 1u8,
                "arp" => 2u8,
                _ => 0u8,
            };
            let mode = match mode.to_ascii_lowercase().as_str() {
                "usb" => 1u8,
                "both" => 2u8,
                _ => 0u8,
            };
            Decoded::Command(Command::SetEmitMode { target, mode })
        }
        Request::Hello {
            protocol,
            client,
            realtime_owner,
        } => Decoded::Hello {
            protocol,
            client,
            realtime_owner,
        },
        Request::Touch {
            gesture,
            phase,
            x,
            y,
            channel,
            velocity,
        } => Decoded::Touch {
            gesture,
            phase,
            x,
            y,
            channel,
            velocity,
        },
        Request::Repeat {
            gesture,
            phase,
            note,
            channel,
            velocity,
            division,
        } => Decoded::Repeat {
            gesture,
            phase,
            note,
            channel,
            velocity,
            division: map_repeat_division(division),
        },
        Request::AudioReopen => Decoded::AudioReopen,
        Request::AudioDevices => Decoded::AudioDevices,
        Request::AudioSelect { output, input } => Decoded::AudioSelect { output, input },
        Request::MidiPorts => Decoded::MidiPorts,
        Request::MidiSelect { input, output } => Decoded::MidiSelect { input, output },
        Request::ChannelMap { bits } => Decoded::ChannelMap { bits },
        Request::FullVel { on } => Decoded::FullVel { on },
        Request::ScaleLock { on, root, mask } => Decoded::ScaleLock { on, root, mask },
        Request::KaossYRange { bend_semis, vel_min, vel_max } => Decoded::KaossYRange {
            bend_semis,
            vel_min,
            vel_max,
        },
        Request::MidiAssign {
            stick_x,
            stick_y,
            aftertouch,
            stick_x_range,
            stick_y_range,
        } => Decoded::MidiAssign {
            stick_x,
            stick_y,
            aftertouch,
            stick_x_range,
            stick_y_range,
        },
        Request::DrumRepeat { slots, latch } => Decoded::DrumRepeat { slots, latch },
        Request::Ui { action } => Decoded::Ui { action },
        Request::SeqCueBeep { enabled } => Decoded::Command(Command::SetSeqCueBeep { enabled }),
        Request::SetArp {
            enabled,
            latch,
            order,
            division,
            octaves,
            gate,
            capture,
        } => Decoded::Command(Command::SetArp {
            enabled,
            latch,
            order: ArpOrder::from_name(&order).as_u8(),
            division: ArpDivision::from_name(&division).as_u8(),
            octaves,
            gate,
            capture,
        }),
        Request::SetArpStep { index, interval } => {
            Decoded::Command(Command::SetArpStep { index, interval })
        }
        Request::SetArpLen { len } => Decoded::Command(Command::SetArpLen { len }),
        Request::SetLfo {
            index,
            enabled,
            shape,
            rate_mode,
            rate,
            depth,
            phase,
            bipolar,
            retrigger,
        } => Decoded::Command(Command::SetLfo {
            index,
            enabled,
            shape,
            rate_mode,
            rate,
            depth,
            phase,
            bipolar,
            retrigger,
        }),
        Request::SetLfoRoute {
            lfo,
            slot,
            dest,
            amount,
        } => {
            let dest_id = jambox_core::ModDest::from_wire(&dest)
                .map(|d| d as u16)
                .ok_or_else(|| format!("unknown lfo dest: {dest}"))?;
            Decoded::Command(Command::SetLfoRoute {
                lfo,
                slot,
                dest: dest_id,
                amount,
            })
        }
        Request::ClearLfoRoute { lfo, slot } => {
            Decoded::Command(Command::ClearLfoRoute { lfo, slot })
        }
    })
}

fn map_repeat_division(division: WireRepeatDivision) -> RepeatDivision {
    match division {
        WireRepeatDivision::Quarter => RepeatDivision::Quarter,
        WireRepeatDivision::Eighth => RepeatDivision::Eighth,
        WireRepeatDivision::EighthTriplet => RepeatDivision::EighthTriplet,
        WireRepeatDivision::Sixteenth => RepeatDivision::Sixteenth,
        WireRepeatDivision::QuarterTriplet => RepeatDivision::QuarterTriplet,
        WireRepeatDivision::Half => RepeatDivision::Half,
        WireRepeatDivision::Whole => RepeatDivision::Whole,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode_line(line: &str) -> Decoded {
        let request: Request = serde_json::from_str(line).expect("parse");
        decode(request).expect("decode")
    }

    #[test]
    fn note_on_round_trips_from_json() {
        let d = decode_line(r#"{"cmd":"note_on","channel":0,"note":60,"velocity":100}"#);
        match d {
            Decoded::MidiIn(midi_core::MidiEvent::NoteOn {
                channel,
                note,
                velocity,
            }) => {
                assert_eq!((channel, note, velocity), (0, 60, 100));
            }
            _ => panic!("wrong decode"),
        }
    }

    #[test]
    fn channel_and_note_are_masked_to_midi_range() {
        let d = decode_line(r#"{"cmd":"note_on","channel":99,"note":200,"velocity":250}"#);
        match d {
            Decoded::MidiIn(midi_core::MidiEvent::NoteOn {
                channel,
                note,
                velocity,
            }) => {
                assert!(channel <= 15 && note <= 127 && velocity <= 127);
            }
            _ => panic!("wrong decode"),
        }
    }

    #[test]
    fn punch_fx_decodes_to_the_master_bus_command() {
        let d = decode_line(r#"{"cmd":"punch_fx","slot":1,"amount":0.8}"#);
        match d {
            Decoded::Command(Command::SetPunchFx {
                source,
                slot,
                amount,
            }) => {
                assert_eq!(source, 0);
                assert_eq!(slot, 1);
                assert!((amount - 0.8).abs() < 1e-6);
            }
            _ => panic!("wrong decode"),
        }
    }

    #[test]
    fn punch_lock_decodes() {
        let d = decode_line(r#"{"cmd":"punch_lock","locked":true}"#);
        match d {
            Decoded::Command(Command::SetPunchLock { source, locked }) => {
                assert_eq!(source, 0);
                assert!(locked);
            }
            _ => panic!("wrong decode"),
        }
    }

    #[test]
    fn punch_grab_decodes() {
        let d = decode_line(r#"{"cmd":"punch_grab","active":true}"#);
        match d {
            Decoded::Command(Command::SetPunchGrab { source, active }) => {
                assert_eq!(source, 0);
                assert!(active);
            }
            _ => panic!("wrong decode"),
        }
    }

    #[test]
    fn punch_dry_decodes() {
        let d = decode_line(r#"{"cmd":"punch_dry","enabled":true}"#);
        match d {
            Decoded::Command(Command::SetPunchDry { enabled }) => assert!(enabled),
            _ => panic!("wrong decode"),
        }
    }

    #[test]
    fn fx_target_selects_the_right_insert() {
        let d = decode_line(
            r#"{"cmd":"fx","target":{"kind":"drum","index":3},"param":"delay_mix","value":0.5}"#,
        );
        match d {
            Decoded::Command(Command::SetFx { target, param, .. }) => {
                assert_eq!(target, FxTarget::Drum(3));
                assert_eq!(param, FxParam::DelayMix);
            }
            _ => panic!("wrong decode"),
        }
    }

    #[test]
    fn clip_load_carries_a_locked_voice_snapshot() {
        let d = decode_line(
            r#"{"cmd":"clip_load","slot":0,"length_ticks":960,"tone":0.2,
                "voice":{"locked":true,"morph_a":2,"morph_b":3,"morph":0.4,
                         "delay_mix":0.5,"reverb_mix":0.3},"events":[]}"#,
        );
        match d {
            Decoded::ClipUpdate { voice, tone, .. } => {
                assert_eq!(tone, Some(0.2));
                let voice = voice.expect("voice");
                assert!(voice.locked);
                assert_eq!(voice.morph_a, 2);
                assert!((voice.tone - 0.2).abs() < 1e-6);
                assert!((voice.delay_mix - 0.5).abs() < 1e-6);
            }
            _ => panic!("wrong decode"),
        }
    }

    #[test]
    fn clip_load_allocates_off_the_audio_thread() {
        let d = decode_line(
            r#"{"cmd":"clip_load","slot":2,"length_ticks":3840,"mode":"loop",
                "events":[{"tick":0,"on":true,"channel":9,"note":36,"velocity":110}]}"#,
        );
        match d {
            Decoded::ClipUpdate {
                slot,
                clip,
                mode,
                tone,
                voice,
            } => {
                assert_eq!(slot, 2);
                assert_eq!(mode, Some(LaunchMode::Loop));
                assert!(tone.is_none());
                assert!(voice.is_none());
                let clip = clip.expect("clip");
                assert_eq!(clip.events().len(), 1);
                assert_eq!(clip.length_ticks(), 3840);
            }
            _ => panic!("wrong decode"),
        }
    }

    #[test]
    fn clip_gain_is_a_plain_command() {
        let d = decode_line(r#"{"cmd":"clip_gain","slot":16,"value":0.5}"#);
        match d {
            Decoded::Command(Command::SetClipGain { slot, value }) => {
                assert_eq!(slot, 16);
                assert!((value - 0.5).abs() < 1e-6);
            }
            _ => panic!("wrong decode"),
        }
    }

    #[test]
    fn fm_connect_decodes_as_a_raw_synth_value() {
        let d = decode_line(r#"{"cmd":"synth","param":"fm_connect","value":3.7}"#);
        match d {
            Decoded::Command(Command::SetSynth {
                param: SynthParam::FmConnect,
                value,
            }) => {
                assert!((value - 3.7).abs() < 1e-5);
            }
            _ => panic!("wrong decode"),
        }
    }

    #[test]
    fn unknown_param_is_reported_not_panicked() {
        let request: Request =
            serde_json::from_str(r#"{"cmd":"synth","param":"nope","value":1.0}"#).unwrap();
        assert!(decode(request).is_err());
    }

    #[test]
    fn quantize_defaults_to_off() {
        assert_eq!(parse_quantize(None), Quantize::Off);
        assert_eq!(parse_quantize(Some("bar")), Quantize::Bar);
        assert_eq!(parse_quantize(Some("beat")), Quantize::Beat);
    }

    #[test]
    fn dj_requests_decode_to_commands() {
        let pad: Request =
            serde_json::from_str(r#"{"cmd":"dj_pad","deck":1,"button":"sync","down":true}"#)
                .unwrap();
        assert!(matches!(
            decode(pad),
            Ok(Decoded::Command(Command::Dj(jambox_core::DjCommand::Pad {
                deck: 1,
                button: jambox_core::DjButton::Sync,
                down: true
            })))
        ));
        let param: Request =
            serde_json::from_str(r#"{"cmd":"dj_param","param":"tempo","deck":0,"value":2.0}"#)
                .unwrap();
        assert!(matches!(
            decode(param),
            Ok(Decoded::Command(Command::Dj(jambox_core::DjCommand::Param {
                param: jambox_core::DjParam::Tempo(0),
                value
            }))) if value == 1.0
        ));
        let bad: Request =
            serde_json::from_str(r#"{"cmd":"dj_pad","deck":0,"button":"jog","down":true}"#)
                .unwrap();
        assert!(decode(bad).is_err());
        let seek: Request =
            serde_json::from_str(r#"{"cmd":"dj_seek","deck":1,"pos":1.5}"#).unwrap();
        assert!(matches!(
            decode(seek),
            Ok(Decoded::Command(Command::Dj(jambox_core::DjCommand::Seek {
                deck: 1,
                pos
            }))) if pos == 1.0
        ));
        let load: Request =
            serde_json::from_str(r#"{"cmd":"dj_load","deck":2,"path":"/x.mp3"}"#).unwrap();
        assert!(decode(load).is_err());
    }

    #[test]
    fn status_reply_serializes_for_the_ui() {
        let json = serde_json::to_string(&Response::Status(StatusReply {
            bpm: 120.0,
            ..Default::default()
        }))
        .unwrap();
        assert!(json.contains("bpm"));
    }

    #[test]
    fn midi_notice_is_externally_tagged() {
        let json = serde_json::to_string(&Response::Midi(MidiNotice::from_event(
            midi_core::MidiEvent::ControlChange {
                channel: 0,
                controller: 71,
                value: 64,
            },
        )))
        .unwrap();
        assert!(json.contains("\"midi\""));
        assert!(json.contains("control_change"));
        assert!(json.contains("71"));
    }

    #[test]
    fn set_arp_decodes_to_a_plain_command() {
        let d = decode_line(
            r#"{"cmd":"set_arp","enabled":true,"latch":true,"order":"incl_up","division":"sixteenth","octaves":2,"gate":90}"#,
        );
        match d {
            Decoded::Command(Command::SetArp {
                enabled: true,
                latch: true,
                octaves: 2,
                gate: 90,
                capture: true,
                ..
            }) => {}
            _ => panic!("wrong decode"),
        }
        let d = decode_line(
            r#"{"cmd":"set_arp","enabled":true,"latch":true,"order":"up","division":"quarter","octaves":0,"gate":64,"capture":false}"#,
        );
        match d {
            Decoded::Command(Command::SetArp {
                capture: false,
                ..
            }) => {}
            _ => panic!("capture:false must decode"),
        }
    }

    #[test]
    fn hello_is_a_handshake_not_a_command() {
        let d = decode_line(r#"{"cmd":"hello","protocol":1,"client":"pidi-native"}"#);
        match d {
            Decoded::Hello {
                protocol,
                realtime_owner,
                ..
            } => {
                assert_eq!(protocol, 1);
                assert!(!realtime_owner);
            }
            _ => panic!("wrong decode"),
        }
    }

    #[test]
    fn touch_and_repeat_decode_from_json() {
        let d = decode_line(r#"{"cmd":"touch","gesture":41,"phase":"down","x":0.1,"y":0.9}"#);
        assert!(matches!(d, Decoded::Touch { gesture: 41, .. }));
        let d = decode_line(r#"{"cmd":"repeat","gesture":7,"phase":"down","note":36}"#);
        match d {
            Decoded::Repeat {
                note,
                channel,
                division,
                ..
            } => {
                assert_eq!(note, 36);
                assert_eq!(channel, 9);
                assert_eq!(division, RepeatDivision::Quarter);
            }
            _ => panic!("wrong decode"),
        }
    }

    #[test]
    fn audio_reopen_decodes() {
        let d = decode_line(r#"{"cmd":"audio_reopen"}"#);
        assert!(matches!(d, Decoded::AudioReopen));
    }

    #[test]
    fn scale_lock_decodes_with_defaults() {
        let d = decode_line(r#"{"cmd":"scale_lock","on":true}"#);
        assert!(matches!(
            d,
            Decoded::ScaleLock { on: true, root: 0, mask: 0b1010_1011_0101 }
        ));
        let d = decode_line(r#"{"cmd":"scale_lock","on":true,"root":9,"mask":1165}"#);
        assert!(matches!(d, Decoded::ScaleLock { on: true, root: 9, mask: 1165 }));
    }

    #[test]
    fn kaoss_y_range_decodes_with_defaults() {
        let d = decode_line(r#"{"cmd":"kaoss_y_range"}"#);
        assert!(matches!(
            d,
            Decoded::KaossYRange { bend_semis: 12, vel_min: 72, vel_max: 127 }
        ));
        let d = decode_line(r#"{"cmd":"kaoss_y_range","bend_semis":2,"vel_min":1,"vel_max":90}"#);
        assert!(matches!(d, Decoded::KaossYRange { bend_semis: 2, vel_min: 1, vel_max: 90 }));
    }

    #[test]
    fn full_vel_decodes() {
        let d = decode_line(r#"{"cmd":"full_vel","on":false}"#);
        assert!(matches!(d, Decoded::FullVel { on: false }));
    }

    #[test]
    fn lfo_route_decodes() {
        let d = decode_line(
            r#"{"cmd":"set_lfo_route","lfo":0,"slot":1,"dest":"drum_tone","amount":0.5}"#,
        );
        assert!(matches!(
            d,
            Decoded::Command(Command::SetLfoRoute {
                lfo: 0,
                slot: 1,
                dest,
                amount,
            }) if dest == jambox_core::ModDest::DrumTone as u16 && (amount - 0.5).abs() < 1e-5
        ));
    }

    #[test]
    fn midi_assign_decodes() {
        let d = decode_line(r#"{"cmd":"midi_assign","stick_y":"tone","aftertouch":"vibrato"}"#);
        match d {
            Decoded::MidiAssign {
                stick_y: Some(y),
                aftertouch: Some(at),
                stick_x: None,
                stick_x_range: None,
                stick_y_range: None,
            } => {
                assert_eq!(y, "tone");
                assert_eq!(at, "vibrato");
            }
            _ => panic!("midi_assign decode"),
        }
    }

    #[test]
    fn midi_assign_carries_the_stick_range_toggle() {
        let d = decode_line(
            r#"{"cmd":"midi_assign","stick_x_range":"distance","stick_y_range":"bipolar"}"#,
        );
        match d {
            Decoded::MidiAssign {
                stick_x_range: Some(x),
                stick_y_range: Some(y),
                stick_x: None,
                stick_y: None,
                aftertouch: None,
            } => {
                assert_eq!((x.as_str(), y.as_str()), ("distance", "bipolar"));
            }
            _ => panic!("midi_assign range decode"),
        }
    }

    #[test]
    fn drum_repeat_decodes() {
        let d = decode_line(
            r#"{"cmd":"drum_repeat","slots":[1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],"latch":true}"#,
        );
        match d {
            Decoded::DrumRepeat { slots, latch } => {
                assert_eq!(slots[0], 1);
                assert!(latch);
            }
            _ => panic!("wrong decode"),
        }
    }

    #[test]
    fn drum_synth_param_targets_one_model() {
        let d = decode_line(r#"{"cmd":"synth","param":"drum_pitch","value":0.8,"drum":0}"#);
        match d {
            Decoded::Command(Command::SetDrumMacro {
                model: 0,
                param: SynthParam::DrumPitch,
                value,
            }) => assert!((value - 0.8).abs() < 1e-6),
            _ => panic!("expected SetDrumMacro"),
        }
        let d = decode_line(r#"{"cmd":"synth","param":"drum_pitch","value":0.8}"#);
        match d {
            Decoded::Command(Command::SetSynth {
                param: SynthParam::DrumPitch,
                value,
            }) => assert!((value - 0.8).abs() < 1e-6),
            _ => panic!("expected global SetSynth drum_pitch"),
        }
    }
}
