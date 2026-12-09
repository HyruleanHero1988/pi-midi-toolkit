//! Instrument-surface state. Rendering and IPC consume this; they do not own notes.
//!
//! MAP is the home-screen MIDI channel remap. PORTS (Settings) keep IN/OUT.

use crate::arp::ArpUi;
use crate::chords::{self, ChordSpec, Overlay as ChordsOverlay, QualityRow, PALETTE_SLOTS};
use crate::client::Outbox;
use crate::font::FontStyle;
use crate::host::{self, HostTask};
use crate::kaoss_ui::{self, KaossPicker, KaossProgramFilter, KAOSS_PROGRAMS};
use crate::layout::{Hit, Layout, Rect, Surface, NAV_H, SCREEN_H};
use crate::mode::UiMode;
use crate::phrases::{self, PhrasePad};
use crate::presets::{self, PresetSnapshot};
use crate::screensaver;
use crate::scroll::{
    self, ScrollCoast, ScrollEnd, ScrollGesture, ScrollKind, ScrollPhase, TOUCH_SCROLL_THRESH_PX,
};
use crate::seq::{SeqAction, SeqModel, SEQ_CLIP_SLOT, SEQ_DRUM_MIX_SLOT, SEQ_KAOSS_MIX_SLOT};
use crate::session::{self, ClipQuantize, OutMode, SessionState};
use crate::song_viz::{self, VizNote};
use crate::songs::{self, SONG_CLIP_SLOT};
use crate::voice_bake;
use crate::waves;
use jambox_core::{
    drum_model_for_note, hw_repeat_owner, kaoss_scale, note_at_x, scale_notes, stick_note_x,
    tempo_fx_delay_unit, tempo_fx_flanger_rate_unit, tempo_fx_grid_label, tempo_fx_tone_lfo_unit,
    velocity_at_y, DrumKit, DrumMacros, DrumModel, DRUM_MODEL_COUNT, DRUM_PREVIEW_SAMPLES,
    DRUM_PREVIEW_SR,
};
use jambox_protocol::{
    AudioDevicesReply, MidiNotice, MidiPortsReply, RepeatDivision, RepeatPhase, StatusReply,
    TouchPhase, WireClipEvent, WireClipVoice,
};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

pub const LED_COLS: usize = 12;
pub const LED_ROWS: usize = 7;
/// Same whole-BPM window the Kaoss ± buttons already used.
pub const KAOSS_BPM_MIN: f32 = 40.0;
pub const KAOSS_BPM_MAX: f32 = 240.0;

/// Full-screen option sheet for lists with 4+ choices.
/// Short lists (≤3) stay press-to-cycle on the button itself.
/// Named `SettingsPicker` for the Settings page origins; also used on FX / Pads / ARP / PORTS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsPicker {
    Scale,
    KaossYBend,
    KaossYVel,
    PunchPrio,
    PadsChannel,
    ArpDivision,
    ArpGate,
    MapIn,
    MapOut,
    AudioOut,
    AudioIn,
}

const KAOSS_Y_BEND_STEPS: [u8; 5] = [12, 7, 5, 2, 1];
const KAOSS_Y_VEL_SPANS: [(u8, u8); 5] = [(72, 127), (1, 127), (40, 127), (100, 127), (127, 127)];
#[allow(dead_code)]
pub const KICK_NOTE: u8 = 36;
pub const DRUM_CHANNEL: u8 = 9;
pub const MAX_FINGERS: usize = 5;
/// Hold still on the bottom edge this long to leave FULL PAD (Tk uses ~700ms).
pub const KAOSS_PLAY_EXIT_MS: u64 = 500;
/// Bottom strip above the nav bar for full-pad exit.
pub const KAOSS_FULL_EXIT_EDGE_PX: i32 = 24;
const KAOSS_CC_X: u8 = 12;
const KAOSS_CC_Y: u8 = 13;
const KAOSS_CC_TOUCH: u8 = 92;
/// Standard MIDI pan (0 = left, 64 = center, 127 = right).
const KAOSS_CC_PAN: u8 = 10;
/// KIT sliders: tone / snap(noise) / pitch / decay / level.
const DEFAULT_DRUM_MACROS: [f32; 5] = [0.60, 0.45, 0.50, 0.55, 0.50];
const KIT_WAVE_POINTS: usize = 160;
/// How long two chord-button fingers may come up apart and still count as one
/// combo lift (m7 / M7 / dim / …). Shorter than this and the leftover button
/// would steal the strum-pad chord.
const CHORDS_COMBO_RELEASE_S: f32 = 0.2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepeatDivisionChoice {
    Off,
    Quarter,
    Eighth,
    EighthTriplet,
    Sixteenth,
    Half,
    Whole,
}

impl RepeatDivisionChoice {
    /// NOTE REPEAT picker cells (stable indices: tests use 0 / 4).
    pub const ALL: [Self; 7] = [
        Self::Off,
        Self::Quarter,
        Self::Eighth,
        Self::EighthTriplet,
        Self::Sixteenth,
        Self::Half,
        Self::Whole,
    ];

    /// Inverse of `as_slot`; unknown slots (newer files) → Off.
    /// Slot 5 was the removed quarter-triplet (“TRIPLE”) — map to 1/8.
    pub fn from_slot(slot: u8) -> Self {
        if slot == 5 {
            return Self::Eighth;
        }
        Self::ALL
            .iter()
            .copied()
            .find(|c| c.as_slot() == slot)
            .unwrap_or(Self::Off)
    }

    pub fn from_index(index: usize) -> Self {
        Self::ALL[index % Self::ALL.len()]
    }

    pub fn is_on(self) -> bool {
        !matches!(self, Self::Off)
    }

    pub fn as_slot(self) -> u8 {
        match self {
            Self::Off => 0,
            Self::Quarter => 1,
            Self::Eighth => 2,
            Self::EighthTriplet => 3,
            Self::Sixteenth => 4,
            Self::Half => 6,
            Self::Whole => 7,
        }
    }

    pub fn as_wire(self) -> RepeatDivision {
        match self {
            Self::Off | Self::Quarter => RepeatDivision::Quarter,
            Self::Eighth => RepeatDivision::Eighth,
            Self::EighthTriplet => RepeatDivision::EighthTriplet,
            Self::Sixteenth => RepeatDivision::Sixteenth,
            Self::Half => RepeatDivision::Half,
            Self::Whole => RepeatDivision::Whole,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "OFF",
            Self::Quarter => "1/4",
            Self::Eighth => "1/8",
            Self::EighthTriplet => "1/8T",
            Self::Sixteenth => "1/16",
            Self::Half => "1/2",
            Self::Whole => "1",
        }
    }

    pub fn pad_label(self) -> Option<&'static str> {
        match self {
            Self::Off => None,
            Self::Quarter => Some("1/4"),
            Self::Eighth => Some("1/8"),
            Self::EighthTriplet => Some("1/8T"),
            Self::Sixteenth => Some("1/16"),
            Self::Half => Some("1/2"),
            Self::Whole => Some("1"),
        }
    }

    /// Seconds between hold-to-repeat hits at `bpm`.
    pub fn interval_secs(self, bpm: f32) -> Option<f64> {
        if !self.is_on() {
            return None;
        }
        let ticks = self.as_wire_ticks();
        Some(ticks as f64 / f64::from(jambox_core::PPQ) * 60.0 / f64::from(bpm.max(1.0)))
    }

    fn as_wire_ticks(self) -> u64 {
        match self {
            Self::Off | Self::Quarter => jambox_core::PPQ as u64,
            Self::Eighth => jambox_core::PPQ as u64 / 2,
            Self::EighthTriplet => jambox_core::PPQ as u64 / 3,
            Self::Sixteenth => jambox_core::PPQ as u64 / 4,
            Self::Half => jambox_core::PPQ as u64 * 2,
            Self::Whole => jambox_core::PPQ as u64 * 4,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FxEditTarget {
    Bus,
    Voice,
    DrumGroup,
}

impl FxEditTarget {
    pub const ALL: [Self; 3] = [Self::Bus, Self::Voice, Self::DrumGroup];

    pub fn label(self) -> &'static str {
        match self {
            Self::Bus => "BUS",
            Self::Voice => "VOICE",
            Self::DrumGroup => "DRUMS",
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Bus => 0,
            Self::Voice => 1,
            Self::DrumGroup => 2,
        }
    }
}

/// Secondary insert-FX knobs (0..1), parallel to the six wet mixes.
/// Mix amounts live in `fx_bus` / `fx_voice` / `fx_drum`; these are TIME/FB/RATE/…
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FxDetailParams {
    pub delay_time: f32,
    pub delay_fb: f32,
    pub reverb_size: f32,
    pub flanger_rate: f32,
    pub flanger_depth: f32,
    pub flanger_fb: f32,
    pub chorus_rate: f32,
    pub chorus_depth: f32,
    pub phaser_rate: f32,
    pub phaser_depth: f32,
    pub phaser_fb: f32,
}

impl Default for FxDetailParams {
    fn default() -> Self {
        // Match jambox_core::FxParams::default (non-mix fields).
        Self {
            delay_time: 0.28,
            delay_fb: 0.35,
            reverb_size: 0.45,
            flanger_rate: 0.35,
            flanger_depth: 0.70,
            flanger_fb: 0.45,
            chorus_rate: 0.35,
            chorus_depth: 0.40,
            phaser_rate: 0.35,
            phaser_depth: 0.85,
            phaser_fb: 0.55,
        }
    }
}

impl FxDetailParams {
    fn get(&self, name: &str) -> Option<f32> {
        Some(match name {
            "delay_time" => self.delay_time,
            "delay_fb" => self.delay_fb,
            "reverb_size" => self.reverb_size,
            "flanger_rate" => self.flanger_rate,
            "flanger_depth" => self.flanger_depth,
            "flanger_fb" => self.flanger_fb,
            "chorus_rate" => self.chorus_rate,
            "chorus_depth" => self.chorus_depth,
            "phaser_rate" => self.phaser_rate,
            "phaser_depth" => self.phaser_depth,
            "phaser_fb" => self.phaser_fb,
            _ => return None,
        })
    }

    fn set(&mut self, name: &str, value: f32) -> bool {
        let v = value.clamp(0.0, 1.0);
        match name {
            "delay_time" => self.delay_time = v,
            "delay_fb" => self.delay_fb = v,
            "reverb_size" => self.reverb_size = v,
            "flanger_rate" => self.flanger_rate = v,
            "flanger_depth" => self.flanger_depth = v,
            "flanger_fb" => self.flanger_fb = v,
            "chorus_rate" => self.chorus_rate = v,
            "chorus_depth" => self.chorus_depth = v,
            "phaser_rate" => self.phaser_rate = v,
            "phaser_depth" => self.phaser_depth = v,
            "phaser_fb" => self.phaser_fb = v,
            _ => return false,
        }
        true
    }
}

#[derive(Debug, Clone, Copy)]
struct Finger {
    active: bool,
    id: i32,
    gesture: u32,
    x: f32,
    y: f32,
    px: i32,
    py: i32,
    surface: Surface,
    /// GATE ARP phase for this Kaoss contact (independent of other fingers).
    gate_on: bool,
}

impl Finger {
    const fn silent() -> Self {
        Self {
            active: false,
            id: -1,
            gesture: 0,
            x: 0.0,
            y: 0.0,
            px: 0,
            py: 0,
            surface: Surface::UiTap,
            gate_on: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PadRecEvent {
    pub t: f64,
    pub on: bool,
    pub ch: u8,
    pub note: u8,
    pub vel: u8,
}

pub struct NativeModel {
    pub layout: Layout,
    pub mode: UiMode,
    /// Per-kit-voice note repeat. Off is a single tap; other values hold-to-repeat.
    pub drum_repeat: [RepeatDivisionChoice; DRUM_MODEL_COUNT],
    pub status: StatusReply,
    /// Master-mix scope. Each column is the min and max sample in that pixel.
    pub scope_min: [i16; jambox_protocol::SCOPE_COLUMNS],
    pub scope_max: [i16; jambox_protocol::SCOPE_COLUMNS],
    /// Synth and FM scope squares. True draws live left/right mix traces;
    /// false draws the calculated oscillator cycle.
    pub scope_live: bool,
    /// Left, right, and sub wave layout.
    pub wave_signals: [crate::wave_viz::WaveSignal; 3],
    pub wave_sub_hz: f32,
    pub wave_setup: bool,
    /// Live wave with nav, status, and SETUP hidden. A second tap restores them.
    pub wave_fullscreen: bool,
    pub wave_left: [i16; jambox_protocol::WAVE_VIZ_POINTS],
    pub wave_right: [i16; jambox_protocol::WAVE_VIZ_POINTS],
    pub wave_sub: [i16; jambox_protocol::WAVE_VIZ_POINTS],
    pub fps: f32,
    pub connected: bool,
    pub frame: u64,
    pub bpm: f32,
    pub phrases: [PhrasePad; 16],
    pub phrase_playing: [bool; 16],
    pub pads_edit: bool,
    /// Home launcher layout editor (drag tiles to reorder).
    pub home_edit: bool,
    /// Ordered home tiles (top-left first). Merged with shipping set on load.
    pub home_tile_order: Vec<UiMode>,
    pub pads_clear_armed: bool,
    pub pads_mode_armed: bool,
    pub pads_selected: usize,
    pub pads_recording: Option<usize>,
    pub pad_rec_events: Vec<PadRecEvent>,
    pub pad_rec_started: Option<Instant>,
    /// On-screen keyboard to name the selected pad.
    pub pad_name_open: bool,
    pub pad_name_buf: String,
    pub seq_to_pad_armed: bool,
    pub status_line: String,
    pub synth_params: [f32; 5],
    /// Global ADSR decay (0..1 → engine exp time). Shared with all wavetable voices.
    pub env_decay: f32,
    /// Global ADSR sustain level (0..1). 1.0 = classic attack/release hold.
    pub env_sustain: f32,
    /// Release pitch glide. 0.5 is no drift; above rises, below falls (±12 st).
    pub release_drift: f32,
    /// Wavetable stereo width. 0 = dual-mono, 1 = A/B split plus keyboard pan.
    pub synth_width: f32,
    /// Last synth-slider tap (index, time) for double-tap-to-neutral.
    synth_slider_tap: Option<(usize, Instant)>,
    fx_slider_tap: Option<(usize, Instant)>,
    fm_slider_tap: Option<(usize, Instant)>,
    env_slider_tap: Option<(usize, Instant)>,
    /// Last wave-viz horizontal slider tap (signal, param, time).
    wave_slider_tap: Option<(usize, u8, Instant)>,
    pub vibrato_always: f32,
    /// Vibrato depth in semitones (0..2).
    pub vibrato_depth: f32,
    /// Vibrato rate in Hz (1..9).
    pub vibrato_rate: f32,
    /// Kaoss VIB is a live override. The panel values stay here so HOLD FX
    /// cannot autosave a near-zero pad rest over the mod-wheel depth.
    kaoss_vib_borrowed: bool,
    kaoss_vib_saved_depth: f32,
    kaoss_vib_saved_rate: f32,
    kaoss_vib_saved_always: f32,
    pub wave_names: Vec<String>,
    pub wave_bank: Option<jambox_core::WaveBank>,
    pub morph_a: u16,
    pub morph_b: u16,
    /// `Some(true)` = picking A, `Some(false)` = picking B.
    pub synth_pick_a: Option<bool>,
    /// Vibrato depth / rate / always-on overlay (replaces redundant VOICES grid).
    pub synth_vib_open: bool,
    pub synth_pick_scroll: i32,
    pub home_scroll: i32,
    /// Post-lift fling coast for any [`ScrollKind`] sheet.
    pub scroll_coast: Option<ScrollCoast>,
    /// On-screen keyboard octave relative to C4 (−3 = C1 … +3 = C7).
    pub synth_octave: i8,
    /// Four-operator FM playground: recipe, selected op, per-op knobs, draw matrix.
    pub fm_recipe: usize,
    pub fm_selected: usize,
    pub fm_ops: [jambox_core::FmOpParams; jambox_core::FM_OP_COUNT],
    pub fm_matrix: [[f32; jambox_core::FM_OP_COUNT]; jambox_core::FM_OP_COUNT],
    pub fm_params: [f32; 4],
    /// FM WIDTH slider (global, not per-op). 0 = dual mono (old sound).
    pub fm_width: f32,
    /// FM mono toggle (last-note-wins legato) and GLIDE slider (0..1).
    pub fm_mono: bool,
    pub fm_glide: f32,
    /// Clipper ACID mono toggle (FM pattern). Default true = Clipper mono.
    pub acid_mono: bool,
    /// True while the heard graph is the saved user patch, not a recipe.
    pub fm_user_live: bool,
    /// Live melody on keys / Kaoss: FM when true, morph synth when false.
    /// Set only when entering SYN or FM pages; leaving those pages does not flip it.
    pub melody_fm: bool,
    /// Blade Runner engine — mutually exclusive with `melody_fm` and wavetable.
    pub melody_br: bool,
    /// 3D SPACE: wavetable keys through the binaural spatializer.
    pub melody_space: bool,
    /// Clipper-ported engine on the keys bus.
    pub melody_clipper: bool,
    /// [`jambox_core::ClipperEngineId`] discriminant (0..22).
    pub eng_engine: usize,
    pub eng_params: [f32; jambox_core::CLIPPER_PARAM_COUNT],
    /// Spatial controls (slider rows 0..6); row 7 is the shared synth LEVEL.
    pub space: jambox_core::SpaceParams,
    space_slider_tap: Option<(usize, Instant)>,
    pub br_page: usize,
    pub br_preset: usize,
    pub br_params: [f32; jambox_core::BR_PARAM_COUNT],
    br_slider_tap: Option<(usize, Instant)>,
    pub fm_user_index: Option<usize>,
    /// Name shown on the play-screen patch button.
    pub fm_patch_name: String,
    pub fm_patches: Vec<session::FmNamedPatch>,
    pub fm_patches_open: bool,
    pub fm_patch_scroll: i32,
    pub fm_name_open: bool,
    pub fm_name_buf: String,
    /// Last single save, kept so an older session file still round-trips.
    pub fm_user: Option<session::FmUserPatch>,
    fm_undo: Vec<FmUndo>,
    pub kaoss_picker_scroll: i32,
    pub log_scroll: usize,
    /// Kit macros per model: tone, noise/snap, pitch, decay, level.
    pub drum_macros: [[f32; 5]; DRUM_MODEL_COUNT],
    /// Snapshot shown while ALL DRUMS is the edit target.
    pub drum_group_macros: [f32; 5],
    /// Selected kit pad (screen index 0..15 into `PHRASE_GRID_CELLS`).
    pub kit_selected: usize,
    pub kit_all_drums: bool,
    /// WAVE drill-down: sliders + CRT one-shot for the current edit target.
    pub kit_edit_open: bool,
    /// NOTE REPEAT drill-down: none / 1/4 / 1/8 / 1/8T / 1/16 / 1/2 / 1.
    pub kit_repeat_open: bool,
    pub kit_wave: [f32; KIT_WAVE_POINTS],
    kit_wave_dirty: bool,
    pub kaoss_scale_index: u8,
    pub kaoss_key: u8,
    /// Left-edge MIDI of the pad window (C1..C8).
    pub kaoss_root_midi: u8,
    pub kaoss_octaves: u8,
    pub kaoss_full: bool,
    /// Finger parked in the bottom exit strip while full — hold to leave.
    pub kaoss_full_exit_since: Option<Instant>,
    pub kaoss_hold: bool,
    /// When true, pad FX stays after the finger lifts. When false, it springs back.
    pub kaoss_fx_hold: bool,
    kaoss_fx_spring: Option<KaossFxSpring>,
    /// SPIKE 1 — in-flight soft FX Release (wet mixes ramping to spring).
    kaoss_fx_release: Option<KaossFxReleaseTail>,
    kaoss_delay_time: f32,
    kaoss_delay_fb: f32,
    kaoss_reverb_size: f32,
    kaoss_tone_lfo_amount: f32,
    pub kaoss_program: usize,
    pub kaoss_gate: usize,
    pub kaoss_show_all: bool,
    /// PROG picker category chip (NOTE / FX / MIDI / ALL). Persisted in session.
    pub kaoss_prog_filter: KaossProgramFilter,
    pub kaoss_channel: u8,
    pub kaoss_settings_open: bool,
    pub kaoss_settings_scroll: i32,
    pub kaoss_fx_target: session::KaossFxTarget,
    /// Drill-down pad color picker (opened from KAOSS settings COLOR).
    pub kaoss_color_picker_open: bool,
    /// Exclusive tempo sheet on the Kaoss page.
    pub kaoss_bpm_open: bool,
    /// Direct-entry numpad, drawn instead of the ± buttons.
    pub kaoss_bpm_numpad: bool,
    pub kaoss_bpm_digits: String,
    pub kaoss_show_axis_labels: bool,
    pub kaoss_show_grid_lines: bool,
    pub kaoss_grid_width: i8,
    nav_stack: Vec<UiMode>,
    nav_back_navigating: bool,
    pub kaoss_gate_on: bool,
    pub kaoss_gate_t0: Option<Instant>,
    pub kaoss_latched_xy: (f32, f32),
    pub kaoss_touching: bool,
    pub kaoss_picker: Option<KaossPicker>,
    kaoss_hold_gesture: Option<u32>,
    kaoss_gate_gesture: Option<u32>,
    /// Per-finger BEND note X so a vertical flick does not hop scale cells.
    kaoss_bend_note_x: [Option<f32>; MAX_FINGERS],
    pub seq: SeqModel,
    pub preset_occupied: [bool; 8],
    pub preset_selected: usize,
    pub song_files: Vec<PathBuf>,
    pub song_selected: usize,
    /// Tempo read from each song file, for the SONGS BPM column.
    pub song_bpms: Vec<Option<f32>>,
    /// K1 stepping the open browser (LIBRARY, DJ LOAD).
    pub(crate) browser_knob: crate::browser::KnobStepper,
    /// UP / DOWN held: finger slot and the page-repeat timer.
    browser_hold: Option<(usize, crate::browser::HoldRepeat)>,
    /// Knob map last sent to the engine.
    knob_map_sent: &'static str,
    /// Frames of on-screen button highlight after MPK/touch press.
    pub library_btn_flash: [u8; 8],
    pub library: crate::library::LibraryState,
    pub dj: crate::dj::DjUi,
    pub song_playing: bool,
    pub song_loop: bool,
    pub song_viz_open: bool,
    song_viz_notes: Vec<VizNote>,
    song_viz_length: u32,
    song_viz_name: String,
    song_origin: Option<Instant>,
    song_elapsed_ticks: f64,
    pub fx_bus: [f32; 6],
    pub fx_voice: [f32; 6],
    /// SEQ clip voice insert snapshot (slot [`SEQ_CLIP_SLOT`]).
    pub fx_seq: [f32; 6],
    /// Voice flanger LFO rate (0..1). Independent of SYNTH FLANGE mix.
    /// Kept in sync with `fx_detail[Voice].flanger_rate`.
    pub fx_flanger_rate: f32,
    pub fx_drum: [f32; 6],
    /// Secondary knobs per insert target: [bus, voice, drum_group].
    pub fx_detail: [FxDetailParams; 3],
    pub fx_target: FxEditTarget,
    pub fx_voice_scope: session::VoiceFxScope,
    /// EFFECTS page: which insert (0..5) is open for fine-tune, if any.
    pub effects_edit: Option<usize>,
    pub punch_amount: [f32; Layout::PUNCH_PAD_COUNT],
    pub punch_armed: [bool; Layout::PUNCH_PAD_COUNT],
    /// FX GRAB: freeze loop is playing (committed after a hold).
    pub punch_locked: bool,
    /// Finger currently holding GRAB (recording into the freeze buffer).
    pub punch_grabbing: bool,
    /// Which bus the pads edit: 0 keys, 1 drums, 2 mic.
    pub punch_source: u8,
    punch_bank: [[f32; Layout::PUNCH_PAD_COUNT]; 3],
    punch_armed_bank: [[bool; Layout::PUNCH_PAD_COUNT]; 3],
    punch_locked_bank: [bool; 3],
    punch_grabbing_bank: [bool; 3],
    /// Buffer FX precedence (TAPE/RPT/DROP). See [`jambox_core::PunchBufferPrio`].
    pub punch_buffer_prio: jambox_core::PunchBufferPrio,
    /// RPT refresh (morph) vs hold (freeze grab).
    pub punch_rpt_mode: jambox_core::PunchRptMode,
    /// Beat divisions vs a smooth span of the captured audio.
    pub punch_grid_mode: jambox_core::PunchGridMode,
    /// Bank A pads arm punch FX. Off: those pads play the kit.
    pub punch_pads_fx: bool,
    /// Pad aftertouch drives that pad's punch amount on the FX page.
    pub punch_aftertouch: bool,
    /// Last Bank A pad that saw note-on / poly pressure (channel AT fallback).
    punch_aftertouch_pad: Option<usize>,
    /// Mix pre-punch (dry) audio alongside the wet FX chain. Default off.
    pub punch_dry: bool,
    /// Idle 4-second punch rings. Off skips them until a buffer effect, LOCK, or GRAB is on.
    pub punch_history: bool,
    /// KAOSS↔Punch pairing: linked rack slot sculpted by the pad's right strip.
    /// `None` = off. Product rule: pad = gesture instrument; Punch = rack
    /// (don't expose the full Punch rack as PROG entries — SCREAM/VINYL/DROP
    /// are the curated destroy exceptions that ride Punch DSP).
    pub kaoss_punch_link: Option<usize>,
    /// True while the strip finger momentarily armed the linked slot (lift → disarm).
    kaoss_punch_strip_momentary: bool,
    /// Instant PROG favorite slots (`KAOSS_FAV_EMPTY` = unassigned).
    pub kaoss_prog_favs: [u16; kaoss_ui::KAOSS_FAV_SLOTS],
    /// Punch slots momentary-armed by a destroy PROG gesture (lift restores).
    kaoss_destroy_punch_mask: u8,
    /// Headphones play the capture ring only. Synth, punch, and bus FX stay quiet.
    pub input_bypass: bool,
    /// FX SET sheet (granularity, prio, repeat mode).
    pub fx_settings_open: bool,
    /// Kit bus trim (FX DRUMS / MIX KIT). Independent of melody `synth_params[2]` (LEVEL).
    pub drum_level: f32,
    /// USB mic / line trim (FX MIC / MIX MIC). Default 0 = muted.
    pub input_level: f32,
    /// Left/right sweep (0 = L, 0.5 = center, 1 = R). Kaoss FX PAN.
    pub sweep: f32,
    /// SEQ / songs key trim (MIX KEY). Phrase pads use `phrases[i].gain`.
    pub seq_level: f32,
    pub seq_drum_level: f32,
    pub seq_kaoss_level: f32,
    pub log_lines: Vec<String>,
    pub midi_in_filter: String,
    pub midi_out_filter: String,
    pub midi_in_connected: String,
    pub midi_out_connected: String,
    pub midi_inputs: Vec<String>,
    pub midi_outputs: Vec<String>,
    /// ALSA/cpal output name substring. Empty = AUTO ranked pick.
    pub audio_out_filter: String,
    pub audio_out_connected: String,
    pub audio_outputs: Vec<String>,
    /// ALSA/cpal capture name substring. Empty = AUTO (USB else HiFiBerry).
    pub audio_in_filter: String,
    pub audio_in_connected: String,
    pub audio_inputs: Vec<String>,
    /// Map for the live keybed (MPK, SMK-37, …). Unknown ports stay MPK-compatible.
    pub controller_profile: midi_core::ControllerProfile,
    pub last_midi_activity: String,
    /// Per-input destination bitmask (0 = identity).
    pub channel_map_bits: [u16; 16],
    /// When set, MAP is picking outputs for this input channel (0–15).
    pub map_out_edit: Option<u8>,
    pub pads_out: OutMode,
    pub clip_quantize: ClipQuantize,
    pub song_out: OutMode,
    pub kaoss_out: OutMode,
    pub chords_out: OutMode,
    pub arp: ArpUi,
    pub chords_hold: bool,
    pub chords_key: u8,
    /// Block chords + strumplate octave (−2..+2; 0 = C3 factory).
    pub chords_octave: i8,
    pub chords_arm: bool,
    pub chords_current: Option<ChordSpec>,
    /// Keybed notes held while in Chords mode, for fingered-chord recognition.
    pub chords_fingered: Vec<u8>,
    pub chords_palette: [Option<ChordSpec>; PALETTE_SLOTS],
    pub chords_overlay: Option<ChordsOverlay>,
    chords_held: [(Option<u32>, usize, QualityRow); MAX_FINGERS],
    chords_block: [Option<u8>; 4],
    chords_strum_note: Option<u8>,
    /// Seconds left in the combo-lift window; 0 = inactive.
    chords_combo_grace: f32,
    pub font_style: FontStyle,
    pub power_menu_open: bool,
    /// SET → UPDATE submenu (Tk-style: local build, CHECK, then INSTALL).
    pub update_panel_open: bool,
    pub update_status: String,
    pub update_busy: bool,
    pub update_available: bool,
    pub update_confirming: bool,
    update_job: Option<std::sync::mpsc::Receiver<host::UpdateCheckResult>>,
    update_job_kind: Option<host::UpdateJobKind>,
    /// Seconds left before an in-process kiosk reload after a successful OTA.
    pub reload_ui_in: Option<f32>,
    request_reexec: bool,
    /// SET → WIFI scan/join panel.
    pub wifi_panel_open: bool,
    pub wifi_busy: bool,
    pub wifi_status: String,
    pub wifi_networks: Vec<crate::wifi::WifiNetwork>,
    pub wifi_scroll: usize,
    wifi_job: Option<std::sync::mpsc::Receiver<host::WifiJobResult>>,
    /// Password keyboard overlay (SSID being joined).
    pub wifi_kb_open: bool,
    pub wifi_kb_ssid: String,
    pub wifi_kb_text: String,
    pub wifi_kb_shift: bool,
    pub wifi_kb_sym: bool,
    pub wifi_kb_show: bool,
    /// Last known USB VBUS state for the Wi-Fi dongle (true until first park).
    wifi_usb_on: bool,
    wifi_usb_job: Option<std::sync::mpsc::Receiver<(bool, bool, String)>>,
    pending_scan_after_power: bool,
    /// SET → NET latch: keep the dongle up for SSH after leaving WIFI/UPDATE.
    pub wifi_usb_hold: bool,
    mode_before_power: UiMode,
    pub screensaver: screensaver::IdleWatch,
    panel_backlight: screensaver::PanelBacklight,
    pub ui_shift: (i32, i32),
    screensaver_elapsed: f32,
    screensaver_orbit: f32,
    /// USB MIDI note each Kaoss finger is holding. Same pitch can be shared.
    kaoss_usb_notes: [Option<u8>; MAX_FINGERS],
    /// Note latched by HOLD after the last finger lifts.
    kaoss_usb_hold: Option<u8>,
    kaoss_cc_x_sent: Option<u8>,
    kaoss_cc_y_sent: Option<u8>,
    kaoss_cc_touch_sent: Option<u8>,
    /// Last channel-wide Kaoss MIDI CC (expression, brightness, glide, pan, mod).
    kaoss_gesture_cc: [Option<u8>; 128],
    kaoss_gesture_pressure: Option<u8>,
    /// Pad bend in semitones. Combined with the vibrato LFO and sent as pitch wheel.
    kaoss_expr_bend: f32,
    kaoss_expr_phase: f32,
    /// True while the vibrato LFO is being written to MIDI pitch bend.
    kaoss_expr_vib: bool,
    /// Last pitch-wheel value sent per channel. 8192 means center, not yet moved.
    kaoss_expr_wheel: [u16; 16],
    /// Notes currently held from USB MIDI in, per channel. Pitch wheel follows these.
    midi_held: [u8; 16],
    pub session_dirty: bool,
    pub last_autosave: Instant,
    /// Pad visualizer: LED cells vs soft radial glow.
    pub kaoss_viz_style: crate::kaoss_viz::KaossVizStyle,
    /// Index into [`crate::kaoss_viz::PAD_COLORS`] (0 = RAINBOW).
    pub kaoss_mono_color: usize,
    /// Peak GLOW envelope across fingers (for HUD / tests).
    pub kaoss_glow_amp: f32,
    /// Per-finger membrane glow (amp + lag shells). Soft-unioned when drawn.
    pub kaoss_glow: [crate::kaoss_viz::GlowTouch; MAX_FINGERS],
    /// Accumulated viz time for wave / pulse animation.
    kaoss_viz_time: f32,
    /// Trail points `(x, y, age)` with age 1 = fresh.
    kaoss_trail: Vec<(f32, f32, f32)>,
    /// Ripples `(x, y, age)` with age 0 = fresh → 1 = gone.
    kaoss_ripples: Vec<(f32, f32, f32)>,
    /// Per-cell touch envelope (CELLS viz) — fades in fast, out slow.
    cell_amp: [[f32; LED_COLS]; LED_ROWS],
    fingers: [Finger; MAX_FINGERS],
    /// Next SEQ / pad-REC capture instant for a held note-repeat drum.
    repeat_due: [Option<Instant>; MAX_FINGERS],
    next_gesture: u32,
    cells: [[u32; LED_COLS]; LED_ROWS],
    phrases_loaded: bool,
    session_loaded: bool,
    /// In-flight SET/MAP host subprocess (UPDATE/WIFI/THRU). Polled from tick.
    host_rx: Option<Receiver<(String, Vec<String>)>>,
    host_busy: Option<HostTask>,
    /// Pi firmware throttle / under-voltage flags (sticky for the session).
    pub throttle: crate::throttle::ThrottleState,
    last_throttle_poll: Instant,
    logged_undervolt: bool,
    /// SET→PROBE: append engine health to `probe.log` every couple of seconds.
    pub probe: bool,
    /// SET→PWR: draw the LOW PWR / THROTTLE status badge. Off by default.
    pub power_warn: bool,
    /// SET→FULL VEL: rewrite keyboard note-ons to 127. On by default for MPK.
    pub full_vel: bool,
    /// SET→SCALE: `KAOSS_SCALES` index the keybed maps onto (0 = OFF).
    pub scale_lock: u8,
    /// SET→Y BEND: Kaoss pad Y bend range, ± semitones.
    pub kaoss_y_bend: u8,
    /// SET→Y VEL: Kaoss pad Y velocity span (bottom, top).
    pub kaoss_y_vel: (u8, u8),
    /// Settings option sheet (scale / Y bend / Y vel).
    pub settings_picker: Option<SettingsPicker>,
    pub settings_picker_scroll: i32,
    /// SET→MIDI controller assignment sheet.
    pub midi_panel_open: bool,
    pub midi_assign_pick: usize,
    pub midi_stick_x: midi_core::MidiDest,
    pub midi_stick_y: midi_core::MidiDest,
    pub midi_stick_x_range: midi_core::StickRange,
    pub midi_stick_y_range: midi_core::StickRange,
    pub midi_aftertouch: midi_core::MidiDest,
    /// Profile default last applied, so a user toggle survives a hotplug swap.
    full_vel_profile_default: bool,
    /// DRUMS→LOCK: note-repeat keeps running after the pad is released.
    pub drum_repeat_lock: bool,
    repeat_held: [u8; DRUM_MODEL_COUNT],
    repeat_latched: [bool; DRUM_MODEL_COUNT],
    repeat_capture_due: [Option<Instant>; DRUM_MODEL_COUNT],
    repeat_capture_note: [u8; DRUM_MODEL_COUNT],
    pub probe_reconnects: u64,
    last_probe_write: Instant,
    last_logged_xruns: u64,
    last_logged_drops: u64,
}

struct FmUndo {
    recipe: usize,
    user_live: bool,
    user_index: Option<usize>,
    name: String,
    patch: session::FmUserPatch,
}

fn clean_fm_patch_name(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        let c = ch.to_ascii_uppercase();
        if c.is_ascii_alphanumeric() || c == ' ' || c == '-' {
            if c == ' ' && (out.is_empty() || out.ends_with(' ')) {
                continue;
            }
            out.push(c);
            if out.len() >= 12 {
                break;
            }
        }
    }
    let out = out.trim().to_string();
    if out.is_empty() {
        "PATCH".into()
    } else {
        out
    }
}

/// Pad FX values from just before a touch, restored on lift when HOLD FX is off.
#[derive(Clone, Copy)]
struct KaossFxSpring {
    synth_params: [f32; 5],
    vibrato_depth: f32,
    vibrato_always: f32,
    vibrato_rate: f32,
    fx_voice: [f32; 6],
    fx_drum: [f32; 6],
    fx_flanger_rate: f32,
    delay_time: f32,
    delay_fb: f32,
    reverb_size: f32,
    tone_lfo_amount: f32,
    bend: f32,
    sweep: f32,
    /// Punch amounts / armed flags captured before a destroy PROG touch.
    punch_amount: [f32; Layout::PUNCH_PAD_COUNT],
    punch_armed: [bool; Layout::PUNCH_PAD_COUNT],
}

/// SPIKE 1 — soft FX Release: ramp insert wet mixes to the pre-touch spring.
/// Non-mix params snap immediately in `spring_kaoss_fx`; only drive / delay /
/// reverb / flange mixes ease out so `FxUnit` tanks stay audible briefly.
#[derive(Clone, Copy)]
struct KaossFxReleaseTail {
    voice_from: [f32; 6],
    voice_to: [f32; 6],
    drum_from: [f32; 6],
    drum_to: [f32; 6],
    elapsed: f32,
}

impl Default for NativeModel {
    fn default() -> Self {
        Self::new()
    }
}


mod common;
mod dj;
mod eng;
mod kaoss;
mod seq;
mod settings;

#[cfg(test)]
mod tests;
