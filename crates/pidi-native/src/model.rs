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
    /// User-authored Kaoss programs (editor). Persisted in session.
    pub user_kaoss_programs: Vec<kaoss_ui::UserKaossProgram>,
    /// When set, the active program is `user_kaoss_programs[i]` (not a builtin).
    pub kaoss_user_active: Option<usize>,
    /// Full-page program editor (NEW / EDIT from the PROG picker).
    pub kaoss_prog_editor_open: bool,
    pub kaoss_prog_editor_scroll: i32,
    pub kaoss_prog_editor_draft: kaoss_ui::UserKaossProgram,
    /// `Some(i)` edits `user_kaoss_programs[i]`; `None` is a NEW program.
    pub kaoss_prog_editor_edit_index: Option<usize>,
    pub kaoss_prog_name_open: bool,
    pub kaoss_prog_name_buf: String,
    pub kaoss_prog_name_target: kaoss_ui::KaossNameTarget,
    /// Nested full-page axis source list (replaces the editor page while open).
    pub kaoss_axis_picker_open: bool,
    pub kaoss_axis_picker_target: kaoss_ui::KaossAxisPickerTarget,
    /// Live program-slider amount (0 bottom .. 1 top) for chrome.
    pub kaoss_slider_value: f32,
    /// Editor scroll to restore after the axis list closes.
    kaoss_prog_editor_saved_scroll: i32,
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

impl NativeModel {
    pub fn new() -> Self {
        let fm_patch = jambox_core::fm_recipe_patch(0);
        let out = Self {
            layout: Layout::new(),
            mode: UiMode::Home,
            drum_repeat: [RepeatDivisionChoice::Off; DRUM_MODEL_COUNT],
            status: StatusReply::default(),
            scope_min: [0; jambox_protocol::SCOPE_COLUMNS],
            scope_max: [0; jambox_protocol::SCOPE_COLUMNS],
            scope_live: true,
            wave_signals: crate::wave_viz::default_signals(),
            wave_sub_hz: crate::wave_viz::default_sub_hz(),
            wave_setup: false,
            wave_fullscreen: false,
            wave_left: [0; jambox_protocol::WAVE_VIZ_POINTS],
            wave_right: [0; jambox_protocol::WAVE_VIZ_POINTS],
            wave_sub: [0; jambox_protocol::WAVE_VIZ_POINTS],
            fps: 0.0,
            connected: false,
            frame: 0,
            bpm: 120.0,
            phrases: std::array::from_fn(|_| PhrasePad::default()),
            phrase_playing: [false; 16],
            pads_edit: false,
            home_edit: false,
            home_tile_order: crate::layout::default_home_tile_order(),
            pads_clear_armed: false,
            pads_mode_armed: false,
            pads_selected: 0,
            pads_recording: None,
            pad_rec_events: Vec::new(),
            pad_rec_started: None,
            pad_name_open: false,
            pad_name_buf: String::new(),
            seq_to_pad_armed: false,
            status_line: String::new(),
            synth_params: [0.5, 0.5, 0.8, 0.05, 0.3],
            env_decay: 0.35,
            env_sustain: 1.0,
            release_drift: 0.5,
            synth_width: 0.6,
            synth_slider_tap: None,
            fx_slider_tap: None,
            fm_slider_tap: None,
            env_slider_tap: None,
            wave_slider_tap: None,
            vibrato_always: 0.0,
            vibrato_depth: 0.5,
            vibrato_rate: 5.0,
            kaoss_vib_borrowed: false,
            kaoss_vib_saved_depth: 0.5,
            kaoss_vib_saved_rate: 5.0,
            kaoss_vib_saved_always: 0.0,
            wave_names: waves::list_wave_names(&waves::waves_dirs_from_env()),
            wave_bank: None,
            morph_a: 0,
            morph_b: 1,
            synth_pick_a: None,
            synth_vib_open: false,
            synth_pick_scroll: 0,
            home_scroll: 0,
            scroll_coast: None,
            synth_octave: 0,
            fm_recipe: 0,
            fm_selected: 3,
            fm_ops: fm_patch.ops,
            fm_matrix: fm_patch.matrix,
            fm_width: 0.0,
            fm_mono: false,
            fm_glide: 0.0,
            acid_mono: true,
            fm_params: [
                fm_patch.ops[3].ratio,
                fm_patch.ops[3].audio,
                fm_patch.ops[3].fold,
                fm_patch.ops[3].env,
            ],
            fm_user_live: false,
            melody_fm: false,
            melody_br: false,
            melody_space: false,
            melody_clipper: false,
            eng_engine: jambox_core::ClipperEngineId::Lofi as usize,
            eng_params: {
                let p = jambox_core::ClipperEngineId::Lofi.default_params();
                let mut u = [0.5f32; jambox_core::CLIPPER_PARAM_COUNT];
                for (i, v) in p.iter().enumerate() {
                    u[i] = *v as f32 / 127.0;
                }
                u
            },
            space: jambox_core::SpaceParams::default(),
            space_slider_tap: None,
            br_page: 0,
            br_preset: 0,
            br_params: Self::br_params_from_preset(0),
            br_slider_tap: None,
            fm_user_index: None,
            fm_patch_name: "BELL".into(),
            fm_patches: Vec::new(),
            fm_patches_open: false,
            fm_patch_scroll: 0,
            fm_name_open: false,
            fm_name_buf: String::new(),
            fm_user: None,
            fm_undo: Vec::new(),
            kaoss_picker_scroll: 0,
            log_scroll: 0,
            drum_macros: [DEFAULT_DRUM_MACROS; DRUM_MODEL_COUNT],
            drum_group_macros: DEFAULT_DRUM_MACROS,
            kit_selected: 4,
            kit_all_drums: false,
            kit_edit_open: false,
            kit_repeat_open: false,
            kit_wave: [0.0; KIT_WAVE_POINTS],
            kit_wave_dirty: true,
            kaoss_scale_index: jambox_core::DEFAULT_KAOSS_SCALE_INDEX,
            kaoss_key: 0,
            kaoss_root_midi: jambox_core::DEFAULT_ROOT_MIDI,
            kaoss_octaves: 2,
            kaoss_full: false,
            kaoss_full_exit_since: None,
            kaoss_hold: false,
            kaoss_fx_hold: false,
            kaoss_fx_spring: None,
            kaoss_fx_release: None,
            kaoss_delay_time: 0.0,
            kaoss_delay_fb: 0.0,
            kaoss_reverb_size: 0.0,
            kaoss_tone_lfo_amount: 0.0,
            kaoss_program: 0,
            user_kaoss_programs: Vec::new(),
            kaoss_user_active: None,
            kaoss_prog_editor_open: false,
            kaoss_prog_editor_scroll: 0,
            kaoss_prog_editor_draft: kaoss_ui::UserKaossProgram::default_new("user_1"),
            kaoss_prog_editor_edit_index: None,
            kaoss_prog_name_open: false,
            kaoss_prog_name_buf: String::new(),
            kaoss_prog_name_target: kaoss_ui::KaossNameTarget::Program,
            kaoss_axis_picker_open: false,
            kaoss_axis_picker_target: kaoss_ui::KaossAxisPickerTarget::Y,
            kaoss_slider_value: 0.0,
            kaoss_prog_editor_saved_scroll: 0,
            kaoss_gate: 0,
            kaoss_show_all: false,
            kaoss_prog_filter: KaossProgramFilter::default(),
            kaoss_channel: 0,
            kaoss_settings_open: false,
            kaoss_settings_scroll: 0,
            kaoss_fx_target: session::KaossFxTarget::Voice,
            kaoss_color_picker_open: false,
            kaoss_bpm_open: false,
            kaoss_bpm_numpad: false,
            kaoss_bpm_digits: String::new(),
            kaoss_show_axis_labels: true,
            kaoss_show_grid_lines: true,
            kaoss_grid_width: 2,
            nav_stack: Vec::new(),
            nav_back_navigating: false,
            kaoss_gate_on: false,
            kaoss_gate_t0: None,
            kaoss_latched_xy: (0.5, 0.5),
            kaoss_touching: false,
            kaoss_picker: None,
            kaoss_hold_gesture: None,
            kaoss_gate_gesture: None,
            kaoss_bend_note_x: [None; MAX_FINGERS],
            seq: SeqModel::new(),
            preset_occupied: [false; 8],
            preset_selected: 0,
            song_files: Vec::new(),
            song_selected: 0,
            song_bpms: Vec::new(),
            browser_knob: Default::default(),
            browser_hold: None,
            knob_map_sent: "",
            library_btn_flash: [0; 8],
            library: crate::library::LibraryState::new(crate::paths::track_library_dir()),
            dj: crate::dj::DjUi::default(),
            song_playing: false,
            song_loop: false,
            song_viz_open: false,
            song_viz_notes: Vec::new(),
            song_viz_length: 0,
            song_viz_name: String::new(),
            song_origin: None,
            song_elapsed_ticks: 0.0,
            fx_bus: [0.0; 6],
            fx_voice: [0.0; 6],
            fx_seq: [0.0; 6],
            fx_flanger_rate: 0.35,
            fx_drum: [0.0; 6],
            fx_detail: [FxDetailParams::default(); 3],
            fx_target: FxEditTarget::Bus,
            fx_voice_scope: session::VoiceFxScope::Live,
            effects_edit: None,
            punch_amount: [0.0; Layout::PUNCH_PAD_COUNT],
            punch_armed: [false; Layout::PUNCH_PAD_COUNT],
            punch_locked: false,
            punch_grabbing: false,
            punch_source: 0,
            punch_bank: [[0.0; Layout::PUNCH_PAD_COUNT]; 3],
            punch_armed_bank: [[false; Layout::PUNCH_PAD_COUNT]; 3],
            punch_locked_bank: [false; 3],
            punch_grabbing_bank: [false; 3],
            punch_buffer_prio: jambox_core::PunchBufferPrio::TapeRptDrop,
            punch_rpt_mode: jambox_core::PunchRptMode::Refresh,
            punch_grid_mode: jambox_core::PunchGridMode::Beat,
            punch_pads_fx: true,
            punch_aftertouch: false,
            punch_aftertouch_pad: None,
            punch_dry: false,
            punch_history: true,
            kaoss_punch_link: None,
            kaoss_punch_strip_momentary: false,
            kaoss_prog_favs: kaoss_ui::default_prog_favs(),
            kaoss_destroy_punch_mask: 0,
            input_bypass: false,
            fx_settings_open: false,
            drum_level: 1.0,
            input_level: 0.0,
            sweep: 0.5,
            seq_level: 1.0,
            seq_drum_level: 1.0,
            seq_kaoss_level: 1.0,
            log_lines: Vec::new(),
            midi_in_filter: String::new(),
            midi_out_filter: String::new(),
            midi_in_connected: String::new(),
            midi_out_connected: String::new(),
            midi_inputs: Vec::new(),
            midi_outputs: Vec::new(),
            audio_out_filter: String::new(),
            audio_out_connected: String::new(),
            audio_outputs: Vec::new(),
            audio_in_filter: String::new(),
            audio_in_connected: String::new(),
            audio_inputs: Vec::new(),
            controller_profile: midi_core::ControllerProfile::mpk_mini(),
            last_midi_activity: String::new(),
            channel_map_bits: [0; 16],
            map_out_edit: None,
            pads_out: OutMode::Both,
            clip_quantize: ClipQuantize::Bar,
            song_out: OutMode::Both,
            kaoss_out: OutMode::Local,
            chords_out: OutMode::Both,
            arp: ArpUi::new(),
            chords_hold: true,
            chords_key: 0,
            chords_octave: 0,
            chords_arm: false,
            chords_current: Some(ChordSpec::new(0, chords::ChordQuality::Maj)),
            chords_fingered: Vec::new(),
            chords_palette: [None; PALETTE_SLOTS],
            chords_overlay: None,
            chords_held: [(None, 0, QualityRow::Maj); MAX_FINGERS],
            chords_block: [None; 4],
            chords_strum_note: None,
            chords_combo_grace: 0.0,
            font_style: FontStyle::Retro,
            power_menu_open: false,
            update_panel_open: false,
            update_status: String::new(),
            update_busy: false,
            update_available: false,
            update_confirming: false,
            update_job: None,
            update_job_kind: None,
            reload_ui_in: None,
            request_reexec: false,
            wifi_panel_open: false,
            wifi_busy: false,
            wifi_status: String::new(),
            wifi_networks: Vec::new(),
            wifi_scroll: 0,
            wifi_job: None,
            wifi_kb_open: false,
            wifi_kb_ssid: String::new(),
            wifi_kb_text: String::new(),
            wifi_kb_shift: false,
            wifi_kb_sym: false,
            wifi_kb_show: false,
            wifi_usb_on: true,
            wifi_usb_job: None,
            pending_scan_after_power: false,
            wifi_usb_hold: false,
            mode_before_power: UiMode::Kaoss,
            screensaver: screensaver::IdleWatch::new(screensaver::timeout_from_env()),
            panel_backlight: screensaver::PanelBacklight::new(),
            ui_shift: (0, 0),
            screensaver_elapsed: 0.0,
            screensaver_orbit: 0.0,
            kaoss_usb_notes: [None; MAX_FINGERS],
            kaoss_usb_hold: None,
            kaoss_cc_x_sent: None,
            kaoss_cc_y_sent: None,
            kaoss_cc_touch_sent: None,
            kaoss_gesture_cc: [None; 128],
            kaoss_gesture_pressure: None,
            kaoss_expr_bend: 0.0,
            kaoss_expr_phase: 0.0,
            kaoss_expr_vib: false,
            kaoss_expr_wheel: [8192; 16],
            midi_held: [0; 16],
            session_dirty: false,
            last_autosave: Instant::now(),
            kaoss_viz_style: crate::kaoss_viz::KaossVizStyle::Cells,
            kaoss_mono_color: 0,
            kaoss_glow_amp: 0.0,
            kaoss_glow: [crate::kaoss_viz::GlowTouch::idle(); MAX_FINGERS],
            kaoss_viz_time: 0.0,
            kaoss_trail: Vec::new(),
            kaoss_ripples: Vec::new(),
            cell_amp: [[0.0; LED_COLS]; LED_ROWS],
            fingers: [Finger::silent(); MAX_FINGERS],
            repeat_due: [None; MAX_FINGERS],
            next_gesture: 1,
            cells: [[0; LED_COLS]; LED_ROWS],
            phrases_loaded: false,
            session_loaded: false,
            host_rx: None,
            host_busy: None,
            throttle: crate::throttle::ThrottleState::default(),
            last_throttle_poll: Instant::now(),
            logged_undervolt: false,
            probe: false,
            power_warn: false,
            full_vel: true,
            scale_lock: 0,
            kaoss_y_bend: jambox_core::DEFAULT_Y_BEND_SEMIS,
            kaoss_y_vel: (jambox_core::DEFAULT_Y_VEL_MIN, jambox_core::DEFAULT_Y_VEL_MAX),
            settings_picker: None,
            settings_picker_scroll: 0,
            midi_panel_open: false,
            midi_assign_pick: 1,
            midi_stick_x: midi_core::MidiDest::default_for(midi_core::MidiSource::StickX),
            midi_stick_y: midi_core::MidiDest::default_for(midi_core::MidiSource::StickY),
            midi_stick_x_range: midi_core::StickRange::default_for(midi_core::MidiSource::StickX),
            midi_stick_y_range: midi_core::StickRange::default_for(midi_core::MidiSource::StickY),
            midi_aftertouch: midi_core::MidiDest::default_for(midi_core::MidiSource::Aftertouch),
            full_vel_profile_default: true,
            drum_repeat_lock: false,
            repeat_held: [0; DRUM_MODEL_COUNT],
            repeat_latched: [false; DRUM_MODEL_COUNT],
            repeat_capture_due: [None; DRUM_MODEL_COUNT],
            repeat_capture_note: [0; DRUM_MODEL_COUNT],
            probe_reconnects: 0,
            last_probe_write: Instant::now(),
            last_logged_xruns: 0,
            last_logged_drops: 0,
        };
        // Ensure ~/.local/share/pidi/{songs,phrases,…} exist on first boot.
        let _ = crate::paths::data_root();
        out
    }

    pub fn ensure_library_loaded(&mut self) {
        self.ensure_library_loaded_with(None);
    }

    /// Load presets/songs/wave bank, and once per process the factory `settings.json` session.
    pub fn ensure_library_loaded_with(&mut self, outbox: Option<&mut Outbox>) {
        let presets_dir = presets::presets_dir_from_env();
        self.preset_occupied = presets::list_occupied(&presets_dir);
        let songs_dir = songs::songs_dir_from_env();
        self.set_song_files(songs::list_songs(&songs_dir));
        if self.wave_names.len() <= 4 {
            self.wave_names = waves::list_wave_names(&waves::waves_dirs_from_env());
        }
        if self.wave_bank.is_none() {
            // Full catalog bank (builtins + wav dirs) so scope A/B indices match the picker.
            let mut bank = waves::load_wave_bank(&waves::waves_dirs_from_env());
            // Prefer bank order (skips files that failed to decode).
            if bank.len() > self.wave_names.len() || self.wave_names.len() <= 4 {
                self.wave_names = bank.names().to_vec();
            }
            let max = bank.len().saturating_sub(1);
            bank.set_morph_pair(
                (self.morph_a as usize).min(max),
                (self.morph_b as usize).min(max),
            );
            bank.set_morph(self.synth_params[0]);
            bank.rebuild_morph();
            self.wave_bank = Some(bank);
        }
        if !self.session_loaded {
            if let Some(outbox) = outbox {
                self.session_loaded = true;
                if let Some(s) = session::load(&session::session_path_from_env()) {
                    self.apply_session(&s, outbox);
                }
            }
        }
        self.panel_backlight.ensure_lit();
    }

    fn sync_wave_bank(&mut self) {
        let Some(bank) = self.wave_bank.as_mut() else {
            return;
        };
        let max = bank.len().saturating_sub(1);
        bank.set_morph_pair(
            (self.morph_a as usize).min(max),
            (self.morph_b as usize).min(max),
        );
        bank.set_morph(self.synth_params[0]);
        bank.rebuild_morph();
    }

    pub fn wave_label(&self, index: u16) -> &str {
        self.wave_names
            .get(index as usize)
            .map(|s| s.as_str())
            .unwrap_or("—")
    }

    pub fn ensure_phrases_loaded(&mut self, outbox: &mut Outbox) {
        if self.phrases_loaded {
            return;
        }
        self.phrases_loaded = true;
        let dir = phrases::phrases_dir_from_env();
        self.phrases = phrases::load_bank(&dir, self.bpm);
        let mut n = 0usize;
        for slot in 0..16 {
            if self.phrases[slot].empty {
                outbox.clip_clear(slot as u8);
                continue;
            }
            n += 1;
            self.send_phrase_clip(slot, outbox);
        }
        self.status_line = format!("phrases {}/16 from {}", n, dir.display());
    }

    pub fn set_mode(&mut self, mode: UiMode) {
        self.power_menu_open = false;
        self.update_panel_open = false;
        self.update_job = None;
        self.update_job_kind = None;
        self.update_busy = false;
        self.update_confirming = false;
        self.midi_panel_open = false;
        self.settings_picker = None;
        self.settings_picker_scroll = 0;
        self.wifi_panel_open = false;
        self.wifi_kb_open = false;
        self.wifi_job = None;
        self.wifi_busy = false;
        self.mode = mode;
        self.status_line.clear();
        self.kaoss_picker = None;
        self.kaoss_picker_scroll = 0;
        self.sync_kaoss_prog_favs_layout();
        self.kaoss_settings_open = false;
        self.kaoss_settings_scroll = 0;
        self.reset_kaoss_prog_editor();
        self.kaoss_color_picker_open = false;
        self.kaoss_bpm_open = false;
        self.kaoss_bpm_numpad = false;
        self.kaoss_bpm_digits.clear();
        self.synth_pick_a = None;
        self.synth_vib_open = false;
        self.synth_pick_scroll = 0;
        self.fm_patches_open = false;
        self.fm_name_open = false;
        self.fm_patch_scroll = 0;
        self.kit_edit_open = false;
        self.kit_repeat_open = false;
        self.fx_settings_open = false;
        self.effects_edit = None;
        self.chords_overlay = None;
        self.chords_arm = false;
        self.map_out_edit = None;
        if mode != UiMode::Songs {
            self.song_viz_open = false;
        }
        if mode == UiMode::Drums {
            self.kit_wave_dirty = true;
        }
        self.wave_setup = false;
        self.wave_fullscreen = false;
        if mode != UiMode::Home {
            self.home_edit = false;
        }
        if mode != UiMode::Kaoss && self.kaoss_full {
            self.kaoss_full = false;
            self.kaoss_full_exit_since = None;
            self.layout.apply_kaoss_full(false);
            self.sync_kaoss_prog_favs_layout();
        }
    }

    fn sync_melody_engine(&mut self, outbox: &mut Outbox) {
        if self.melody_br {
            self.push_br_params(outbox);
            outbox.synth("br_enable", 1.0);
            outbox.synth("fm_enable", 0.0);
            outbox.synth("space_enable", 0.0);
            outbox.synth("clipper_enable", 0.0);
        } else if self.melody_fm {
            self.push_fm_params(outbox);
            outbox.synth("fm_enable", 1.0);
            outbox.synth("br_enable", 0.0);
            outbox.synth("space_enable", 0.0);
            outbox.synth("clipper_enable", 0.0);
        } else if self.melody_space {
            self.push_space_params(outbox);
            outbox.synth("space_enable", 1.0);
            outbox.synth("fm_enable", 0.0);
            outbox.synth("br_enable", 0.0);
            outbox.synth("clipper_enable", 0.0);
        } else if self.melody_clipper {
            self.push_eng_params(outbox);
            outbox.synth("clipper_enable", 1.0);
            outbox.synth("fm_enable", 0.0);
            outbox.synth("br_enable", 0.0);
            outbox.synth("space_enable", 0.0);
        } else {
            outbox.synth("fm_enable", 0.0);
            outbox.synth("br_enable", 0.0);
            outbox.synth("space_enable", 0.0);
            outbox.synth("clipper_enable", 0.0);
        }
        self.send_knob_map(outbox);
    }

    /// Engine knob/pad map for this page. LIBRARY frees K1 from MORPH for the
    /// browser; DJ LOAD hands the pads and K1 to the browser.
    fn knob_map_name(&self) -> &'static str {
        match self.mode {
            UiMode::Fm => "fm",
            UiMode::Br => "br",
            UiMode::Eng => "engines",
            UiMode::Space => "space",
            UiMode::Drums => "drums",
            UiMode::Fx => "punch",
            UiMode::Dj if self.dj.picker.is_some() => "dj_browse",
            UiMode::Dj => "dj",
            UiMode::Library => "browse",
            _ => "keys",
        }
    }

    fn send_knob_map(&mut self, outbox: &mut Outbox) {
        let name = self.knob_map_name();
        outbox.knob_map(name);
        self.knob_map_sent = name;
    }

    fn switch_mode(&mut self, mode: UiMode, outbox: &mut Outbox) {
        if self.mode == UiMode::Kaoss && mode != UiMode::Kaoss {
            self.leave_kaoss_mode(outbox);
        }
        if self.mode == UiMode::Chords && mode != UiMode::Chords {
            self.leave_chords_mode(outbox);
        }
        if self.mode == UiMode::Arp && mode != UiMode::Arp {
            self.leave_arp_mode(outbox);
        }
        let leaving_fx = self.mode == UiMode::Fx && mode != UiMode::Fx;
        if mode == UiMode::Fm {
            self.melody_fm = true;
            self.melody_br = false;
            self.melody_space = false;
            self.melody_clipper = false;
        } else if mode == UiMode::Br {
            self.melody_br = true;
            self.melody_fm = false;
            self.melody_space = false;
            self.melody_clipper = false;
        } else if mode == UiMode::Eng {
            self.melody_clipper = true;
            self.melody_fm = false;
            self.melody_br = false;
            self.melody_space = false;
        } else if mode == UiMode::Space {
            self.melody_space = true;
            self.melody_fm = false;
            self.melody_br = false;
            self.melody_clipper = false;
        } else if mode == UiMode::Synth {
            self.melody_fm = false;
            self.melody_br = false;
            self.melody_space = false;
            self.melody_clipper = false;
        }
        self.set_mode(mode);
        self.sync_melody_engine(outbox);
        // Re-assert Pads→FX whenever FX opens so a stale engine flag cannot
        // leave the kit firing under a green PAD FX button.
        if mode == UiMode::Fx {
            outbox.punch_pads(self.punch_pads_fx);
        } else if leaving_fx {
            // "pads → kit" is an FX-page choice only; never leave the engine
            // flag off after Ray leaves FX (ch1 would have played drums).
            self.punch_pads_fx = true;
            outbox.punch_pads(true);
        }
        if mode == UiMode::Arp {
            self.enter_arp_mode(outbox);
        }
        if mode == UiMode::Fm {
            self.status_line = if self.fm_user_live {
                self.fm_patch_name.clone()
            } else {
                jambox_core::fm_recipe(self.fm_recipe).hint.into()
            };
        }
        if mode == UiMode::Br {
            let preset = jambox_core::BR_PRESETS[self.br_preset % jambox_core::BR_PRESET_COUNT];
            self.status_line = format!("{} — {}", preset.label, preset.hint);
        }
        if mode == UiMode::Eng {
            let id = jambox_core::ClipperEngineId::from_index(self.eng_engine);
            let meta = jambox_core::clipper_engine_meta(id);
            self.status_line = if meta.ported {
                format!(
                    "{} · Clipper #{} — chip 8-bit / game sounds",
                    meta.name, meta.clipper_index
                )
            } else {
                format!("{} — not ported yet (picker only)", meta.name)
            };
        }
        if mode == UiMode::Space {
            self.status_line =
                "Headphones on - drag the dot round your head; K1-K8 follow the rows".into();
        }
        if mode == UiMode::Ports {
            outbox.midi_ports();
        }
        if mode == UiMode::Songs {
            self.refresh_song_list();
            self.status_line = if self.song_files.is_empty() {
                "no songs in songs/".into()
            } else {
                format!("{} songs", self.song_files.len())
            };
        }
        if mode == UiMode::Library {
            for line in self.library.on_enter() {
                self.push_log(line);
            }
            self.status_line = self.library.status_line.clone();
        }
        if mode == UiMode::Dj {
            self.dj.close_picker();
            self.status_line = "DJ: LOAD a track on each deck".into();
        }
        self.browser_knob.reset();
        self.browser_hold = None;
        if mode == UiMode::Presets {
            let dir = presets::presets_dir_from_env();
            self.preset_occupied = presets::list_occupied(&dir);
        }
    }

    fn refresh_song_list(&mut self) {
        let dir = songs::songs_dir_from_env();
        self.set_song_files(songs::list_songs(&dir));
        if self.song_selected >= self.song_files.len() {
            self.song_selected = self.song_files.len().saturating_sub(1);
        }
    }

    fn set_song_files(&mut self, files: Vec<PathBuf>) {
        self.song_bpms = files.iter().map(|p| songs::load_smf_bpm(p)).collect();
        self.song_files = files;
    }

    fn tracks_nav_history(mode: UiMode) -> bool {
        matches!(
            mode,
            UiMode::Home
                | UiMode::Synth
                | UiMode::Fm
                | UiMode::Br
                | UiMode::Eng
                | UiMode::Space
                | UiMode::Seq
                | UiMode::SeqGrid
                | UiMode::Pads
                | UiMode::Kaoss
                | UiMode::Chords
                | UiMode::Arp
                | UiMode::Songs
                | UiMode::Library
                | UiMode::Dj
                | UiMode::Presets
                | UiMode::Fx
                | UiMode::Effects
                | UiMode::Mix
                | UiMode::Env
                | UiMode::Map
                | UiMode::Ports
                | UiMode::Log
                | UiMode::Wave
                | UiMode::Settings
        )
    }

    fn push_nav_history(&mut self, next: UiMode) {
        if self.nav_back_navigating {
            return;
        }
        let prev = self.mode;
        if prev == next || !Self::tracks_nav_history(prev) {
            return;
        }
        if self.nav_stack.last() == Some(&prev) {
            return;
        }
        self.nav_stack.push(prev);
        if self.nav_stack.len() > 16 {
            self.nav_stack.remove(0);
        }
    }

    pub fn can_nav_back(&self) -> bool {
        self.overlay_nav_target().is_some() || !self.nav_stack.is_empty()
    }

    fn overlay_nav_target(&self) -> Option<&'static str> {
        if self.power_menu_open {
            return Some("power");
        }
        if self.update_panel_open {
            return Some("update");
        }
        if self.midi_panel_open {
            return Some("midi");
        }
        if self.settings_picker.is_some() {
            return Some("settings_picker");
        }
        if self.wifi_kb_open {
            return Some("wifi_kb");
        }
        if self.wifi_panel_open {
            return Some("wifi");
        }
        if self.kaoss_prog_name_open {
            return Some("kaoss_prog_name");
        }
        if self.kaoss_axis_picker_open {
            return Some("kaoss_axis_picker");
        }
        if self.kaoss_prog_editor_open {
            return Some("kaoss_prog_editor");
        }
        if self.kaoss_color_picker_open {
            return Some("kaoss_color");
        }
        if self.kaoss_bpm_numpad {
            return Some("kaoss_bpm_numpad");
        }
        if self.kaoss_bpm_open {
            return Some("kaoss_bpm");
        }
        if self.kaoss_settings_open {
            return Some("kaoss_settings");
        }
        if self.kaoss_picker.is_some() {
            return Some("kaoss_picker");
        }
        if self.synth_pick_a.is_some() {
            return Some("morph");
        }
        if self.synth_vib_open {
            return Some("vib");
        }
        if self.kit_edit_open {
            return Some("kit_edit");
        }
        if self.kit_repeat_open {
            return Some("kit_repeat");
        }
        if self.fx_settings_open {
            return Some("fx_settings");
        }
        if self.effects_edit.is_some() {
            return Some("effects_edit");
        }
        if self.chords_overlay.is_some() {
            return Some("chords");
        }
        if self.map_out_edit.is_some() {
            return Some("map_out");
        }
        if self.song_viz_open {
            return Some("song_viz");
        }
        if self.pad_name_open {
            return Some("pad_name");
        }
        if self.fm_name_open {
            return Some("fm_name");
        }
        if self.fm_patches_open {
            return Some("fm_patches");
        }
        None
    }

    fn leave_kaoss_mode(&mut self, outbox: &mut Outbox) {
        self.reset_kaoss_prog_editor();
        self.kaoss_settings_open = false;
        self.kaoss_color_picker_open = false;
        self.kaoss_bpm_open = false;
        self.kaoss_bpm_numpad = false;
        self.kaoss_bpm_digits.clear();
        self.kaoss_picker = None;
        self.sync_kaoss_prog_favs_layout();
        if self.kaoss_full {
            self.leave_kaoss_full();
        }
        let ids: Vec<i32> = self
            .fingers
            .iter()
            .filter(|f| f.active && f.surface == Surface::Kaoss)
            .map(|f| f.id)
            .collect();
        for id in ids {
            self.finger_up(id, outbox);
        }
        if !self.kaoss_hold && (self.kaoss_gate_on || self.kaoss_touching) {
            self.release_kaoss_gate(outbox);
            self.kaoss_touching = false;
        }
        self.restore_borrowed_vibrato(outbox);
    }

    fn enter_arp_mode(&mut self, outbox: &mut Outbox) {
        self.push_arp_config(outbox);
        self.push_arp_pattern(outbox);
        outbox.emit_mode("arp", self.arp.out.wire());
        self.status_line = if self.arp.latch {
            if self.arp.feed_outside {
                "ARP LATCH · FEED on — outside keys/chords still feed".into()
            } else {
                "ARP LATCH · OVER — leave and strum without rewriting".into()
            }
        } else {
            "ARP · hold the notes, in order. LATCH keeps them when you let go".into()
        };
    }

    fn leave_arp_mode(&mut self, outbox: &mut Outbox) {
        // Latched patterns keep running outside ARP UI; only tear down when
        // latch is off (or an explicit silence/panic/unlatch path runs).
        // Default OVER (feed_outside=false): capture off so Chords/keys play
        // through without reseeding. FEED keeps capture armed outside ARP.
        if self.arp.latch {
            outbox.set_arp(
                true,
                true,
                self.arp.order.wire(),
                self.arp.division.wire(),
                self.arp.octaves,
                self.arp.gate,
                self.arp.feed_outside,
            );
            return;
        }
        self.disable_arp(outbox);
        outbox.all_notes_off();
    }

    /// Disarm the engine arp so later note-ons are not stolen outside ARP UI.
    fn disable_arp(&mut self, outbox: &mut Outbox) {
        outbox.set_arp(
            false,
            self.arp.latch,
            self.arp.order.wire(),
            self.arp.division.wire(),
            self.arp.octaves,
            self.arp.gate,
            false,
        );
    }

    fn push_arp_config(&mut self, outbox: &mut Outbox) {
        // On the ARP page, capture is always armed so you can author/retarget.
        outbox.set_arp(
            true,
            self.arp.latch,
            self.arp.order.wire(),
            self.arp.division.wire(),
            self.arp.octaves,
            self.arp.gate,
            true,
        );
        outbox.emit_mode("arp", self.arp.out.wire());
        self.session_dirty = true;
    }

    /// Mirror a chord the engine just captured onto the step boxes.
    ///
    /// A status poll that still shows the previous pattern is left alone, so a
    /// step tweak or a saved chord is not overwritten before the engine has it.
    pub fn sync_arp_pattern_from_status(&mut self) {
        let len = self.status.arp_len as usize;
        if len == 0 || len > jambox_core::MAX_ARP_STEPS {
            return;
        }
        let incoming = &self.status.arp_steps[..len];
        let same_as_echo = self.arp.echoed
            && self.arp.echoed_len as usize == len
            && self.arp.echoed_steps[..len] == *incoming;
        self.arp.echoed = true;
        self.arp.echoed_len = len as u8;
        self.arp.echoed_steps[..len].copy_from_slice(incoming);
        if !self.status.arp_enabled {
            return;
        }
        if self.arp.len as usize == len && self.arp.steps[..len] == *incoming {
            return;
        }
        if same_as_echo {
            return;
        }
        self.arp.len = len as u8;
        self.arp.steps[..len].copy_from_slice(incoming);
        if self.arp.selected >= len {
            self.arp.selected = len - 1;
        }
        self.mark_dirty();
    }

    fn push_arp_pattern(&mut self, outbox: &mut Outbox) {
        outbox.set_arp_len(self.arp.len);
        for i in 0..self.arp.len {
            outbox.set_arp_step(i, self.arp.steps[i as usize]);
        }
        self.session_dirty = true;
    }

    fn leave_chords_mode(&mut self, outbox: &mut Outbox) {
        self.chords_fingered.clear();
        let ids: Vec<i32> = self
            .fingers
            .iter()
            .filter(|f| {
                f.active
                    && matches!(
                        f.surface,
                        Surface::ChordsButton { .. }
                            | Surface::ChordsPalette { .. }
                            | Surface::ChordsStrum
                    )
            })
            .map(|f| f.id)
            .collect();
        for id in ids {
            self.finger_up(id, outbox);
        }
        // HOLD latches the last block across modes; MOM (and a leftover
        // strum swipe) still silence when leaving the page.
        if !self.chords_hold {
            self.chords_block_off(outbox);
        }
        self.chords_strum_off(outbox);
    }

    fn close_kaoss_settings(&mut self) {
        self.kaoss_settings_open = false;
        self.kaoss_settings_scroll = 0;
        self.scroll_coast = None;
        self.kaoss_color_picker_open = false;
        self.status_line.clear();
    }

    fn open_kaoss_settings(&mut self) {
        if self.kaoss_settings_open {
            return;
        }
        if self.kaoss_full {
            self.leave_kaoss_full();
        }
        self.kaoss_picker = None;
        self.sync_kaoss_prog_favs_layout();
        self.kaoss_color_picker_open = false;
        self.kaoss_bpm_open = false;
        self.kaoss_bpm_numpad = false;
        self.kaoss_bpm_digits.clear();
        self.kaoss_settings_open = true;
        self.kaoss_settings_scroll = 0;
        self.scroll_coast = None;
        self.status_line = "KAOSS settings".into();
        self.mark_dirty();
    }

    /// Activate a KAOSS-settings control after a scroll gesture resolved as a tap.
    fn apply_kaoss_settings_control(&mut self, hit: Hit, outbox: &mut Outbox) {
        match hit {
            Hit::KaossWipeFx => self.wipe_kaoss_fx(outbox),
            Hit::KaossFxDest(index) => {
                self.kaoss_fx_target =
                    session::KaossFxTarget::ALL[index as usize % session::KaossFxTarget::ALL.len()];
                self.status_line = format!("kaoss FX → {}", self.kaoss_fx_target.label());
                self.mark_dirty();
            }
            Hit::KaossShowAll => {
                self.kaoss_show_all = !self.kaoss_show_all;
                self.status_line = if self.kaoss_show_all {
                    "SHOW ALL programs".into()
                } else {
                    "starter programs".into()
                };
                self.mark_dirty();
            }
            Hit::KaossAxes => {
                self.kaoss_show_axis_labels = !self.kaoss_show_axis_labels;
                self.status_line = if self.kaoss_show_axis_labels {
                    "axis labels ON".into()
                } else {
                    "axis labels OFF".into()
                };
                self.mark_dirty();
            }
            Hit::KaossGridLines => {
                self.kaoss_show_grid_lines = !self.kaoss_show_grid_lines;
                self.status_line = if self.kaoss_show_grid_lines {
                    "grid lines ON".into()
                } else {
                    "grid lines OFF".into()
                };
                self.mark_dirty();
            }
            Hit::KaossViz | Hit::KaossVizCells => {
                self.kaoss_viz_style = crate::kaoss_viz::KaossVizStyle::Cells;
                self.status_line = format!(
                    "PAD VIZ: CELLS · {}",
                    crate::kaoss_viz::pad_color_label(self.kaoss_mono_color)
                );
                self.mark_dirty();
            }
            Hit::KaossVizGlow => {
                self.kaoss_viz_style = crate::kaoss_viz::KaossVizStyle::Glow;
                self.status_line = format!(
                    "PAD VIZ: GLOW · {}",
                    crate::kaoss_viz::pad_color_label(self.kaoss_mono_color)
                );
                self.mark_dirty();
            }
            Hit::KaossColor => self.open_kaoss_color_picker(),
            Hit::KaossGridWidthUp => {
                self.kaoss_grid_width = (self.kaoss_grid_width + 1).clamp(1, 6);
                self.status_line = format!("grid {} px", self.kaoss_grid_width);
                self.mark_dirty();
            }
            Hit::KaossGridWidthDown => {
                self.kaoss_grid_width = (self.kaoss_grid_width - 1).clamp(1, 6);
                self.status_line = format!("grid {} px", self.kaoss_grid_width);
                self.mark_dirty();
            }
            Hit::KaossOutPick(index) => {
                self.kaoss_out = OutMode::ALL[index % OutMode::ALL.len()];
                outbox.emit_mode("kaoss", self.kaoss_out.wire());
                self.status_line = self.kaoss_out.label().into();
                self.push_log(format!("kaoss {}", self.kaoss_out.label()));
                self.mark_dirty();
            }
            Hit::KaossChannelPick(ch) => {
                self.kaoss_channel = ch.min(15);
                self.status_line = format!("kaoss CH {}", self.kaoss_channel + 1);
                self.mark_dirty();
            }
            _ => {}
        }
    }

    fn reset_kaoss_prog_editor(&mut self) {
        self.kaoss_prog_editor_open = false;
        self.kaoss_prog_editor_scroll = 0;
        self.kaoss_prog_editor_saved_scroll = 0;
        self.kaoss_prog_editor_edit_index = None;
        self.kaoss_prog_name_open = false;
        self.kaoss_prog_name_buf.clear();
        self.kaoss_axis_picker_open = false;
    }

    /// NEW (`edit = None`) or EDIT (`Some(i)`) — one scrollable page, no overlay.
    fn open_kaoss_prog_editor(&mut self, edit: Option<usize>) {
        if self.kaoss_full {
            self.leave_kaoss_full();
        }
        self.kaoss_picker = None;
        self.sync_kaoss_prog_favs_layout();
        self.kaoss_settings_open = false;
        self.kaoss_color_picker_open = false;
        self.kaoss_bpm_open = false;
        self.kaoss_bpm_numpad = false;
        self.kaoss_bpm_digits.clear();
        self.kaoss_prog_name_open = false;
        self.kaoss_axis_picker_open = false;
        match edit.and_then(|i| self.user_kaoss_programs.get(i).cloned().map(|u| (i, u))) {
            Some((i, user)) => {
                self.kaoss_prog_editor_draft = user;
                self.kaoss_prog_editor_edit_index = Some(i);
            }
            None => {
                let id = kaoss_ui::next_user_program_id(&self.user_kaoss_programs);
                let mut draft = kaoss_ui::UserKaossProgram::default_new(id);
                draft.name = format!("USER {}", self.user_kaoss_programs.len() + 1);
                self.kaoss_prog_editor_draft = draft;
                self.kaoss_prog_editor_edit_index = None;
            }
        }
        self.kaoss_prog_editor_open = true;
        self.kaoss_prog_editor_scroll = 0;
        self.scroll_coast = None;
        self.status_line = if edit.is_some() {
            "edit program".into()
        } else {
            "new program".into()
        };
        self.mark_dirty();
    }

    fn close_kaoss_prog_editor(&mut self) {
        self.reset_kaoss_prog_editor();
        self.scroll_coast = None;
        self.status_line.clear();
        self.mark_dirty();
    }

    fn open_kaoss_axis_picker(&mut self, target: kaoss_ui::KaossAxisPickerTarget) {
        self.kaoss_axis_picker_target = target;
        self.kaoss_axis_picker_open = true;
        self.kaoss_prog_editor_saved_scroll = self.kaoss_prog_editor_scroll;
        self.kaoss_prog_editor_scroll = 0;
        self.scroll_coast = None;
        self.status_line = match target {
            kaoss_ui::KaossAxisPickerTarget::X => "pick X source".into(),
            kaoss_ui::KaossAxisPickerTarget::Y => "pick Y source".into(),
            kaoss_ui::KaossAxisPickerTarget::Slider => "pick slider source".into(),
        };
        self.mark_dirty();
    }

    pub fn kaoss_prog_slider_active(&self) -> bool {
        self.kaoss_punch_link.is_none()
            && self
                .active_user_kaoss()
                .map(|u| u.slider.is_active())
                .unwrap_or(false)
    }

    fn kaoss_user_remap_xy(&self, x: f32, y: f32) -> (f32, f32) {
        if let Some(u) = self.active_user_kaoss() {
            (
                kaoss_ui::map_axis_raw(x, u.x_range_idx),
                kaoss_ui::map_axis_raw(y, u.y_range_idx),
            )
        } else {
            (x, y)
        }
    }

    fn close_kaoss_axis_picker(&mut self) {
        self.kaoss_axis_picker_open = false;
        self.kaoss_prog_editor_scroll = self.kaoss_prog_editor_saved_scroll;
        self.scroll_coast = None;
        self.status_line = "edit program".into();
        self.mark_dirty();
    }

    fn open_kaoss_prog_name(&mut self, target: kaoss_ui::KaossNameTarget) {
        let d = &self.kaoss_prog_editor_draft;
        self.kaoss_prog_name_buf = match target {
            kaoss_ui::KaossNameTarget::Program => d.name.clone(),
            kaoss_ui::KaossNameTarget::XAxis => d.x_axis_name.clone(),
            kaoss_ui::KaossNameTarget::YAxis => d.y_axis_name.clone(),
            kaoss_ui::KaossNameTarget::SliderAxis => d.slider_axis_name.clone(),
        };
        self.kaoss_prog_name_target = target;
        self.kaoss_prog_name_open = true;
        self.status_line = "type a name".into();
        self.mark_dirty();
    }

    /// Close the name keyboard; `commit` writes the buffer into the draft.
    fn close_kaoss_prog_name(&mut self, commit: bool) {
        if commit {
            let raw = self.kaoss_prog_name_buf.clone();
            match self.kaoss_prog_name_target {
                kaoss_ui::KaossNameTarget::Program => {
                    let fallback = self.kaoss_prog_editor_draft.name.clone();
                    self.kaoss_prog_editor_draft.name =
                        kaoss_ui::clean_user_kaoss_name(&raw, &fallback);
                }
                kaoss_ui::KaossNameTarget::XAxis => {
                    self.kaoss_prog_editor_draft.x_axis_name =
                        kaoss_ui::clean_user_kaoss_name(&raw, "");
                }
                kaoss_ui::KaossNameTarget::YAxis => {
                    self.kaoss_prog_editor_draft.y_axis_name =
                        kaoss_ui::clean_user_kaoss_name(&raw, "");
                }
                kaoss_ui::KaossNameTarget::SliderAxis => {
                    self.kaoss_prog_editor_draft.slider_axis_name =
                        kaoss_ui::clean_user_kaoss_name(&raw, "");
                }
            }
        }
        self.kaoss_prog_name_open = false;
        self.kaoss_prog_name_buf.clear();
        self.status_line = "edit program".into();
        self.mark_dirty();
    }

    fn type_kaoss_prog_name(&mut self, index: u8) {
        let label = crate::layout::fm_name_key_label(index as usize);
        match label {
            "DEL" => {
                self.kaoss_prog_name_buf.pop();
            }
            "SP" => {
                if !self.kaoss_prog_name_buf.is_empty()
                    && !self.kaoss_prog_name_buf.ends_with(' ')
                    && self.kaoss_prog_name_buf.len() < kaoss_ui::KAOSS_NAME_MAX
                {
                    self.kaoss_prog_name_buf.push(' ');
                }
            }
            "" => {}
            other => {
                if self.kaoss_prog_name_buf.len() < kaoss_ui::KAOSS_NAME_MAX {
                    self.kaoss_prog_name_buf.push_str(other);
                }
            }
        }
        self.mark_dirty();
    }

    /// Persist the draft (new or edit), make it the active program, close the page.
    fn save_kaoss_prog_draft(&mut self, outbox: &mut Outbox) {
        let draft = self.kaoss_prog_editor_draft.clone();
        let index = match self.kaoss_prog_editor_edit_index {
            Some(i) if i < self.user_kaoss_programs.len() => {
                self.user_kaoss_programs[i] = draft;
                i
            }
            _ => {
                if self.user_kaoss_programs.len() >= kaoss_ui::KAOSS_USER_PROGRAM_MAX {
                    self.status_line = "program list is full".into();
                    self.mark_dirty();
                    return;
                }
                self.user_kaoss_programs.push(draft);
                self.user_kaoss_programs.len() - 1
            }
        };
        let name = self.user_kaoss_programs[index].name.clone();
        self.reset_kaoss_prog_editor();
        self.set_kaoss_active(kaoss_ui::ActiveKaossRef::User(index), outbox);
        self.status_line = format!("saved {name}");
        self.session_dirty = true;
        self.mark_dirty();
    }

    fn delete_kaoss_prog_draft(&mut self, outbox: &mut Outbox) {
        let Some(i) = self.kaoss_prog_editor_edit_index else {
            return;
        };
        if i >= self.user_kaoss_programs.len() {
            return;
        }
        if self.kaoss_user_active == Some(i) {
            self.set_kaoss_active(kaoss_ui::ActiveKaossRef::Builtin(0), outbox);
        } else if let Some(a) = self.kaoss_user_active {
            if a > i {
                self.kaoss_user_active = Some(a - 1);
            }
        }
        let name = self.user_kaoss_programs.remove(i).name;
        let fav_base = KAOSS_PROGRAMS.len() as u16;
        for slot in 0..kaoss_ui::KAOSS_FAV_SLOTS {
            match kaoss_ui::fav_to_active(self.kaoss_prog_favs[slot]) {
                Some(kaoss_ui::ActiveKaossRef::User(ui)) if ui == i => {
                    self.kaoss_prog_favs[slot] = kaoss_ui::KAOSS_FAV_EMPTY;
                }
                Some(kaoss_ui::ActiveKaossRef::User(ui)) if ui > i => {
                    self.kaoss_prog_favs[slot] = fav_base + (ui - 1) as u16;
                }
                _ => {}
            }
        }
        self.reset_kaoss_prog_editor();
        self.status_line = format!("deleted {name}");
        self.session_dirty = true;
        self.mark_dirty();
    }

    /// Tap on the editor page (after the scroll gesture resolved as a tap).
    fn apply_kaoss_prog_editor_tap(&mut self, px: i32, py: i32, outbox: &mut Outbox) {
        use kaoss_ui::{KaossEdRow, KaossNameTarget};
        if self.kaoss_axis_picker_open {
            let Some(i) = self.layout.kaoss_axis_picker_index_at(
                px,
                py,
                self.kaoss_prog_editor_scroll,
            ) else {
                return;
            };
            let src = kaoss_ui::axis_catalog_at(i);
            match self.kaoss_axis_picker_target {
                kaoss_ui::KaossAxisPickerTarget::X => self.kaoss_prog_editor_draft.x = src,
                kaoss_ui::KaossAxisPickerTarget::Y => self.kaoss_prog_editor_draft.y = src,
                kaoss_ui::KaossAxisPickerTarget::Slider => {
                    self.kaoss_prog_editor_draft.slider = src
                }
            }
            self.close_kaoss_axis_picker();
            return;
        }
        let editing = self.kaoss_prog_editor_edit_index.is_some();
        let Some(row) = self.layout.kaoss_prog_editor_control_at(
            px,
            py,
            self.kaoss_prog_editor_scroll,
            editing,
        ) else {
            return;
        };
        match row {
            KaossEdRow::Name => self.open_kaoss_prog_name(KaossNameTarget::Program),
            KaossEdRow::Note => {
                self.kaoss_prog_editor_draft.note = !self.kaoss_prog_editor_draft.note;
                self.mark_dirty();
            }
            KaossEdRow::XSource => {
                if self.kaoss_prog_editor_draft.note {
                    self.status_line = "NOTE programs play pitch on X".into();
                    self.mark_dirty();
                } else {
                    self.open_kaoss_axis_picker(kaoss_ui::KaossAxisPickerTarget::X);
                }
            }
            KaossEdRow::XName => self.open_kaoss_prog_name(KaossNameTarget::XAxis),
            KaossEdRow::XRange => {
                let n = kaoss_ui::axis_range_preset_count() as u8;
                self.kaoss_prog_editor_draft.x_range_idx =
                    (self.kaoss_prog_editor_draft.x_range_idx + 1) % n.max(1);
                self.mark_dirty();
            }
            KaossEdRow::YSource => self.open_kaoss_axis_picker(kaoss_ui::KaossAxisPickerTarget::Y),
            KaossEdRow::YName => self.open_kaoss_prog_name(KaossNameTarget::YAxis),
            KaossEdRow::YRange => {
                let n = kaoss_ui::axis_range_preset_count() as u8;
                self.kaoss_prog_editor_draft.y_range_idx =
                    (self.kaoss_prog_editor_draft.y_range_idx + 1) % n.max(1);
                self.mark_dirty();
            }
            KaossEdRow::SliderSource => {
                self.open_kaoss_axis_picker(kaoss_ui::KaossAxisPickerTarget::Slider);
            }
            KaossEdRow::SliderName => self.open_kaoss_prog_name(KaossNameTarget::SliderAxis),
            KaossEdRow::SliderRange => {
                let n = kaoss_ui::axis_range_preset_count() as u8;
                self.kaoss_prog_editor_draft.slider_range_idx =
                    (self.kaoss_prog_editor_draft.slider_range_idx + 1) % n.max(1);
                self.mark_dirty();
            }
            KaossEdRow::Curated => {
                self.kaoss_prog_editor_draft.curated = !self.kaoss_prog_editor_draft.curated;
                self.mark_dirty();
            }
            KaossEdRow::Save => self.save_kaoss_prog_draft(outbox),
            KaossEdRow::Cancel => self.close_kaoss_prog_editor(),
            KaossEdRow::Delete => self.delete_kaoss_prog_draft(outbox),
        }
    }

    /// Picker row count; PROG includes saved user programs after the builtins.
    pub fn kaoss_picker_count(&self, kind: KaossPicker) -> usize {
        match kind {
            KaossPicker::Program => kaoss_ui::program_count_with_users(
                self.kaoss_show_all,
                self.kaoss_prog_filter,
                &self.user_kaoss_programs,
            ),
            _ => kaoss_ui::picker_count(kind, self.kaoss_show_all, self.kaoss_prog_filter),
        }
    }

    pub fn active_kaoss_ref(&self) -> kaoss_ui::ActiveKaossRef {
        match self.kaoss_user_active {
            Some(i) if i < self.user_kaoss_programs.len() => kaoss_ui::ActiveKaossRef::User(i),
            _ => kaoss_ui::ActiveKaossRef::Builtin(self.kaoss_program % KAOSS_PROGRAMS.len()),
        }
    }

    pub fn active_user_kaoss(&self) -> Option<&kaoss_ui::UserKaossProgram> {
        match self.active_kaoss_ref() {
            kaoss_ui::ActiveKaossRef::User(i) => self.user_kaoss_programs.get(i),
            _ => None,
        }
    }

    /// Engine-facing program for the active builtin or user program.
    pub fn kaoss_prog(&self) -> kaoss_ui::KaossProgram {
        match self.active_user_kaoss() {
            Some(u) => u.as_program(),
            None => kaoss_ui::program(self.kaoss_program),
        }
    }

    pub fn kaoss_prog_label(&self) -> String {
        match self.active_user_kaoss() {
            Some(u) => u.display_label(),
            None => kaoss_ui::program(self.kaoss_program).label.to_string(),
        }
    }

    pub fn kaoss_prog_display_label(&self) -> String {
        match self.active_user_kaoss() {
            Some(u) => u.display_label(),
            None => kaoss_ui::program(self.kaoss_program).display_label(),
        }
    }

    pub fn kaoss_prog_category(&self) -> kaoss_ui::KaossProgramCategory {
        match self.active_user_kaoss() {
            Some(u) => u.category(),
            None => kaoss_ui::program(self.kaoss_program).category(),
        }
    }

    fn open_kaoss_bpm(&mut self) {
        if self.kaoss_full {
            self.leave_kaoss_full();
        }
        self.kaoss_picker = None;
        self.sync_kaoss_prog_favs_layout();
        self.kaoss_settings_open = false;
        self.kaoss_settings_scroll = 0;
        self.kaoss_color_picker_open = false;
        self.kaoss_bpm_open = true;
        self.kaoss_bpm_numpad = false;
        self.kaoss_bpm_digits.clear();
        self.status_line = format!("tempo {:.0}", self.bpm);
        self.mark_dirty();
    }

    fn close_kaoss_bpm(&mut self) {
        self.kaoss_bpm_open = false;
        self.kaoss_bpm_numpad = false;
        self.kaoss_bpm_digits.clear();
        self.status_line.clear();
        self.mark_dirty();
    }

    fn open_kaoss_bpm_numpad(&mut self) {
        self.kaoss_bpm_numpad = true;
        self.kaoss_bpm_digits.clear();
        self.status_line.clear();
        self.mark_dirty();
    }

    fn close_kaoss_bpm_numpad(&mut self) {
        self.kaoss_bpm_numpad = false;
        self.kaoss_bpm_digits.clear();
        self.status_line = format!("tempo {:.0}", self.bpm);
        self.mark_dirty();
    }

    fn open_kaoss_color_picker(&mut self) {
        self.kaoss_bpm_open = false;
        self.kaoss_bpm_numpad = false;
        self.kaoss_bpm_digits.clear();
        self.kaoss_color_picker_open = true;
        self.status_line = "PAD COLOR".into();
        self.mark_dirty();
    }

    fn close_kaoss_color_picker(&mut self) {
        self.kaoss_color_picker_open = false;
        self.status_line = "KAOSS settings".into();
    }

    fn open_settings_picker(&mut self, kind: SettingsPicker) {
        if kind == SettingsPicker::PadsChannel && !self.pads_edit {
            self.status_line = "switch to EDIT first".into();
            self.mark_dirty();
            return;
        }
        self.midi_panel_open = false;
        self.settings_picker = Some(kind);
        self.settings_picker_scroll = 0;
        self.status_line = match kind {
            SettingsPicker::Scale => "pick scale".into(),
            SettingsPicker::KaossYBend => "pick Y bend".into(),
            SettingsPicker::KaossYVel => "pick Y vel".into(),
            SettingsPicker::PunchPrio => "pick buffer prio".into(),
            SettingsPicker::PadsChannel => "pick pad channel".into(),
            SettingsPicker::ArpDivision => "pick ARP division".into(),
            SettingsPicker::ArpGate => "pick ARP gate".into(),
            SettingsPicker::MapIn => "pick MIDI in".into(),
            SettingsPicker::MapOut => "pick MIDI out".into(),
            SettingsPicker::AudioOut => "pick audio out".into(),
            SettingsPicker::AudioIn => "pick audio in".into(),
        };
        self.mark_dirty();
    }

    fn close_settings_picker(&mut self) {
        self.settings_picker = None;
        self.settings_picker_scroll = 0;
        self.status_line.clear();
        self.mark_dirty();
    }

    fn audio_picker_outputs(names: &[String]) -> Vec<&String> {
        let skip = |lower: &str| -> bool {
            lower == "null"
                || lower.starts_with("dmix:")
                || lower.starts_with("dsnoop:")
                || lower.contains("pulse")
                || lower.contains("jack")
                || lower.contains("pipewire")
                || lower.contains("hdmi")
                || lower.contains("monitor")
        };
        let card_token = |lower: &str| -> Option<String> {
            lower.split("card=").nth(1).map(|c| {
                c.split([',', ':'])
                    .next()
                    .unwrap_or(c)
                    .to_string()
            })
        };
        let mut seen_hw_cards: Vec<String> = Vec::new();
        for name in names {
            let lower = name.to_ascii_lowercase();
            if skip(&lower) {
                continue;
            }
            if lower.starts_with("hw:card=") {
                if let Some(card) = card_token(&lower) {
                    seen_hw_cards.push(card);
                }
            }
        }
        let mut out: Vec<&String> = Vec::new();
        for name in names {
            let lower = name.to_ascii_lowercase();
            if skip(&lower) {
                continue;
            }
            // Prefer direct hw: over default/sysdefault/plughw for the same card.
            if lower.starts_with("default")
                || lower.starts_with("sysdefault")
                || lower.starts_with("plughw:")
            {
                if let Some(card) = card_token(&lower) {
                    if seen_hw_cards.iter().any(|c| c == &card) {
                        continue;
                    }
                }
            }
            out.push(name);
        }
        out
    }

    /// Compact label for Settings AUDIO / the picker sheet.
    pub fn short_audio_label(name: &str) -> String {
        let lower = name.to_ascii_lowercase();
        if lower.contains("hifiberry")
            || lower.contains("dacplus")
            || lower.contains("sndrpihifiberry")
        {
            return "HIFIBERRY".into();
        }
        if lower.contains("headphone") || lower.contains("bcm2835") {
            return "HEADPHONE".into();
        }
        if lower == "usb" || lower.contains("usb") || lower.contains("pnp") {
            if let Some(rest) = lower.split("card=").nth(1) {
                let card = rest.split([',', ':']).next().unwrap_or(rest);
                if !card.is_empty() && card != "usb" {
                    return card.to_ascii_uppercase();
                }
            }
            return "USB".into();
        }
        if let Some(rest) = lower.split("card=").nth(1) {
            let card = rest.split([',', ':']).next().unwrap_or(rest);
            if !card.is_empty() {
                return card.to_ascii_uppercase();
            }
        }
        let trimmed = name.trim();
        if trimmed.len() > 18 {
            format!("{}…", &trimmed[..17])
        } else if trimmed.is_empty() {
            "AUTO".into()
        } else {
            trimmed.to_ascii_uppercase()
        }
    }

    pub fn audio_out_button_label(&self) -> String {
        let name = if !self.audio_out_connected.trim().is_empty() {
            Self::short_audio_label(&self.audio_out_connected)
        } else if self.audio_out_filter.trim().is_empty() {
            "AUTO".into()
        } else {
            Self::short_audio_label(&self.audio_out_filter)
        };
        format!("OUT {name}")
    }

    pub fn audio_in_button_label(&self) -> String {
        let name = if !self.audio_in_connected.trim().is_empty() {
            Self::short_audio_label(&self.audio_in_connected)
        } else if self.audio_in_filter.trim().is_empty() {
            "AUTO".into()
        } else {
            Self::short_audio_label(&self.audio_in_filter)
        };
        format!("IN {name}")
    }

    fn map_picker_ports(names: &[String]) -> Vec<&String> {
        let hardware: Vec<&String> = names
            .iter()
            .filter(|n| !midi_core::is_virtual_port_name(n))
            .collect();
        if hardware.is_empty() {
            names.iter().collect()
        } else {
            hardware
        }
    }

    pub fn settings_picker_count(&self, kind: SettingsPicker) -> usize {
        match kind {
            SettingsPicker::Scale => jambox_core::KAOSS_SCALES.len(),
            SettingsPicker::KaossYBend => KAOSS_Y_BEND_STEPS.len(),
            SettingsPicker::KaossYVel => KAOSS_Y_VEL_SPANS.len(),
            SettingsPicker::PunchPrio => jambox_core::PunchBufferPrio::ALL.len(),
            SettingsPicker::PadsChannel => 17, // rec + CH1..CH16
            SettingsPicker::ArpDivision => jambox_core::ArpDivision::ALL.len(),
            SettingsPicker::ArpGate => crate::arp::GATE_PRESETS.len(),
            SettingsPicker::MapIn => 1 + Self::map_picker_ports(&self.midi_inputs).len(),
            SettingsPicker::MapOut => 1 + Self::map_picker_ports(&self.midi_outputs).len(),
            SettingsPicker::AudioOut => 1 + Self::audio_picker_outputs(&self.audio_outputs).len(),
            SettingsPicker::AudioIn => 1 + Self::audio_picker_outputs(&self.audio_inputs).len(),
        }
    }

    pub fn settings_picker_title(kind: SettingsPicker) -> &'static str {
        match kind {
            SettingsPicker::Scale => "SCALE",
            SettingsPicker::KaossYBend => "Y BEND",
            SettingsPicker::KaossYVel => "Y VEL",
            SettingsPicker::PunchPrio => "PRIO",
            SettingsPicker::PadsChannel => "PAD CH",
            SettingsPicker::ArpDivision => "ARP DIV",
            SettingsPicker::ArpGate => "ARP GATE",
            SettingsPicker::MapIn => "MIDI IN",
            SettingsPicker::MapOut => "MIDI OUT",
            SettingsPicker::AudioOut => "AUDIO OUT",
            SettingsPicker::AudioIn => "AUDIO IN",
        }
    }

    pub fn settings_picker_hint(kind: SettingsPicker) -> &'static str {
        match kind {
            SettingsPicker::Scale => "keybed maps each key to the next scale degree",
            SettingsPicker::KaossYBend => "pad Y pitch bend range",
            SettingsPicker::KaossYVel => "pad Y velocity span",
            SettingsPicker::PunchPrio => "who wins when buffer FX overlap",
            SettingsPicker::PadsChannel => "MIDI out channel for this pad",
            SettingsPicker::ArpDivision => "step rate",
            SettingsPicker::ArpGate => "note length as % of the step",
            SettingsPicker::MapIn => "ALL = every hardware USB MIDI in",
            SettingsPicker::MapOut => "AUTO = first non-keybed out",
            SettingsPicker::AudioOut => "AUTO = HiFiBerry / headphone / first card",
            SettingsPicker::AudioIn => "AUTO = USB mic if present, else HiFiBerry line-in",
        }
    }

    pub fn settings_picker_label(&self, kind: SettingsPicker, index: usize) -> String {
        match kind {
            SettingsPicker::Scale => jambox_core::kaoss_scale(index).label.to_string(),
            SettingsPicker::KaossYBend => {
                format!("±{}", KAOSS_Y_BEND_STEPS[index % KAOSS_Y_BEND_STEPS.len()])
            }
            SettingsPicker::KaossYVel => {
                let (lo, hi) = KAOSS_Y_VEL_SPANS[index % KAOSS_Y_VEL_SPANS.len()];
                format!("{lo}-{hi}")
            }
            SettingsPicker::PunchPrio => jambox_core::PunchBufferPrio::ALL
                [index % jambox_core::PunchBufferPrio::ALL.len()]
            .label()
            .to_string(),
            SettingsPicker::PadsChannel => {
                if index == 0 {
                    "REC".into()
                } else {
                    format!("CH{}", (index - 1) % 16 + 1)
                }
            }
            SettingsPicker::ArpDivision => jambox_core::ArpDivision::ALL
                [index % jambox_core::ArpDivision::ALL.len()]
            .label()
            .to_string(),
            SettingsPicker::ArpGate => {
                let g = crate::arp::GATE_PRESETS[index % crate::arp::GATE_PRESETS.len()];
                format!("{}%", (u16::from(g) * 100 / 127).max(1))
            }
            SettingsPicker::MapIn => {
                if index == 0 {
                    "ALL".into()
                } else {
                    let ports = Self::map_picker_ports(&self.midi_inputs);
                    ports
                        .get(index - 1)
                        .map(|n| midi_core::short_port_label(n).to_string())
                        .unwrap_or_else(|| "—".into())
                }
            }
            SettingsPicker::MapOut => {
                if index == 0 {
                    "AUTO".into()
                } else {
                    let ports = Self::map_picker_ports(&self.midi_outputs);
                    ports
                        .get(index - 1)
                        .map(|n| midi_core::short_port_label(n).to_string())
                        .unwrap_or_else(|| "—".into())
                }
            }
            SettingsPicker::AudioOut => {
                if index == 0 {
                    "AUTO".into()
                } else {
                    let ports = Self::audio_picker_outputs(&self.audio_outputs);
                    ports
                        .get(index - 1)
                        .map(|n| Self::short_audio_label(n))
                        .unwrap_or_else(|| "—".into())
                }
            }
            SettingsPicker::AudioIn => {
                if index == 0 {
                    "AUTO".into()
                } else {
                    let ports = Self::audio_picker_outputs(&self.audio_inputs);
                    ports
                        .get(index - 1)
                        .map(|n| Self::short_audio_label(n))
                        .unwrap_or_else(|| "—".into())
                }
            }
        }
    }

    pub fn settings_picker_selected(&self, kind: SettingsPicker) -> usize {
        match kind {
            SettingsPicker::Scale => {
                (self.scale_lock as usize) % jambox_core::KAOSS_SCALES.len()
            }
            SettingsPicker::KaossYBend => KAOSS_Y_BEND_STEPS
                .iter()
                .position(|&s| s == self.kaoss_y_bend)
                .unwrap_or(0),
            SettingsPicker::KaossYVel => KAOSS_Y_VEL_SPANS
                .iter()
                .position(|&s| s == self.kaoss_y_vel)
                .unwrap_or(0),
            SettingsPicker::PunchPrio => jambox_core::PunchBufferPrio::ALL
                .iter()
                .position(|&p| p == self.punch_buffer_prio)
                .unwrap_or(0),
            SettingsPicker::PadsChannel => {
                let ch = self.phrases[self.pads_selected.min(15)].out_channel;
                if ch < 0 {
                    0
                } else {
                    (ch as usize).min(15) + 1
                }
            }
            SettingsPicker::ArpDivision => jambox_core::ArpDivision::ALL
                .iter()
                .position(|&d| d == self.arp.division)
                .unwrap_or(0),
            SettingsPicker::ArpGate => crate::arp::GATE_PRESETS
                .iter()
                .position(|&g| g == self.arp.gate)
                .unwrap_or(0),
            SettingsPicker::MapIn => {
                if self.midi_in_filter.trim().is_empty() {
                    0
                } else {
                    let ports = Self::map_picker_ports(&self.midi_inputs);
                    let cur = self.midi_in_filter.trim().to_ascii_lowercase();
                    ports
                        .iter()
                        .position(|n| n.to_ascii_lowercase().contains(&cur))
                        .map(|i| i + 1)
                        .unwrap_or(0)
                }
            }
            SettingsPicker::MapOut => {
                if self.midi_out_filter.trim().is_empty() {
                    0
                } else {
                    let ports = Self::map_picker_ports(&self.midi_outputs);
                    let cur = self.midi_out_filter.trim().to_ascii_lowercase();
                    ports
                        .iter()
                        .position(|n| n.to_ascii_lowercase().contains(&cur))
                        .map(|i| i + 1)
                        .unwrap_or(0)
                }
            }
            SettingsPicker::AudioOut => {
                if self.audio_out_filter.trim().is_empty() {
                    0
                } else {
                    let ports = Self::audio_picker_outputs(&self.audio_outputs);
                    let cur = self.audio_out_filter.trim().to_ascii_lowercase();
                    ports
                        .iter()
                        .position(|n| {
                            let n = n.to_ascii_lowercase();
                            n.contains(&cur) || cur.contains(&n)
                        })
                        .map(|i| i + 1)
                        .unwrap_or(0)
                }
            }
            SettingsPicker::AudioIn => {
                if self.audio_in_filter.trim().is_empty() {
                    0
                } else {
                    let ports = Self::audio_picker_outputs(&self.audio_inputs);
                    let cur = self.audio_in_filter.trim().to_ascii_lowercase();
                    ports
                        .iter()
                        .position(|n| {
                            let n = n.to_ascii_lowercase();
                            n.contains(&cur) || cur.contains(&n)
                        })
                        .map(|i| i + 1)
                        .unwrap_or(0)
                }
            }
        }
    }

    fn apply_settings_picker(&mut self, index: usize, outbox: &mut Outbox) {
        let Some(kind) = self.settings_picker else {
            return;
        };
        match kind {
            SettingsPicker::Scale => {
                self.scale_lock = (index % jambox_core::KAOSS_SCALES.len()) as u8;
                self.push_scale_lock(outbox);
                self.status_line = self.scale_lock_label();
            }
            SettingsPicker::KaossYBend => {
                self.kaoss_y_bend = KAOSS_Y_BEND_STEPS[index % KAOSS_Y_BEND_STEPS.len()];
                self.push_kaoss_y_range(outbox);
                self.status_line = self.kaoss_y_bend_label();
            }
            SettingsPicker::KaossYVel => {
                self.kaoss_y_vel = KAOSS_Y_VEL_SPANS[index % KAOSS_Y_VEL_SPANS.len()];
                self.push_kaoss_y_range(outbox);
                self.status_line = self.kaoss_y_vel_label();
            }
            SettingsPicker::PunchPrio => {
                self.punch_buffer_prio =
                    jambox_core::PunchBufferPrio::ALL[index % jambox_core::PunchBufferPrio::ALL.len()];
                outbox.punch_buffer_prio(self.punch_buffer_prio.as_u8());
                self.status_line = format!(
                    "buffer prio {} — {}",
                    self.punch_buffer_prio.label(),
                    match self.punch_buffer_prio {
                        jambox_core::PunchBufferPrio::TapeRptDrop => "TAPE wins (bounce)",
                        jambox_core::PunchBufferPrio::RptTapeDrop => "RPT wins, keeps the drop pitch",
                        jambox_core::PunchBufferPrio::DropTapeRpt => "DROP wins",
                        jambox_core::PunchBufferPrio::RptOnTape => "repeat on tape",
                        jambox_core::PunchBufferPrio::Engage => "first effect keeps its pitch",
                    }
                );
            }
            SettingsPicker::PadsChannel => {
                if !self.pads_edit {
                    self.status_line = "switch to EDIT first".into();
                    return;
                }
                let pad = self.pads_selected.min(15);
                let next = if index == 0 {
                    -1
                } else {
                    ((index - 1) % 16) as i8
                };
                self.phrases[pad].out_channel = next;
                let dir = phrases::phrases_dir_from_env();
                let _ = phrases::save_pad(&dir, pad, &self.phrases[pad], self.bpm);
                self.status_line = if next < 0 {
                    format!("{} OUT:rec", phrases::pad_label(pad))
                } else {
                    format!("{} OUT:CH{}", phrases::pad_label(pad), next + 1)
                };
            }
            SettingsPicker::ArpDivision => {
                self.arp.division =
                    jambox_core::ArpDivision::ALL[index % jambox_core::ArpDivision::ALL.len()];
                self.push_arp_config(outbox);
                self.status_line = format!("ARP {}", self.arp.division.label());
            }
            SettingsPicker::ArpGate => {
                self.arp.gate = crate::arp::GATE_PRESETS[index % crate::arp::GATE_PRESETS.len()];
                self.push_arp_config(outbox);
                self.status_line = format!("ARP gate {}", self.arp.gate_label());
            }
            SettingsPicker::MapIn => {
                if index == 0 {
                    self.midi_in_filter.clear();
                } else {
                    let ports = Self::map_picker_ports(&self.midi_inputs);
                    if let Some(name) = ports.get(index - 1) {
                        self.midi_in_filter = (*name).clone();
                    }
                }
                self.apply_midi_select(outbox);
            }
            SettingsPicker::MapOut => {
                if index == 0 {
                    self.midi_out_filter.clear();
                } else {
                    let ports = Self::map_picker_ports(&self.midi_outputs);
                    if let Some(name) = ports.get(index - 1) {
                        self.midi_out_filter = (*name).clone();
                    }
                }
                self.apply_midi_select(outbox);
            }
            SettingsPicker::AudioOut => {
                if index == 0 {
                    self.audio_out_filter.clear();
                } else {
                    let ports = Self::audio_picker_outputs(&self.audio_outputs);
                    if let Some(name) = ports.get(index - 1) {
                        self.audio_out_filter = Self::audio_filter_for_device(name);
                    }
                }
                self.apply_audio_out_select(outbox);
            }
            SettingsPicker::AudioIn => {
                if index == 0 {
                    self.audio_in_filter.clear();
                } else {
                    let ports = Self::audio_picker_outputs(&self.audio_inputs);
                    if let Some(name) = ports.get(index - 1) {
                        self.audio_in_filter = Self::audio_filter_for_device(name);
                    }
                }
                self.apply_audio_in_select(outbox);
            }
        }
        self.mark_dirty();
    }

    fn audio_filter_for_device(name: &str) -> String {
        let lower = name.to_ascii_lowercase();
        if lower.contains("hifiberry")
            || lower.contains("sndrpihifiberry")
            || lower.contains("dacplus")
        {
            return "hifiberry".into();
        }
        if lower.contains("headphone") || lower.contains("bcm2835") {
            return "headphone".into();
        }
        if lower.contains("usb") || lower.contains("pnp") {
            if let Some(rest) = name
                .split("CARD=")
                .nth(1)
                .or_else(|| name.split("card=").nth(1))
            {
                let card = rest.split([',', ':']).next().unwrap_or(rest).trim();
                if !card.is_empty() {
                    return card.to_string();
                }
            }
            return "usb".into();
        }
        if let Some(rest) = name
            .split("CARD=")
            .nth(1)
            .or_else(|| name.split("card=").nth(1))
        {
            let card = rest.split([',', ':']).next().unwrap_or(rest).trim();
            if !card.is_empty() {
                return card.to_string();
            }
        }
        name.to_string()
    }

    /// Leave SeqGrid when the backbone is no longer editable (REC / clear / etc.).
    fn leave_seq_grid_if_disallowed(&mut self, outbox: &mut Outbox) {
        if self.mode != UiMode::SeqGrid || self.seq.backbone_grid_allowed() {
            return;
        }
        if self.nav_stack.last() == Some(&UiMode::Seq) {
            self.nav_back(outbox);
        } else {
            self.switch_mode(UiMode::Seq, outbox);
        }
        self.status_line = self.seq.status.clone();
        self.mark_dirty();
    }

    fn nav_back(&mut self, outbox: &mut Outbox) {
        if !self.can_nav_back() {
            return;
        }
        match self.overlay_nav_target() {
            Some("power") => self.close_power_menu(true),
            Some("update") => self.close_update_panel(),
            Some("midi") => self.close_midi_panel(),
            Some("settings_picker") => self.close_settings_picker(),
            Some("wifi_kb") => self.close_wifi_keyboard(),
            Some("wifi") => self.close_wifi_panel(),
            Some("kaoss_prog_name") => self.close_kaoss_prog_name(false),
            Some("kaoss_axis_picker") => self.close_kaoss_axis_picker(),
            Some("kaoss_prog_editor") => self.close_kaoss_prog_editor(),
            Some("kaoss_color") => self.close_kaoss_color_picker(),
            Some("kaoss_bpm_numpad") => self.close_kaoss_bpm_numpad(),
            Some("kaoss_bpm") => self.close_kaoss_bpm(),
            Some("kaoss_settings") => self.close_kaoss_settings(),
            Some("kaoss_picker") => {
                self.kaoss_picker = None;
                self.sync_kaoss_prog_favs_layout();
            }
            Some("morph") => {
                self.synth_pick_a = None;
                self.synth_pick_scroll = 0;
                self.status_line.clear();
            }
            Some("vib") => {
                self.synth_vib_open = false;
                self.status_line.clear();
            }
            Some("kit_edit") => {
                self.kit_edit_open = false;
                self.status_line.clear();
            }
            Some("kit_repeat") => {
                self.kit_repeat_open = false;
                self.status_line.clear();
            }
            Some("fx_settings") => {
                self.fx_settings_open = false;
                self.status_line.clear();
            }
            Some("effects_edit") => {
                self.effects_edit = None;
                self.status_line.clear();
            }
            Some("chords") => {
                self.chords_overlay = None;
                self.status_line.clear();
            }
            Some("map_out") => {
                self.map_out_edit = None;
                self.status_line = "MAP".into();
            }
            Some("song_viz") => self.close_song_viz(),
            Some("pad_name") => {
                self.pad_name_open = false;
                self.status_line = phrases::pad_title(self.pads_selected.min(15), &self.phrases[self.pads_selected.min(15)]);
            }
            Some("fm_name") => {
                self.fm_name_open = false;
                self.status_line = self.fm_patch_name.clone();
            }
            Some("fm_patches") => {
                self.fm_patches_open = false;
                self.status_line = self.fm_patch_name.clone();
            }
            _ => {
                if let Some(prev) = self.nav_stack.pop() {
                    self.nav_back_navigating = true;
                    self.switch_mode(prev, outbox);
                    self.nav_back_navigating = false;
                }
            }
        }
        self.mark_dirty();
    }

    #[allow(dead_code)] // kept for session JSON labels; boot no longer restores last mode
    fn mode_from_session(raw: &str) -> UiMode {
        match raw.to_ascii_lowercase().as_str() {
            "home" => UiMode::Home,
            "syn" | "synth" => UiMode::Synth,
            "fm" => UiMode::Fm,
            "br" => UiMode::Br,
            "eng" | "engines" => UiMode::Eng,
            "3d" | "space" | "3d space" => UiMode::Space,
            "kit" | "drums" => UiMode::Drums,
            "seq" => UiMode::Seq,
            "grd" | "seqgrid" | "seq_grid" | "backbone_grid" => UiMode::SeqGrid,
            "pad" | "pads" => UiMode::Pads,
            "kao" | "kaoss" => UiMode::Kaoss,
            "chd" | "chords" => UiMode::Chords,
            "arp" => UiMode::Arp,
            "sng" | "songs" => UiMode::Songs,
            "lib" | "library" => UiMode::Library,
            "dj" => UiMode::Dj,
            "pre" | "presets" => UiMode::Presets,
            "fx" => UiMode::Fx,
            "efx" | "effects" => UiMode::Effects,
            "mix" => UiMode::Mix,
            "env" | "envelope" | "adsr" => UiMode::Env,
            "map" => UiMode::Map,
            "port" | "ports" => UiMode::Ports,
            "log" => UiMode::Log,
            "wav" | "wave" | "viz" => UiMode::Wave,
            "set" | "settings" => UiMode::Settings,
            _ => UiMode::Kaoss,
        }
    }

    pub fn push_log(&mut self, line: impl Into<String>) {
        self.log_lines.push(line.into());
        if self.log_lines.len() > 14 {
            let drop = self.log_lines.len() - 14;
            self.log_lines.drain(0..drop);
        }
    }

    pub fn active_fingers(&self) -> usize {
        self.fingers.iter().filter(|f| f.active).count()
    }

    pub fn kaoss_finger(&self) -> Option<(f32, f32)> {
        self.fingers
            .iter()
            .find(|f| f.active && f.surface == Surface::Kaoss)
            .map(|f| (f.x, f.y))
    }

    /// Fill `out` with live Kaoss pad contacts (pad-normalized XY). Returns count.
    pub fn copy_kaoss_fingers(&self, out: &mut [(f32, f32)]) -> usize {
        let mut n = 0;
        for f in &self.fingers {
            if n >= out.len() {
                break;
            }
            if f.active && f.surface == Surface::Kaoss {
                out[n] = (f.x, f.y);
                n += 1;
            }
        }
        n
    }

    /// Peak GLOW envelope across all finger blooms (wash / tests).
    pub fn kaoss_glow_amp(&self) -> f32 {
        self.kaoss_glow
            .iter()
            .map(|g| g.amp)
            .fold(0.0_f32, f32::max)
    }

    /// Pad X for the note currently sounding (live finger or HOLD latch).
    pub fn kaoss_sounding_x(&self) -> Option<f32> {
        if !self.kaoss_prog().note {
            return None;
        }
        if let Some((x, _)) = self.kaoss_finger() {
            return Some(x);
        }
        if self.kaoss_hold_gesture.is_some() || (self.kaoss_hold && self.kaoss_gate_on) {
            return Some(self.kaoss_latched_xy.0);
        }
        None
    }

    pub fn kaoss_viz_time(&self) -> f32 {
        self.kaoss_viz_time
    }

    pub fn kaoss_trail_points(&self) -> &[(f32, f32, f32)] {
        &self.kaoss_trail
    }

    pub fn kaoss_ripple_points(&self) -> &[(f32, f32, f32)] {
        &self.kaoss_ripples
    }

    /// Drop edit-only pad hits while PLAY view is active (rects stay laid out).
    fn filter_hit(&self, hit: Hit) -> Hit {
        if self.mode == UiMode::Pads && !self.pads_edit {
            match hit {
                Hit::PadsClearArm
                | Hit::PadsTrig
                | Hit::PadsModeArm
                | Hit::PadsRec
                | Hit::PadsVolUp
                | Hit::PadsVolDown
                | Hit::PadsVoice
                | Hit::PadsChannel
                | Hit::PadsSynth
                | Hit::PadsName => Hit::None,
                other => other,
            }
        } else {
            hit
        }
    }

    /// 1 while GATE ARP is in the on phase — drives the LED field pulse.
    pub fn kaoss_gate_flash(&self) -> f32 {
        let prog = self.kaoss_prog();
        if !prog.note {
            return 0.0;
        }
        let gate = kaoss_ui::gate(self.kaoss_gate);
        if gate.beats <= 0.0 || !self.kaoss_touching {
            return 0.0;
        }
        if self.kaoss_gate_on {
            1.0
        } else {
            0.0
        }
    }

    pub fn cell(&self, col: usize, row: usize) -> u32 {
        self.cells[row][col]
    }

    pub fn tick(&mut self, dt: f32, outbox: &mut Outbox) {
        self.frame = self.frame.wrapping_add(1);
        if dt > 0.0001 {
            let inst = 1.0 / dt;
            self.fps = if self.fps <= 0.1 {
                inst
            } else {
                self.fps * 0.9 + inst * 0.1
            };
        }
        if self.mode == UiMode::Kaoss {
            self.age_kaoss_viz(dt);
            if self.kaoss_viz_style.is_cells() {
                self.paint_cells();
            }
            self.tick_kaoss_full_exit();
        }
        self.tick_song_playhead(dt);
        if self.mode == UiMode::Dj {
            self.dj.tick(&self.status.dj, outbox);
            self.poll_dj_load(Instant::now());
        } else {
            self.dj.cancel_load_tap();
            self.dj.close_picker();
        }
        if self.knob_map_name() != self.knob_map_sent {
            self.send_knob_map(outbox);
        }
        self.tick_browser_hold(outbox);
        self.library.set_engine_previewing(self.status.preview_playing);
        let library_changed = self.library.poll_copy();
        if self.mode == UiMode::Library {
            if library_changed {
                self.status_line = self.library.status_line.clone();
            }
            for line in self.library.tick_usb() {
                self.push_log(line);
            }
            for flash in &mut self.library_btn_flash {
                if *flash > 0 {
                    *flash -= 1;
                }
            }
        }
        self.tick_kaoss_gate(outbox);
        // Finger-down/move is not enough: the engine snaps bend home on a
        // near-zero target, and nothing else refreshes it while the contact
        // is still. Re-send the held Y every frame.
        self.tick_kaoss_held_bend(outbox);
        self.tick_kaoss_midi_expression(dt, outbox);
        // SPIKE 1 — ease wet mixes toward the pre-touch spring after lift.
        self.tick_kaoss_fx_release(dt, outbox);
        self.tick_chords_combo_grace(dt, outbox);
        self.capture_held_repeats_at(Instant::now());
        self.tick_screensaver(dt);
        self.poll_host_job();
        self.poll_update_job();
        self.poll_wifi_job();
        self.poll_wifi_usb();
        self.sync_wifi_usb();
        self.poll_throttle();
        self.tick_probe();
        self.tick_ota_reload(dt);
        self.tick_scroll_coast(dt);
        if self.mode == UiMode::Drums && self.kit_edit_open && self.kit_wave_dirty {
            self.rebuild_kit_wave();
        }
    }

    fn tick_scroll_coast(&mut self, dt: f32) {
        let Some(mut coast) = self.scroll_coast else {
            return;
        };
        match coast.tick(dt) {
            Some(delta) if delta != 0 => {
                // List scrolls are row indices; fling velocity is pixels/sec.
                let next = match coast.kind {
                    ScrollKind::Log => {
                        let row_h = self.layout.log_list_scroll(1).row_h.max(1);
                        self.scroll_offset(coast.kind) + delta / row_h
                    }
                    _ => self.scroll_offset(coast.kind) + delta,
                };
                self.set_scroll_offset(coast.kind, next);
                self.scroll_coast = Some(coast);
            }
            Some(_) => {
                self.scroll_coast = Some(coast);
            }
            None => {
                self.scroll_coast = None;
            }
        }
    }

    pub fn host_busy(&self) -> Option<HostTask> {
        self.host_busy
    }

    fn start_host_job(&mut self, task: HostTask) {
        if self.host_busy.is_some() {
            self.status_line = "busy — wait".into();
            self.push_log("host job already running");
            self.mark_dirty();
            return;
        }
        self.status_line = task.busy_status().into();
        self.push_log(task.busy_status());
        self.host_rx = Some(task.spawn());
        self.host_busy = Some(task);
        self.mark_dirty();
    }

    fn poll_throttle(&mut self) {
        if self.frame > 1 && self.last_throttle_poll.elapsed() < Duration::from_secs(2) {
            return;
        }
        self.last_throttle_poll = Instant::now();
        let mut next = crate::throttle::read_throttle();
        if self.throttle.power_fault() {
            next.flags |= crate::throttle::UV_OCCURRED;
        }
        let became_fault = next.power_fault() && !self.throttle.power_fault();
        let became_now = next.power_fault_now() && !self.throttle.power_fault_now();
        if next != self.throttle {
            self.throttle = next;
            self.mark_dirty();
        }
        if (became_fault || became_now) && !self.logged_undervolt {
            self.logged_undervolt = true;
            self.push_log(next.log_line());
            self.mark_dirty();
        }
    }

    /// Track engine socket drops so probe.log can attribute reconnect storms.
    /// On a reconnect edge, re-push live map flags the new engine process lost.
    pub fn note_engine_link(&mut self, connected: bool, outbox: &mut Outbox) {
        if self.connected && !connected {
            self.probe_reconnects = self.probe_reconnects.saturating_add(1);
            if self.probe {
                self.push_log(format!(
                    "probe engine link down ({})",
                    self.probe_reconnects
                ));
            }
        } else if !self.connected && connected {
            outbox.full_vel(self.full_vel);
            self.push_scale_lock(outbox);
            self.push_kaoss_y_range(outbox);
            self.send_midi_assign(outbox);
            outbox.channel_map(self.channel_map_bits);
            self.sync_drum_repeat_map(outbox);
            // Engine process defaults to MODE_KEYS / pads_to_fx=true. Restore the
            // live page map so FX stays in MODE_PUNCH and PAD FX keeps its flag
            // after a deploy/restart without leaving the screen.
            outbox.punch_pads(self.punch_pads_fx);
            outbox.punch_rpt_mode(self.punch_rpt_mode.as_u8());
            outbox.punch_grid(self.punch_grid_mode.as_u8());
            outbox.punch_buffer_prio(self.punch_buffer_prio.as_u8());
            outbox.punch_dry(self.punch_dry);
            outbox.punch_history(self.punch_history);
            self.sync_melody_engine(outbox);
        }
        self.connected = connected;
    }

    fn tick_probe(&mut self) {
        if !self.probe {
            return;
        }
        if self.frame > 1
            && self.last_probe_write.elapsed().as_secs_f32() < crate::probe::INTERVAL_SEC
        {
            return;
        }
        self.write_probe_sample();
    }

    fn write_probe_sample(&mut self) {
        let thr = format!("thr={:#x}", self.throttle.flags);
        let line = crate::probe::format_line(
            self.connected,
            self.probe_reconnects,
            self.status.callback_frames,
            self.status.callback_micros,
            self.status.callback_peak_micros,
            self.status.xruns,
            self.status.command_drops,
            self.status.emergency_releases,
            self.status.active_voices,
            self.status.active_drums,
            self.status.playing_clips,
            self.status.peak,
            &thr,
        );
        let wrote = crate::probe::append(&line);
        let xrun_jump = self.status.xruns > self.last_logged_xruns;
        let drop_jump = self.status.command_drops > self.last_logged_drops;
        self.last_logged_xruns = self.status.xruns;
        self.last_logged_drops = self.status.command_drops;
        self.last_probe_write = Instant::now();
        if wrote && (xrun_jump || drop_jump) {
            self.push_log(format!(
                "probe xrun={} drop={}",
                self.status.xruns, self.status.command_drops
            ));
        }
    }

    fn poll_host_job(&mut self) {
        let Some(rx) = self.host_rx.as_ref() else {
            return;
        };
        match rx.try_recv() {
            Ok((status, lines)) => {
                self.host_rx = None;
                self.host_busy = None;
                self.status_line = status;
                for line in lines {
                    self.push_log(line);
                }
                self.mark_dirty();
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.host_rx = None;
                self.host_busy = None;
                self.status_line = "host job failed".into();
                self.push_log("host worker exited without a result");
                self.mark_dirty();
            }
        }
    }

    pub fn screensaver_active(&self) -> bool {
        self.screensaver.active
    }

    pub fn screensaver_orbit(&self) -> f32 {
        self.screensaver_orbit
    }

    fn tick_screensaver(&mut self, dt: f32) {
        self.screensaver_elapsed += dt;
        if self.screensaver.active {
            self.screensaver_orbit += dt;
            self.ui_shift = (0, 0);
            return;
        }
        self.ui_shift = screensaver::pixel_shift_xy(self.screensaver_elapsed);
        if self.screensaver.due() {
            self.show_screensaver();
        }
    }

    fn open_power_menu(&mut self) {
        if self.power_menu_open {
            return;
        }
        self.mode_before_power = self.mode;
        self.kaoss_picker = None;
        self.sync_kaoss_prog_favs_layout();
        self.reset_kaoss_prog_editor();
        self.kaoss_settings_open = false;
        self.kaoss_color_picker_open = false;
        self.kaoss_bpm_open = false;
        self.kaoss_bpm_numpad = false;
        self.kaoss_bpm_digits.clear();
        self.synth_vib_open = false;
        self.synth_pick_a = None;
        self.update_panel_open = false;
        self.update_job = None;
        self.midi_panel_open = false;
        self.settings_picker = None;
        self.settings_picker_scroll = 0;
        self.wifi_panel_open = false;
        self.wifi_kb_open = false;
        self.wifi_job = None;
        self.power_menu_open = true;
        self.status_line = "power menu".into();
        self.mark_dirty();
    }

    fn close_power_menu(&mut self, restore_mode: bool) {
        if !self.power_menu_open {
            return;
        }
        self.power_menu_open = false;
        if restore_mode {
            self.mode = self.mode_before_power;
        }
        self.mark_dirty();
    }

    fn open_update_panel(&mut self) {
        self.power_menu_open = false;
        self.midi_panel_open = false;
        self.wifi_panel_open = false;
        self.wifi_kb_open = false;
        self.wifi_job = None;
        self.update_panel_open = true;
        self.update_busy = false;
        self.update_available = false;
        self.update_confirming = false;
        self.update_job = None;
        self.update_job_kind = None;
        // Local stamp only — never blocks on network.
        self.update_status = format!(
            "{}\n\nRemote: —\nTap CHECK to look at GitHub master.",
            host::update_local_status()
        );
        if !self.wifi_usb_on {
            self.update_status.push_str("\nPowering Wi-Fi…");
        }
        self.status_line = "Update".into();
        self.mark_dirty();
    }

    fn open_midi_panel(&mut self) {
        self.power_menu_open = false;
        self.update_panel_open = false;
        self.wifi_panel_open = false;
        self.wifi_kb_open = false;
        self.settings_picker = None;
        self.settings_picker_scroll = 0;
        self.midi_panel_open = true;
        self.status_line = format!(
            "{} → {}",
            midi_core::MidiSource::from_index(self.midi_assign_pick).title(),
            self.midi_dest_for(self.midi_assign_pick).title()
        );
        self.mark_dirty();
    }

    fn close_midi_panel(&mut self) {
        if !self.midi_panel_open {
            return;
        }
        self.midi_panel_open = false;
        self.status_line.clear();
        self.mark_dirty();
    }

    fn send_midi_assign(&self, outbox: &mut Outbox) {
        outbox.midi_assign(
            self.midi_stick_x,
            self.midi_stick_y,
            self.midi_aftertouch,
            self.midi_stick_x_range,
            self.midi_stick_y_range,
        );
    }

    /// Travel mapping for a source row. Aftertouch has no stick travel, so it
    /// always reads as distance.
    pub fn midi_range_for(&self, source: usize) -> midi_core::StickRange {
        match source % midi_core::MidiSource::ALL.len() {
            0 => self.midi_stick_x_range,
            1 => self.midi_stick_y_range,
            _ => midi_core::StickRange::Distance,
        }
    }

    fn toggle_midi_range(&mut self, source: usize, outbox: &mut Outbox) {
        let source = source % midi_core::MidiSource::ALL.len();
        match source {
            0 => self.midi_stick_x_range = self.midi_stick_x_range.toggled(),
            1 => self.midi_stick_y_range = self.midi_stick_y_range.toggled(),
            _ => return,
        }
        self.midi_assign_pick = source;
        self.send_midi_assign(outbox);
        self.status_line = format!(
            "{} range: {}",
            midi_core::MidiSource::from_index(source).title(),
            self.midi_range_for(source).title()
        );
        self.session_dirty = true;
        self.mark_dirty();
    }

    pub fn midi_dest_for(&self, source: usize) -> midi_core::MidiDest {
        match source % midi_core::MidiSource::ALL.len() {
            0 => self.midi_stick_x,
            1 => self.midi_stick_y,
            _ => self.midi_aftertouch,
        }
    }

    fn set_midi_dest(&mut self, source: usize, dest: midi_core::MidiDest, outbox: &mut Outbox) {
        match source % midi_core::MidiSource::ALL.len() {
            0 => self.midi_stick_x = dest,
            1 => self.midi_stick_y = dest,
            _ => self.midi_aftertouch = dest,
        }
        self.midi_assign_pick = source % midi_core::MidiSource::ALL.len();
        self.send_midi_assign(outbox);
        self.status_line = format!(
            "{} → {}",
            midi_core::MidiSource::from_index(self.midi_assign_pick).title(),
            dest.title()
        );
        self.session_dirty = true;
        self.mark_dirty();
    }

    fn close_update_panel(&mut self) {
        if !self.update_panel_open {
            return;
        }
        self.update_panel_open = false;
        self.update_busy = false;
        self.update_confirming = false;
        self.update_job = None;
        self.update_job_kind = None;
        self.status_line.clear();
        self.mark_dirty();
    }

    fn open_wifi_panel(&mut self) {
        self.power_menu_open = false;
        self.update_panel_open = false;
        self.midi_panel_open = false;
        self.wifi_kb_open = false;
        self.wifi_panel_open = true;
        self.wifi_busy = false;
        self.wifi_job = None;
        self.wifi_scroll = 0;
        self.status_line = "Wi-Fi".into();
        self.mark_dirty();
        if self.wifi_usb_on {
            self.wifi_status = "Tap SCAN to list networks, or REJOIN saved credentials.".into();
            if self.wifi_networks.is_empty() {
                self.start_wifi_scan();
            }
        } else {
            self.pending_scan_after_power = self.wifi_networks.is_empty();
            self.wifi_status = "Powering Wi-Fi…".into();
        }
    }

    fn close_wifi_panel(&mut self) {
        self.close_wifi_keyboard();
        if !self.wifi_panel_open {
            return;
        }
        self.wifi_panel_open = false;
        self.wifi_busy = false;
        self.wifi_job = None;
        self.status_line.clear();
        self.mark_dirty();
    }

    fn start_wifi_scan(&mut self) {
        if self.wifi_busy {
            return;
        }
        self.wifi_busy = true;
        self.wifi_status = "Scanning…".into();
        self.wifi_job = Some(host::spawn_wifi_job(host::WifiJobKind::Scan));
        self.status_line = "SCAN…".into();
        self.mark_dirty();
    }

    fn start_wifi_rejoin(&mut self) {
        if self.wifi_busy {
            return;
        }
        self.wifi_busy = true;
        self.wifi_status = "Rejoining…".into();
        self.wifi_job = Some(host::spawn_wifi_job(host::WifiJobKind::Rejoin));
        self.status_line = "REJOIN…".into();
        self.mark_dirty();
    }

    fn start_wifi_join(&mut self, ssid: String, password: String) {
        if self.wifi_busy {
            return;
        }
        self.wifi_busy = true;
        self.wifi_status = format!("Joining {ssid}…");
        self.wifi_job = Some(host::spawn_wifi_job(host::WifiJobKind::Join {
            ssid,
            password,
        }));
        self.status_line = "JOIN…".into();
        self.mark_dirty();
    }

    fn open_wifi_keyboard(&mut self, ssid: String) {
        self.wifi_kb_open = true;
        self.wifi_kb_ssid = ssid;
        self.wifi_kb_text.clear();
        self.wifi_kb_shift = false;
        self.wifi_kb_sym = false;
        self.wifi_kb_show = false;
        self.wifi_status = format!("Enter password for {}", self.wifi_kb_ssid);
        self.mark_dirty();
    }

    fn close_wifi_keyboard(&mut self) {
        if !self.wifi_kb_open {
            return;
        }
        self.wifi_kb_open = false;
        self.wifi_kb_ssid.clear();
        self.wifi_kb_text.clear();
        self.wifi_kb_shift = false;
        self.wifi_kb_sym = false;
        self.wifi_kb_show = false;
        self.mark_dirty();
    }

    fn wifi_scroll_by(&mut self, delta: i32) {
        let max_scroll = self
            .wifi_networks
            .len()
            .saturating_sub(crate::wifi::LIST_VISIBLE);
        let next = (self.wifi_scroll as i32 + delta).clamp(0, max_scroll as i32);
        self.wifi_scroll = next as usize;
        self.mark_dirty();
    }

    fn wifi_select_row(&mut self, row: usize) {
        if self.wifi_busy {
            return;
        }
        let idx = self.wifi_scroll + row;
        let Some(net) = self.wifi_networks.get(idx).cloned() else {
            return;
        };
        if net.is_open() {
            self.start_wifi_join(net.ssid, String::new());
        } else {
            self.open_wifi_keyboard(net.ssid);
        }
    }

    fn handle_wifi_kb_key(&mut self, row: usize, col: usize) {
        let rows = if self.wifi_kb_sym {
            crate::wifi::keyboard_sym_rows()
        } else {
            crate::wifi::keyboard_abc_rows(self.wifi_kb_shift)
        };
        let Some(r) = rows.get(row) else {
            return;
        };
        let Some((_label, action, _span)) = r.get(col) else {
            return;
        };
        match *action {
            "pad" => {}
            "shift" => {
                self.wifi_kb_shift = !self.wifi_kb_shift;
            }
            "sym" => {
                self.wifi_kb_sym = true;
                self.wifi_kb_shift = false;
            }
            "abc" => {
                self.wifi_kb_sym = false;
            }
            "back" => {
                self.wifi_kb_text.pop();
            }
            "space" => {
                self.wifi_kb_text.push(' ');
            }
            "ok" => {
                let ssid = self.wifi_kb_ssid.clone();
                let pass = self.wifi_kb_text.clone();
                self.close_wifi_keyboard();
                self.start_wifi_join(ssid, pass);
                return;
            }
            ch => {
                self.wifi_kb_text.push_str(ch);
                if self.wifi_kb_shift && !self.wifi_kb_sym {
                    self.wifi_kb_shift = false;
                }
            }
        }
        self.mark_dirty();
    }

    fn wifi_usb_wanted(&self) -> bool {
        crate::wifi_power::usb_wanted(
            self.wifi_panel_open,
            self.wifi_kb_open,
            self.update_panel_open,
            self.wifi_busy,
            self.update_busy,
            self.wifi_usb_hold,
        ) || self.reload_ui_in.is_some()
    }

    fn sync_wifi_usb(&mut self) {
        if self.wifi_usb_job.is_some() {
            return;
        }
        let want = self.wifi_usb_wanted();
        if want == self.wifi_usb_on {
            return;
        }
        self.wifi_usb_job = Some(crate::wifi_power::spawn(want));
        if want {
            if self.wifi_panel_open && self.wifi_status == "Powering Wi-Fi…" {
                // already set
            } else if self.update_panel_open && !self.update_busy {
                if !self.update_status.contains("Powering Wi-Fi") {
                    self.update_status.push_str("\nPowering Wi-Fi…");
                }
            }
        }
        self.mark_dirty();
    }

    fn poll_wifi_usb(&mut self) {
        let Some(rx) = self.wifi_usb_job.as_ref() else {
            return;
        };
        let Ok((ok, on, detail)) = rx.try_recv() else {
            return;
        };
        self.wifi_usb_job = None;
        if ok {
            self.wifi_usb_on = on;
        } else if on {
            // Power-on failed; still treat as available so SCAN/CHECK can try Ethernet.
            self.wifi_usb_on = true;
        }
        if !detail.is_empty() && !detail.contains("dry-run") && !detail.contains("appliance only") {
            self.push_log(detail.clone());
        }
        if on {
            if self.wifi_panel_open {
                if self.pending_scan_after_power {
                    self.pending_scan_after_power = false;
                    self.start_wifi_scan();
                } else if self.wifi_status == "Powering Wi-Fi…" {
                    self.wifi_status =
                        "Tap SCAN to list networks, or REJOIN saved credentials.".into();
                }
            }
            if self.update_panel_open && !self.update_busy {
                self.update_status = format!(
                    "{}\n\nRemote: —\nTap CHECK to look at GitHub master.",
                    host::update_local_status()
                );
            }
        }
        if !ok {
            if self.wifi_panel_open {
                self.wifi_status = detail;
            }
        }
        self.mark_dirty();
    }

    fn poll_wifi_job(&mut self) {
        let Some(rx) = self.wifi_job.as_ref() else {
            return;
        };
        let Ok(result) = rx.try_recv() else {
            return;
        };
        self.wifi_job = None;
        self.wifi_busy = false;
        match result {
            host::WifiJobResult::Scan { networks, error } => {
                self.wifi_networks = networks;
                self.wifi_scroll = 0;
                if error.is_empty() {
                    self.wifi_status = format!("{} networks", self.wifi_networks.len());
                    self.status_line = "scan ok".into();
                } else {
                    self.wifi_status = error.clone();
                    self.status_line = "scan fail".into();
                    self.push_log(error);
                }
            }
            host::WifiJobResult::Rejoin { ok, detail, lines } => {
                for line in lines {
                    self.push_log(line);
                }
                self.wifi_status = detail.clone();
                self.status_line = if ok {
                    format!("WIFI OK {detail}")
                } else {
                    format!("WIFI {detail}")
                };
            }
            host::WifiJobResult::Join { ok, detail, ssid } => {
                self.push_log(detail.clone());
                self.wifi_status = detail.clone();
                self.status_line = if ok {
                    format!("joined {ssid}")
                } else {
                    format!("join fail")
                };
                if ok {
                    self.close_wifi_keyboard();
                }
            }
        }
        self.mark_dirty();
    }

    fn start_update_check(&mut self) {
        if self.update_busy {
            return;
        }
        if self.update_confirming {
            self.update_confirming = false;
            self.update_status = format!("{}\n\nConfirm cancelled.", host::update_local_status());
            self.mark_dirty();
            return;
        }
        self.update_busy = true;
        self.update_confirming = false;
        self.update_status = format!(
            "{}\n\nChecking GitHub for the latest master…",
            host::update_local_status()
        );
        self.update_job_kind = Some(host::UpdateJobKind::Check);
        self.update_job = Some(host::spawn_update_job(host::UpdateJobKind::Check));
        self.status_line = "CHECK…".into();
        self.mark_dirty();
    }

    fn start_update_apply(&mut self) {
        if self.update_busy {
            return;
        }
        if !self.update_confirming {
            if !self.update_available {
                // No prior CHECK, or already up to date — run CHECK first.
                self.update_busy = true;
                self.update_status = format!(
                    "{}\n\nChecking before install…",
                    host::update_local_status()
                );
                self.update_job_kind = Some(host::UpdateJobKind::Check);
                self.update_job = Some(host::spawn_update_job(host::UpdateJobKind::Check));
                // When check returns available, arm confirm (see poll_update_job).
                self.status_line = "CHECK…".into();
                self.mark_dirty();
                return;
            }
            self.update_confirming = true;
            self.update_status = format!(
                "{}\n\nThis deploys new code from GitHub.\n\
                 The screen stays on; the kiosk reloads itself when ready.\n\
                 Phrases, songs, presets, and settings.json are kept.\n\
                 Tap INSTALL NOW to continue, or CANCEL (CHECK).",
                host::update_local_status()
            );
            self.status_line = "confirm install".into();
            self.mark_dirty();
            return;
        }
        self.update_confirming = false;
        self.update_busy = true;
        self.update_status =
            "Starting install…\n(Screen stays on — do not unplug. Engines restart when done.)"
                .into();
        self.update_job_kind = Some(host::UpdateJobKind::Apply);
        self.update_job = Some(host::spawn_update_job(host::UpdateJobKind::Apply));
        self.status_line = "INSTALL…".into();
        self.mark_dirty();
    }

    fn poll_update_job(&mut self) {
        let Some(rx) = self.update_job.as_ref() else {
            return;
        };
        let Ok(result) = rx.try_recv() else {
            return;
        };
        let kind = self.update_job_kind.take();
        self.update_job = None;
        self.update_busy = false;
        for line in &result.lines {
            self.push_log(line.clone());
        }
        match kind {
            Some(host::UpdateJobKind::Check) => {
                self.update_available = result.available;
                let local = host::update_local_status();
                if result.available && self.update_status.contains("Checking before install") {
                    self.update_confirming = true;
                    self.update_status = format!(
                        "{}\n\n{}\n\nTap INSTALL NOW to continue, or CANCEL (CHECK).",
                        local, result.status
                    );
                    self.status_line = "confirm install".into();
                } else {
                    self.update_confirming = false;
                    let remote = if result.available {
                        format!("{}\nUPDATE available.", result.status)
                    } else {
                        result.status.clone()
                    };
                    self.update_status = format!("{local}\n\n{remote}");
                    self.status_line = if result.available {
                        "UPDATE ready".into()
                    } else if result.ok {
                        "up to date".into()
                    } else {
                        "CHECK failed".into()
                    };
                }
            }
            Some(host::UpdateJobKind::Apply) => {
                self.update_available = false;
                self.update_confirming = false;
                self.update_status = result.status.clone();
                self.status_line = if result.ok {
                    "installed".into()
                } else {
                    "INSTALL failed".into()
                };
                if result.ok && result.reload_kiosk {
                    self.reload_ui_in = Some(1.6);
                }
            }
            None => {}
        }
        self.mark_dirty();
    }

    fn tick_ota_reload(&mut self, dt: f32) {
        let Some(left) = self.reload_ui_in.as_mut() else {
            return;
        };
        *left -= dt;
        if *left > 0.0 {
            return;
        }
        self.reload_ui_in = None;
        self.request_reexec = true;
    }

    /// After a successful OTA that replaced `pidi-native`, the main loop
    /// drops KMSDRM and execs the new binary. False on dummy/`--frames` tests.
    pub fn take_reexec(&mut self) -> bool {
        std::mem::take(&mut self.request_reexec)
    }

    fn show_screensaver(&mut self) {
        if !self.screensaver.activate() {
            return;
        }
        self.panel_backlight.dim();
        self.close_power_menu(false);
        self.close_update_panel();
        self.close_wifi_panel();
        self.mark_dirty();
    }

    fn wake_screensaver(&mut self) {
        if self.screensaver.poke() {
            self.panel_backlight.restore();
            self.mark_dirty();
        }
    }

    fn on_midi_screensaver(&mut self, notice: &MidiNotice) {
        if !screensaver::midi_notice_is_user_activity(&notice.kind) {
            return;
        }
        if self
            .screensaver
            .poke_midi_activity(screensaver::MIDI_ACTIVITY_POKE_INTERVAL)
        {
            self.panel_backlight.restore();
            self.mark_dirty();
        }
    }

    fn run_pi_power(&mut self, action: &str, outbox: &mut Outbox) {
        outbox.panic();
        self.panic_ui_state(outbox);
        let path = session::session_path_from_env();
        let _ = session::save(&path, &self.capture_session());
        let (status, lines) = host::pi_power(action);
        self.status_line = status;
        for line in lines {
            self.push_log(line);
        }
        self.mark_dirty();
    }

    pub fn mark_dirty(&mut self) {
        self.session_dirty = true;
    }

    fn apply_wave_slider(&mut self, signal: usize, param: u8, px: i32) {
        let chrome = crate::wave_viz::chrome(self.layout.content);
        if signal == 3 {
            let unit = crate::wave_viz::unit_at(chrome.cutoff, px);
            self.wave_sub_hz = crate::wave_viz::cutoff_from_unit(unit);
            self.mark_dirty();
            return;
        }
        let Some(row) = chrome
            .cols
            .get(signal)
            .and_then(|col| col.rows.get(param as usize))
        else {
            return;
        };
        let unit = crate::wave_viz::unit_at(*row, px);
        let Some(sig) = self.wave_signals.get_mut(signal) else {
            return;
        };
        match param {
            0 => sig.offset = unit,
            1 => sig.thickness = crate::wave_viz::thick_from_unit(unit),
            2 => sig.amplitude = crate::wave_viz::amp_from_unit(unit),
            3 => sig.rgb[0] = (unit * 255.0).round() as u8,
            4 => sig.rgb[1] = (unit * 255.0).round() as u8,
            5 => sig.rgb[2] = (unit * 255.0).round() as u8,
            _ => return,
        }
        self.mark_dirty();
    }

    /// Double-tap: restore factory defaults (offset centre, default thick/amp/colour).
    fn reset_wave_slider(&mut self, signal: usize, param: u8) {
        if signal == 3 {
            self.wave_sub_hz = crate::wave_viz::default_sub_hz();
            self.status_line = format!("sub {:.0} Hz", self.wave_sub_hz);
            self.mark_dirty();
            return;
        }
        let defaults = crate::wave_viz::default_signals();
        let Some(def) = defaults.get(signal).copied() else {
            return;
        };
        let Some(sig) = self.wave_signals.get_mut(signal) else {
            return;
        };
        match param {
            0 => {
                sig.offset = def.offset;
                self.status_line = format!("base {:.2}", def.offset);
            }
            1 => {
                sig.thickness = def.thickness;
                self.status_line = format!("thick {:.1}", def.thickness);
            }
            2 => {
                sig.amplitude = def.amplitude;
                self.status_line = format!("amp {:.2}", def.amplitude);
            }
            3 => {
                sig.rgb[0] = def.rgb[0];
                self.status_line = format!("R {}", def.rgb[0]);
            }
            4 => {
                sig.rgb[1] = def.rgb[1];
                self.status_line = format!("G {}", def.rgb[1]);
            }
            5 => {
                sig.rgb[2] = def.rgb[2];
                self.status_line = format!("B {}", def.rgb[2]);
            }
            _ => return,
        }
        self.mark_dirty();
    }

    pub fn apply_session(&mut self, s: &SessionState, outbox: &mut Outbox) {
        self.bpm = s.bpm.clamp(40.0, 240.0);
        self.seq.bpm = self.bpm;
        self.seq.cue_beep = s.seq_cue_beep;
        self.seq.record_source = s.seq_record_source;
        self.synth_params = [s.morph, s.tone, s.level, s.attack, s.release];
        self.env_decay = s.env_decay.clamp(0.0, 1.0);
        self.env_sustain = s.env_sustain.clamp(0.0, 1.0);
        self.release_drift = s.release_drift.clamp(0.0, 1.0);
        self.synth_width = s.synth_width.clamp(0.0, 1.0);
        self.drum_level = s.drum_level.clamp(0.0, 1.0);
        self.input_level = s.input_level.clamp(0.0, 1.0);
        self.seq_level = s.seq_level.clamp(0.0, 2.0);
        self.seq_drum_level = s.seq_drum_level.clamp(0.0, 2.0);
        self.seq_kaoss_level = s.seq_kaoss_level.clamp(0.0, 2.0);
        self.vibrato_always = s.vibrato_always.clamp(0.0, 1.0);
        self.vibrato_depth = s.vibrato_depth.clamp(0.0, 2.0);
        self.vibrato_rate = s.vibrato_rate.clamp(1.0, 9.0);
        // Kaoss VIB + HOLD FX used to autosave a finger rest: ~0.2 st at 1 Hz
        // with the wheel gate off. Full CC1 then scaled that drift, so the
        // joystick sounded dead. Put the panel back to the factory wheel.
        if self.vibrato_always < 0.01 && self.vibrato_depth <= 0.25 && self.vibrato_rate <= 1.05 {
            self.vibrato_depth = 0.5;
            self.vibrato_rate = 5.0;
        }
        self.morph_a = s.morph_a;
        self.morph_b = s.morph_b;
        self.synth_octave = s.synth_octave.clamp(
            crate::layout::Layout::SYNTH_OCTAVE_MIN,
            crate::layout::Layout::SYNTH_OCTAVE_MAX,
        );
        self.kaoss_scale_index = if s.version < 2 {
            jambox_core::migrate_legacy_scale_index(s.kaoss_scale_index)
        } else {
            s.kaoss_scale_index
                .min(jambox_core::KAOSS_SCALES.len() as u8 - 1)
        };
        self.kaoss_key = s.kaoss_key.min(11);
        self.kaoss_root_midi = kaoss_ui::clamp_root_midi(s.kaoss_root_midi);
        self.kaoss_octaves = s.kaoss_octaves.clamp(1, 4);
        self.kaoss_program = s.kaoss_program % KAOSS_PROGRAMS.len();
        self.user_kaoss_programs = s
            .user_kaoss_programs
            .iter()
            .take(kaoss_ui::KAOSS_USER_PROGRAM_MAX)
            .cloned()
            .collect();
        self.kaoss_user_active = s
            .kaoss_user_active
            .filter(|i| *i < self.user_kaoss_programs.len());
        let fav_base = KAOSS_PROGRAMS.len() as u16;
        self.kaoss_prog_favs = s.kaoss_prog_favs.map(|idx| {
            if idx == kaoss_ui::KAOSS_FAV_EMPTY {
                kaoss_ui::KAOSS_FAV_EMPTY
            } else if idx < fav_base {
                (idx as usize % KAOSS_PROGRAMS.len()) as u16
            } else {
                let ui = (idx - fav_base) as usize;
                if ui < self.user_kaoss_programs.len() {
                    idx
                } else {
                    kaoss_ui::KAOSS_FAV_EMPTY
                }
            }
        });
        self.kaoss_gate = if s.version < 3 {
            kaoss_ui::migrate_legacy_gate_index(s.kaoss_gate)
        } else {
            s.kaoss_gate % kaoss_ui::GATE_PATTERNS.len()
        };
        self.kaoss_hold = s.kaoss_hold;
        self.kaoss_fx_hold = s.kaoss_fx_hold;
        self.kaoss_fx_target = s.kaoss_fx_target;
        self.fx_voice_scope = s.fx_voice_scope;
        self.punch_buffer_prio = jambox_core::PunchBufferPrio::from_u8(s.punch_buffer_prio);
        self.punch_rpt_mode = jambox_core::PunchRptMode::from_u8(s.punch_rpt_mode);
        self.punch_grid_mode = jambox_core::PunchGridMode::from_u8(s.punch_grid_mode);
        // "pads → kit" is FX-page only; a saved `false` must not survive reboot
        // on Home with the engine still treating ch1 pads as drums.
        self.punch_pads_fx = true;
        self.punch_aftertouch = s.punch_aftertouch;
        self.punch_dry = s.punch_dry;
        self.punch_history = s.punch_history;
        self.kaoss_punch_link = s
            .kaoss_punch_link
            .map(|i| (i as usize) % Layout::PUNCH_PAD_COUNT);
        self.input_bypass = s.input_bypass;
        self.kaoss_show_all = s.kaoss_show_all;
        self.kaoss_prog_filter = KaossProgramFilter::from_wire(&s.kaoss_prog_filter);
        self.kaoss_channel = s.kaoss_channel & 0x0f;
        self.fx_bus = [
            s.fx_bus[0],
            s.fx_bus[1],
            s.fx_bus[2],
            s.fx_bus_flanger.clamp(0.0, 1.0),
            s.fx_bus_chorus.clamp(0.0, 1.0),
            s.fx_bus_phaser.clamp(0.0, 1.0),
        ];
        // Voice flange (SYNTH / FX→VOICE); bus flange is independent global wet.
        self.fx_voice[3] = s.fx_flanger.clamp(0.0, 1.0);
        self.fx_voice[4] = s.fx_chorus.clamp(0.0, 1.0);
        self.fx_voice[5] = s.fx_phaser.clamp(0.0, 1.0);
        self.fx_flanger_rate = s.fx_flanger_rate.clamp(0.0, 1.0);
        self.fx_detail[FxEditTarget::Voice.index()].flanger_rate = self.fx_flanger_rate;
        self.pads_out = s.pads_out;
        self.clip_quantize = s.clip_quantize;
        self.song_out = s.song_out;
        self.kaoss_out = s.kaoss_out;
        self.chords_out = s.chords_out;
        self.arp.out = s.arp_out;
        self.arp.latch = s.arp_latch;
        self.arp.feed_outside = s.arp_feed_outside;
        if !s.arp_order.is_empty() {
            self.arp.order = jambox_core::ArpOrder::from_name(&s.arp_order);
        }
        if !s.arp_division.is_empty() {
            self.arp.division = jambox_core::ArpDivision::from_name(&s.arp_division);
        }
        self.arp.octaves = s.arp_octaves.min(jambox_core::MAX_ARP_OCTAVES);
        self.arp.gate = s.arp_gate.clamp(1, 127);
        if !s.arp_steps.is_empty() {
            self.arp.len = (s.arp_steps.len() as u8).min(jambox_core::MAX_ARP_STEPS as u8);
            for (i, interval) in s
                .arp_steps
                .iter()
                .take(jambox_core::MAX_ARP_STEPS)
                .enumerate()
            {
                self.arp.steps[i] = (*interval).clamp(-24, 24);
            }
        }
        self.chords_hold = s.chords_hold;
        self.chords_key = s.chords_key.min(11);
        self.chords_octave = s
            .chords_octave
            .clamp(chords::OCTAVE_MIN, chords::OCTAVE_MAX);
        self.font_style = s.font_style;
        let (style, color) =
            crate::kaoss_viz::load_viz_from_session(&s.kaoss_viz_style, s.kaoss_mono_color);
        self.kaoss_viz_style = style;
        self.kaoss_mono_color = color;
        if s.screensaver_sec >= 0.0 && std::env::var("MIDI_TONE_SCREENSAVER_SEC").is_err() {
            self.screensaver.timeout_sec = s.screensaver_sec;
        }
        self.midi_in_filter = s.midi_in.clone();
        self.midi_out_filter = s.midi_out.clone();
        self.audio_out_filter = s.audio_out.clone();
        self.audio_in_filter = s.audio_in.clone();
        self.channel_map_bits = s.channel_map;
        self.probe = s.probe;
        self.power_warn = s.power_warn;
        self.wifi_usb_hold = s.wifi_usb_hold;
        self.full_vel = s.full_velocity;
        self.scale_lock = s.scale_lock % jambox_core::KAOSS_SCALES.len() as u8;
        let (b, lo, hi) =
            jambox_core::clamp_y_range(s.kaoss_y_bend, s.kaoss_y_vel_min, s.kaoss_y_vel_max);
        self.kaoss_y_bend = b;
        self.kaoss_y_vel = (lo, hi);
        self.midi_stick_x = s.midi_stick_x;
        self.midi_stick_y = s.midi_stick_y;
        self.midi_stick_x_range = s.midi_stick_x_range;
        self.midi_stick_y_range = s.midi_stick_y_range;
        self.midi_aftertouch = s.midi_aftertouch;
        self.drum_repeat_lock = s.drum_repeat_lock;
        self.set_drum_repeat_slots(&s.drum_repeat);
        self.wave_signals = s.wave_signals;
        for signal in &mut self.wave_signals {
            signal.offset = signal.offset.clamp(0.0, 1.0);
            signal.thickness = signal
                .thickness
                .clamp(crate::wave_viz::THICK_MIN, crate::wave_viz::THICK_MAX);
            signal.amplitude = signal
                .amplitude
                .clamp(crate::wave_viz::AMP_MIN, crate::wave_viz::AMP_MAX);
        }
        self.wave_sub_hz = s
            .wave_sub_hz
            .clamp(crate::wave_viz::SUB_HZ_MIN, crate::wave_viz::SUB_HZ_MAX);
        let saved_home: Vec<UiMode> = s
            .home_tiles
            .iter()
            .filter_map(|name| crate::layout::parse_home_tile(name))
            .collect();
        self.home_tile_order = crate::layout::merge_home_tile_order(&saved_home);
        self.home_edit = false;
        self.fm_patches = s.fm_patches.clone();
        self.fm_width = s.fm_width.clamp(0.0, 1.0);
        self.fm_mono = s.fm_mono;
        self.fm_glide = s.fm_glide.clamp(0.0, 1.0);
        self.acid_mono = s.acid_mono;
        if self.fm_patches.is_empty() {
            if let Some(old) = s.fm_user {
                self.fm_patches.push(session::FmNamedPatch {
                    name: "USER".into(),
                    patch: old,
                });
            }
        }
        self.fm_user = self.fm_patches.last().map(|p| p.patch);
        outbox.midi_select(
            Some(self.midi_in_filter.clone()),
            Some(self.midi_out_filter.clone()),
        );
        outbox.channel_map(self.channel_map_bits);
        outbox.midi_ports();
        // Empty = keep the service CLI defaults. Only push saved preferences.
        let out = if self.audio_out_filter.is_empty() {
            None
        } else {
            Some(self.audio_out_filter.clone())
        };
        let inn = if self.audio_in_filter.is_empty() {
            None
        } else {
            Some(self.audio_in_filter.clone())
        };
        if out.is_some() || inn.is_some() {
            outbox.audio_select(out, inn);
        }
        outbox.audio_devices();
        self.write_midi_ports_file();
        crate::host::write_live_thru_preset(
            &self.midi_in_filter,
            &self.midi_out_filter,
            self.channel_map_bits,
            self.full_vel,
        );
        outbox.full_vel(self.full_vel);
        self.push_scale_lock(outbox);
        self.push_kaoss_y_range(outbox);
        self.send_midi_assign(outbox);
        self.sync_drum_repeat_map(outbox);
        outbox.emit_mode("clips", self.pads_out.wire());
        outbox.emit_mode("kaoss", self.kaoss_out.wire());
        outbox.tempo(self.bpm);
        outbox.morph_pair(self.morph_a, self.morph_b);
        outbox.synth("morph", self.synth_params[0]);
        outbox.synth("tone", self.synth_params[1]);
        outbox.synth("level", self.synth_params[2]);
        outbox.synth("drum_level", self.drum_level);
        outbox.synth("input_level", self.input_level);
        outbox.synth("sweep", self.sweep);
        outbox.synth("width", self.synth_width);
        outbox.punch_buffer_prio(self.punch_buffer_prio.as_u8());
        outbox.punch_rpt_mode(self.punch_rpt_mode.as_u8());
        outbox.punch_grid(self.punch_grid_mode.as_u8());
        outbox.punch_pads(self.punch_pads_fx);
        outbox.punch_dry(self.punch_dry);
        outbox.punch_history(self.punch_history);
        outbox.input_bypass(self.input_bypass);
        outbox.clip_gain(SEQ_CLIP_SLOT, self.seq_level);
        outbox.clip_gain(SEQ_DRUM_MIX_SLOT, self.seq_drum_level);
        outbox.clip_gain(SEQ_KAOSS_MIX_SLOT, self.seq_kaoss_level);
        outbox.seq_cue_beep(self.seq.cue_beep);
        outbox.synth("attack", self.synth_params[3]);
        outbox.synth("decay", self.env_decay);
        outbox.synth("sustain_level", self.env_sustain);
        outbox.synth("release", self.synth_params[4]);
        outbox.synth("release_drift", self.release_drift);
        outbox.synth("vibrato_always", self.vibrato_always);
        outbox.synth("vibrato_depth", self.vibrato_depth / 2.0);
        outbox.synth(
            "vibrato_rate",
            ((self.vibrato_rate - 1.0) / 8.0).clamp(0.0, 1.0),
        );
        for (model, macros) in self.drum_macros.iter().enumerate() {
            for (i, name) in Self::DRUM_MACRO_NAMES.iter().enumerate() {
                outbox.synth_drum(name, macros[i], Some(model as u8));
            }
        }
        for (i, name) in Self::FX_PARAM_NAMES.iter().enumerate() {
            outbox.fx_bus(name, self.fx_bus[i]);
        }
        self.push_voice_fx("flanger_mix", self.fx_voice[3], outbox);
        self.push_voice_fx("chorus_mix", self.fx_voice[4], outbox);
        self.push_voice_fx("phaser_mix", self.fx_voice[5], outbox);
        self.push_voice_fx("flanger_rate", self.fx_flanger_rate, outbox);
        self.push_fx_detail_target(FxEditTarget::Bus, outbox);
        self.push_fx_detail_target(FxEditTarget::Voice, outbox);
        self.push_fx_detail_target(FxEditTarget::DrumGroup, outbox);
        self.sync_wave_bank();
        self.push_kaoss_scale(outbox);
        // Last screen is still written to settings.json, but power-on is
        // always the launcher — not whatever mode was up at shutdown.
        self.mode = UiMode::Home;
        self.sync_melody_engine(outbox);
        self.session_dirty = false;
        self.status_line = "session loaded".into();
    }

    pub fn capture_session(&self) -> SessionState {
        SessionState {
            version: 3,
            bpm: self.bpm,
            morph: self.synth_params[0],
            tone: self.synth_params[1],
            level: self.synth_params[2],
            drum_level: self.drum_level,
            input_level: self.input_level,
            seq_level: self.seq_level,
            seq_drum_level: self.seq_drum_level,
            seq_kaoss_level: self.seq_kaoss_level,
            attack: self.synth_params[3],
            env_decay: self.env_decay,
            env_sustain: self.env_sustain,
            release: self.synth_params[4],
            release_drift: self.release_drift,
            synth_width: self.synth_width,
            morph_a: self.morph_a,
            morph_b: self.morph_b,
            synth_octave: self.synth_octave,
            kaoss_scale_index: self.kaoss_scale_index,
            kaoss_key: self.kaoss_key,
            kaoss_root_midi: self.kaoss_root_midi,
            kaoss_octaves: self.kaoss_octaves,
            kaoss_program: self.kaoss_program,
            user_kaoss_programs: self.user_kaoss_programs.clone(),
            kaoss_user_active: self.kaoss_user_active,
            kaoss_prog_favs: self.kaoss_prog_favs,
            kaoss_gate: self.kaoss_gate,
            kaoss_hold: self.kaoss_hold,
            kaoss_fx_hold: self.kaoss_fx_hold,
            kaoss_fx_target: self.kaoss_fx_target,
            fx_voice_scope: self.fx_voice_scope,
            punch_buffer_prio: self.punch_buffer_prio.as_u8(),
            punch_rpt_mode: self.punch_rpt_mode.as_u8(),
            punch_grid_mode: self.punch_grid_mode.as_u8(),
            punch_pads_fx: self.punch_pads_fx,
            punch_aftertouch: self.punch_aftertouch,
            punch_dry: self.punch_dry,
            punch_history: self.punch_history,
            kaoss_punch_link: self.kaoss_punch_link.map(|i| i as u8),
            input_bypass: self.input_bypass,
            fx_bus: [self.fx_bus[0], self.fx_bus[1], self.fx_bus[2]],
            fx_flanger: self.fx_voice[3],
            fx_flanger_rate: self.fx_flanger_rate,
            fx_bus_flanger: self.fx_bus[3],
            fx_chorus: self.fx_voice[4],
            fx_phaser: self.fx_voice[5],
            fx_bus_chorus: self.fx_bus[4],
            fx_bus_phaser: self.fx_bus[5],
            kaoss_show_all: self.kaoss_show_all,
            kaoss_prog_filter: self.kaoss_prog_filter.wire().to_string(),
            kaoss_channel: self.kaoss_channel,
            vibrato_always: if self.kaoss_vib_borrowed {
                self.kaoss_vib_saved_always
            } else {
                self.vibrato_always
            },
            vibrato_depth: if self.kaoss_vib_borrowed {
                self.kaoss_vib_saved_depth
            } else {
                self.vibrato_depth
            },
            vibrato_rate: if self.kaoss_vib_borrowed {
                self.kaoss_vib_saved_rate
            } else {
                self.vibrato_rate
            },
            mode: self.mode.label().to_ascii_lowercase(),
            pads_out: self.pads_out,
            clip_quantize: self.clip_quantize,
            song_out: self.song_out,
            kaoss_out: self.kaoss_out,
            chords_out: self.chords_out,
            arp_out: self.arp.out,
            arp_latch: self.arp.latch,
            arp_feed_outside: self.arp.feed_outside,
            arp_order: self.arp.order.wire().into(),
            arp_division: self.arp.division.wire().into(),
            arp_octaves: self.arp.octaves,
            arp_gate: self.arp.gate,
            arp_steps: self.arp.steps[..self.arp.len as usize].to_vec(),
            chords_hold: self.chords_hold,
            chords_key: self.chords_key,
            chords_octave: self.chords_octave,
            font_style: self.font_style,
            screensaver_sec: self.screensaver.timeout_sec,
            kaoss_viz_style: self.kaoss_viz_style.wire().into(),
            kaoss_mono_color: self.kaoss_mono_color,
            seq_cue_beep: self.seq.cue_beep,
            seq_record_source: self.seq.record_source,
            midi_in: self.midi_in_filter.clone(),
            midi_out: self.midi_out_filter.clone(),
            audio_out: self.audio_out_filter.clone(),
            audio_in: self.audio_in_filter.clone(),
            channel_map: self.channel_map_bits,
            probe: self.probe,
            power_warn: self.power_warn,
            wifi_usb_hold: self.wifi_usb_hold,
            full_velocity: self.full_vel,
            scale_lock: self.scale_lock,
            kaoss_y_bend: self.kaoss_y_bend,
            kaoss_y_vel_min: self.kaoss_y_vel.0,
            kaoss_y_vel_max: self.kaoss_y_vel.1,
            midi_stick_x: self.midi_stick_x,
            midi_stick_y: self.midi_stick_y,
            midi_stick_x_range: self.midi_stick_x_range,
            midi_stick_y_range: self.midi_stick_y_range,
            midi_aftertouch: self.midi_aftertouch,
            drum_repeat_lock: self.drum_repeat_lock,
            drum_repeat: self.drum_repeat_save_slots(),
            fm_user: self.fm_user,
            fm_patches: self.fm_patches.clone(),
            fm_width: self.fm_width,
            fm_mono: self.fm_mono,
            fm_glide: self.fm_glide,
            acid_mono: self.acid_mono,
            wave_signals: self.wave_signals,
            wave_sub_hz: self.wave_sub_hz,
            home_tiles: self
                .home_tile_order
                .iter()
                .filter_map(|mode| crate::layout::home_tile_wire(*mode))
                .collect(),
        }
    }

    pub fn maybe_autosave(&mut self) {
        if !self.session_dirty {
            return;
        }
        if self.last_autosave.elapsed().as_secs_f32() < 2.0 {
            return;
        }
        let path = session::session_path_from_env();
        if session::save(&path, &self.capture_session()) {
            self.session_dirty = false;
            self.last_autosave = Instant::now();
        }
    }

    /// Lab automation: `{"cmd":"ui","action":…}` relayed by the engine.
    /// Arms / clears / dumps SEQ without mock touch so MIDI inject can score
    /// record fidelity against an expected pattern.
    pub fn on_ui_action(&mut self, action: &str, outbox: &mut Outbox) {
        let action = action.trim().to_ascii_lowercase();
        if let Some(raw) = action.strip_prefix("seq_bpm:") {
            if let Ok(bpm) = raw.parse::<f32>() {
                let bpm = bpm.clamp(40.0, 240.0);
                self.seq.bpm = bpm;
                self.bpm = bpm;
                outbox.tempo(bpm);
                self.status_line = format!("SEQ BPM {bpm:.0}");
                self.mark_dirty();
            } else {
                self.push_log(format!("ui action bad bpm: {action}"));
            }
            return;
        }
        match action.as_str() {
            "seq_rec" => {
                let next = self.seq.toggle_record();
                self.apply_seq_action(next, outbox);
                self.status_line = self.seq.status.clone();
                self.mark_dirty();
            }
            "seq_clear" => {
                let next = self.seq.clear();
                self.apply_seq_action(next, outbox);
                self.status_line = self.seq.status.clone();
                self.mark_dirty();
            }
            "seq_keep" => {
                let next = self.seq.keep();
                self.apply_seq_action(next, outbox);
                self.status_line = self.seq.status.clone();
                self.mark_dirty();
            }
            "seq_drop" => {
                let next = self.seq.drop();
                self.apply_seq_action(next, outbox);
                self.status_line = self.seq.status.clone();
                self.mark_dirty();
            }
            "seq_dump" => {
                self.dump_seq_take();
            }
            other => {
                self.push_log(format!("ui action ignored: {other}"));
            }
        }
    }

    fn dump_seq_take(&mut self) {
        let path = crate::paths::data_root().join("takes").join("seq_dump.json");
        let state = format!("{:?}", self.seq.state);
        let recording = self.seq.is_recording();
        let bpm = self.seq.bpm;
        let (events, length_ticks, total_len) = match self.seq.snapshot() {
            Some((events, length_ticks, total_len)) => (events, length_ticks, total_len),
            None => (Vec::new(), 0, 0.0),
        };
        let payload = serde_json::json!({
            "state": state,
            "recording": recording,
            "bpm": bpm,
            "length_ticks": length_ticks,
            "total_len": total_len,
            "layer_count": self.seq.layer_count(),
            "events": events,
        });
        match std::fs::write(&path, serde_json::to_vec_pretty(&payload).unwrap_or_default()) {
            Ok(()) => {
                self.status_line = format!("SEQ dump → {}", path.display());
                self.push_log(format!("seq dump {} events → {}", events.len(), path.display()));
            }
            Err(err) => {
                self.status_line = format!("SEQ dump failed: {err}");
                self.push_log(format!("seq dump failed: {err}"));
            }
        }
        self.mark_dirty();
    }

    /// DJ page: the engine already routed pads/knobs to the decks. Flash the
    /// mirrored grid cell and keep every pad-channel note and knob away from
    /// the other UI handlers (kit focus, phrase pads, synth sliders).
    fn apply_dj_midi(&mut self, notice: &MidiNotice, outbox: &mut Outbox) -> bool {
        if self.mode != UiMode::Dj {
            return false;
        }
        let kind = notice.kind.to_ascii_lowercase();
        let profile = self.profile_for_notice(notice);
        let pad_channel = midi_core::is_wire_pad_channel(notice.channel);
        if kind.contains("note") {
            if !pad_channel {
                return false;
            }
            let on = (kind == "note_on" || kind == "noteon") && notice.velocity.unwrap_or(0) > 0;
            if on {
                if let Some(index) = notice.note.and_then(|n| profile.punch_index_for_pad(n)) {
                    self.dj.flash_pad(index);
                    if self.dj.picker.is_some() {
                        if let Some(action) = crate::dj::BrowseAction::for_cell(index) {
                            self.dj_browse(action, outbox);
                        }
                    }
                    self.mark_dirty();
                }
            }
            return true;
        }
        if kind.contains("pressure") {
            return pad_channel;
        }
        if kind == "control_change" || kind == "cc" {
            if !profile.knobs_on_channel(notice.channel) {
                return false;
            }
            let Some(knob) = notice.control.and_then(|cc| profile.knob_index(cc)) else {
                return false;
            };
            if knob == 0 && self.dj.picker.is_some() {
                let raw = notice.value.unwrap_or(0).min(127) as u8;
                let steps = self.browser_knob.steps(profile.knob_encoding, raw);
                self.browser_step(steps, outbox);
            }
            return true;
        }
        false
    }

    /// A single LOAD tap opens the picker only once a second tap can no longer
    /// turn it into a restart.
    fn poll_dj_load(&mut self, now: Instant) {
        if let Some(deck) = self.dj.due_load(now, Self::SLIDER_DOUBLE_TAP) {
            if self.dj.picker.is_none() {
                self.open_dj_picker(deck);
                self.mark_dirty();
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn open_dj_picker_for_test(&mut self, deck: u8) {
        self.dj.open_picker(deck);
        self.browser_knob.reset();
    }

    fn open_dj_picker(&mut self, deck: u8) {
        self.library.rescan();
        self.dj.open_picker(deck);
        self.browser_knob.reset();
        self.status_line = if self.library.entries.is_empty() {
            format!("no tracks in {}", self.library.browse_dir.display())
        } else {
            format!(
                "load deck {}: {} tracks",
                crate::dj::deck_letter(deck as usize),
                self.library.entries.len()
            )
        };
        self.mark_dirty();
    }

    fn load_dj_selection(&mut self, outbox: &mut Outbox) {
        let Some(deck) = self.dj.picker else {
            return;
        };
        let index = self.library.selected;
        let Some(entry) = self.library.entries.get(index) else {
            self.status_line = "no track to load".into();
            return;
        };
        let title = self.library.row_label(index);
        outbox.dj_load(deck, &entry.path, &title);
        self.status_line = format!("deck {} ← {}", crate::dj::deck_letter(deck as usize), title);
        self.close_dj_picker(outbox);
    }

    fn close_dj_picker(&mut self, outbox: &mut Outbox) {
        if self.library.previewing() {
            self.library.stop_preview(outbox);
        }
        self.dj.close_picker();
        self.browser_hold = None;
        self.mark_dirty();
    }

    /// A browse pad (screen or MPK) while LOAD SONG is open.
    fn dj_browse(&mut self, action: crate::dj::BrowseAction, outbox: &mut Outbox) {
        use crate::dj::BrowseAction as A;
        match action {
            A::Load => self.load_dj_selection(outbox),
            A::Preview => {
                if self.library.previewing() {
                    self.library.stop_preview(outbox);
                } else {
                    self.library.preview_selected(outbox);
                }
                self.status_line = self.library.status_line.clone();
            }
            A::Sort => {
                self.library.cycle_sort();
                self.status_line = self.library.status_line.clone();
            }
            A::Cancel => {
                self.close_dj_picker(outbox);
                self.status_line = "load cancelled".into();
            }
            A::PageUp => self.browser_page(-1, outbox),
            A::Up => self.browser_step(-1, outbox),
            A::Down => self.browser_step(1, outbox),
            A::PageDown => self.browser_page(1, outbox),
        }
    }

    /// The shared list browser on this page, if one is showing.
    pub fn browser_layout(&self) -> Option<crate::browser::BrowserLayout> {
        match self.mode {
            UiMode::Library => Some(self.layout.library_browser()),
            UiMode::Dj if self.dj.picker.is_some() => Some(self.layout.dj_browser()),
            UiMode::Songs if !self.song_viz_open => Some(self.layout.song_browser()),
            _ => None,
        }
    }

    /// Item count and selection of the list on this page.
    pub fn browser_cursor(&self) -> (usize, usize) {
        if self.mode == UiMode::Songs {
            (self.song_files.len(), self.song_selected)
        } else {
            (self.library.entries.len(), self.library.selected)
        }
    }

    fn browser_select(&mut self, idx: usize, outbox: &mut Outbox) {
        let (len, selected) = self.browser_cursor();
        if idx >= len || idx == selected {
            return;
        }
        if self.mode == UiMode::Songs {
            self.select_song(idx, outbox);
        } else {
            self.library.select_index(idx);
            self.status_line = self.library.status_line.clone();
        }
    }

    fn browser_step(&mut self, delta: isize, outbox: &mut Outbox) {
        if delta == 0 {
            return;
        }
        let (len, selected) = self.browser_cursor();
        self.browser_select(crate::browser::step(selected, delta, len), outbox);
    }

    fn browser_page(&mut self, pages: isize, outbox: &mut Outbox) {
        let Some(browser) = self.browser_layout() else {
            return;
        };
        let (len, selected) = self.browser_cursor();
        let next = crate::browser::page_step(selected, pages, browser.rows(), len);
        self.browser_select(next, outbox);
    }

    #[allow(clippy::too_many_arguments)]
    fn on_browser_hit(
        &mut self,
        hit: crate::browser::BrowserHit,
        slot: usize,
        id: i32,
        gesture: u32,
        px: i32,
        py: i32,
        outbox: &mut Outbox,
    ) {
        use crate::browser::{BrowserHit, HoldRepeat};
        match hit {
            BrowserHit::Up | BrowserHit::Down => {
                let dir = if hit == BrowserHit::Up { -1 } else { 1 };
                self.tap_ui(slot, id, gesture, px, py);
                self.fingers[slot].surface = Surface::BrowserHold;
                self.browser_hold = Some((slot, HoldRepeat::start(dir, Instant::now())));
                self.browser_step(dir, outbox);
            }
            BrowserHit::BarButton => {
                self.tap_ui(slot, id, gesture, px, py);
                if let Some(deck) = self.dj.picker {
                    let deck = 1 - deck.min(1);
                    self.dj.picker = Some(deck);
                    self.status_line =
                        format!("load to deck {}", crate::dj::deck_letter(deck as usize));
                }
            }
            BrowserHit::Row(row) => {
                self.tap_ui(slot, id, gesture, px, py);
                let Some(browser) = self.browser_layout() else {
                    return;
                };
                let (len, selected) = self.browser_cursor();
                let Some(idx) = crate::browser::index_for_row(selected, row, browser.rows(), len)
                else {
                    return;
                };
                if self.mode == UiMode::Dj && idx == selected {
                    self.load_dj_selection(outbox);
                } else {
                    self.browser_select(idx, outbox);
                }
            }
        }
    }

    /// Held UP / DOWN pages after a moment, then keeps paging.
    fn tick_browser_hold(&mut self, outbox: &mut Outbox) {
        let Some((slot, mut hold)) = self.browser_hold else {
            return;
        };
        let held = self.fingers[slot].active && self.fingers[slot].surface == Surface::BrowserHold;
        if !held || self.browser_layout().is_none() {
            self.browser_hold = None;
            return;
        }
        if hold.due(Instant::now()) {
            self.browser_page(hold.dir, outbox);
        }
        self.browser_hold = Some((slot, hold));
    }

    fn apply_dj_slider(&mut self, index: usize, px: i32, outbox: &mut Outbox) {
        let track = self.layout.dj_slider(index);
        if matches!(
            jambox_core::DJ_KNOB_PARAMS.get(index),
            Some(jambox_core::DjParam::Tempo(_))
        ) {
            self.dj
                .drag_tempo(&self.status.dj, index, px, track.w, outbox);
            self.mark_dirty();
            return;
        }
        let mut t = ((px - track.x) as f32 / track.w.max(1) as f32).clamp(0.0, 1.0);
        if jambox_core::DJ_KNOB_PARAMS.get(index) == Some(&jambox_core::DjParam::Crossfader) {
            t = jambox_core::xfade_from_knob(t);
        }
        self.dj.set_slider(index, t, outbox);
        self.mark_dirty();
    }

    pub fn fire_library_button(&mut self, index: usize, outbox: &mut Outbox) {
        if index < self.library_btn_flash.len() {
            self.library_btn_flash[index] = 14;
        }
        self.library.apply_button(index, outbox);
        self.status_line = self.library.status_line.clone();
        self.mark_dirty();
    }

    pub fn on_midi_notice(&mut self, notice: &MidiNotice, outbox: &mut Outbox) {
        self.on_midi_screensaver(notice);
        let kind = notice.kind.to_ascii_lowercase();
        let note = notice.note.unwrap_or(0);
        if self.profile_for_notice(notice).is_transport_note(note)
            && (kind.contains("note") || kind.contains("pressure"))
        {
            return;
        }
        if self.apply_dj_midi(notice, outbox) {
            return;
        }
        let vel = self.maybe_full_vel(notice.channel, notice.velocity.unwrap_or(0) as u8);
        if self.apply_punch_midi(notice, outbox) {
            return;
        }
        if self.apply_fm_midi(notice, outbox) {
            return;
        }
        if crate::library_midi::apply(self, notice, outbox) {
            return;
        }
        if self.apply_phrase_pad_midi(notice, outbox) {
            return;
        }
        if kind == "note_on" || kind == "noteon" {
            if vel > 0 {
                self.note_midi_held(notice.channel, true);
                if notice.channel == DRUM_CHANNEL {
                    // Focus the played pad on the KIT page only. Never copy
                    // that pad's macros onto another voice — selection is
                    // display/edit target, not a broadcast.
                    self.focus_kit_pad_for_note(notice.channel, note);
                    if self.handle_hardware_drum_repeat(note, true, outbox) {
                        self.last_midi_activity =
                            format!("IN  ch{} n{} v{}", notice.channel + 1, note, vel);
                        return;
                    }
                }
                if self.mode != UiMode::Arp {
                    self.seq.push_note(true, notice.channel, note, vel);
                    self.push_pad_rec(true, notice.channel, note, vel);
                }
                self.chords_fingered_edge(notice.channel, note, true, outbox);
                self.last_midi_activity =
                    format!("IN  ch{} n{} v{}", notice.channel + 1, note, vel);
                self.push_log(format!("midi on ch{} n{} v{}", notice.channel, note, vel));
            } else if self.mode != UiMode::Arp {
                self.chords_fingered_edge(notice.channel, note, false, outbox);
                self.note_midi_held(notice.channel, false);
                if notice.channel == DRUM_CHANNEL {
                    self.handle_hardware_drum_repeat(note, false, outbox);
                }
                self.seq.push_note(false, notice.channel, note, 0);
                self.push_pad_rec(false, notice.channel, note, 0);
                self.push_log(format!("midi off ch{} n{}", notice.channel, note));
            }
        } else if kind == "note_off" || kind == "noteoff" {
            self.chords_fingered_edge(notice.channel, note, false, outbox);
            self.note_midi_held(notice.channel, false);
            if notice.channel == DRUM_CHANNEL {
                self.handle_hardware_drum_repeat(note, false, outbox);
            }
            if self.mode != UiMode::Arp {
                self.seq.push_note(false, notice.channel, note, 0);
                self.push_pad_rec(false, notice.channel, note, 0);
            }
            self.push_log(format!("midi off ch{} n{}", notice.channel, note));
        } else if kind == "control_change" || kind == "cc" {
            if self.apply_mix_cc(notice) {
                return;
            }
            let cc = notice.control.unwrap_or(0);
            let raw = notice.value.unwrap_or(0);
            self.last_midi_activity = format!("IN  ch{} cc{} v{}", notice.channel + 1, cc, raw);
            if cc != 1 && self.apply_page_slider_knobs(notice, outbox) {
                return;
            }
        }
    }

    pub fn apply_midi_ports(&mut self, ports: &MidiPortsReply) {
        self.apply_midi_ports_with(ports, None);
    }

    pub fn apply_midi_ports_with(&mut self, ports: &MidiPortsReply, outbox: Option<&mut Outbox>) {
        self.midi_inputs = ports.inputs.clone();
        self.midi_outputs = ports.outputs.clone();
        self.midi_in_connected = ports.input_connected.clone();
        self.midi_out_connected = ports.output_connected.clone();
        let next = self.live_controller_profile();
        if next.id != self.controller_profile.id {
            if self.full_vel == self.full_vel_profile_default {
                self.full_vel = next.full_vel_default;
                if let Some(out) = outbox {
                    out.full_vel(self.full_vel);
                }
            }
            self.full_vel_profile_default = next.full_vel_default;
        }
        self.controller_profile = next;
        self.layout.pad_notes = self.controller_profile.phrase_notes;
        self.sync_on_screen_keys_from_ports();
    }

    fn sync_on_screen_keys_from_ports(&mut self) {
        self.layout.show_on_screen_keys =
            midi_core::on_screen_keys_visible(&self.midi_in_connected, &self.midi_inputs);
    }

    fn live_controller_profile(&self) -> midi_core::ControllerProfile {
        let from_connected = midi_core::profile_for_port_name(&self.midi_in_connected);
        if from_connected.id != "generic" {
            return from_connected;
        }
        self.midi_inputs
            .iter()
            .map(|name| midi_core::profile_for_port_name(name))
            .find(|p| p.id != "generic")
            .unwrap_or(from_connected)
    }

    pub(crate) fn profile_for_notice(&self, notice: &MidiNotice) -> midi_core::ControllerProfile {
        if let Some(id) = notice.controller.as_deref() {
            midi_core::installed_profiles()
                .into_iter()
                .find(|p| p.id == id)
                .unwrap_or_else(|| self.controller_profile.clone())
        } else {
            self.controller_profile.clone()
        }
    }

    /// Hide on-screen piano keys when a known keybed is plugged in.
    pub fn hardware_keybed_connected(&self) -> bool {
        midi_core::hardware_keybed_present(&self.midi_in_connected, &self.midi_inputs)
    }

    fn write_midi_ports_file(&self) {
        let path = crate::paths::midi_ports_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let body = serde_json::json!({
            "input": self.midi_in_filter,
            "output": self.midi_out_filter,
            "channel_map": self.channel_map_bits,
            "full_velocity": self.full_vel,
        });
        let _ = std::fs::write(path, body.to_string() + "\n");
    }

    fn persist_midi_filters(&mut self) {
        self.mark_dirty();
        self.write_midi_ports_file();
    }

    fn apply_midi_select(&mut self, outbox: &mut Outbox) {
        outbox.midi_select(
            Some(self.midi_in_filter.clone()),
            Some(self.midi_out_filter.clone()),
        );
        self.persist_midi_filters();
        let inn = if self.midi_in_filter.is_empty() {
            "ALL".into()
        } else {
            midi_core::short_port_label(&self.midi_in_filter).to_string()
        };
        let out = if self.midi_out_filter.is_empty() {
            "AUTO".into()
        } else {
            midi_core::short_port_label(&self.midi_out_filter).to_string()
        };
        self.status_line = format!("MIDI in={inn}  out={out}");
        self.push_log(self.status_line.clone());
    }

    pub fn apply_audio_devices(&mut self, reply: &AudioDevicesReply) {
        if !reply.outputs.is_empty() {
            self.audio_outputs = reply.outputs.clone();
        }
        if !reply.inputs.is_empty() {
            self.audio_inputs = reply.inputs.clone();
        }
        if !reply.output_connected.trim().is_empty() {
            self.audio_out_connected = reply.output_connected.clone();
        } else {
            self.audio_out_connected.clear();
        }
        if !reply.input_connected.trim().is_empty() {
            self.audio_in_connected = reply.input_connected.clone();
        } else {
            self.audio_in_connected.clear();
        }
        self.mark_dirty();
    }

    fn apply_audio_out_select(&mut self, outbox: &mut Outbox) {
        outbox.all_notes_off();
        outbox.audio_select(Some(self.audio_out_filter.clone()), None);
        self.mark_dirty();
        let label = if self.audio_out_filter.trim().is_empty() {
            "AUTO".into()
        } else {
            Self::short_audio_label(&self.audio_out_filter)
        };
        self.status_line = format!("audio out={label}");
        self.push_log(self.status_line.clone());
    }

    fn apply_audio_in_select(&mut self, outbox: &mut Outbox) {
        outbox.audio_select(None, Some(self.audio_in_filter.clone()));
        self.mark_dirty();
        let label = if self.audio_in_filter.trim().is_empty() {
            "AUTO".into()
        } else {
            Self::short_audio_label(&self.audio_in_filter)
        };
        self.status_line = format!("audio in={label}");
        self.push_log(self.status_line.clone());
    }


    fn pick_midi_in_row(&mut self, index: usize, outbox: &mut Outbox) {
        let Some(name) = self.midi_inputs.get(index).cloned() else {
            return;
        };
        if midi_core::is_virtual_port_name(&name)
            && self
                .midi_inputs
                .iter()
                .any(|n| !midi_core::is_virtual_port_name(n))
        {
            // Allow picking Through only when the user taps it explicitly.
        }
        self.midi_in_filter = name;
        self.apply_midi_select(outbox);
    }

    fn pick_midi_out_row(&mut self, index: usize, outbox: &mut Outbox) {
        let Some(name) = self.midi_outputs.get(index).cloned() else {
            return;
        };
        self.midi_out_filter = name;
        self.apply_midi_select(outbox);
    }

    fn tap_map_channel(&mut self, channel: u8, outbox: &mut Outbox) {
        let channel = channel.min(15);
        if let Some(input) = self.map_out_edit {
            self.channel_map_bits[input as usize] =
                midi_core::toggle_fanout_bit(self.channel_map_bits[input as usize], input, channel);
            self.apply_channel_map(outbox);
            if let Some(targets) =
                midi_core::format_fanout_targets(self.channel_map_bits[input as usize], input)
            {
                self.status_line = format!("CH {} → {targets}", input + 1);
            } else {
                self.status_line = format!("CH {} pass through", input + 1);
            }
            return;
        }
        self.map_out_edit = Some(channel);
        self.status_line = format!("CH {} → tap outputs", channel + 1);
        self.mark_dirty();
    }

    fn apply_channel_map(&mut self, outbox: &mut Outbox) {
        outbox.channel_map(self.channel_map_bits);
        self.mark_dirty();
        self.write_midi_ports_file();
        crate::host::write_live_thru_preset(
            &self.midi_in_filter,
            &self.midi_out_filter,
            self.channel_map_bits,
            self.full_vel,
        );
    }

    fn maybe_full_vel(&self, _channel: u8, velocity: u8) -> u8 {
        if self.full_vel && velocity > 0 {
            127
        } else {
            velocity
        }
    }

    /// Scale mode's 12-bit pitch-class mask for a `KAOSS_SCALES` index.
    pub fn scale_lock_mask(index: u8) -> u16 {
        jambox_core::kaoss_scale(index as usize)
            .degrees
            .iter()
            .fold(0u16, |m, d| m | 1 << (d % 12))
    }

    fn push_scale_lock(&self, outbox: &mut Outbox) {
        outbox.scale_lock(
            self.scale_lock != 0,
            self.chords_key,
            Self::scale_lock_mask(self.scale_lock),
        );
    }

    /// Apply the Y range locally (UI-side previews/MIDI out) and on the engine.
    fn push_kaoss_y_range(&self, outbox: &mut Outbox) {
        let (lo, hi) = self.kaoss_y_vel;
        // Unit tests run in parallel in one process; keep the shared globals at
        // their defaults there (jambox-core tests the mapping itself).
        #[cfg(not(test))]
        jambox_core::set_kaoss_y_range(self.kaoss_y_bend, lo, hi);
        outbox.kaoss_y_range(self.kaoss_y_bend, lo, hi);
    }

    pub fn kaoss_y_bend_label(&self) -> String {
        format!("Y BEND ±{}", self.kaoss_y_bend)
    }

    pub fn kaoss_y_vel_label(&self) -> String {
        format!("Y VEL {}-{}", self.kaoss_y_vel.0, self.kaoss_y_vel.1)
    }

    pub fn scale_lock_label(&self) -> String {
        if self.scale_lock == 0 {
            "SCALE: OFF".into()
        } else {
            format!(
                "SCALE: {} {}",
                chords::KEY_NAMES[self.chords_key as usize % 12],
                jambox_core::kaoss_scale(self.scale_lock as usize).label
            )
        }
    }

    fn toggle_full_vel(&mut self, outbox: &mut Outbox) {
        self.full_vel = !self.full_vel;
        outbox.full_vel(self.full_vel);
        self.write_midi_ports_file();
        crate::host::write_live_thru_preset(
            &self.midi_in_filter,
            &self.midi_out_filter,
            self.channel_map_bits,
            self.full_vel,
        );
        self.status_line = if self.full_vel {
            "FULL VEL ON — all MPK notes at 127".into()
        } else {
            "FULL VEL OFF — MPK velocity".into()
        };
        self.push_log(format!(
            "Full velocity → {}",
            if self.full_vel { "ON" } else { "OFF" }
        ));
        self.mark_dirty();
    }

    fn test_midi_out(&mut self, outbox: &mut Outbox) {
        outbox.midi_emit("note_on", 0, Some(60), Some(100), None, None);
        outbox.midi_emit("note_off", 0, Some(60), Some(0), None, None);
        self.last_midi_activity = "OUT  test C4".into();
        self.status_line = "sent test note C4 on USB out".into();
        self.push_log(self.status_line.clone());
    }

    pub fn panic_ui_state(&mut self, outbox: &mut Outbox) {
        self.phrase_playing = [false; 16];
        self.stop_song_clock();
        self.kaoss_hold = false;
        self.kaoss_touching = false;
        self.kaoss_gate_on = false;
        self.kaoss_hold_gesture = None;
        self.kaoss_gate_gesture = None;
        self.arp.latch = false;
        self.disable_arp(outbox);
        let action = self.seq.stop_all();
        self.apply_seq_action(action, outbox);
        self.clear_punch(outbox);
        self.clear_drum_repeats(outbox);
        self.kaoss_usb_notes = [None; MAX_FINGERS];
        self.kaoss_usb_hold = None;
        self.midi_held = [0; 16];
        self.panic_midi_notes(outbox);
    }

    /// USB all-sound-off plus all-notes-off on every channel, and lift the
    /// sustain pedal so a held damper cannot keep the notes ringing.
    fn panic_midi_notes(&mut self, outbox: &mut Outbox) {
        for channel in 0..16u8 {
            outbox.midi_emit("cc", channel, None, None, Some(120), Some(0));
            outbox.midi_emit("cc", channel, None, None, Some(123), Some(0));
            outbox.midi_emit("cc", channel, None, None, Some(64), Some(0));
        }
    }

    pub fn finger_down(&mut self, id: i32, px: i32, py: i32, outbox: &mut Outbox) {
        if self.screensaver.active {
            self.wake_screensaver();
            return;
        }
        self.screensaver.poke();
        if self.fingers.iter().any(|f| f.active && f.id == id) {
            self.finger_move(id, px, py, outbox);
            return;
        }
        let slot = match self.fingers.iter().position(|f| !f.active) {
            Some(s) => s,
            None => return,
        };
        let gesture = self.next_gesture;
        self.next_gesture = self.next_gesture.wrapping_add(1).max(1);

        if self.mode == UiMode::Wave && self.wave_fullscreen && !self.power_menu_open {
            self.tap_ui(slot, id, gesture, px, py);
            self.wave_fullscreen = false;
            return;
        }

        // Chrome (back, home, power, mode tabs) sits above every menu. Overlays
        // used to eat those taps, so VIB / settings could not be left.
        let hit = if self.layout.nav.contains(px, py) {
            self.layout.hit(self.mode, px, py)
        } else if self.settings_picker.is_some() {
            let base = self.layout.hit(self.mode, px, py);
            if matches!(
                base,
                Hit::Nav(_) | Hit::NavBack | Hit::Power | Hit::HomeTile(_)
            ) {
                base
            } else if self.layout.content.contains(px, py) {
                let n = self.settings_picker_count(self.settings_picker.unwrap());
                self.layout.hit_settings_picker(px, py, n)
            } else {
                base
            }
        } else if self.kaoss_prog_name_open {
            let base = self.layout.hit(self.mode, px, py);
            if matches!(
                base,
                Hit::Nav(_) | Hit::NavBack | Hit::Power | Hit::HomeTile(_)
            ) {
                base
            } else {
                // Same keyboard geometry as the FM / pad name entry.
                match self.layout.hit_fm_name(px, py) {
                    Hit::FmNameOk => Hit::KaossNameOk,
                    Hit::FmNameCancel => Hit::KaossNameCancel,
                    Hit::FmNameKey(index) => Hit::KaossNameKey(index),
                    other => other,
                }
            }
        } else if self.kaoss_prog_editor_open {
            let base = self.layout.hit(self.mode, px, py);
            if matches!(
                base,
                Hit::Nav(_) | Hit::NavBack | Hit::Power | Hit::HomeTile(_)
            ) {
                base
            } else if self.layout.content.contains(px, py) {
                Hit::ScrollArea(ScrollKind::KaossProgEditor)
            } else {
                base
            }
        } else if self.kaoss_color_picker_open {
            let base = self.layout.hit(self.mode, px, py);
            if matches!(
                base,
                Hit::Nav(_) | Hit::NavBack | Hit::Power | Hit::HomeTile(_)
            ) {
                base
            } else if self.layout.content.contains(px, py) {
                self.layout.hit_kaoss_color_picker(px, py)
            } else {
                base
            }
        } else if self.kaoss_bpm_open {
            let base = self.layout.hit(self.mode, px, py);
            if matches!(
                base,
                Hit::Nav(_) | Hit::NavBack | Hit::Power | Hit::HomeTile(_)
            ) {
                base
            } else if self.layout.content.contains(px, py) {
                self.layout.hit_kaoss_bpm(px, py, self.kaoss_bpm_numpad)
            } else {
                base
            }
        } else if self.kaoss_settings_open {
            let base = self.layout.hit(self.mode, px, py);
            if matches!(
                base,
                Hit::Nav(_) | Hit::NavBack | Hit::Power | Hit::HomeTile(_)
            ) {
                base
            } else if self.layout.content.contains(px, py) {
                self.layout
                    .hit_kaoss_settings(px, py, self.kaoss_settings_scroll)
            } else {
                base
            }
        } else if self.fx_settings_open {
            let base = self.layout.hit(self.mode, px, py);
            if matches!(
                base,
                Hit::Nav(_) | Hit::NavBack | Hit::Power | Hit::HomeTile(_) | Hit::PunchSet
            ) {
                base
            } else if self.layout.content.contains(px, py) {
                self.layout.hit_fx_settings(px, py)
            } else {
                base
            }
        } else if let Some(effect) = self.effects_edit {
            let base = self.layout.hit(self.mode, px, py);
            if matches!(
                base,
                Hit::Nav(_) | Hit::NavBack | Hit::Power | Hit::HomeTile(_)
            ) {
                base
            } else if self.layout.content.contains(px, py) {
                let n = Self::effect_detail_params(effect).len();
                self.layout.hit_effects_edit(px, py, n)
            } else {
                base
            }
        } else if let Some(kind) = self.kaoss_picker {
            let base = self.layout.hit(self.mode, px, py);
            match base {
                Hit::KaossProg
                | Hit::KaossFav(_)
                | Hit::KaossScale
                | Hit::KaossKey
                | Hit::KaossOct
                | Hit::KaossOctUp
                | Hit::KaossOctDown
                | Hit::KaossHold
                | Hit::KaossFxHold
                | Hit::KaossPunchLink
                | Hit::KaossGate
                | Hit::KaossBpm
                | Hit::KaossBpmUp
                | Hit::KaossBpmDown
                | Hit::KaossBpmUp5
                | Hit::KaossBpmDown5
                | Hit::KaossFull
                | Hit::KaossShowAll
                | Hit::KaossChannel
                | Hit::KaossSettings
                | Hit::KaossWipeFx
                | Hit::KaossFxDest(_)
                | Hit::KaossViz
                | Hit::KaossOut
                | Hit::Drum { .. }
                | Hit::Division(_)
                | Hit::Nav(_)
                | Hit::NavBack
                | Hit::Power => base,
                _ => {
                    if matches!(kind, KaossPicker::Program) {
                        if let Some(action) = self.layout.hit_kaoss_prog_actions(px, py) {
                            action
                        } else if let Some(filter_hit) = self.layout.hit_kaoss_prog_filter(px, py) {
                            filter_hit
                        } else if self.layout.kaoss.contains(px, py) {
                            Hit::ScrollArea(ScrollKind::KaossPicker)
                        } else {
                            base
                        }
                    } else if self.layout.kaoss.contains(px, py) {
                        Hit::ScrollArea(ScrollKind::KaossPicker)
                    } else {
                        base
                    }
                }
            }
        } else if self.power_menu_open {
            // The menu is painted over the current page. Do not let that page
            // (home tiles, especially) steal Shut down / Screen off.
            self.layout.hit_power_menu(px, py)
        } else if self.midi_panel_open {
            let base = self.layout.hit(self.mode, px, py);
            if matches!(
                base,
                Hit::Nav(_) | Hit::NavBack | Hit::Power | Hit::HomeTile(_) | Hit::SeqRec
            ) {
                base
            } else {
                self.layout.hit_midi_panel(px, py)
            }
        } else if self.update_panel_open {
            let base = self.layout.hit(self.mode, px, py);
            if matches!(
                base,
                Hit::Nav(_) | Hit::NavBack | Hit::Power | Hit::HomeTile(_) | Hit::SeqRec
            ) {
                base
            } else {
                self.layout.hit_update_panel(px, py)
            }
        } else if self.wifi_kb_open {
            let base = self.layout.hit(self.mode, px, py);
            if matches!(
                base,
                Hit::Nav(_) | Hit::NavBack | Hit::Power | Hit::HomeTile(_) | Hit::SeqRec
            ) {
                base
            } else {
                self.layout
                    .hit_wifi_keyboard(px, py, self.wifi_kb_sym, self.wifi_kb_shift)
            }
        } else if self.wifi_panel_open {
            let base = self.layout.hit(self.mode, px, py);
            if matches!(
                base,
                Hit::Nav(_) | Hit::NavBack | Hit::Power | Hit::HomeTile(_) | Hit::SeqRec
            ) {
                base
            } else {
                self.layout.hit_wifi_panel(px, py)
            }
        } else if self.mode == UiMode::Pads && self.pad_name_open {
            let base = self.layout.hit(self.mode, px, py);
            if matches!(
                base,
                Hit::Nav(_) | Hit::NavBack | Hit::Power | Hit::HomeTile(_)
            ) {
                base
            } else {
                // Reuse the FM name keyboard geometry for pad naming.
                match self.layout.hit_fm_name(px, py) {
                    Hit::FmNameOk => Hit::PadsNameOk,
                    Hit::FmNameCancel => Hit::PadsNameCancel,
                    Hit::FmNameKey(index) => Hit::PadsNameKey(index),
                    other => other,
                }
            }
        } else if self.mode == UiMode::Fm && (self.fm_patches_open || self.fm_name_open) {
            let base = self.layout.hit(self.mode, px, py);
            if matches!(
                base,
                Hit::Nav(_) | Hit::NavBack | Hit::Power | Hit::HomeTile(_)
            ) {
                base
            } else if self.fm_name_open {
                self.layout.hit_fm_name(px, py)
            } else {
                self.layout.hit_fm_patches(
                    px,
                    py,
                    jambox_core::FM_RECIPE_COUNT + self.fm_patches.len(),
                    self.fm_patch_scroll,
                )
            }
        } else if self.mode == UiMode::Synth && (self.synth_pick_a.is_some() || self.synth_vib_open)
        {
            self.layout
                .hit_synth_overlay(px, py, self.synth_vib_open, self.synth_pick_a.is_some())
        } else if self.mode == UiMode::Drums && self.kit_edit_open {
            let base = self.layout.hit(self.mode, px, py);
            if matches!(
                base,
                Hit::Nav(_) | Hit::NavBack | Hit::Power | Hit::HomeTile(_)
            ) {
                base
            } else {
                self.layout.hit_kit_edit(px, py)
            }
        } else if self.mode == UiMode::Drums && self.kit_repeat_open {
            let base = self.layout.hit(self.mode, px, py);
            if matches!(
                base,
                Hit::Nav(_) | Hit::NavBack | Hit::Power | Hit::HomeTile(_)
            ) {
                base
            } else {
                self.layout.hit_kit_repeat(px, py)
            }
        } else if self.mode == UiMode::Home && self.layout.content.contains(px, py) {
            // EDIT + tiles go through the scroll engine so a drag on chrome or a
            // tile can scroll; a stationary release still taps. Editor mode keeps
            // tile reorder as a dedicated drag surface.
            if self.home_edit {
                let grid = self.home_grid();
                let edit = self.layout.home_edit_btn(self.home_scroll);
                if edit.intersects(self.layout.content) && edit.contains(px, py) {
                    Hit::ScrollArea(ScrollKind::Home)
                } else if let Some(index) = grid.index_at(px, py, self.home_scroll) {
                    Hit::HomeTileReorder(index)
                } else {
                    Hit::ScrollArea(ScrollKind::Home)
                }
            } else {
                Hit::ScrollArea(ScrollKind::Home)
            }
        } else if self.mode == UiMode::Wave {
            if self.layout.nav.contains(px, py) {
                self.layout.hit(self.mode, px, py)
            } else {
                crate::wave_viz::hit(self.layout.content, px, py, self.wave_setup)
            }
        } else if self.mode == UiMode::Songs && self.song_viz_open {
            Layout::hit_song_viz(px, py)
        } else if self.mode == UiMode::Dj && self.dj.picker.is_some() {
            self.layout.hit_dj_picker(px, py)
        } else if self.mode == UiMode::Log {
            let log_top = crate::layout::HUD_H + 70;
            let log_bottom = log_top + 18 * 10;
            if py >= log_top && py < log_bottom {
                Hit::ScrollArea(ScrollKind::Log)
            } else {
                self.layout.hit(self.mode, px, py)
            }
        } else if self.mode == UiMode::Chords && self.chords_overlay.is_some() {
            self.hit_chords_overlay(px, py)
        } else if self.mode == UiMode::Seq {
            self.layout
                .hit_seq(px, py, self.seq.backbone_grid_allowed())
        } else {
            self.layout.hit(self.mode, px, py)
        };
        let hit = self.filter_hit(hit);

        match hit {
            Hit::NavBack => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nav_back(outbox);
            }
            Hit::Nav(mode) => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                self.close_power_menu(false);
                self.push_nav_history(mode);
                self.switch_mode(mode, outbox);
            }
            Hit::HomeTile(mode) => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                self.push_nav_history(mode);
                self.switch_mode(mode, outbox);
            }
            Hit::HomeEdit => {
                self.tap_ui(slot, id, gesture, px, py);
                self.home_edit = !self.home_edit;
                self.status_line = if self.home_edit {
                    "drag tiles — top = first".into()
                } else {
                    "home layout saved".into()
                };
                if !self.home_edit {
                    self.mark_dirty();
                }
            }
            Hit::HomeTileReorder(index) => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::HomeTileDrag {
                        index,
                        start_px: px,
                        start_py: py,
                        dragging: false,
                    },
                    gate_on: false,
                };
            }
            Hit::Power => {
                self.tap_ui(slot, id, gesture, px, py);
                if self.power_menu_open {
                    self.close_power_menu(true);
                } else {
                    self.open_power_menu();
                }
            }
            Hit::PowerShutdown => {
                self.tap_ui(slot, id, gesture, px, py);
                self.run_pi_power("poweroff", outbox);
            }
            Hit::PowerReboot => {
                self.tap_ui(slot, id, gesture, px, py);
                self.run_pi_power("reboot", outbox);
            }
            Hit::PowerScreenOff => {
                self.tap_ui(slot, id, gesture, px, py);
                self.close_power_menu(true);
                self.show_screensaver();
                self.status_line = "screen off — tap to wake".into();
            }
            Hit::PowerBlankCycle => {
                self.tap_ui(slot, id, gesture, px, py);
                self.screensaver.timeout_sec =
                    screensaver::next_timeout_preset(self.screensaver.timeout_sec);
                self.screensaver.poke();
                let label = screensaver::timeout_label_dynamic(self.screensaver.timeout_sec);
                self.status_line = format!("burn-in guard → {label}");
                self.push_log(self.status_line.clone());
                self.mark_dirty();
            }
            Hit::Kaoss { x, y } => {
                // Linked Punch strip owns the right edge so notes stay on the
                // play surface — pad = instrument, Punch = rack.
                if let Some(index) = self.kaoss_punch_link {
                    if self.layout.in_kaoss_punch_strip(px, py) {
                        self.fingers[slot] = Finger {
                            active: true,
                            id,
                            gesture,
                            x,
                            y,
                            px,
                            py,
                            surface: Surface::KaossPunchStrip { index },
                            gate_on: false,
                        };
                        self.begin_kaoss_punch_strip(index, py, outbox);
                        return;
                    }
                } else if self.kaoss_prog_slider_active()
                    && self.layout.in_kaoss_punch_strip(px, py)
                {
                    self.fingers[slot] = Finger {
                        active: true,
                        id,
                        gesture,
                        x,
                        y,
                        px,
                        py,
                        surface: Surface::KaossProgSlider,
                        gate_on: false,
                    };
                    self.begin_kaoss_prog_slider(py, outbox);
                    return;
                }
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x,
                    y,
                    px,
                    py,
                    surface: Surface::Kaoss,
                    gate_on: false,
                };
                self.watch_kaoss_full_exit(py, true);
                self.begin_kaoss_touch(gesture, x, y, outbox);
            }
            Hit::KaossPunchLink => {
                self.tap_ui(slot, id, gesture, px, py);
                self.cycle_kaoss_punch_link();
            }
            Hit::Drum { index, note } => {
                if self.mode == UiMode::Drums {
                    self.kit_selected = index;
                    self.kit_all_drums = false;
                    if self.kit_edit_open {
                        self.kit_wave_dirty = true;
                    }
                }
                let repeating = self.begin_screen_drum(note, gesture, outbox);
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::Drum {
                        note,
                        repeat: repeating,
                    },
                    gate_on: false,
                };
            }
            Hit::KitRepeatLock => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_drum_repeat_lock(outbox);
            }
            Hit::KitNoteRepeat => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_kit_repeat();
            }
            Hit::Division(index) => {
                self.apply_drum_repeat(RepeatDivisionChoice::from_index(index), outbox);
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
            }
            Hit::PhrasePad(index) => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::Phrase { slot: index },
                    gate_on: false,
                };
                if self.seq_to_pad_armed {
                    self.finish_seq_to_pad(index, outbox);
                } else if self.pads_edit && self.pads_clear_armed {
                    self.clear_phrase(index, outbox);
                } else if self.pads_edit && self.pads_mode_armed {
                    self.pads_selected = index;
                    self.pads_mode_armed = false;
                    self.toggle_phrase_trig(outbox);
                } else if self.pads_edit && self.pads_recording.is_some() {
                    let slot = self.pads_recording.unwrap_or(index);
                    self.status_line = format!("{} recording…", phrases::pad_label(slot));
                } else if self.pads_edit {
                    self.pads_selected = index;
                    self.status_line = format!(
                        "{} · {} · gain {:.1}",
                        phrases::pad_label(index),
                        if self.phrases[index].empty {
                            "empty"
                        } else if self.phrases[index].loop_mode {
                            "LOOP"
                        } else {
                            "1SHOT"
                        },
                        self.phrases[index].gain
                    );
                } else {
                    self.toggle_phrase(index, outbox);
                }
            }
            Hit::PadsPlayView => {
                self.tap_ui(slot, id, gesture, px, py);
                self.pads_edit = false;
                self.pads_clear_armed = false;
                self.pads_mode_armed = false;
                self.hide_pads_edit_chrome();
                self.status_line = "pads PLAY".into();
            }
            Hit::PadsEditView => {
                self.tap_ui(slot, id, gesture, px, py);
                self.pads_edit = true;
                self.show_pads_edit_chrome();
                self.status_line = "pads EDIT — CLEAR/MODE/REC/VOL, or TRIG for loop/1shot".into();
            }
            Hit::PadsClearArm => {
                self.tap_ui(slot, id, gesture, px, py);
                if !self.pads_edit {
                    self.status_line = "switch to EDIT first".into();
                } else {
                    self.pads_clear_armed = !self.pads_clear_armed;
                    self.pads_mode_armed = false;
                    self.status_line = if self.pads_clear_armed {
                        "CLEAR armed — tap a pad".into()
                    } else {
                        "CLEAR disarmed".into()
                    };
                }
            }
            Hit::PadsTrig => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_phrase_trig(outbox);
            }
            Hit::PadsModeArm => {
                self.tap_ui(slot, id, gesture, px, py);
                if !self.pads_edit {
                    self.status_line = "switch to EDIT first".into();
                } else {
                    self.pads_mode_armed = !self.pads_mode_armed;
                    self.pads_clear_armed = false;
                    self.status_line = if self.pads_mode_armed {
                        "MODE armed — tap pad to toggle LOOP/1SHOT".into()
                    } else {
                        "MODE disarmed".into()
                    };
                }
            }
            Hit::PadsRec => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_pad_record(outbox);
            }
            Hit::PadsVolUp => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_pad_gain(phrases::PHRASE_GAIN_STEP, outbox);
            }
            Hit::PadsVolDown => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_pad_gain(-phrases::PHRASE_GAIN_STEP, outbox);
            }
            Hit::PadsVoice => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_pads_voice(outbox);
            }
            Hit::PadsName => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_pad_name();
            }
            Hit::PadsNameOk => {
                self.tap_ui(slot, id, gesture, px, py);
                self.commit_pad_name();
            }
            Hit::PadsNameCancel => {
                self.tap_ui(slot, id, gesture, px, py);
                self.pad_name_open = false;
                let index = self.pads_selected.min(15);
                self.status_line = phrases::pad_title(index, &self.phrases[index]);
                self.mark_dirty();
            }
            Hit::PadsNameKey(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.type_pad_name(index);
            }
            Hit::PadsChannel => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_settings_picker(SettingsPicker::PadsChannel);
            }
            Hit::PadsSynth => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_pads_local_synth();
            }
            Hit::ClipQuantize => {
                self.tap_ui(slot, id, gesture, px, py);
                self.clip_quantize = self.clip_quantize.cycle();
                self.status_line = format!(
                    "clips lock to {}",
                    match self.clip_quantize {
                        ClipQuantize::Off => "now",
                        ClipQuantize::Beat => "the next beat",
                        ClipQuantize::Bar => "the next bar",
                    }
                );
                self.mark_dirty();
            }
            Hit::PadsOut => {
                self.tap_ui(slot, id, gesture, px, py);
                self.pads_out = self.pads_out.cycle();
                outbox.emit_mode("clips", self.pads_out.wire());
                self.status_line = self.pads_out.label().into();
                self.push_log(format!("pads {}", self.pads_out.label()));
                self.mark_dirty();
            }
            Hit::StopAllClips => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                outbox.stop_all_clips();
                self.phrase_playing = [false; 16];
                self.status_line = "stop all clips".into();
            }
            Hit::SynthWaveA => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_synth_pick(true);
            }
            Hit::SynthWaveB => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_synth_pick(false);
            }
            Hit::SynthSwap => {
                self.tap_ui(slot, id, gesture, px, py);
                self.swap_morph_pair(outbox);
            }
            Hit::SynthSaveAs => {
                self.tap_ui(slot, id, gesture, px, py);
                self.save_voice_as(outbox);
            }
            Hit::SynthVib => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_vib_menu();
            }
            Hit::SynthOctDown => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_synth_octave(-1);
            }
            Hit::SynthOctUp => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_synth_octave(1);
            }
            Hit::ScopeMode => {
                self.tap_ui(slot, id, gesture, px, py);
                self.scope_live = !self.scope_live;
            }
            Hit::SynthVibAlways => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_vibrato_always(outbox);
            }
            Hit::SynthVibDepthUp => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_vibrato_depth(0.10, outbox);
            }
            Hit::SynthVibDepthDown => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_vibrato_depth(-0.10, outbox);
            }
            Hit::SynthVibRateUp => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_vibrato_rate(0.5, outbox);
            }
            Hit::SynthVibRateDown => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_vibrato_rate(-0.5, outbox);
            }
            Hit::DrumMacro(index) | Hit::KitSlider(index) => {
                // Lock the edit target at grab time so a later pad hit (or
                // kit_selected change) cannot retarget the same finger onto
                // kick and leave snare's LEVEL looking "lost".
                let drum = if self.kit_all_drums {
                    None
                } else {
                    Some(self.selected_drum_model().index() as u8)
                };
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::KitSlider { index, drum },
                    gate_on: false,
                };
                self.apply_kit_slider(index, py, false, drum, outbox);
            }
            Hit::KitWave => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kit_repeat_open = false;
                self.open_kit_edit();
            }
            Hit::KitPlay => {
                self.tap_ui(slot, id, gesture, px, py);
                self.audition_selected_drum(outbox);
            }
            Hit::KitAllDrums => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kit_all_drums = true;
                self.drum_group_macros = self.edit_source_macros();
                self.fx_target = FxEditTarget::DrumGroup;
                if self.kit_edit_open {
                    self.kit_wave_dirty = true;
                }
                self.status_line = "ALL DRUMS — sliders reshape the whole kit".into();
                self.mark_dirty();
            }
            Hit::ScrollArea(kind) => {
                self.scroll_coast = None;
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::ScrollDrag(ScrollGesture::begin(
                        kind,
                        px,
                        py,
                        self.scroll_offset(kind),
                    )),
                    gate_on: false,
                };
            }
            Hit::SynthPickDone => {
                self.tap_ui(slot, id, gesture, px, py);
                self.synth_pick_a = None;
                self.synth_vib_open = false;
                self.status_line.clear();
            }
            Hit::SynthSlider(index) => {
                let now = Instant::now();
                let double = matches!(
                    self.synth_slider_tap,
                    Some((prev, at))
                        if prev == index && now.duration_since(at) <= Self::SLIDER_DOUBLE_TAP
                );
                if double {
                    self.synth_slider_tap = None;
                    self.tap_ui(slot, id, gesture, px, py);
                    let neutral = Self::synth_slider_neutral(index);
                    self.set_synth_slider_unit(index, neutral, false, outbox);
                } else {
                    self.synth_slider_tap = Some((index, now));
                    self.fingers[slot] = Finger {
                        active: true,
                        id,
                        gesture,
                        x: 0.0,
                        y: 0.0,
                        px,
                        py,
                        surface: Surface::SynthSlider { index },
                        gate_on: false,
                    };
                    self.apply_synth_slider(index, px, py, false, outbox);
                }
            }
            Hit::FmRecipe(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.select_fm_recipe(index, outbox);
            }
            Hit::FmPatches => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_fm_patches();
            }
            Hit::FmPatchDone => {
                self.tap_ui(slot, id, gesture, px, py);
                self.fm_patches_open = false;
                self.status_line = self.fm_patch_name.clone();
                self.mark_dirty();
            }
            Hit::FmPatchDelete => {
                self.tap_ui(slot, id, gesture, px, py);
                self.delete_selected_fm_patch(outbox);
            }
            Hit::FmGraphBg => {
                self.tap_ui(slot, id, gesture, px, py);
                if let Some((from, to)) = self.layout.fm_link_hit(px, py, &self.fm_matrix) {
                    self.erase_fm_link(from, to, outbox);
                } else {
                    self.status_line = "tap a wire to erase · CLEAR all".into();
                    self.mark_dirty();
                }
            }
            Hit::FmNameOk => {
                self.tap_ui(slot, id, gesture, px, py);
                self.commit_fm_name();
            }
            Hit::FmNameCancel => {
                self.tap_ui(slot, id, gesture, px, py);
                self.fm_name_open = false;
                self.status_line = self.fm_patch_name.clone();
                self.mark_dirty();
            }
            Hit::FmNameKey(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.type_fm_name(index);
            }
            Hit::FmOp(index) => {
                // Feedback rings sit inside the op hit pad. Treat a tap on the
                // halo as erase so self-loops are deletable without CLEAR/redraw.
                let feedback = self.fm_matrix[index][index];
                if self.layout.fm_on_feedback_ring(px, py, index, feedback) {
                    self.tap_ui(slot, id, gesture, px, py);
                    self.erase_fm_link(index, index, outbox);
                } else {
                    self.fingers[slot] = Finger {
                        active: true,
                        id,
                        gesture,
                        x: 0.0,
                        y: 0.0,
                        px,
                        py,
                        surface: Surface::FmGraph { from: index },
                        gate_on: false,
                    };
                }
            }
            Hit::FmClear => {
                self.tap_ui(slot, id, gesture, px, py);
                self.clear_fm_links(outbox);
            }
            Hit::FmUndo => {
                self.tap_ui(slot, id, gesture, px, py);
                self.undo_fm(outbox);
            }
            Hit::FmSave => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_fm_name();
            }
            Hit::FmMono => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_fm_mono(outbox);
            }
            Hit::EngMono => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_acid_mono(outbox);
            }
            Hit::FmUser => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_fm_patches();
            }
            Hit::FmSlider(index) => {
                let now = Instant::now();
                let double = matches!(
                    self.fm_slider_tap,
                    Some((prev, at)) if prev == index && now.duration_since(at) <= Self::SLIDER_DOUBLE_TAP
                );
                if double {
                    self.fm_slider_tap = None;
                    self.tap_ui(slot, id, gesture, px, py);
                    self.set_fm_slider_unit(index, 0.0, outbox);
                } else {
                    self.fm_slider_tap = Some((index, now));
                    self.fingers[slot] = Finger {
                        active: true,
                        id,
                        gesture,
                        x: 0.0,
                        y: 0.0,
                        px,
                        py,
                        surface: Surface::FmSlider { index },
                        gate_on: false,
                    };
                    self.apply_fm_slider(index, py, outbox);
                }
            }
            Hit::BrPreset(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.select_br_preset(index, outbox);
            }
            Hit::BrPage(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.br_page = index % Layout::BR_PAGE_COUNT;
                self.status_line = jambox_core::BR_PAGE_LABELS[self.br_page].into();
                self.mark_dirty();
            }
            Hit::BrSlider(index) => {
                let now = Instant::now();
                let double = matches!(
                    self.br_slider_tap,
                    Some((prev, at)) if prev == index && now.duration_since(at) <= Self::SLIDER_DOUBLE_TAP
                );
                if double {
                    self.br_slider_tap = None;
                    self.tap_ui(slot, id, gesture, px, py);
                    self.set_br_slider_unit(index, self.br_slider_default(index), outbox);
                } else {
                    self.br_slider_tap = Some((index, now));
                    self.fingers[slot] = Finger {
                        active: true,
                        id,
                        gesture,
                        x: 0.0,
                        y: 0.0,
                        px,
                        py,
                        surface: Surface::BrSlider { index },
                        gate_on: false,
                    };
                    self.apply_br_slider(index, px, py, outbox);
                }
            }
            Hit::EngPrev => {
                self.tap_ui(slot, id, gesture, px, py);
                self.eng_step_engine(-1, outbox);
                self.mark_dirty();
            }
            Hit::EngNext => {
                self.tap_ui(slot, id, gesture, px, py);
                self.eng_step_engine(1, outbox);
                self.mark_dirty();
            }
            Hit::EngSlider(index) => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::EngSlider { index },
                    gate_on: false,
                };
                self.apply_eng_slider(index, px, py, outbox);
            }
            Hit::SpaceSlider(index) => {
                let now = Instant::now();
                let double = matches!(
                    self.space_slider_tap,
                    Some((prev, at)) if prev == index && now.duration_since(at) <= Self::SLIDER_DOUBLE_TAP
                );
                if double {
                    self.space_slider_tap = None;
                    self.tap_ui(slot, id, gesture, px, py);
                    self.set_space_slider_unit(index, Self::space_slider_default(index), outbox);
                } else {
                    self.space_slider_tap = Some((index, now));
                    self.fingers[slot] = Finger {
                        active: true,
                        id,
                        gesture,
                        x: 0.0,
                        y: 0.0,
                        px,
                        py,
                        surface: Surface::SpaceSlider { index },
                        gate_on: false,
                    };
                    self.apply_space_slider(index, px, py, outbox);
                }
            }
            Hit::SpacePad => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::SpacePad,
                    gate_on: false,
                };
                self.apply_space_pad(px, py, outbox);
            }
            Hit::SynthKey { note } => {
                if self.hardware_keybed_connected() {
                    return;
                }
                let note = self.transpose_synth_key(note);
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::SynthKey { note },
                    gate_on: false,
                };
                // Two fingers on the same key share one MIDI note — only the
                // first contact sounds it; later ones just claim ownership.
                if !self.synth_note_held_elsewhere(slot, note) {
                    outbox.note_on(0, note, 110);
                    if self.mode != UiMode::Arp {
                        self.seq.push_note(true, 0, note, 110);
                        self.push_pad_rec(true, 0, note, 110);
                    }
                }
            }
            Hit::KaossProg => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_kaoss_picker(KaossPicker::Program);
            }
            Hit::KaossFav(slot_i) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.tap_kaoss_fav(slot_i as usize, outbox);
            }
            Hit::KaossScale => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_kaoss_picker(KaossPicker::Scale);
            }
            Hit::KaossKey => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_kaoss_picker(KaossPicker::Key);
            }
            Hit::KaossOct => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_kaoss_picker(KaossPicker::Octave);
            }
            Hit::KaossOctDown => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_kaoss_root_octave(-1, outbox);
            }
            Hit::KaossOctUp => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_kaoss_root_octave(1, outbox);
            }
            Hit::KaossHold => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_kaoss_hold(outbox);
            }
            Hit::KaossFxHold => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_kaoss_fx_hold(outbox);
            }
            Hit::KaossGate => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_kaoss_picker(KaossPicker::Gate);
            }
            Hit::KaossBpmUp => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_kaoss_bpm(1.0, outbox);
            }
            Hit::KaossBpmDown => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_kaoss_bpm(-1.0, outbox);
            }
            Hit::KaossBpmUp5 => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_kaoss_bpm(5.0, outbox);
            }
            Hit::KaossBpmDown5 => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_kaoss_bpm(-5.0, outbox);
            }
            Hit::KaossBpmUp10 => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_kaoss_bpm(10.0, outbox);
            }
            Hit::KaossBpmDown10 => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_kaoss_bpm(-10.0, outbox);
            }
            Hit::KaossBpm => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_kaoss_bpm();
            }
            Hit::KaossBpmValue => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_kaoss_bpm_numpad();
            }
            Hit::KaossBpmDone => {
                self.tap_ui(slot, id, gesture, px, py);
                self.close_kaoss_bpm();
            }
            Hit::KaossBpmDigit(digit) => {
                self.tap_ui(slot, id, gesture, px, py);
                if self.kaoss_bpm_digits.len() < 3 {
                    self.kaoss_bpm_digits.push(char::from(b'0' + digit));
                    self.mark_dirty();
                }
            }
            Hit::KaossBpmBackspace => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_bpm_digits.pop();
                self.mark_dirty();
            }
            Hit::KaossBpmOk => {
                self.tap_ui(slot, id, gesture, px, py);
                self.apply_kaoss_bpm_entry(outbox);
            }
            Hit::KaossBpmCancel => {
                self.tap_ui(slot, id, gesture, px, py);
                self.close_kaoss_bpm_numpad();
            }
            Hit::KaossFull => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_picker = None;
                self.sync_kaoss_prog_favs_layout();
                if self.kaoss_full {
                    self.leave_kaoss_full();
                } else {
                    self.kaoss_full = true;
                    self.kaoss_full_exit_since = None;
                    self.layout.apply_kaoss_full(true);
                    self.status_line = "hold bottom edge to exit".into();
                    self.mark_dirty();
                }
            }
            Hit::KaossShowAll => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_show_all = !self.kaoss_show_all;
                self.status_line = if self.kaoss_show_all {
                    "SHOW ALL programs".into()
                } else {
                    "starter programs".into()
                };
                self.mark_dirty();
            }
            Hit::KaossSettings => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_kaoss_settings();
            }
            Hit::KaossViz | Hit::KaossVizCells => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_viz_style = crate::kaoss_viz::KaossVizStyle::Cells;
                self.status_line = format!(
                    "PAD VIZ: CELLS · {}",
                    crate::kaoss_viz::pad_color_label(self.kaoss_mono_color)
                );
                self.mark_dirty();
            }
            Hit::KaossVizGlow => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_viz_style = crate::kaoss_viz::KaossVizStyle::Glow;
                self.status_line = format!(
                    "PAD VIZ: GLOW · {}",
                    crate::kaoss_viz::pad_color_label(self.kaoss_mono_color)
                );
                self.mark_dirty();
            }
            Hit::KaossColor => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_kaoss_color_picker();
            }
            Hit::KaossColorPick(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_mono_color = index % crate::kaoss_viz::pad_color_count();
                self.status_line = format!(
                    "PAD COLOR → {}",
                    crate::kaoss_viz::pad_color_label(self.kaoss_mono_color)
                );
                self.mark_dirty();
            }
            Hit::KaossColorDone => {
                self.tap_ui(slot, id, gesture, px, py);
                self.close_kaoss_color_picker();
            }
            Hit::KaossAxes => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_show_axis_labels = !self.kaoss_show_axis_labels;
                self.status_line = if self.kaoss_show_axis_labels {
                    "axis labels ON".into()
                } else {
                    "axis labels OFF".into()
                };
                self.mark_dirty();
            }
            Hit::KaossGridLines => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_show_grid_lines = !self.kaoss_show_grid_lines;
                self.status_line = if self.kaoss_show_grid_lines {
                    "grid lines ON".into()
                } else {
                    "grid lines OFF".into()
                };
                self.mark_dirty();
            }
            Hit::KaossGridWidthUp => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_grid_width = (self.kaoss_grid_width + 1).clamp(1, 6);
                self.status_line = format!("grid {} px", self.kaoss_grid_width);
                self.mark_dirty();
            }
            Hit::KaossGridWidthDown => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_grid_width = (self.kaoss_grid_width - 1).clamp(1, 6);
                self.status_line = format!("grid {} px", self.kaoss_grid_width);
                self.mark_dirty();
            }
            Hit::KaossWipeFx => {
                self.tap_ui(slot, id, gesture, px, py);
                self.wipe_kaoss_fx(outbox);
            }
            Hit::KaossFxDest(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_fx_target =
                    session::KaossFxTarget::ALL[index as usize % session::KaossFxTarget::ALL.len()];
                self.status_line = format!("kaoss FX → {}", self.kaoss_fx_target.label());
                self.mark_dirty();
            }
            Hit::KaossChannel => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_channel = (self.kaoss_channel + 1) & 0x0f;
                self.status_line = format!("kaoss CH {}", self.kaoss_channel + 1);
                self.mark_dirty();
            }
            Hit::KaossChannelPick(ch) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_channel = ch.min(15);
                self.status_line = format!("kaoss CH {}", self.kaoss_channel + 1);
                self.mark_dirty();
            }
            Hit::KaossOut => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_out = self.kaoss_out.cycle();
                outbox.emit_mode("kaoss", self.kaoss_out.wire());
                self.status_line = self.kaoss_out.label().into();
                self.push_log(format!("kaoss {}", self.kaoss_out.label()));
                self.mark_dirty();
            }
            Hit::KaossOutPick(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_out = OutMode::ALL[index % OutMode::ALL.len()];
                outbox.emit_mode("kaoss", self.kaoss_out.wire());
                self.status_line = self.kaoss_out.label().into();
                self.push_log(format!("kaoss {}", self.kaoss_out.label()));
                self.mark_dirty();
            }
            Hit::KaossPicker(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.apply_kaoss_picker(index, outbox);
            }
            Hit::KaossProgFilter(filter) => {
                self.tap_ui(slot, id, gesture, px, py);
                if self.kaoss_prog_filter != filter {
                    self.kaoss_prog_filter = filter;
                    self.kaoss_picker_scroll = 0;
                    self.status_line = format!("programs · {}", filter.label());
                    self.mark_dirty();
                }
            }
            Hit::KaossProgNew => {
                self.tap_ui(slot, id, gesture, px, py);
                if self.user_kaoss_programs.len() >= kaoss_ui::KAOSS_USER_PROGRAM_MAX {
                    self.status_line = "program list is full".into();
                    self.mark_dirty();
                } else {
                    self.open_kaoss_prog_editor(None);
                }
            }
            Hit::KaossProgEdit => {
                self.tap_ui(slot, id, gesture, px, py);
                match self.active_kaoss_ref() {
                    kaoss_ui::ActiveKaossRef::User(i) => self.open_kaoss_prog_editor(Some(i)),
                    kaoss_ui::ActiveKaossRef::Builtin(_) => {
                        self.status_line = "pick a user program to EDIT".into();
                        self.mark_dirty();
                    }
                }
            }
            Hit::KaossNameKey(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.type_kaoss_prog_name(index);
            }
            Hit::KaossNameOk => {
                self.tap_ui(slot, id, gesture, px, py);
                self.close_kaoss_prog_name(true);
            }
            Hit::KaossNameCancel => {
                self.tap_ui(slot, id, gesture, px, py);
                self.close_kaoss_prog_name(false);
            }
            Hit::KaossPickerClose => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_picker = None;
                self.sync_kaoss_prog_favs_layout();
            }
            Hit::SeqRec => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                let action = self.seq.toggle_record();
                self.apply_seq_action(action, outbox);
            }
            Hit::SeqPlay => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                let action = self.seq.toggle_play();
                self.apply_seq_action(action, outbox);
                self.status_line = self.seq.status.clone();
                self.mark_dirty();
            }
            Hit::SeqKeep => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                let action = self.seq.keep();
                self.apply_seq_action(action, outbox);
            }
            Hit::SeqDrop => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                let action = self.seq.drop();
                self.apply_seq_action(action, outbox);
            }
            Hit::SeqUndo => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                let action = self.seq.undo();
                self.apply_seq_action(action, outbox);
            }
            Hit::SeqLenDouble => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                let action = self.seq.double_len();
                self.apply_seq_action(action, outbox);
            }
            Hit::SeqLenHalve => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                let action = self.seq.halve_len();
                self.apply_seq_action(action, outbox);
            }
            Hit::SeqExtend => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                self.seq.toggle_extend();
                self.status_line = self.seq.status.clone();
            }
            Hit::SeqCue => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                let action = self.seq.toggle_cue_beep();
                self.apply_seq_action(action, outbox);
                self.mark_dirty();
            }
            Hit::SeqRecSource(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                let source = crate::seq::SeqRecordSource::ALL
                    [index as usize % crate::seq::SeqRecordSource::ALL.len()];
                if self.seq.record_source != source {
                    self.seq.record_source = source;
                    self.status_line = source.status_line().into();
                    self.mark_dirty();
                }
            }
            Hit::SeqStop => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                let action = self.seq.stop_all();
                self.apply_seq_action(action, outbox);
            }
            Hit::SeqClear => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                let action = self.seq.clear();
                self.apply_seq_action(action, outbox);
            }
            Hit::SeqBpmUp => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                self.seq.nudge_bpm(1.0);
                outbox.tempo(self.seq.bpm);
                self.bpm = self.seq.bpm;
                self.status_line = self.seq.status.clone();
                self.mark_dirty();
            }
            Hit::SeqBpmDown => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                self.seq.nudge_bpm(-1.0);
                outbox.tempo(self.seq.bpm);
                self.bpm = self.seq.bpm;
                self.status_line = self.seq.status.clone();
                self.mark_dirty();
            }
            Hit::SeqBackboneGridMode => {
                self.tap_ui(slot, id, gesture, px, py);
                if self.mode == UiMode::SeqGrid {
                    self.nav_back(outbox);
                } else if self.seq.backbone_grid_allowed() {
                    self.push_nav_history(UiMode::SeqGrid);
                    self.switch_mode(UiMode::SeqGrid, outbox);
                    self.status_line =
                        "BACKBONE GRID — tap cells · PLAY/STOP · DONE or ← BACK".into();
                } else {
                    self.status_line = "GRID needs a locked backbone".into();
                }
                self.mark_dirty();
            }
            Hit::SeqBackboneGrid { step, model: row } => {
                let profile = &self.controller_profile;
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                if self.mode != UiMode::SeqGrid {
                    self.status_line = "open GRID first".into();
                    self.mark_dirty();
                    return;
                }
                let row = row.min(self.seq.backbone_grid_row_models().len().saturating_sub(1));
                let action = self.seq.toggle_backbone_grid_cell(step, row, profile);
                self.apply_seq_action(action, outbox);
                self.status_line = self.seq.status.clone();
                self.mark_dirty();
            }
            Hit::SeqToPad => {
                self.tap_ui(slot, id, gesture, px, py);
                self.arm_seq_to_pad(outbox);
            }
            Hit::SeqAllOff => {
                self.tap_ui(slot, id, gesture, px, py);
                self.disable_arp(outbox);
                outbox.all_notes_off();
                outbox.stop_all_clips();
                self.phrase_playing = [false; 16];
                self.status_line = "all off".into();
            }
            Hit::PresetSlot(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.preset_selected = index;
                let dir = presets::presets_dir_from_env();
                self.preset_occupied = presets::list_occupied(&dir);
                if self.preset_occupied[index] {
                    self.load_preset(index, outbox);
                } else {
                    self.status_line = format!("slot {} empty — SAVE first", index + 1);
                }
            }
            Hit::PresetSave => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                self.save_preset(self.preset_selected);
            }
            Hit::PresetLoad => {
                self.tap_ui(slot, id, gesture, px, py);
                self.load_preset(self.preset_selected, outbox);
            }
            Hit::PresetDelete => {
                self.tap_ui(slot, id, gesture, px, py);
                self.delete_preset(self.preset_selected);
            }
            Hit::PresetFactory => {
                self.tap_ui(slot, id, gesture, px, py);
                self.factory_reset_synth(outbox);
            }
            Hit::LibraryBtn(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.fire_library_button(index, outbox);
            }
            Hit::Browser(hit) => {
                self.on_browser_hit(hit, slot, id, gesture, px, py, outbox);
            }
            Hit::DjPad(index) if self.dj.picker.is_some() => {
                self.tap_ui(slot, id, gesture, px, py);
                self.dj.flash_pad(index);
                if let Some(action) = crate::dj::BrowseAction::for_cell(index) {
                    self.dj_browse(action, outbox);
                }
                self.mark_dirty();
            }
            Hit::DjPad(index) => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::DjPad { index },
                    gate_on: false,
                };
                self.dj.pad(index, true, outbox);
                self.mark_dirty();
            }
            Hit::DjSlider(index) => {
                let now = Instant::now();
                let double = matches!(
                    self.dj.slider_tap,
                    Some((prev, at)) if prev == index && now.duration_since(at) <= Self::SLIDER_DOUBLE_TAP
                );
                if double {
                    self.dj.slider_tap = None;
                    self.tap_ui(slot, id, gesture, px, py);
                    self.dj.reset_slider(index, outbox);
                    self.mark_dirty();
                } else {
                    self.dj.slider_tap = Some((index, now));
                    self.fingers[slot] = Finger {
                        active: true,
                        id,
                        gesture,
                        x: 0.0,
                        y: 0.0,
                        px,
                        py,
                        surface: Surface::DjSlider { index },
                        gate_on: false,
                    };
                    self.dj.start_tempo_drag(index, px);
                    self.apply_dj_slider(index, px, outbox);
                }
            }
            Hit::DjLoad(deck) => {
                self.tap_ui(slot, id, gesture, px, py);
                let loaded = self.status.dj.decks[(deck as usize).min(1)].loaded;
                let tap = self.dj.tap_load(
                    deck,
                    loaded,
                    Instant::now(),
                    Self::SLIDER_DOUBLE_TAP,
                    outbox,
                );
                match tap {
                    crate::dj::LoadTap::OpenNow => self.open_dj_picker(deck),
                    crate::dj::LoadTap::Restart => {
                        self.status_line = format!(
                            "deck {} back to the start",
                            crate::dj::deck_letter(deck as usize)
                        );
                    }
                    crate::dj::LoadTap::Pending => {}
                }
                self.mark_dirty();
            }
            Hit::DjScrub(deck) => {
                if self.status.dj.decks[(deck as usize).min(1)].loaded {
                    self.fingers[slot] = Finger {
                        active: true,
                        id,
                        gesture,
                        x: 0.0,
                        y: 0.0,
                        px,
                        py,
                        surface: Surface::DjScrub { deck },
                        gate_on: false,
                    };
                    let pos = self.layout.dj_scrub_pos(deck as usize, px);
                    self.dj.scrub_to(deck, pos);
                    self.mark_dirty();
                } else {
                    self.tap_ui(slot, id, gesture, px, py);
                }
            }
            Hit::DjLoopChip(deck) => {
                self.tap_ui(slot, id, gesture, px, py);
                let status = self.status.dj;
                let exp = self.dj.cycle_loop_base(&status, deck as usize, outbox);
                self.status_line = format!(
                    "deck {} loop {} beats",
                    crate::dj::deck_letter(deck as usize),
                    jambox_core::loop_label(exp)
                );
                self.mark_dirty();
            }
            Hit::SongPlay => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                self.play_selected_song(outbox);
            }
            Hit::SongStop => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                outbox.clip_stop(SONG_CLIP_SLOT, "off");
                self.stop_song_clock();
                self.status_line = "song stop".into();
            }
            Hit::SongViz => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_song_viz();
            }
            Hit::SongVizClose => {
                self.tap_ui(slot, id, gesture, px, py);
                self.close_song_viz();
            }
            Hit::SongLoop => {
                self.tap_ui(slot, id, gesture, px, py);
                self.song_loop = !self.song_loop;
                self.status_line = if self.song_loop {
                    "song LOOP".into()
                } else {
                    "song ONESHOT".into()
                };
            }
            Hit::SongDelete => {
                self.tap_ui(slot, id, gesture, px, py);
                self.delete_selected_song();
            }
            Hit::SongBpmUp => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_kaoss_bpm(1.0, outbox);
            }
            Hit::SongBpmDown => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_kaoss_bpm(-1.0, outbox);
            }
            Hit::SongSaveSeq => {
                self.tap_ui(slot, id, gesture, px, py);
                self.save_seq_as_song();
            }
            Hit::SongOut => {
                self.tap_ui(slot, id, gesture, px, py);
                self.song_out = self.song_out.cycle();
                outbox.emit_mode("clips", self.song_out.wire());
                self.status_line = self.song_out.label().into();
                self.push_log(format!("song {}", self.song_out.label()));
                self.mark_dirty();
            }
            Hit::SettingsPanic => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                outbox.panic();
                self.panic_ui_state(outbox);
                self.status_line = "PANIC".into();
                self.push_log("panic");
            }
            Hit::SettingsAllOff => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                self.disable_arp(outbox);
                outbox.all_notes_off();
                self.status_line = "all notes off".into();
                self.push_log("all notes off");
            }
            Hit::SettingsFullVel => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_full_vel(outbox);
            }
            Hit::SettingsKaossYBend => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_settings_picker(SettingsPicker::KaossYBend);
            }
            Hit::SettingsKaossYVel => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_settings_picker(SettingsPicker::KaossYVel);
            }
            Hit::SettingsScale => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_settings_picker(SettingsPicker::Scale);
            }
            Hit::SettingsPickerPick(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.apply_settings_picker(index, outbox);
            }
            Hit::SettingsPickerDone => {
                self.tap_ui(slot, id, gesture, px, py);
                self.close_settings_picker();
            }
            Hit::SettingsMidi => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_midi_panel();
            }
            Hit::MidiClose => {
                self.tap_ui(slot, id, gesture, px, py);
                self.close_midi_panel();
            }
            Hit::MidiSource(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.midi_assign_pick = index % midi_core::MidiSource::ALL.len();
                self.status_line = format!(
                    "{} → {}",
                    midi_core::MidiSource::from_index(self.midi_assign_pick).title(),
                    self.midi_dest_for(self.midi_assign_pick).title()
                );
                self.mark_dirty();
            }
            Hit::MidiRange(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_midi_range(index, outbox);
            }
            Hit::MidiDest(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                if let Some(dest) = midi_core::MidiDest::ALL.get(index).copied() {
                    self.set_midi_dest(self.midi_assign_pick, dest, outbox);
                }
            }
            Hit::SettingsAudio => {
                self.tap_ui(slot, id, gesture, px, py);
                outbox.audio_devices();
                self.open_settings_picker(SettingsPicker::AudioOut);
            }
            Hit::SettingsAudioIn => {
                self.tap_ui(slot, id, gesture, px, py);
                outbox.audio_devices();
                self.open_settings_picker(SettingsPicker::AudioIn);
            }
            Hit::FxTarget => {
                self.tap_ui(slot, id, gesture, px, py);
                self.cycle_fx_target();
            }
            Hit::FxVoiceScope => {
                self.tap_ui(slot, id, gesture, px, py);
                self.cycle_fx_voice_scope();
            }
            Hit::FxSlider(index) => {
                let now = Instant::now();
                let double = matches!(
                    self.fx_slider_tap,
                    Some((prev, at)) if prev == index && now.duration_since(at) <= Self::SLIDER_DOUBLE_TAP
                );
                if double {
                    self.fx_slider_tap = None;
                    self.tap_ui(slot, id, gesture, px, py);
                    self.set_fx_slider_unit(index, 0.0, outbox);
                } else {
                    self.fx_slider_tap = Some((index, now));
                    self.fingers[slot] = Finger {
                        active: true,
                        id,
                        gesture,
                        x: 0.0,
                        y: 0.0,
                        px,
                        py,
                        surface: Surface::FxSlider { index },
                        gate_on: false,
                    };
                    self.apply_fx_slider(index, px, py, false, outbox);
                }
            }
            Hit::EffectEdit(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.effects_edit = Some(index.min(Layout::FX_INSERT_COUNT - 1));
                self.status_line = format!(
                    "{} edit",
                    Self::FX_INSERT_LABELS[index.min(Layout::FX_INSERT_COUNT - 1)].to_ascii_lowercase()
                );
                self.mark_dirty();
            }
            Hit::EffectEditClose => {
                self.tap_ui(slot, id, gesture, px, py);
                self.effects_edit = None;
                self.status_line.clear();
                self.mark_dirty();
            }
            Hit::EffectDetailSlider(index) => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::EffectDetailSlider { index },
                    gate_on: false,
                };
                self.apply_effect_detail_slider(index, px, py, outbox);
            }
            Hit::PunchPad(index) => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::PunchPad {
                        index,
                        start_py: py,
                        dragged: false,
                    },
                    gate_on: false,
                };
            }
            Hit::PunchClear => {
                self.tap_ui(slot, id, gesture, px, py);
                self.clear_punch(outbox);
            }
            Hit::PunchSource => {
                self.tap_ui(slot, id, gesture, px, py);
                self.cycle_punch_source();
            }
            Hit::PunchLock => {
                let releasing = self.punch_locked;
                let source = self.punch_source;
                if releasing {
                    self.punch_locked = false;
                    self.punch_grabbing = false;
                    self.each_keys_punch_source(outbox, |o, src| o.punch_lock(src, false));
                    self.status_line = format!(
                        "{} GRAB off — live",
                        jambox_core::PunchSource::from_u8(source).label()
                    );
                } else {
                    self.punch_grabbing = true;
                    self.each_keys_punch_source(outbox, |o, src| o.punch_grab(src, true));
                    self.status_line = format!(
                        "{} GRAB — hold to capture",
                        jambox_core::PunchSource::from_u8(source).label()
                    );
                }
                self.sync_punch_bank();
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::PunchLock { releasing },
                    gate_on: false,
                };
            }
            Hit::PunchPrio => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_settings_picker(SettingsPicker::PunchPrio);
            }
            Hit::PunchRptMode => {
                self.tap_ui(slot, id, gesture, px, py);
                self.cycle_punch_rpt_mode(outbox);
            }
            Hit::PunchGrid => {
                self.tap_ui(slot, id, gesture, px, py);
                self.cycle_punch_grid(outbox);
            }
            Hit::PunchAftertouch => {
                self.tap_ui(slot, id, gesture, px, py);
                self.punch_aftertouch = !self.punch_aftertouch;
                self.status_line = if self.punch_aftertouch {
                    "aftertouch → that FX pad".into()
                } else {
                    "aftertouch off (FX pads)".into()
                };
                self.mark_dirty();
            }
            Hit::PunchDry => {
                self.tap_ui(slot, id, gesture, px, py);
                self.punch_dry = !self.punch_dry;
                outbox.punch_dry(self.punch_dry);
                self.status_line = if self.punch_dry {
                    "DRY — hear pre-FX with the wet chain".into()
                } else {
                    "DRY OFF — wet replaces".into()
                };
                self.mark_dirty();
            }
            Hit::PunchPads => {
                self.tap_ui(slot, id, gesture, px, py);
                self.set_punch_pads_fx(!self.punch_pads_fx, outbox);
            }
            Hit::PunchSet => {
                self.tap_ui(slot, id, gesture, px, py);
                self.fx_settings_open = !self.fx_settings_open;
                self.mark_dirty();
            }
            Hit::MixBus(index) => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::MixBus { index },
                    gate_on: false,
                };
                self.apply_mix_bus(index, py, outbox);
            }
            Hit::EnvSlider(index) => {
                let now = Instant::now();
                let double = matches!(
                    self.env_slider_tap,
                    Some((prev, at)) if prev == index && now.duration_since(at) <= Self::SLIDER_DOUBLE_TAP
                );
                if double {
                    self.env_slider_tap = None;
                    self.tap_ui(slot, id, gesture, px, py);
                    self.set_env_slider_unit(index, Self::env_slider_neutral(index), outbox);
                } else {
                    self.env_slider_tap = Some((index, now));
                    self.fingers[slot] = Finger {
                        active: true,
                        id,
                        gesture,
                        x: 0.0,
                        y: 0.0,
                        px,
                        py,
                        surface: Surface::EnvSlider { index },
                        gate_on: false,
                    };
                    self.apply_env_slider(index, py, outbox);
                }
            }
            Hit::MixPad(index) => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::MixPad { index },
                    gate_on: false,
                };
                self.apply_mix_pad(index, py, outbox);
            }
            Hit::SettingsWifi => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_wifi_panel();
            }
            Hit::SettingsWifiUsb => {
                self.tap_ui(slot, id, gesture, px, py);
                self.wifi_usb_hold = !self.wifi_usb_hold;
                self.status_line = if self.wifi_usb_hold {
                    "Wi-Fi dongle on — SSH".into()
                } else {
                    "Wi-Fi dongle parked".into()
                };
                self.push_log(self.status_line.clone());
                self.session_dirty = true;
                self.mark_dirty();
            }
            Hit::SettingsUpdate => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_update_panel();
            }
            Hit::WifiClose => {
                self.tap_ui(slot, id, gesture, px, py);
                self.close_wifi_panel();
            }
            Hit::WifiScan => {
                self.tap_ui(slot, id, gesture, px, py);
                self.start_wifi_scan();
            }
            Hit::WifiRejoin => {
                self.tap_ui(slot, id, gesture, px, py);
                self.start_wifi_rejoin();
            }
            Hit::WifiScrollUp => {
                self.tap_ui(slot, id, gesture, px, py);
                self.wifi_scroll_by(-(crate::wifi::LIST_VISIBLE as i32));
            }
            Hit::WifiScrollDown => {
                self.tap_ui(slot, id, gesture, px, py);
                self.wifi_scroll_by(crate::wifi::LIST_VISIBLE as i32);
            }
            Hit::WifiRow(row) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.wifi_select_row(row);
            }
            Hit::WifiKbCancel => {
                self.tap_ui(slot, id, gesture, px, py);
                self.close_wifi_keyboard();
            }
            Hit::WifiKbShow => {
                self.tap_ui(slot, id, gesture, px, py);
                self.wifi_kb_show = !self.wifi_kb_show;
                self.mark_dirty();
            }
            Hit::WifiKbKey { row, col } => {
                self.tap_ui(slot, id, gesture, px, py);
                self.handle_wifi_kb_key(row, col);
            }
            Hit::UpdateClose => {
                self.tap_ui(slot, id, gesture, px, py);
                self.close_update_panel();
            }
            Hit::UpdateCheck => {
                self.tap_ui(slot, id, gesture, px, py);
                self.start_update_check();
            }
            Hit::UpdateApply => {
                self.tap_ui(slot, id, gesture, px, py);
                self.start_update_apply();
            }
            Hit::SettingsFont => {
                self.tap_ui(slot, id, gesture, px, py);
                self.font_style = self.font_style.cycle();
                self.status_line = format!("UI font → {}", self.font_style.label());
                self.mark_dirty();
            }
            Hit::SettingsLog => {
                self.tap_ui(slot, id, gesture, px, py);
                self.push_nav_history(UiMode::Log);
                self.switch_mode(UiMode::Log, outbox);
            }
            Hit::SettingsMap => {
                self.tap_ui(slot, id, gesture, px, py);
                self.push_nav_history(UiMode::Ports);
                self.switch_mode(UiMode::Ports, outbox);
            }
            Hit::SettingsProbe => {
                self.tap_ui(slot, id, gesture, px, py);
                self.probe = !self.probe;
                if self.probe {
                    self.status_line = "PROBE ON — writing probe.log".into();
                    self.push_log("probe on");
                    self.write_probe_sample();
                } else {
                    self.status_line = "PROBE OFF".into();
                    self.push_log("probe off");
                }
                self.mark_dirty();
            }
            Hit::SettingsPowerWarn => {
                self.tap_ui(slot, id, gesture, px, py);
                self.power_warn = !self.power_warn;
                if self.power_warn {
                    self.status_line = "LOW PWR badge on".into();
                    self.push_log("power warn on");
                } else {
                    self.status_line = "LOW PWR badge off".into();
                    self.push_log("power warn off");
                }
                self.mark_dirty();
            }
            Hit::MapThruOn => {
                self.tap_ui(slot, id, gesture, px, py);
                self.start_host_job(HostTask::MapThruOn);
            }
            Hit::MapThruOff => {
                self.tap_ui(slot, id, gesture, px, py);
                self.start_host_job(HostTask::MapThruOff);
            }
            Hit::MapRefresh => {
                self.tap_ui(slot, id, gesture, px, py);
                outbox.midi_ports();
                self.start_host_job(HostTask::MapList);
            }
            Hit::MapIn => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_settings_picker(SettingsPicker::MapIn);
            }
            Hit::MapOut => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_settings_picker(SettingsPicker::MapOut);
            }
            Hit::MapTest => {
                self.tap_ui(slot, id, gesture, px, py);
                self.test_midi_out(outbox);
            }
            Hit::MapInRow(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.pick_midi_in_row(index, outbox);
            }
            Hit::MapOutRow(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.pick_midi_out_row(index, outbox);
            }
            Hit::MapChannel(channel) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.tap_map_channel(channel, outbox);
            }
            Hit::MapChannelDone => {
                self.tap_ui(slot, id, gesture, px, py);
                if self.map_out_edit.take().is_some() {
                    self.status_line = "MAP".into();
                    self.mark_dirty();
                }
            }
            Hit::MapChannelClear => {
                self.tap_ui(slot, id, gesture, px, py);
                if let Some(input) = self.map_out_edit {
                    self.channel_map_bits[input as usize] = 0;
                    self.apply_channel_map(outbox);
                    self.status_line = format!("CH {} pass through", input + 1);
                    self.mark_dirty();
                }
            }
            Hit::ChordsOut => {
                self.tap_ui(slot, id, gesture, px, py);
                self.chords_out = self.chords_out.cycle();
                self.status_line = format!("chords {}", self.chords_out.label());
                self.mark_dirty();
            }
            Hit::ChordsHold => {
                self.tap_ui(slot, id, gesture, px, py);
                self.chords_hold = !self.chords_hold;
                if !self.chords_hold && !self.chords_contact_held() {
                    // Leaving HOLD with nothing pressed: silence a latched block.
                    self.chords_block_off(outbox);
                }
                self.status_line = if self.chords_hold {
                    "HOLD on".into()
                } else {
                    "HOLD off".into()
                };
                self.mark_dirty();
            }
            Hit::ChordsKey => {
                self.tap_ui(slot, id, gesture, px, py);
                self.chords_overlay = Some(ChordsOverlay::Key);
                self.status_line = "pick key".into();
            }
            Hit::ChordsChanges => {
                self.tap_ui(slot, id, gesture, px, py);
                self.chords_overlay = Some(ChordsOverlay::Changes);
                self.status_line = "pick progressions".into();
            }
            Hit::ChordsArm => {
                self.tap_ui(slot, id, gesture, px, py);
                self.chords_arm = !self.chords_arm;
                self.status_line = if self.chords_arm {
                    "ARM: tap a palette pad to store".into()
                } else {
                    "ARM off".into()
                };
            }
            Hit::ChordsOctDown => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_chords_octave(-1, outbox);
            }
            Hit::ChordsOctUp => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_chords_octave(1, outbox);
            }
            Hit::ChordsKeyPick(pc) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.set_chords_key(pc.min(11), outbox);
            }
            Hit::ChordsChangesPick(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.load_changes(index);
                self.chords_overlay = None;
            }
            Hit::ChordsOverlayClose => {
                self.tap_ui(slot, id, gesture, px, py);
                self.chords_overlay = None;
            }
            Hit::ArpOrder(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                if let Some(order) = jambox_core::ArpOrder::ALL.get(index).copied() {
                    self.arp.order = order;
                    self.push_arp_config(outbox);
                    self.status_line = format!("ARP {}", order.label());
                }
            }
            Hit::ArpLatch => {
                self.tap_ui(slot, id, gesture, px, py);
                self.arp.latch = !self.arp.latch;
                self.push_arp_config(outbox);
                self.status_line = if self.arp.latch {
                    "LATCH on — release keeps the loop; next key retargets".into()
                } else {
                    "HOLD — lift keys to stop".into()
                };
            }
            Hit::ArpFeedOutside => {
                self.tap_ui(slot, id, gesture, px, py);
                self.arp.feed_outside = !self.arp.feed_outside;
                self.session_dirty = true;
                self.status_line = if self.arp.feed_outside {
                    "FEED — leave ARP and keys/chords still feed the latch".into()
                } else {
                    "OVER — leave ARP and strum/play without rewriting latch".into()
                };
                self.mark_dirty();
            }
            Hit::ArpDivision => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_settings_picker(SettingsPicker::ArpDivision);
            }
            Hit::ArpOctDown => {
                self.tap_ui(slot, id, gesture, px, py);
                self.arp.bump_octaves(-1);
                self.push_arp_config(outbox);
                self.status_line = format!(
                    "ARP octaves {}",
                    crate::arp::ArpUi::octaves_display(self.arp.octaves)
                );
            }
            Hit::ArpOctUp => {
                self.tap_ui(slot, id, gesture, px, py);
                self.arp.bump_octaves(1);
                self.push_arp_config(outbox);
                self.status_line = format!(
                    "ARP octaves {}",
                    crate::arp::ArpUi::octaves_display(self.arp.octaves)
                );
            }
            Hit::ArpGate => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_settings_picker(SettingsPicker::ArpGate);
            }
            Hit::ArpOut => {
                self.tap_ui(slot, id, gesture, px, py);
                self.arp.out = self.arp.out.cycle();
                self.push_arp_config(outbox);
                self.status_line = format!("ARP {}", self.arp.out.label());
            }
            Hit::ArpStep(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                if index < self.arp.len as usize {
                    self.arp.select_step(index);
                    self.push_arp_pattern(outbox);
                } else if index == self.arp.len as usize {
                    self.arp.add_step();
                    self.push_arp_pattern(outbox);
                }
            }
            Hit::ArpIntervalUp => {
                self.tap_ui(slot, id, gesture, px, py);
                self.arp.bump_interval(1);
                self.push_arp_pattern(outbox);
            }
            Hit::ArpIntervalDown => {
                self.tap_ui(slot, id, gesture, px, py);
                self.arp.bump_interval(-1);
                self.push_arp_pattern(outbox);
            }
            Hit::ArpAdd => {
                self.tap_ui(slot, id, gesture, px, py);
                self.arp.add_step();
                self.push_arp_pattern(outbox);
            }
            Hit::ArpDel => {
                self.tap_ui(slot, id, gesture, px, py);
                self.arp.del_step();
                self.push_arp_pattern(outbox);
            }
            Hit::ArpKeyOctDown => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_synth_octave(-1);
            }
            Hit::ArpKeyOctUp => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_synth_octave(1);
            }
            Hit::ChordsButton { col, row } => {
                if let Some(qrow) = QualityRow::from_index(row) {
                    self.fingers[slot] = Finger {
                        active: true,
                        id,
                        gesture,
                        x: 0.0,
                        y: 0.0,
                        px,
                        py,
                        surface: Surface::ChordsButton { col, row },
                        gate_on: false,
                    };
                    self.chords_press_button(gesture, col, qrow, outbox);
                }
            }
            Hit::ChordsStrum { y } => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y,
                    px,
                    py,
                    surface: Surface::ChordsStrum,
                    gate_on: false,
                };
                self.chords_strum_to(y, outbox);
            }
            Hit::ChordsPalette { slot: pal } => {
                // ARM / empty-store stay as taps. Playing a filled slot tracks the
                // finger so MOM can release on lift (HOLD keeps the latch).
                if self.chords_arm || self.chords_palette[pal].is_none() {
                    self.tap_ui(slot, id, gesture, px, py);
                    self.chords_palette_tap(pal, outbox);
                } else {
                    self.fingers[slot] = Finger {
                        active: true,
                        id,
                        gesture,
                        x: 0.0,
                        y: 0.0,
                        px,
                        py,
                        surface: Surface::ChordsPalette { slot: pal },
                        gate_on: false,
                    };
                    self.chords_palette_press(pal, outbox);
                }
            }
            Hit::LogClear => {
                self.tap_ui(slot, id, gesture, px, py);
                self.log_lines.clear();
                self.status_line = "log cleared".into();
            }
            Hit::WaveVizSetup => {
                self.tap_ui(slot, id, gesture, px, py);
                self.wave_setup = true;
            }
            Hit::WaveVizDone => {
                self.tap_ui(slot, id, gesture, px, py);
                self.wave_setup = false;
                self.mark_dirty();
            }
            Hit::WaveVizHistory => {
                self.tap_ui(slot, id, gesture, px, py);
                self.punch_history = !self.punch_history;
                outbox.punch_history(self.punch_history);
                self.status_line = if self.punch_history {
                    "punch history on".into()
                } else {
                    "punch history off — GRAB has no pre-roll".into()
                };
                self.mark_dirty();
            }
            Hit::WaveVizBypass => {
                self.tap_ui(slot, id, gesture, px, py);
                self.input_bypass = !self.input_bypass;
                outbox.input_bypass(self.input_bypass);
                self.status_line = if self.input_bypass {
                    "dry input — synth paused, mic trim only".into()
                } else {
                    "input through the mixer again".into()
                };
                self.mark_dirty();
            }
            Hit::WaveVizOrient(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                if let Some(signal) = self.wave_signals.get_mut(index) {
                    signal.orient = signal.orient.cycle();
                    self.mark_dirty();
                }
            }
            Hit::WaveVizSlider { signal, param } => {
                const DOUBLE_TAP: Duration = Duration::from_millis(300);
                let now = Instant::now();
                let double = matches!(
                    self.wave_slider_tap,
                    Some((prev_s, prev_p, at))
                        if prev_s == signal && prev_p == param
                            && now.duration_since(at) <= DOUBLE_TAP
                );
                if double {
                    self.wave_slider_tap = None;
                    self.tap_ui(slot, id, gesture, px, py);
                    self.reset_wave_slider(signal, param);
                } else {
                    self.wave_slider_tap = Some((signal, param, now));
                    self.fingers[slot] = Finger {
                        active: true,
                        id,
                        gesture,
                        x: 0.0,
                        y: 0.0,
                        px,
                        py,
                        surface: Surface::WaveSlider { signal, param },
                        gate_on: false,
                    };
                    self.apply_wave_slider(signal, param, px);
                }
            }
            Hit::LogAllOff => {
                self.tap_ui(slot, id, gesture, px, py);
                self.disable_arp(outbox);
                outbox.all_notes_off();
                outbox.stop_all_clips();
                self.phrase_playing = [false; 16];
                self.status_line = "all notes off".into();
                self.push_log("all notes off");
            }
            Hit::None => {
                if self.mode == UiMode::Wave && !self.wave_setup {
                    self.tap_ui(slot, id, gesture, px, py);
                    self.wave_fullscreen = true;
                }
            }
        }
    }

    pub fn finger_move(&mut self, id: i32, px: i32, py: i32, outbox: &mut Outbox) {
        let Some(slot) = self.fingers.iter().position(|f| f.active && f.id == id) else {
            return;
        };
        self.fingers[slot].px = px;
        self.fingers[slot].py = py;
        match self.fingers[slot].surface {
            Surface::Kaoss => {
                let (x, y) = self.layout.kaoss.pad_xy(px, py);
                self.fingers[slot].x = x;
                self.fingers[slot].y = y;
                self.watch_kaoss_full_exit(py, true);
                self.move_kaoss_touch(self.fingers[slot].gesture, x, y, outbox);
            }
            Surface::KaossPunchStrip { index } => {
                self.move_kaoss_punch_strip(index, py, outbox);
            }
            Surface::KaossProgSlider => {
                self.move_kaoss_prog_slider(py, outbox);
            }
            Surface::SynthSlider { index } => {
                self.apply_synth_slider(index, px, py, true, outbox);
            }
            Surface::FmSlider { index } => {
                self.apply_fm_slider(index, py, outbox);
            }
            Surface::BrSlider { index } => {
                let px = self.fingers[slot].px;
                self.apply_br_slider(index, px, py, outbox);
            }
            Surface::EngSlider { index } => {
                let px = self.fingers[slot].px;
                self.apply_eng_slider(index, px, py, outbox);
            }
            Surface::SpaceSlider { index } => {
                let px = self.fingers[slot].px;
                self.apply_space_slider(index, px, py, outbox);
            }
            Surface::SpacePad => {
                let px = self.fingers[slot].px;
                self.apply_space_pad(px, py, outbox);
            }
            Surface::FmGraph { .. } => {}
            Surface::DjSlider { index } => {
                self.apply_dj_slider(index, px, outbox);
            }
            Surface::DjScrub { deck } => {
                let pos = self.layout.dj_scrub_pos(deck as usize, px);
                self.dj.scrub_to(deck, pos);
                self.mark_dirty();
            }
            Surface::DjPad { .. } | Surface::BrowserHold => {}
            Surface::KitSlider { index, drum } => {
                self.apply_kit_slider(index, py, true, drum, outbox);
            }
            Surface::FxSlider { index } => {
                let px = self.fingers[slot].px;
                self.apply_fx_slider(index, px, py, true, outbox);
            }
            Surface::EffectDetailSlider { index } => {
                let px = self.fingers[slot].px;
                self.apply_effect_detail_slider(index, px, py, outbox);
            }
            Surface::EnvSlider { index } => {
                self.apply_env_slider(index, py, outbox);
            }
            Surface::PunchPad {
                index,
                start_py,
                dragged,
            } => {
                if !dragged && (py - start_py).abs() >= TOUCH_SCROLL_THRESH_PX {
                    self.fingers[slot].surface = Surface::PunchPad {
                        index,
                        start_py,
                        dragged: true,
                    };
                }
                if dragged || (py - start_py).abs() >= TOUCH_SCROLL_THRESH_PX {
                    self.set_punch_amount(index, py, outbox);
                }
            }
            Surface::MixBus { index } => {
                self.apply_mix_bus(index, py, outbox);
            }
            Surface::MixPad { index } => {
                self.apply_mix_pad(index, py, outbox);
            }
            Surface::WaveSlider { signal, param } => {
                self.apply_wave_slider(signal, param, px);
            }
            Surface::ChordsStrum => {
                let y = self.layout.chords_strum_touch(px);
                self.fingers[slot].y = y;
                self.chords_strum_to(y, outbox);
            }
            Surface::SynthKey { note } => {
                let raw = if self.mode == UiMode::Arp {
                    self.layout.arp_keyboard_note_at(px, py)
                } else {
                    self.layout.synth_keyboard_note_at(px, py)
                };
                if let Some(raw) = raw {
                    let new_note = self.transpose_synth_key(raw);
                    if new_note != note {
                        // Glissando must not kill a note another finger still holds
                        // (lift smear often parks the rising finger on the neighbor).
                        if !self.synth_note_held_elsewhere(slot, note) {
                            outbox.note_off(0, note);
                            if self.mode != UiMode::Arp {
                                self.seq.push_note(false, 0, note, 0);
                                self.push_pad_rec(false, 0, note, 0);
                            }
                        }
                        if !self.synth_note_held_elsewhere(slot, new_note) {
                            outbox.note_on(0, new_note, 110);
                            if self.mode != UiMode::Arp {
                                self.seq.push_note(true, 0, new_note, 110);
                                self.push_pad_rec(true, 0, new_note, 110);
                            }
                        }
                        self.fingers[slot].surface = Surface::SynthKey { note: new_note };
                    }
                }
            }
            Surface::ScrollDrag(mut gesture) => {
                let phase = gesture.on_move(py);
                self.fingers[slot].surface = Surface::ScrollDrag(gesture);
                if phase == ScrollPhase::Dragging {
                    self.apply_scroll_drag(
                        gesture.kind,
                        gesture.start_py,
                        py,
                        gesture.scroll_at_start,
                    );
                }
            }
            Surface::HomeTileDrag {
                index,
                start_px,
                start_py,
                dragging,
            } => {
                let dist = (px - start_px).abs().max((py - start_py).abs());
                let now_dragging = dragging || dist >= TOUCH_SCROLL_THRESH_PX;
                if now_dragging {
                    let mut from = index;
                    if let Some(to) = self.home_grid().index_at(px, py, self.home_scroll) {
                        if to != from {
                            self.reorder_home_tile(from, to);
                            from = to;
                            self.mark_dirty();
                        }
                    }
                    self.fingers[slot].surface = Surface::HomeTileDrag {
                        index: from,
                        start_px,
                        start_py,
                        dragging: true,
                    };
                }
            }
            _ => {}
        }
    }

    pub fn finger_up(&mut self, id: i32, outbox: &mut Outbox) {
        self.finger_up_at(id, None, None, outbox);
    }

    /// End a contact, optionally applying a final lift position reported by the driver.
    pub fn finger_up_at(&mut self, id: i32, px: Option<i32>, py: Option<i32>, outbox: &mut Outbox) {
        let Some(slot) = self.fingers.iter().position(|f| f.active && f.id == id) else {
            return;
        };
        if let (Some(px), Some(py)) = (px, py) {
            self.fingers[slot].px = px;
            self.fingers[slot].py = py;
        }
        let finger = self.fingers[slot];
        self.kaoss_bend_note_x[slot] = None;
        self.fingers[slot] = Finger::silent();
        match finger.surface {
            Surface::KaossPunchStrip { index } => {
                self.end_kaoss_punch_strip(index, outbox);
            }
            Surface::KaossProgSlider => {
                self.end_kaoss_prog_slider(outbox);
            }
            Surface::Kaoss => {
                self.watch_kaoss_full_exit(0, false);
                self.end_kaoss_touch(
                    slot,
                    finger.gesture,
                    finger.x,
                    finger.y,
                    finger.gate_on,
                    outbox,
                );
            }
            Surface::Drum { note, repeat } => {
                self.release_screen_drum(note, finger.gesture, repeat, outbox);
                self.repeat_due[slot] = None;
            }
            Surface::SynthKey { note } => {
                // Finger already cleared above; remaining holders keep the note.
                if !self.synth_note_held_elsewhere(slot, note) {
                    outbox.note_off(0, note);
                    if self.mode != UiMode::Arp {
                        self.seq.push_note(false, 0, note, 0);
                        self.push_pad_rec(false, 0, note, 0);
                    }
                }
            }
            Surface::FmGraph { from } => {
                self.finish_fm_draw(from, finger.px, finger.py, outbox);
            }
            Surface::DjPad { index } => {
                self.dj.pad(index, false, outbox);
                self.mark_dirty();
            }
            Surface::BrowserHold => {
                self.browser_hold = None;
            }
            Surface::DjScrub { .. } => {
                self.dj.finish_scrub(outbox);
                self.mark_dirty();
            }
            Surface::ChordsButton { col, row } => {
                if let Some(qrow) = QualityRow::from_index(row) {
                    self.chords_release_button(finger.gesture, col, qrow, outbox);
                }
            }
            Surface::ChordsPalette { .. } => {
                self.chords_palette_release(outbox);
            }
            Surface::ChordsStrum => {
                self.chords_strum_off(outbox);
            }
            Surface::ScrollDrag(gesture) => match gesture.on_up(finger.py) {
                ScrollEnd::Scrolled => {
                    self.apply_scroll_drag(
                        gesture.kind,
                        gesture.start_py,
                        finger.py,
                        gesture.scroll_at_start,
                    );
                    self.scroll_coast = gesture
                        .fling_velocity()
                        .and_then(|v| ScrollCoast::from_fling(gesture.kind, v));
                }
                ScrollEnd::Tap => {
                    self.scroll_coast = None;
                    self.resolve_scroll_tap(gesture.kind, finger.px, finger.py, outbox);
                }
            },
            Surface::PunchPad {
                index,
                start_py,
                dragged,
            } => {
                let moved = dragged || (finger.py - start_py).abs() >= TOUCH_SCROLL_THRESH_PX;
                if moved {
                    self.set_punch_amount(index, finger.py, outbox);
                } else {
                    self.toggle_punch_arm(index, outbox);
                }
            }
            Surface::PunchLock { releasing } => {
                if !releasing && self.punch_grabbing {
                    self.punch_grabbing = false;
                    self.each_keys_punch_source(outbox, |o, src| o.punch_grab(src, false));
                    self.punch_locked = true;
                    self.sync_punch_bank();
                    self.status_line = format!(
                        "{} GRAB locked",
                        jambox_core::PunchSource::from_u8(self.punch_source).label()
                    );
                }
            }
            Surface::Phrase { .. }
            | Surface::SynthSlider { .. }
            | Surface::FmSlider { .. }
            | Surface::BrSlider { .. }
            | Surface::EngSlider { .. }
            | Surface::SpaceSlider { .. }
            | Surface::SpacePad
            | Surface::KitSlider { .. }
            | Surface::FxSlider { .. }
            | Surface::EffectDetailSlider { .. }
            | Surface::MixBus { .. }
            | Surface::EnvSlider { .. }
            | Surface::HomeTileDrag { .. }
            | Surface::MixPad { .. }
            | Surface::WaveSlider { .. }
            | Surface::DjSlider { .. }
            | Surface::UiTap => {}
        }
    }

    pub fn cancel_all(&mut self, outbox: &mut Outbox) {
        let active: Vec<i32> = self
            .fingers
            .iter()
            .filter(|f| f.active)
            .map(|f| f.id)
            .collect();
        for id in active {
            self.finger_up(id, outbox);
        }
    }

    fn toggle_phrase(&mut self, index: usize, outbox: &mut Outbox) {
        if index >= 16 {
            return;
        }
        if self.phrases[index].empty {
            self.status_line = format!("{} empty", phrases::pad_label(index));
            return;
        }
        if self.phrase_playing[index] {
            outbox.clip_stop(index as u8, self.clip_quantize.wire());
            self.phrase_playing[index] = false;
            self.status_line = format!("{} stop", phrases::pad_label(index));
        } else {
            outbox.clip_launch(index as u8, self.clip_quantize.wire());
            self.phrase_playing[index] = true;
            self.status_line = match self.clip_quantize {
                crate::session::ClipQuantize::Off => {
                    format!("{} launch", phrases::pad_label(index))
                }
                crate::session::ClipQuantize::Beat => {
                    format!("{} queued · next beat", phrases::pad_label(index))
                }
                crate::session::ClipQuantize::Bar => {
                    format!("{} queued · next bar", phrases::pad_label(index))
                }
            };
        }
    }

    fn clear_phrase(&mut self, index: usize, outbox: &mut Outbox) {
        if index >= 16 {
            return;
        }
        self.pads_clear_armed = false;
        self.phrases[index] = PhrasePad::default();
        self.phrase_playing[index] = false;
        outbox.clip_clear(index as u8);
        outbox.clip_stop(index as u8, "off");
        let dir = phrases::phrases_dir_from_env();
        let _ = phrases::delete_pad(&dir, index);
        self.pads_selected = index;
        self.status_line = format!("{} cleared", phrases::pad_label(index));
    }

    fn toggle_phrase_trig(&mut self, outbox: &mut Outbox) {
        if !self.pads_edit {
            self.status_line = "switch to EDIT first".into();
            return;
        }
        let index = self.pads_selected.min(15);
        if self.phrases[index].empty {
            self.status_line = format!("{} empty — nothing to TRIG", phrases::pad_label(index));
            return;
        }
        self.phrases[index].loop_mode = !self.phrases[index].loop_mode;
        self.send_phrase_clip(index, outbox);
        let dir = phrases::phrases_dir_from_env();
        let _ = phrases::save_pad(&dir, index, &self.phrases[index], self.bpm);
        let mode = if self.phrases[index].loop_mode {
            "loop"
        } else {
            "oneshot"
        };
        self.status_line = format!(
            "{} → {}",
            phrases::pad_label(index),
            mode.to_ascii_uppercase()
        );
    }

    fn show_pads_edit_chrome(&mut self) {
        let y = crate::layout::HUD_H
            + (crate::layout::SCREEN_H - crate::layout::HUD_H - crate::layout::NAV_H)
            - 56;
        // Compact row so NAME fits beside REC / V±.
        self.layout.pads_clear = Rect {
            x: 8,
            y,
            w: 56,
            h: 48,
        };
        self.layout.pads_trig = Rect {
            x: 68,
            y,
            w: 68,
            h: 48,
        };
        self.layout.pads_mode = Rect {
            x: 140,
            y,
            w: 56,
            h: 48,
        };
        self.layout.pads_voice = Rect {
            x: 200,
            y,
            w: 60,
            h: 48,
        };
        self.layout.pads_synth = Rect {
            x: 264,
            y,
            w: 56,
            h: 48,
        };
        self.layout.pads_channel = Rect {
            x: 324,
            y,
            w: 52,
            h: 48,
        };
        self.layout.pads_name = Rect {
            x: 380,
            y,
            w: 56,
            h: 48,
        };
        self.layout.pads_rec = Rect {
            x: 440,
            y,
            w: 52,
            h: 48,
        };
        self.layout.pads_vol_down = Rect {
            x: 496,
            y,
            w: 44,
            h: 48,
        };
        self.layout.pads_vol_up = Rect {
            x: 544,
            y,
            w: 44,
            h: 48,
        };
        // OUT lives on the play footer; hide while edit chrome uses that strip.
        self.layout.pads_out.w = 0;
    }

    fn hide_pads_edit_chrome(&mut self) {
        self.layout.pads_clear.w = 0;
        self.layout.pads_trig.w = 0;
        self.layout.pads_mode.w = 0;
        self.layout.pads_voice.w = 0;
        self.layout.pads_synth.w = 0;
        self.layout.pads_channel.w = 0;
        self.layout.pads_name.w = 0;
        self.layout.pads_rec.w = 0;
        self.layout.pads_vol_down.w = 0;
        self.layout.pads_vol_up.w = 0;
        let y = crate::layout::HUD_H
            + (crate::layout::SCREEN_H - crate::layout::HUD_H - crate::layout::NAV_H)
            - 56;
        self.layout.pads_out = Rect {
            x: 540,
            y,
            w: 120,
            h: 48,
        };
    }

    fn arm_seq_to_pad(&mut self, outbox: &mut Outbox) {
        if self.seq.snapshot().is_none() {
            self.status_line = "SEQ empty — nothing to assign".into();
            self.seq_to_pad_armed = false;
            return;
        }
        self.seq_to_pad_armed = true;
        self.pads_edit = true;
        self.push_nav_history(UiMode::Pads);
        self.switch_mode(UiMode::Pads, outbox);
        self.show_pads_edit_chrome();
        self.status_line = "→PAD armed — tap a pad slot".into();
    }

    fn finish_seq_to_pad(&mut self, index: usize, outbox: &mut Outbox) {
        self.seq_to_pad_armed = false;
        let Some((events, length_ticks, _)) = self.seq.snapshot() else {
            self.status_line = "SEQ empty".into();
            return;
        };
        let kept_name = self.phrases[index].name.clone();
        let mut pad = phrases::from_wire(events, length_ticks, self.seq.bpm, true);
        pad.tone = self
            .seq
            .baked_tone
            .unwrap_or(self.synth_params[1].clamp(0.0, 1.0));
        self.apply_live_voice_snapshot(&mut pad);
        // Prefer the SEQ take's baked engine when present (FM basslines, etc.).
        pad.fm = self.seq.baked_fm.unwrap_or(self.melody_fm);
        pad.name = kept_name;
        self.phrases[index] = pad;
        let dir = phrases::phrases_dir_from_env();
        let _ = phrases::save_pad(&dir, index, &self.phrases[index], self.bpm);
        self.send_phrase_clip(index, outbox);
        self.pads_selected = index;
        self.pads_edit = false;
        self.hide_pads_edit_chrome();
        self.status_line = format!("{} ← SEQ", phrases::pad_title(index, &self.phrases[index]));
        self.push_log(format!("seq→pad {}", phrases::pad_label(index)));
    }

    fn toggle_pad_record(&mut self, outbox: &mut Outbox) {
        if !self.pads_edit {
            self.status_line = "switch to EDIT first".into();
            return;
        }
        if let Some(slot) = self.pads_recording.take() {
            self.finish_pad_record(slot, outbox);
            return;
        }
        let index = self.pads_selected.min(15);
        self.pads_recording = Some(index);
        self.pad_rec_events.clear();
        self.pad_rec_started = Some(Instant::now());
        self.status_line = format!(
            "REC {} — play notes, STOP REC to keep",
            phrases::pad_label(index)
        );
    }

    fn finish_pad_record(&mut self, index: usize, outbox: &mut Outbox) {
        let wall = self
            .pad_rec_started
            .take()
            .map(|t| t.elapsed().as_secs_f64())
            .unwrap_or(0.0);
        let events = std::mem::take(&mut self.pad_rec_events);
        if events.is_empty() {
            self.status_line = format!("{} REC empty — dropped", phrases::pad_label(index));
            return;
        }
        let take: Vec<crate::seq::RecEvent> = events
            .iter()
            .map(|e| crate::seq::RecEvent {
                t: e.t,
                on: e.on,
                channel: e.ch,
                note: e.note,
                velocity: e.vel,
            })
            .collect();
        let last = take.iter().map(|e| e.t).fold(0.0_f64, f64::max);
        let (trimmed, length_secs) =
            crate::seq::trim_loop_take_ended(&take, 0.35, 0.05, 2.0, Some(wall.max(last)));
        if trimmed.is_empty() || length_secs <= 0.0 {
            self.status_line = format!("{} REC empty — dropped", phrases::pad_label(index));
            return;
        }
        let trimmed = crate::seq::close_open_notes(trimmed, length_secs);
        let length_ticks = phrases::seconds_to_ticks(length_secs, self.bpm);
        let wire: Vec<WireClipEvent> = trimmed
            .iter()
            .map(|e| {
                WireClipEvent::midi(
                    phrases::seconds_to_ticks(e.t, self.bpm),
                    e.on,
                    e.channel,
                    e.note,
                    e.velocity,
                )
            })
            .collect();
        let kept_name = self.phrases[index].name.clone();
        let mut pad = phrases::from_wire(wire, length_ticks.max(1), self.bpm, false);
        pad.tone = self.synth_params[1].clamp(0.0, 1.0);
        self.apply_live_voice_snapshot(&mut pad);
        pad.name = kept_name;
        self.phrases[index] = pad;
        let dir = phrases::phrases_dir_from_env();
        let _ = phrases::save_pad(&dir, index, &self.phrases[index], self.bpm);
        self.send_phrase_clip(index, outbox);
        self.pads_selected = index;
        self.status_line = format!("{} recorded", phrases::pad_title(index, &self.phrases[index]));
        self.push_log(format!("pad rec {}", phrases::pad_label(index)));
    }

    fn push_pad_rec(&mut self, on: bool, channel: u8, note: u8, velocity: u8) {
        let Some(started) = self.pad_rec_started else {
            return;
        };
        self.push_pad_rec_at(on, channel, note, velocity, started.elapsed().as_secs_f64());
    }

    fn push_pad_rec_at(&mut self, on: bool, channel: u8, note: u8, velocity: u8, t: f64) {
        if self.pads_recording.is_none() {
            return;
        }
        if self.pad_rec_started.is_none() {
            return;
        }
        self.pad_rec_events.push(PadRecEvent {
            t: t.max(0.0),
            on,
            ch: channel & 0x0f,
            note: note & 0x7f,
            vel: if on { velocity.max(1).min(127) } else { 0 },
        });
    }

    fn nudge_pad_gain(&mut self, delta: f32, outbox: &mut Outbox) {
        if !self.pads_edit {
            self.status_line = "switch to EDIT first".into();
            return;
        }
        let index = self.pads_selected.min(15);
        if self.phrases[index].empty {
            self.status_line = format!("{} empty", phrases::pad_label(index));
            return;
        }
        let old = self.phrases[index].gain;
        let new_gain = (old + delta).clamp(0.1, 2.0);
        if (new_gain - old).abs() < 0.001 {
            return;
        }
        self.phrases[index].gain = new_gain;
        outbox.clip_gain(index as u8, new_gain);
        let dir = phrases::phrases_dir_from_env();
        let _ = phrases::save_pad(&dir, index, &self.phrases[index], self.bpm);
        self.status_line = format!("{} gain {:.1}", phrases::pad_label(index), new_gain);
        self.mark_dirty();
    }

    fn send_phrase_clip(&self, index: usize, outbox: &mut Outbox) {
        if index >= 16 {
            return;
        }
        let pad = &self.phrases[index];
        if pad.empty {
            outbox.clip_clear(index as u8);
            return;
        }
        outbox.clip_load_voice(
            index as u8,
            pad.length_ticks,
            if pad.loop_mode { "loop" } else { "oneshot" },
            pad.events.clone(),
            pad.tone,
            Some(Self::phrase_clip_voice(pad)),
        );
        outbox.clip_gain(index as u8, pad.gain);
    }

    fn apply_live_voice_snapshot(&self, pad: &mut PhrasePad) {
        pad.voice_locked = true;
        pad.fm = self.melody_fm;
        pad.morph_a = self.morph_a;
        pad.morph_b = self.morph_b;
        pad.morph = self.synth_params[0].clamp(0.0, 1.0);
        pad.fx_drive = self.fx_voice[0].clamp(0.0, 1.0);
        pad.fx_delay_mix = self.fx_voice[1].clamp(0.0, 1.0);
        pad.fx_reverb_mix = self.fx_voice[2].clamp(0.0, 1.0);
        pad.fx_flanger_mix = self.fx_voice[3].clamp(0.0, 1.0);
        pad.fx_chorus_mix = self.fx_voice[4].clamp(0.0, 1.0);
        pad.fx_phaser_mix = self.fx_voice[5].clamp(0.0, 1.0);
        pad.release_drift = Some(self.release_drift.clamp(0.0, 1.0));
    }

    fn apply_live_voice_snapshot_at(&mut self, index: usize) {
        let morph_a = self.morph_a;
        let morph_b = self.morph_b;
        let morph = self.synth_params[0].clamp(0.0, 1.0);
        let fm = self.melody_fm;
        let fx = [
            self.fx_voice[0].clamp(0.0, 1.0),
            self.fx_voice[1].clamp(0.0, 1.0),
            self.fx_voice[2].clamp(0.0, 1.0),
            self.fx_voice[3].clamp(0.0, 1.0),
            self.fx_voice[4].clamp(0.0, 1.0),
            self.fx_voice[5].clamp(0.0, 1.0),
        ];
        let pad = &mut self.phrases[index];
        pad.voice_locked = true;
        pad.fm = fm;
        pad.morph_a = morph_a;
        pad.morph_b = morph_b;
        pad.morph = morph;
        pad.fx_drive = fx[0];
        pad.fx_delay_mix = fx[1];
        pad.fx_reverb_mix = fx[2];
        pad.fx_flanger_mix = fx[3];
        pad.fx_chorus_mix = fx[4];
        pad.fx_phaser_mix = fx[5];
        pad.release_drift = Some(self.release_drift.clamp(0.0, 1.0));
    }

    fn phrase_clip_voice(pad: &PhrasePad) -> WireClipVoice {
        WireClipVoice {
            fm: pad.fm,
            locked: pad.voice_locked,
            morph_a: pad.morph_a,
            morph_b: pad.morph_b,
            morph: pad.morph,
            drive: pad.fx_drive,
            delay_mix: pad.fx_delay_mix,
            reverb_mix: pad.fx_reverb_mix,
            flanger_mix: pad.fx_flanger_mix,
            chorus_mix: pad.fx_chorus_mix,
            phaser_mix: pad.fx_phaser_mix,
            release_drift: pad.release_drift,
        }
    }

    const SYNTH_PARAM_NAMES: [&'static str; 5] = ["morph", "tone", "level", "attack", "release"];
    /// Ignore a captured-slider sample that jumps more than this in one event.
    /// Capacitive panels (and a finger leaving the track) used to clamp to 0 or 1.
    const SLIDER_JUMP: f32 = 0.40;

    fn vertical_slider_t(track: Rect, py: i32) -> Option<f32> {
        if py < track.y || py >= track.y + track.h {
            return None;
        }
        let y = 1.0 - ((py - track.y) as f32 / track.h.max(1) as f32);
        Some(y.clamp(0.0, 1.0))
    }

    fn accept_slider_value(prev: f32, next: f32, moving: bool) -> bool {
        !moving || (next - prev).abs() <= Self::SLIDER_JUMP
    }

    const SLIDER_DOUBLE_TAP: Duration = Duration::from_millis(300);

    pub fn synth_slider_value(&self, index: usize) -> f32 {
        match index {
            0 => self.synth_params[0],
            1 => self.synth_params[1],
            2 => self.synth_params[2],
            3 => self.release_drift,
            4 => self.synth_width,
            _ => 0.0,
        }
    }

    fn synth_slider_neutral(index: usize) -> f32 {
        if index == 3 { 0.5 } else { 0.0 }
    }

    fn fm_slider_value(&self, index: usize) -> f32 {
        match index {
            4 => self.fm_width,
            5 => self.fm_glide,
            i if i < Layout::FM_SLIDER_COUNT => self.fm_params[i],
            _ => 0.0,
        }
    }

    fn env_slider_value(&self, index: usize) -> f32 {
        match index % Layout::ENV_SLIDER_COUNT {
            0 => self.synth_params[3],
            1 => self.env_decay,
            2 => self.env_sustain,
            _ => self.synth_params[4],
        }
    }

    fn env_slider_neutral(index: usize) -> f32 {
        match index % Layout::ENV_SLIDER_COUNT {
            0 => 0.05,
            1 => 0.0,
            2 => 1.0,
            _ => 0.3,
        }
    }

    fn apply_page_slider_knobs(&mut self, notice: &MidiNotice, outbox: &mut Outbox) -> bool {
        if self.mode == UiMode::Fx && !self.fx_settings_open {
            return false;
        }
        let profile = self.profile_for_notice(notice);
        if !profile.knobs_on_channel(notice.channel) {
            return false;
        }
        let cc = notice.control.unwrap_or(255);
        let Some(knob) = profile.knob_index(cc) else {
            return false;
        };
        let raw = notice.value.unwrap_or(0).min(127) as u8;
        match self.mode {
            UiMode::Synth => {
                if knob >= Layout::SYNTH_SLIDER_COUNT {
                    return false;
                }
                let cur = self.synth_slider_value(knob);
                let unit = midi_core::apply_knob_cc(profile.knob_encoding, cur, raw);
                self.set_synth_slider_unit(knob, unit, false, outbox);
                true
            }
            UiMode::Fm if !self.fm_patches_open && !self.fm_name_open => {
                if knob >= Layout::FM_SLIDER_COUNT {
                    return false;
                }
                let cur = self.fm_slider_value(knob);
                let unit = midi_core::apply_knob_cc(profile.knob_encoding, cur, raw);
                self.set_fm_slider_unit(knob, unit, outbox);
                true
            }
            UiMode::Br => {
                if knob >= Layout::BR_SLIDER_COUNT {
                    return false;
                }
                if self.br_slider_param_index(knob).is_none() {
                    return false;
                }
                let cur = self.br_slider_value(knob);
                let unit = midi_core::apply_knob_cc(profile.knob_encoding, cur, raw);
                self.set_br_slider_unit(knob, unit, outbox);
                true
            }
            UiMode::Eng => {
                if knob >= Layout::ENG_SLIDER_COUNT {
                    return false;
                }
                let cur = self.eng_slider_value(knob);
                let unit = midi_core::apply_knob_cc(profile.knob_encoding, cur, raw);
                self.set_eng_slider_unit(knob, unit, outbox);
                true
            }
            UiMode::Space => {
                if knob >= Layout::SPACE_SLIDER_COUNT {
                    return false;
                }
                let cur = self.space_slider_value(knob);
                let unit = midi_core::apply_knob_cc(profile.knob_encoding, cur, raw);
                self.set_space_slider_unit(knob, unit, outbox);
                true
            }
            UiMode::Env => {
                if knob >= Layout::ENV_SLIDER_COUNT {
                    return false;
                }
                let cur = self.env_slider_value(knob);
                let unit = midi_core::apply_knob_cc(profile.knob_encoding, cur, raw);
                self.set_env_slider_unit(knob, unit, outbox);
                true
            }
            UiMode::Drums if self.kit_edit_open => {
                if knob >= Self::DRUM_MACRO_NAMES.len() {
                    return false;
                }
                let cur = self.edit_drum_macros()[knob];
                let unit = midi_core::apply_knob_cc(profile.knob_encoding, cur, raw);
                self.apply_kit_slider_value(knob, unit, None, outbox);
                true
            }
            UiMode::Fx if self.fx_settings_open => false,
            _ => false,
        }
    }

    fn horizontal_slider_t(track: Rect, px: i32, py: i32) -> Option<f32> {
        if !track.contains(px, py) {
            return None;
        }
        let x = (px - track.x) as f32 / track.w.max(1) as f32;
        Some(x.clamp(0.0, 1.0))
    }

    fn apply_synth_slider(
        &mut self,
        index: usize,
        px: i32,
        py: i32,
        moving: bool,
        outbox: &mut Outbox,
    ) {
        let track = self.layout.synth_slider(index);
        let Some(value) = Self::horizontal_slider_t(track, px, py) else {
            return;
        };
        self.set_synth_slider_unit(index, value, moving, outbox);
    }

    fn set_synth_slider_unit(
        &mut self,
        index: usize,
        value: f32,
        moving: bool,
        outbox: &mut Outbox,
    ) {
        if index >= Layout::SYNTH_SLIDER_COUNT {
            return;
        }
        match index {
            0..=2 => {
                if !Self::accept_slider_value(self.synth_params[index], value, moving) {
                    return;
                }
                self.synth_params[index] = value;
                outbox.synth(Self::SYNTH_PARAM_NAMES[index], value);
                if index == 0 {
                    self.sync_wave_bank();
                }
                self.status_line = format!("{} {:.2}", Self::SYNTH_PARAM_NAMES[index], value);
            }
            3 => {
                if !Self::accept_slider_value(self.release_drift, value, moving) {
                    return;
                }
                self.release_drift = value;
                outbox.synth("release_drift", value);
                let semis = jambox_core::release_drift_semis(value);
                self.status_line = format!("release drift {semis:+.1} st");
            }
            4 => {
                if !Self::accept_slider_value(self.synth_width, value, moving) {
                    return;
                }
                self.synth_width = value;
                outbox.synth("width", value);
                self.status_line = format!("width {:.2}", value);
            }
            _ => return,
        }
        self.mark_dirty();
    }

    const FM_PARAM_NAMES: [&'static str; 4] = ["fm_clang", "fm_tail", "fm_bright", "fm_hit"];
    const FM_PARAM_LABELS: [&'static str; 4] = ["RATIO", "OUT", "FOLD", "ENV"];

    pub fn fm_patch(&self) -> jambox_core::FmPatch {
        jambox_core::FmPatch {
            ops: self.fm_ops,
            matrix: self.fm_matrix,
        }
    }

    pub fn fm_drag(&self) -> Option<(usize, i32, i32)> {
        self.fingers.iter().find_map(|f| {
            if !f.active {
                return None;
            }
            match f.surface {
                Surface::FmGraph { from } => Some((from, f.px, f.py)),
                _ => None,
            }
        })
    }

    fn sync_fm_sliders_from_op(&mut self) {
        let op = self.fm_ops[self.fm_selected];
        self.fm_params = [op.ratio, op.audio, op.fold, op.env];
    }

    fn apply_fm_patch(&mut self, index: usize) {
        let patch = jambox_core::fm_recipe_patch(index);
        self.fm_recipe = index % jambox_core::FM_RECIPE_COUNT;
        self.fm_user_live = false;
        self.fm_user_index = None;
        self.fm_patch_name = jambox_core::fm_recipe(self.fm_recipe).label.into();
        self.fm_ops = patch.ops;
        self.fm_matrix = patch.matrix;
        self.fm_selected = 3;
        self.sync_fm_sliders_from_op();
    }

    fn fm_snapshot(&self) -> session::FmUserPatch {
        session::FmUserPatch::from_six(
            self.fm_ops
                .map(|op| [op.ratio, op.audio, op.fold, op.env, op.sustain]),
            self.fm_matrix,
        )
    }

    fn apply_fm_snapshot(&mut self, patch: session::FmUserPatch) {
        let (ops, matrix) = patch.to_six();
        for (i, [ratio, audio, fold, env, sustain]) in ops.into_iter().enumerate() {
            self.fm_ops[i].ratio = ratio;
            self.fm_ops[i].audio = audio;
            self.fm_ops[i].fold = fold;
            self.fm_ops[i].env = env;
            self.fm_ops[i].sustain = sustain;
        }
        self.fm_matrix = matrix;
        self.sync_fm_sliders_from_op();
    }

    fn remember_fm(&mut self) {
        self.fm_undo.push(FmUndo {
            recipe: self.fm_recipe,
            user_live: self.fm_user_live,
            user_index: self.fm_user_index,
            name: self.fm_patch_name.clone(),
            patch: self.fm_snapshot(),
        });
        if self.fm_undo.len() > 24 {
            self.fm_undo.remove(0);
        }
    }

    fn br_params_from_preset(index: usize) -> [f32; jambox_core::BR_PARAM_COUNT] {
        let patch = jambox_core::BrPatch::from_preset(index);
        let mut out = [0.0f32; jambox_core::BR_PARAM_COUNT];
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = patch.param(i);
        }
        out
    }

    fn push_br_params(&self, outbox: &mut Outbox) {
        outbox.synth("br_preset", self.br_preset as f32);
        for (i, &unit) in self.br_params.iter().enumerate() {
            outbox.synth(
                "br_param",
                jambox_core::pack_br_param(i, unit),
            );
        }
    }

    fn push_eng_params(&self, outbox: &mut Outbox) {
        outbox.synth("clipper_engine", self.eng_engine as f32);
        for (i, &unit) in self.eng_params.iter().enumerate() {
            outbox.synth(
                "clipper_param",
                jambox_core::pack_clipper_param(i, unit),
            );
        }
        // FM-style mono flag for ACID (default on). Harmless for other ENGs.
        outbox.synth("acid_mono", if self.acid_mono { 1.0 } else { 0.0 });
    }

    pub fn eng_slider_value(&self, index: usize) -> f32 {
        self.eng_params
            .get(index % jambox_core::CLIPPER_PARAM_COUNT)
            .copied()
            .unwrap_or(0.5)
    }

    pub fn set_eng_slider_unit(&mut self, index: usize, unit: f32, outbox: &mut Outbox) {
        let index = index % jambox_core::CLIPPER_PARAM_COUNT;
        self.eng_params[index] = unit.clamp(0.0, 1.0);
        outbox.synth(
            "clipper_param",
            jambox_core::pack_clipper_param(index, self.eng_params[index]),
        );
    }

    fn eng_step_engine(&mut self, delta: i32, outbox: &mut Outbox) {
        let n = jambox_core::CLIPPER_ENGINE_COUNT as i32;
        let cur = self.eng_engine as i32;
        let next = (cur + delta).rem_euclid(n) as usize;
        self.eng_engine = next;
        let id = jambox_core::ClipperEngineId::from_index(next);
        let defaults = id.default_params();
        for (i, v) in defaults.iter().enumerate() {
            self.eng_params[i] = *v as f32 / 127.0;
        }
        self.push_eng_params(outbox);
        outbox.synth("clipper_engine", next as f32);
    }

    fn push_space_params(&self, outbox: &mut Outbox) {
        outbox.synth("level", self.synth_params[2]);
        for index in 0..jambox_core::SPACE_PARAM_COUNT {
            outbox.synth(
                "space_param",
                jambox_core::pack_space_param(index, self.space.get(index)),
            );
        }
    }

    pub fn space_slider_value(&self, index: usize) -> f32 {
        if index == jambox_core::SPACE_UI_LEVEL {
            self.synth_params[2]
        } else {
            self.space.get(index)
        }
    }

    /// Right-aligned readout on a SPACE row.
    pub fn space_slider_text(&self, index: usize) -> String {
        if index == jambox_core::SPACE_UI_LEVEL {
            format!("{:.0}%", self.synth_params[2] * 100.0)
        } else {
            self.space.value_text(index)
        }
    }

    fn space_slider_default(index: usize) -> f32 {
        if index == jambox_core::SPACE_UI_LEVEL {
            0.8
        } else {
            jambox_core::SpaceParams::default().get(index)
        }
    }

    /// Top-down pad: the head sits in the middle, the rim is the RANGE edge.
    fn apply_space_pad(&mut self, px: i32, py: i32, outbox: &mut Outbox) {
        let (cx, cy, radius) = self.layout.space_pad_circle();
        let r = radius.max(1) as f32;
        let x = (px - cx) as f32 / r;
        let y = (cy - py) as f32 / r;
        let (azim, dist) = jambox_core::space_pad_to_polar(x, y);
        if let Some(azim) = azim {
            self.space.set(jambox_core::SPACE_UI_AZIM, azim);
            outbox.synth(
                "space_param",
                jambox_core::pack_space_param(jambox_core::SPACE_UI_AZIM, azim),
            );
        }
        self.space.set(jambox_core::SPACE_UI_DIST, dist);
        outbox.synth(
            "space_param",
            jambox_core::pack_space_param(jambox_core::SPACE_UI_DIST, dist),
        );
        self.status_line = format!(
            "SOURCE {}  {}",
            self.space.value_text(jambox_core::SPACE_UI_AZIM),
            self.space.value_text(jambox_core::SPACE_UI_DIST)
        );
        self.mark_dirty();
    }

    fn apply_space_slider(&mut self, index: usize, px: i32, py: i32, outbox: &mut Outbox) {
        let track = self.layout.space_slider(index);
        let Some(value) = Self::horizontal_slider_t(track, px, py) else {
            return;
        };
        self.set_space_slider_unit(index, value, outbox);
    }

    fn set_space_slider_unit(&mut self, index: usize, value: f32, outbox: &mut Outbox) {
        if index >= Layout::SPACE_SLIDER_COUNT {
            return;
        }
        let value = value.clamp(0.0, 1.0);
        if index == jambox_core::SPACE_UI_LEVEL {
            self.synth_params[2] = value;
            outbox.synth("level", value);
        } else {
            self.space.set(index, value);
            outbox.synth("space_param", jambox_core::pack_space_param(index, value));
        }
        self.status_line = format!(
            "{} {}",
            jambox_core::SPACE_SLIDER_LABELS[index],
            self.space_slider_text(index)
        );
        self.mark_dirty();
    }

    fn select_br_preset(&mut self, index: usize, outbox: &mut Outbox) {
        self.br_preset = index % jambox_core::BR_PRESET_COUNT;
        self.br_params = Self::br_params_from_preset(self.br_preset);
        self.push_br_params(outbox);
        let preset = jambox_core::BR_PRESETS[self.br_preset];
        self.status_line = format!("{} — {}", preset.label, preset.hint);
        self.mark_dirty();
    }

    fn br_slider_param_index(&self, slider: usize) -> Option<usize> {
        let page = self.br_page % jambox_core::BR_PAGE_LABELS.len();
        jambox_core::br_ui_param_index(page, slider)
    }

    pub fn br_slider_value(&self, slider: usize) -> f32 {
        let Some(param) = self.br_slider_param_index(slider) else {
            return 0.0;
        };
        self.br_params[param]
    }

    fn br_slider_default(&self, slider: usize) -> f32 {
        let Some(param) = self.br_slider_param_index(slider) else {
            return 0.0;
        };
        if param == 8 {
            return jambox_core::BR_FILTER_CENTER_UNIT;
        }
        if param == 10 || param == 15 {
            return jambox_core::BR_PITCH_CENTER_UNIT;
        }
        jambox_core::BrPatch::from_preset(self.br_preset).param(param)
    }

    fn apply_eng_slider(&mut self, slider: usize, px: i32, py: i32, outbox: &mut Outbox) {
        let track = self.layout.br_slider(slider);
        let Some(value) = Self::horizontal_slider_t(track, px, py) else {
            return;
        };
        self.set_eng_slider_unit(slider, value, outbox);
    }

    fn apply_br_slider(&mut self, slider: usize, px: i32, py: i32, outbox: &mut Outbox) {
        let Some(param) = self.br_slider_param_index(slider) else {
            return;
        };
        let track = self.layout.br_slider(slider);
        let Some(value) = Self::horizontal_slider_t(track, px, py) else {
            return;
        };
        self.set_br_slider_unit(slider, value, outbox);
        let _ = param;
    }

    fn set_br_slider_unit(&mut self, slider: usize, value: f32, outbox: &mut Outbox) {
        let Some(param) = self.br_slider_param_index(slider) else {
            return;
        };
        let value = value.clamp(0.0, 1.0);
        self.br_params[param] = value;
        outbox.synth("br_param", jambox_core::pack_br_param(param, value));
        let page = self.br_page % jambox_core::BR_PAGE_LABELS.len();
        let label = jambox_core::BR_SLIDER_LABELS[page][slider];
        self.status_line = if param == 8 {
            format!("{label} {}", jambox_core::br_filter_display(value))
        } else if param == 10 || param == 15 {
            format!("{label} {}", jambox_core::br_pitch_display(value))
        } else if (param == 0 || param == 3) && !jambox_core::br_unison_gate_open(self.br_params[2]) {
            format!("{label} {:.2} — raise UNISON", value)
        } else {
            format!("{label} {:.2}", value)
        };
        self.mark_dirty();
    }

    fn push_fm_params(&self, outbox: &mut Outbox) {
        // Named user patches must not re-apply `fm_recipe`: that resets the
        // engine to the *previous* recipe (including per-op sustain) before the
        // overlay runs. Recipes still start from their baked graph.
        if !self.fm_user_live {
            outbox.synth("fm_recipe", self.fm_recipe as f32);
        }
        outbox.synth("fm_clear", 1.0);
        for src in 0..jambox_core::FM_OP_COUNT {
            for dst in 0..jambox_core::FM_OP_COUNT {
                let amount = self.fm_matrix[src][dst];
                if amount > 0.02 {
                    outbox.synth("fm_connect", jambox_core::pack_fm_link(src, dst, amount));
                }
            }
        }
        for i in 0..jambox_core::FM_OP_COUNT {
            outbox.synth("fm_op", i as f32);
            let op = self.fm_ops[i];
            outbox.synth("fm_clang", op.ratio);
            outbox.synth("fm_tail", op.audio);
            outbox.synth("fm_bright", op.fold);
            outbox.synth("fm_hit", op.env);
            // Sustain used to be recipe-only on the wire; without this, the first
            // select of a user patch kept the prior recipe's held levels.
            outbox.synth("fm_sustain", op.sustain);
        }
        outbox.synth("fm_op", self.fm_selected as f32);
        outbox.synth("fm_width", self.fm_width);
        outbox.synth("fm_mono", if self.fm_mono { 1.0 } else { 0.0 });
        outbox.synth("fm_glide", self.fm_glide);
    }

    fn select_fm_recipe(&mut self, index: usize, outbox: &mut Outbox) {
        self.remember_fm();
        self.apply_fm_patch(index);
        self.push_fm_params(outbox);
        let rec = jambox_core::fm_recipe(self.fm_recipe);
        self.status_line = rec.hint.into();
        self.mark_dirty();
    }

    fn select_fm_op(&mut self, index: usize, outbox: &mut Outbox) {
        self.fm_selected = index % jambox_core::FM_OP_COUNT;
        self.sync_fm_sliders_from_op();
        outbox.synth("fm_op", self.fm_selected as f32);
        self.status_line = format!("op {}", jambox_core::OP_NAMES[self.fm_selected]);
        self.mark_dirty();
    }

    fn connect_fm(&mut self, from: usize, to: usize, amount: f32, outbox: &mut Outbox) {
        let from = from % jambox_core::FM_OP_COUNT;
        let to = to % jambox_core::FM_OP_COUNT;
        if self.fm_matrix[from][to] > 0.02 {
            self.erase_fm_link(from, to, outbox);
            return;
        }
        self.remember_fm();
        let amount = amount.clamp(0.25, 0.95);
        self.fm_matrix[from][to] = amount;
        self.fm_user_live = false;
        self.fm_user_index = None;
        outbox.synth("fm_connect", jambox_core::pack_fm_link(from, to, amount));
        self.status_line = if from == to {
            format!("{} feedback · tap ring to erase", jambox_core::OP_NAMES[from])
        } else {
            format!(
                "{} → {} · tap wire to erase",
                jambox_core::OP_NAMES[from],
                jambox_core::OP_NAMES[to]
            )
        };
        self.mark_dirty();
    }

    /// Erase one FM operator connection (modulation wire / feedback ring).
    fn erase_fm_link(&mut self, from: usize, to: usize, outbox: &mut Outbox) {
        let from = from % jambox_core::FM_OP_COUNT;
        let to = to % jambox_core::FM_OP_COUNT;
        if self.fm_matrix[from][to] <= 0.02 {
            return;
        }
        self.remember_fm();
        self.fm_matrix[from][to] = 0.0;
        self.fm_user_live = false;
        self.fm_user_index = None;
        self.push_fm_params(outbox);
        self.status_line = if from == to {
            format!("erased {} feedback", jambox_core::OP_NAMES[from])
        } else {
            format!(
                "erased {} → {}",
                jambox_core::OP_NAMES[from],
                jambox_core::OP_NAMES[to]
            )
        };
        self.mark_dirty();
    }

    fn clear_fm_links(&mut self, outbox: &mut Outbox) {
        self.remember_fm();
        self.fm_user_live = false;
        self.fm_user_index = None;
        self.fm_matrix = [[0.0; jambox_core::FM_OP_COUNT]; jambox_core::FM_OP_COUNT];
        outbox.synth("fm_clear", 1.0);
        self.status_line = "links cleared".into();
        self.mark_dirty();
    }

    /// Delete the currently selected saved FM patch (user slots only; recipes stay).
    ///
    /// Matches song/preset destructive DEL: select first, then red DEL — no confirm.
    fn delete_selected_fm_patch(&mut self, outbox: &mut Outbox) {
        let Some(index) = self.fm_user_index.filter(|&i| i < self.fm_patches.len()) else {
            self.status_line = "select a saved patch to delete".into();
            self.mark_dirty();
            return;
        };
        if !self.fm_user_live {
            self.status_line = "select a saved patch to delete".into();
            self.mark_dirty();
            return;
        }
        let name = self.fm_patches[index].name.clone();
        self.fm_patches.remove(index);
        self.fm_user = self.fm_patches.last().map(|p| p.patch);
        if let Some(cur) = self.fm_user_index {
            if cur == index {
                self.fm_user_live = false;
                self.fm_user_index = None;
                // Fall back to the active recipe so the board isn't orphaned.
                self.apply_fm_patch(self.fm_recipe);
                self.push_fm_params(outbox);
            } else if cur > index {
                self.fm_user_index = Some(cur - 1);
            }
        }
        self.status_line = format!("deleted {name}");
        self.mark_dirty();
    }

    fn undo_fm(&mut self, outbox: &mut Outbox) {
        let Some(patch) = self.fm_undo.pop() else {
            self.status_line = "nothing to undo".into();
            self.mark_dirty();
            return;
        };
        self.fm_recipe = patch.recipe;
        self.fm_user_live = patch.user_live;
        self.fm_user_index = patch.user_index;
        self.fm_patch_name = patch.name;
        self.apply_fm_snapshot(patch.patch);
        self.push_fm_params(outbox);
        self.status_line = "undid last FM edit".into();
        self.mark_dirty();
    }

    fn open_fm_patches(&mut self) {
        self.fm_name_open = false;
        self.fm_patches_open = true;
        self.fm_patch_scroll = 0;
        self.status_line = "patches · tap to load · DEL removes saved".into();
        self.mark_dirty();
    }

    fn open_fm_name(&mut self) {
        self.fm_patches_open = false;
        self.fm_name_open = true;
        self.fm_name_buf = self.fm_patch_name.clone();
        self.status_line = "name this patch".into();
        self.mark_dirty();
    }

    fn type_fm_name(&mut self, index: u8) {
        let label = crate::layout::fm_name_key_label(index as usize);
        match label {
            "DEL" => {
                self.fm_name_buf.pop();
            }
            "SP" => {
                if !self.fm_name_buf.is_empty()
                    && !self.fm_name_buf.ends_with(' ')
                    && self.fm_name_buf.len() < 12
                {
                    self.fm_name_buf.push(' ');
                }
            }
            "" => {}
            other => {
                if self.fm_name_buf.len() < 12 {
                    self.fm_name_buf.push_str(other);
                }
            }
        }
        self.mark_dirty();
    }

    fn commit_fm_name(&mut self) {
        let name = clean_fm_patch_name(&self.fm_name_buf);
        let body = self.fm_snapshot();
        if let Some(index) = self.fm_patches.iter().position(|p| p.name == name) {
            self.fm_patches[index].patch = body;
            self.fm_user_index = Some(index);
        } else if self.fm_patches.len() >= 32 {
            self.status_line = "patch list is full".into();
            self.mark_dirty();
            return;
        } else {
            self.fm_patches.push(session::FmNamedPatch {
                name: name.clone(),
                patch: body,
            });
            self.fm_user_index = Some(self.fm_patches.len() - 1);
        }
        self.fm_patch_name = name;
        self.fm_user_live = true;
        self.fm_user = Some(body);
        self.fm_name_open = false;
        self.status_line = format!("saved {}", self.fm_patch_name);
        self.mark_dirty();
    }

    fn load_fm_patch_index(&mut self, index: usize, outbox: &mut Outbox) {
        if index < jambox_core::FM_RECIPE_COUNT {
            self.select_fm_recipe(index, outbox);
            return;
        }
        let user = index - jambox_core::FM_RECIPE_COUNT;
        let Some(named) = self.fm_patches.get(user).cloned() else {
            return;
        };
        self.remember_fm();
        self.apply_fm_snapshot(named.patch);
        self.fm_user_live = true;
        self.fm_user_index = Some(user);
        self.fm_patch_name = named.name;
        self.fm_user = Some(named.patch);
        self.push_fm_params(outbox);
        self.status_line = self.fm_patch_name.clone();
        self.mark_dirty();
    }

    fn finish_fm_draw(&mut self, from: usize, px: i32, py: i32, outbox: &mut Outbox) {
        const TAP_PX: f32 = 24.0;
        let (sx, sy) = self.layout.fm_op_center(from);
        let dist = ((px - sx) as f32).hypot((py - sy) as f32);
        if let Some(to) = self.layout.fm_op_hit(px, py) {
            if dist >= TAP_PX {
                if self.fm_selected != from {
                    self.select_fm_op(from, outbox);
                }
                self.connect_fm(from, to, 0.7, outbox);
                return;
            }
        }
        self.select_fm_op(from, outbox);
    }

    fn toggle_fm_mono(&mut self, outbox: &mut Outbox) {
        self.fm_mono = !self.fm_mono;
        outbox.synth("fm_mono", if self.fm_mono { 1.0 } else { 0.0 });
        self.status_line = if self.fm_mono { "FM MONO on" } else { "FM MONO off" }.into();
        self.mark_dirty();
    }

    fn toggle_acid_mono(&mut self, outbox: &mut Outbox) {
        self.acid_mono = !self.acid_mono;
        outbox.synth("acid_mono", if self.acid_mono { 1.0 } else { 0.0 });
        self.status_line = if self.acid_mono {
            "ACID MONO on"
        } else {
            "ACID MONO off"
        }
        .into();
        self.mark_dirty();
    }

    fn apply_fm_slider(&mut self, index: usize, py: i32, outbox: &mut Outbox) {
        if index >= Layout::FM_SLIDER_COUNT {
            return;
        }
        let track = self.layout.fm_slider(index);
        let Some(value) = Self::vertical_slider_t(track, py) else {
            return;
        };
        self.set_fm_slider_unit(index, value, outbox);
    }

    fn set_fm_slider_unit(&mut self, index: usize, value: f32, outbox: &mut Outbox) {
        if index >= Layout::FM_SLIDER_COUNT {
            return;
        }
        let value = value.clamp(0.0, 1.0);
        if index == 4 {
            self.fm_width = value;
            outbox.synth("fm_width", value);
            self.status_line = format!("FM WIDTH {:.2}", value);
            self.mark_dirty();
            return;
        }
        if index == 5 {
            self.fm_glide = value;
            outbox.synth("fm_glide", value);
            self.status_line = format!("FM GLIDE {:.2}", value);
            self.mark_dirty();
            return;
        }
        self.fm_params[index] = value;
        let op = &mut self.fm_ops[self.fm_selected];
        match index {
            0 => op.ratio = value,
            1 => op.audio = value,
            2 => op.fold = value,
            _ => op.env = value,
        }
        // Always re-select before the knob so ops E/F (4/5) cannot land on a
        // stale engine selection if an earlier batch ended on another op.
        outbox.synth("fm_op", self.fm_selected as f32);
        outbox.synth(Self::FM_PARAM_NAMES[index], value);
        self.status_line = if index == 0 {
            format!("RATIO {}", jambox_core::clang_label(value))
        } else {
            format!("{} {:.2}", Self::FM_PARAM_LABELS[index], value)
        };
        self.mark_dirty();
    }

    const FX_PARAM_NAMES: [&'static str; 6] = [
        "drive",
        "delay_mix",
        "reverb_mix",
        "flanger_mix",
        "chorus_mix",
        "phaser_mix",
    ];
    pub const FX_INSERT_LABELS: [&'static str; 6] =
        ["DRIVE", "DELAY", "REVERB", "FLANGE", "CHORUS", "PHASER"];

    /// Secondary params for EFFECTS edit sheets: `(json_key, UI label)`.
    /// Drive has no secondary knobs — edit sheet exposes the same amount for fine control.
    pub fn effect_detail_params(effect: usize) -> &'static [(&'static str, &'static str)] {
        match effect {
            0 => &[("drive", "AMOUNT")],
            1 => &[("delay_time", "TIME"), ("delay_fb", "FEEDBACK")],
            2 => &[("reverb_size", "SIZE")],
            3 => &[
                ("flanger_rate", "RATE"),
                ("flanger_depth", "DEPTH"),
                ("flanger_fb", "FEEDBACK"),
            ],
            4 => &[("chorus_rate", "RATE"), ("chorus_depth", "DEPTH")],
            5 => &[
                ("phaser_rate", "RATE"),
                ("phaser_depth", "DEPTH"),
                ("phaser_fb", "FEEDBACK"),
            ],
            _ => &[],
        }
    }

    fn push_fx_param(&mut self, name: &str, value: f32, outbox: &mut Outbox) {
        match self.fx_target {
            FxEditTarget::Bus => outbox.fx_bus(name, value),
            FxEditTarget::Voice => self.push_voice_fx(name, value, outbox),
            FxEditTarget::DrumGroup => outbox.fx_drum_group(name, value),
        }
    }

    fn push_fx_detail_target(&mut self, target: FxEditTarget, outbox: &mut Outbox) {
        let detail = self.fx_detail[target.index()];
        let prev = self.fx_target;
        self.fx_target = target;
        for (name, value) in [
            ("delay_time", detail.delay_time),
            ("delay_fb", detail.delay_fb),
            ("reverb_size", detail.reverb_size),
            ("flanger_rate", detail.flanger_rate),
            ("flanger_depth", detail.flanger_depth),
            ("flanger_fb", detail.flanger_fb),
            ("chorus_rate", detail.chorus_rate),
            ("chorus_depth", detail.chorus_depth),
            ("phaser_rate", detail.phaser_rate),
            ("phaser_depth", detail.phaser_depth),
            ("phaser_fb", detail.phaser_fb),
        ] {
            self.push_fx_param(name, value, outbox);
        }
        self.fx_target = prev;
    }

    fn apply_effect_detail_slider(
        &mut self,
        param_index: usize,
        px: i32,
        py: i32,
        outbox: &mut Outbox,
    ) {
        let Some(effect) = self.effects_edit else {
            return;
        };
        let params = Self::effect_detail_params(effect);
        let Some(&(name, label)) = params.get(param_index) else {
            return;
        };
        let track = self.layout.effects_detail_slider(param_index);
        let Some(value) = Self::horizontal_slider_t(track, px, py) else {
            return;
        };
        if name == "drive" {
            // Drive's only knob is the wet/amount — keep the main row in sync.
            match self.fx_target {
                FxEditTarget::Bus => self.fx_bus[0] = value,
                FxEditTarget::Voice => self.fx_voice[0] = value,
                FxEditTarget::DrumGroup => self.fx_drum[0] = value,
            }
            self.push_fx_param("drive", value, outbox);
            self.status_line = format!("{} drive {:.2}", self.fx_target.label(), value);
            self.mark_dirty();
            return;
        }
        let ti = self.fx_target.index();
        if !self.fx_detail[ti].set(name, value) {
            return;
        }
        if name == "flanger_rate" && self.fx_target == FxEditTarget::Voice {
            self.fx_flanger_rate = value;
        }
        self.push_fx_param(name, value, outbox);
        self.status_line = format!(
            "{} {} {:.2}",
            self.fx_target.label(),
            label.to_ascii_lowercase(),
            value
        );
        self.mark_dirty();
    }

    pub fn effect_detail_value(&self, name: &str) -> f32 {
        if name == "drive" {
            return match self.fx_target {
                FxEditTarget::Bus => self.fx_bus[0],
                FxEditTarget::Voice => self.fx_voice[0],
                FxEditTarget::DrumGroup => self.fx_drum[0],
            };
        }
        self.fx_detail[self.fx_target.index()]
            .get(name)
            .unwrap_or(0.0)
    }
    const DRUM_MACRO_NAMES: [&'static str; 5] = [
        "drum_tone",
        "drum_noise",
        "drum_pitch",
        "drum_decay",
        "drum_amp",
    ];
    const DRUM_MACRO_LABELS: [&'static str; 5] = ["TONE", "SNAP", "PITCH", "DECAY", "LEVEL"];

    fn selected_kit_note(&self) -> u8 {
        let cell = phrases::PHRASE_GRID_CELLS[self.kit_selected.min(15)];
        self.controller_profile.note_for_phrase_cell(cell)
    }

    pub fn selected_drum_model(&self) -> DrumModel {
        drum_model_for_note(self.selected_kit_note())
    }

    /// Move KIT focus to the pad that owns `note`. Leaves every voice's macros
    /// untouched — playing snare loud must not rewrite kick's LEVEL.
    fn focus_kit_pad_for_note(&mut self, channel: u8, note: u8) {
        if channel != DRUM_CHANNEL || self.mode != UiMode::Drums {
            return;
        }
        let Some(index) = (0..16).find(|&i| {
            let cell = phrases::PHRASE_GRID_CELLS[i];
            self.controller_profile.note_for_phrase_cell(cell) == note
        }) else {
            return;
        };
        if self.kit_selected != index || self.kit_all_drums {
            self.kit_selected = index;
            self.kit_all_drums = false;
            if self.kit_edit_open {
                self.kit_wave_dirty = true;
            }
            self.mark_dirty();
        }
    }

    fn edit_source_macros(&self) -> [f32; 5] {
        self.drum_macros[self.selected_drum_model().index()]
    }

    pub fn edit_drum_macros(&self) -> [f32; 5] {
        if self.kit_all_drums {
            self.drum_group_macros
        } else {
            self.edit_source_macros()
        }
    }

    pub fn drum_repeat_for_note(&self, note: u8) -> RepeatDivisionChoice {
        self.drum_repeat[drum_model_for_note(note).index()]
    }

    fn recording_origin(&self) -> Option<Instant> {
        if self.seq.is_recording() {
            self.seq.rec_origin()
        } else if self.pads_recording.is_some() {
            self.pad_rec_started
        } else {
            None
        }
    }

    fn record_bpm(&self) -> f32 {
        if self.seq.is_recording() {
            self.seq.bpm
        } else {
            self.bpm
        }
    }

    fn lock_repeat_owner(note: u8) -> u32 {
        hw_repeat_owner(note)
    }

    fn drum_repeat_slots(&self) -> [u8; 16] {
        let mut slots = [0u8; 16];
        for (i, choice) in self.drum_repeat.iter().enumerate() {
            slots[i] = choice.as_slot();
        }
        slots
    }

    fn drum_repeat_save_slots(&self) -> Vec<u8> {
        self.drum_repeat.iter().map(|c| c.as_slot()).collect()
    }

    /// Restore saved repeat slots. Missing entries (shorter/older lists) → Off.
    fn set_drum_repeat_slots(&mut self, slots: &[u8]) {
        for (i, choice) in self.drum_repeat.iter_mut().enumerate() {
            *choice = slots
                .get(i)
                .map_or(RepeatDivisionChoice::Off, |&s| RepeatDivisionChoice::from_slot(s));
        }
    }

    fn sync_drum_repeat_map(&mut self, outbox: &mut Outbox) {
        outbox.drum_repeat_map(self.drum_repeat_slots(), self.drum_repeat_lock);
    }

    fn repeat_voice_active(&self, index: usize) -> bool {
        self.repeat_held[index] > 0 || self.repeat_latched[index]
    }

    fn arm_repeat_voice(&mut self, note: u8, now: Instant) {
        let index = drum_model_for_note(note).index();
        self.repeat_capture_note[index] = note;
        self.repeat_capture_due[index] = None;
        let Some(origin) = self.recording_origin() else {
            return;
        };
        let Some(interval) = self
            .drum_repeat_for_note(note)
            .interval_secs(self.record_bpm())
        else {
            return;
        };
        if interval <= 0.0 {
            return;
        }
        let t = now.saturating_duration_since(origin).as_secs_f64();
        let next = (t / interval).floor() * interval + interval;
        self.repeat_capture_due[index] = Some(origin + Duration::from_secs_f64(next.max(0.0)));
    }

    /// Stamp a note-repeat pad-down onto the same capture grid later hits use.
    ///
    /// Free-timing `push_note` for the first hit + grid-locked follow-ups made
    /// `trim_loop_take` shift an off-grid onset to t=0 and warp 1/4·1/2 spacing
    /// (SEQ playback then sounded like the wrong BPM).
    fn record_repeat_note_on_at(&mut self, note: u8, velocity: u8, at: Instant) {
        let Some(interval) = self
            .drum_repeat_for_note(note)
            .interval_secs(self.record_bpm())
            .filter(|i| *i > 0.0)
        else {
            self.seq.push_note(true, DRUM_CHANNEL, note, velocity);
            self.push_pad_rec(true, DRUM_CHANNEL, note, velocity);
            return;
        };
        if let Some(origin) = self.recording_origin() {
            let t = at.saturating_duration_since(origin).as_secs_f64();
            let snapped = (t / interval).floor() * interval;
            if self.seq.is_recording() {
                self.seq
                    .push_note_at(true, DRUM_CHANNEL, note, velocity, snapped.max(0.0));
            }
            if self.pads_recording.is_some() {
                self.push_pad_rec_at(true, DRUM_CHANNEL, note, velocity, snapped.max(0.0));
            }
        } else {
            self.seq.push_note(true, DRUM_CHANNEL, note, velocity);
            self.push_pad_rec(true, DRUM_CHANNEL, note, velocity);
        }
    }

    fn hold_repeat_voice(&mut self, note: u8, now: Instant) {
        let index = drum_model_for_note(note).index();
        self.repeat_held[index] = self.repeat_held[index].saturating_add(1);
        if self.repeat_held[index] == 1 && !self.repeat_latched[index] {
            self.arm_repeat_voice(note, now);
        }
    }

    fn release_repeat_voice(&mut self, index: usize) {
        self.repeat_held[index] = self.repeat_held[index].saturating_sub(1);
        if !self.repeat_voice_active(index) {
            self.repeat_capture_due[index] = None;
        }
    }

    fn stop_repeat_voice(&mut self, index: usize, outbox: &mut Outbox) {
        let note = self.repeat_capture_note[index];
        if note > 0 || self.repeat_latched[index] {
            outbox.repeat(
                Self::lock_repeat_owner(note),
                RepeatPhase::Up,
                note,
                DRUM_CHANNEL,
                110,
                self.drum_repeat_for_note(note).as_wire(),
            );
        }
        self.repeat_latched[index] = false;
        self.repeat_held[index] = 0;
        self.repeat_capture_due[index] = None;
    }

    fn clear_drum_repeats(&mut self, outbox: &mut Outbox) {
        for index in 0..DRUM_MODEL_COUNT {
            if self.repeat_voice_active(index) {
                self.stop_repeat_voice(index, outbox);
            }
        }
        self.repeat_held = [0; DRUM_MODEL_COUNT];
        self.repeat_latched = [false; DRUM_MODEL_COUNT];
        self.repeat_capture_due = [None; DRUM_MODEL_COUNT];
    }

    fn toggle_drum_repeat_lock(&mut self, outbox: &mut Outbox) {
        self.drum_repeat_lock = !self.drum_repeat_lock;
        if !self.drum_repeat_lock {
            for index in 0..DRUM_MODEL_COUNT {
                if self.repeat_latched[index] && self.repeat_held[index] == 0 {
                    self.stop_repeat_voice(index, outbox);
                } else {
                    self.repeat_latched[index] = false;
                }
            }
        }
        self.sync_drum_repeat_map(outbox);
        self.status_line = if self.drum_repeat_lock {
            "REPEAT LOCK — tap a pad to latch the grid".into()
        } else {
            "REPEAT HOLD — keep the pad down".into()
        };
        self.push_log(self.status_line.clone());
        self.mark_dirty();
    }

    /// Start or toggle an on-screen drum. Returns whether lift should stop a hold-repeat.
    fn begin_screen_drum(&mut self, note: u8, gesture: u32, outbox: &mut Outbox) -> bool {
        let repeat = self.drum_repeat_for_note(note);
        let index = drum_model_for_note(note).index();
        if !repeat.is_on() {
            outbox.note_on(DRUM_CHANNEL, note, 110);
            self.seq.push_note(true, DRUM_CHANNEL, note, 110);
            self.push_pad_rec(true, DRUM_CHANNEL, note, 110);
            return false;
        }
        if self.drum_repeat_lock && self.repeat_latched[index] {
            self.stop_repeat_voice(index, outbox);
            self.status_line = format!("{} repeat off", drum_model_for_note(note).name());
            return false;
        }
        let owner = if self.drum_repeat_lock {
            Self::lock_repeat_owner(note)
        } else {
            gesture
        };
        outbox.repeat(
            owner,
            RepeatPhase::Down,
            note,
            DRUM_CHANNEL,
            110,
            repeat.as_wire(),
        );
        let now = Instant::now();
        self.record_repeat_note_on_at(note, 110, now);
        self.hold_repeat_voice(note, now);
        if self.drum_repeat_lock {
            self.repeat_latched[index] = true;
        }
        true
    }

    fn release_screen_drum(
        &mut self,
        note: u8,
        gesture: u32,
        repeating: bool,
        outbox: &mut Outbox,
    ) {
        let index = drum_model_for_note(note).index();
        if repeating && !(self.drum_repeat_lock && self.repeat_latched[index]) {
            outbox.repeat(
                gesture,
                RepeatPhase::Up,
                note,
                DRUM_CHANNEL,
                110,
                self.drum_repeat_for_note(note).as_wire(),
            );
        } else if !repeating {
            outbox.note_off(DRUM_CHANNEL, note);
        }
        if repeating {
            self.release_repeat_voice(index);
        }
        self.seq.push_note(false, DRUM_CHANNEL, note, 0);
        self.push_pad_rec(false, DRUM_CHANNEL, note, 0);
    }

    fn handle_hardware_drum_repeat(&mut self, note: u8, on: bool, outbox: &mut Outbox) -> bool {
        if !self.drum_repeat_for_note(note).is_on() {
            return false;
        }
        let index = drum_model_for_note(note).index();
        if on {
            if self.drum_repeat_lock && self.repeat_latched[index] {
                self.stop_repeat_voice(index, outbox);
                self.push_log(format!("midi lock off n{note}"));
                return true;
            }
            let now = Instant::now();
            if self.drum_repeat_lock {
                self.repeat_latched[index] = true;
                self.arm_repeat_voice(note, now);
            } else {
                self.hold_repeat_voice(note, now);
            }
            if self.mode != UiMode::Arp {
                self.record_repeat_note_on_at(note, 110, now);
            }
            self.push_log(format!("midi repeat on n{note}"));
            true
        } else if !self.drum_repeat_lock {
            self.release_repeat_voice(index);
            false
        } else {
            false
        }
    }

    fn record_repeat_hit(&mut self, note: u8, at: Instant) {
        if self.seq.is_recording() {
            if let Some(origin) = self.seq.rec_origin() {
                let t = at.saturating_duration_since(origin).as_secs_f64();
                self.seq.push_note_at(false, DRUM_CHANNEL, note, 0, t);
                self.seq.push_note_at(true, DRUM_CHANNEL, note, 110, t);
            }
        }
        if self.pads_recording.is_some() {
            if let Some(origin) = self.pad_rec_started {
                let t = at.saturating_duration_since(origin).as_secs_f64();
                self.push_pad_rec_at(false, DRUM_CHANNEL, note, 0, t);
                self.push_pad_rec_at(true, DRUM_CHANNEL, note, 110, t);
            }
        }
    }

    fn capture_held_repeats_at(&mut self, now: Instant) {
        if !self.seq.is_recording() && self.pads_recording.is_none() {
            return;
        }
        let Some(grid_origin) = self.recording_origin() else {
            return;
        };
        let bpm = self.record_bpm();
        let mut hits = Vec::new();
        for index in 0..DRUM_MODEL_COUNT {
            if !self.repeat_voice_active(index) {
                self.repeat_capture_due[index] = None;
                continue;
            }
            let note = self.repeat_capture_note[index];
            if note == 0 {
                continue;
            }
            let Some(interval) = self.drum_repeat_for_note(note).interval_secs(bpm) else {
                self.repeat_capture_due[index] = None;
                continue;
            };
            if interval <= 0.0 {
                self.repeat_capture_due[index] = None;
                continue;
            }
            if self.repeat_capture_due[index].is_none() {
                let t = now.saturating_duration_since(grid_origin).as_secs_f64();
                let next = (t / interval).floor() * interval + interval;
                self.repeat_capture_due[index] =
                    Some(grid_origin + Duration::from_secs_f64(next.max(0.0)));
            }
            let mut due = match self.repeat_capture_due[index] {
                Some(due) => due,
                None => continue,
            };
            let mut n = 0u32;
            while due <= now && n < 32 {
                hits.push((note, due));
                due += Duration::from_secs_f64(interval);
                n += 1;
            }
            self.repeat_capture_due[index] = Some(due);
        }
        for (note, due) in hits {
            self.record_repeat_hit(note, due);
        }
    }

    pub fn edit_drum_repeat(&self) -> RepeatDivisionChoice {
        if self.kit_all_drums {
            self.drum_repeat[0]
        } else {
            self.drum_repeat[self.selected_drum_model().index()]
        }
    }

    pub fn edit_drum_repeat_mixed(&self) -> bool {
        self.kit_all_drums && self.drum_repeat.iter().any(|d| *d != self.drum_repeat[0])
    }

    pub fn note_repeat_button_label(&self) -> String {
        if self.edit_drum_repeat_mixed() {
            "NOTE REPEAT: MIXED".into()
        } else {
            format!("NOTE REPEAT: {}", self.edit_drum_repeat().label())
        }
    }

    fn open_kit_edit(&mut self) {
        self.kit_repeat_open = false;
        self.kit_edit_open = true;
        self.kit_wave_dirty = true;
        let name = if self.kit_all_drums {
            "ALL DRUMS".to_string()
        } else {
            self.selected_drum_model().name().replace('_', " ")
        };
        self.status_line = format!("{name} — sliders reshape this voice");
        self.mark_dirty();
    }

    fn open_kit_repeat(&mut self) {
        self.kit_edit_open = false;
        self.kit_repeat_open = true;
        let name = if self.kit_all_drums {
            "ALL DRUMS".to_string()
        } else {
            self.selected_drum_model().name().replace('_', " ")
        };
        self.status_line = format!("{name} — note repeat");
        self.mark_dirty();
    }

    fn apply_drum_repeat(&mut self, choice: RepeatDivisionChoice, outbox: &mut Outbox) {
        if self.kit_all_drums {
            self.drum_repeat = [choice; DRUM_MODEL_COUNT];
            self.status_line = format!("ALL DRUMS note repeat {}", choice.label());
        } else {
            let model = self.selected_drum_model().index();
            self.drum_repeat[model] = choice;
            self.status_line = format!(
                "{} note repeat {}",
                self.selected_drum_model().name().replace('_', " "),
                choice.label()
            );
        }
        self.kit_repeat_open = false;
        self.sync_drum_repeat_map(outbox);
        if !choice.is_on() {
            let models = if self.kit_all_drums {
                (0..DRUM_MODEL_COUNT).collect::<Vec<_>>()
            } else {
                vec![self.selected_drum_model().index()]
            };
            for index in models {
                if self.repeat_voice_active(index) {
                    self.stop_repeat_voice(index, outbox);
                }
            }
        }
        self.mark_dirty();
    }

    fn audition_selected_drum(&mut self, outbox: &mut Outbox) {
        let note = self.selected_kit_note();
        outbox.note_on(DRUM_CHANNEL, note, 110);
        outbox.note_off(DRUM_CHANNEL, note);
        self.status_line = format!(
            "play {}",
            self.selected_drum_model().name().replace('_', " ")
        );
        self.mark_dirty();
    }

    fn apply_kit_slider(
        &mut self,
        index: usize,
        py: i32,
        moving: bool,
        locked_drum: Option<u8>,
        outbox: &mut Outbox,
    ) {
        if index >= Self::DRUM_MACRO_NAMES.len() {
            return;
        }
        let track = self.layout.kit_edit_slider(index);
        let Some(value) = Self::vertical_slider_t(track, py) else {
            return;
        };
        let all_drums = locked_drum.is_none();
        let prev = if all_drums {
            self.drum_group_macros[index]
        } else {
            let model = locked_drum.unwrap_or(0) as usize % DRUM_MODEL_COUNT;
            self.drum_macros[model][index]
        };
        if !Self::accept_slider_value(prev, value, moving) {
            return;
        }
        self.apply_kit_slider_value(index, value, locked_drum, outbox);
    }

    fn apply_kit_slider_value(
        &mut self,
        index: usize,
        value: f32,
        locked_drum: Option<u8>,
        outbox: &mut Outbox,
    ) {
        if index >= Self::DRUM_MACRO_NAMES.len() {
            return;
        }
        let value = value.clamp(0.0, 1.0);
        let all_drums = locked_drum.is_none();
        let name = Self::DRUM_MACRO_NAMES[index];
        if all_drums {
            self.kit_all_drums = true;
            self.drum_group_macros[index] = value;
            for pad in self.drum_macros.iter_mut() {
                pad[index] = value;
            }
            outbox.synth(name, value);
            self.status_line = format!("ALL DRUMS {} {:.2}", Self::DRUM_MACRO_LABELS[index], value);
        } else {
            let model = locked_drum.unwrap_or(0) as usize % DRUM_MODEL_COUNT;
            self.drum_macros[model][index] = value;
            outbox.synth_drum(name, value, Some(model as u8));
            self.status_line = format!(
                "{} {} {:.2}",
                DrumModel::from_index(model).name().replace('_', " "),
                Self::DRUM_MACRO_LABELS[index],
                value
            );
        }
        self.kit_wave_dirty = true;
        self.mark_dirty();
    }

    fn rebuild_kit_wave(&mut self) {
        let m = self.edit_drum_macros();
        let macros = DrumMacros {
            tone: m[0],
            noise: m[1],
            pitch: m[2],
            decay: m[3],
            level: m[4],
        };
        let mut buf = [0.0f32; DRUM_PREVIEW_SAMPLES];
        DrumKit::preview(
            self.selected_drum_model(),
            macros,
            DRUM_PREVIEW_SR,
            7,
            &mut buf,
        );
        downsample_wave(&buf, &mut self.kit_wave);
        self.kit_wave_dirty = false;
        self.mark_dirty();
    }

    fn apply_fx_slider(
        &mut self,
        index: usize,
        px: i32,
        py: i32,
        moving: bool,
        outbox: &mut Outbox,
    ) {
        if index >= Layout::FX_SLIDER_COUNT {
            return;
        }
        let track = self.layout.settings_fx_slider(index);
        let Some(value) = Self::horizontal_slider_t(track, px, py) else {
            return;
        };
        let prev = match self.fx_target {
            FxEditTarget::Bus => self.fx_bus[index],
            FxEditTarget::Voice => self.fx_voice[index],
            FxEditTarget::DrumGroup => self.fx_drum[index],
        };
        if !Self::accept_slider_value(prev, value, moving) {
            return;
        }
        self.set_fx_slider_unit(index, value, outbox);
    }

    fn set_fx_slider_unit(&mut self, index: usize, value: f32, outbox: &mut Outbox) {
        if index >= Layout::FX_INSERT_COUNT {
            return;
        }
        let value = value.clamp(0.0, 1.0);
        let name = Self::FX_PARAM_NAMES[index];
        match self.fx_target {
            FxEditTarget::Bus => {
                self.fx_bus[index] = value;
                outbox.fx_bus(name, value);
                self.status_line = format!("bus {name} {:.2}", value);
            }
            FxEditTarget::Voice => {
                self.apply_voice_insert_fx(index, name, value, outbox);
                self.status_line = format!(
                    "voice {} {} {:.2}",
                    self.fx_voice_scope.label(),
                    name,
                    value
                );
            }
            FxEditTarget::DrumGroup => {
                self.fx_drum[index] = value;
                outbox.fx_drum_group(name, value);
                self.status_line = format!("drums {name} {:.2}", value);
            }
        }
        self.mark_dirty();
    }

    pub fn punch_active(&self) -> bool {
        self.punch_locked || self.punch_grabbing || self.punch_armed.iter().any(|on| *on)
    }


    fn clear_punch(&mut self, outbox: &mut Outbox) {
        for i in 0..Layout::PUNCH_PAD_COUNT {
            if self.punch_armed[i] {
                self.push_punch_fx_amount(i as u8, 0.0, outbox);
            }
            self.punch_armed[i] = false;
        }
        if self.punch_locked || self.punch_grabbing {
            self.punch_locked = false;
            self.punch_grabbing = false;
            self.each_keys_punch_source(outbox, |o, src| o.punch_lock(src, false));
        }
        self.sync_punch_bank();
        self.status_line = format!(
            "{} punch off",
            jambox_core::PunchSource::from_u8(self.punch_source).label()
        );
    }

    /// Keep the PAD FX / DRUMS label and the engine steal flag in lockstep.
    ///
    /// Engine pad-steal only runs in `MODE_PUNCH`, so re-enabling PAD FX must
    /// also re-assert `knob_map("punch")` — otherwise the button can read
    /// "PAD FX" while ch10 pads still hit the kit (stale keys/fx map).
    fn set_punch_pads_fx(&mut self, enabled: bool, outbox: &mut Outbox) {
        self.punch_pads_fx = enabled;
        if !enabled {
            self.punch_aftertouch_pad = None;
        } else if self.mode == UiMode::Fx {
            // Order: map first, then pads flag — steal needs both.
            outbox.knob_map("punch");
        }
        outbox.punch_pads(enabled);
        self.status_line = if enabled {
            "pads → FX".into()
        } else {
            "pads → kit (ch10)".into()
        };
        self.mark_dirty();
    }

    /// PADS play view: hardware 4×4 phrase grid (wire ch10 only).
    fn apply_phrase_pad_midi(&mut self, notice: &MidiNotice, outbox: &mut Outbox) -> bool {
        if self.mode != UiMode::Pads || self.pads_edit {
            return false;
        }
        let kind = notice.kind.to_ascii_lowercase();
        if kind != "note_on" && kind != "noteon" {
            return false;
        }
        if notice.velocity.unwrap_or(0) == 0 {
            return true;
        }
        let note = notice.note.unwrap_or(255);
        let profile = self.profile_for_notice(notice);
        let Some(cell) = profile.is_phrase_pad_hit(notice.channel, note) else {
            return false;
        };
        self.toggle_phrase(cell, outbox);
        true
    }

    /// MPK K1–K6 (and profile equivalents) drive the FM slider row on the FM page.
    fn apply_fm_midi(&mut self, notice: &MidiNotice, outbox: &mut Outbox) -> bool {
        if self.mode != UiMode::Fm || self.fm_patches_open || self.fm_name_open {
            return false;
        }
        let kind = notice.kind.to_ascii_lowercase();
        if kind != "control_change" && kind != "cc" {
            return false;
        }
        let cc = notice.control.unwrap_or(255);
        if cc == 1 {
            return false;
        }
        let profile = self.profile_for_notice(notice);
        if !profile.knobs_on_channel(notice.channel) {
            return false;
        }
        let Some(index) = profile.knob_index(cc) else {
            return false;
        };
        if index >= Layout::FM_SLIDER_COUNT {
            return false;
        }
        let raw = notice.value.unwrap_or(0).min(127) as u8;
        let prev = match index {
            4 => self.fm_width,
            5 => self.fm_glide,
            i => self.fm_params[i],
        };
        let unit = midi_core::apply_knob_cc(profile.knob_encoding, prev, raw);
        self.set_fm_slider_unit(index, unit, outbox);
        true
    }

    fn apply_punch_midi(&mut self, notice: &MidiNotice, outbox: &mut Outbox) -> bool {
        if self.mode != UiMode::Fx {
            return false;
        }
        let kind = notice.kind.to_ascii_lowercase();
        // Knobs often share the keys channel. Pad toggles: wire ch10 only.
        let profile = self.profile_for_notice(notice);
        if kind == "control_change" || kind == "cc" {
            let Some(index) = profile.punch_index_for_knob(notice.control.unwrap_or(255)) else {
                return false;
            };
            let raw = notice.value.unwrap_or(0).min(127) as u8;
            let unit =
                midi_core::apply_knob_cc(profile.knob_encoding, self.punch_amount[index], raw);
            self.set_punch_amount_unit(index, unit, outbox);
            return true;
        }
        if kind == "channel_pressure" || kind == "aftertouch" {
            // Channel AT has no note — only the last touched punch pad, never a
            // broadcast. DRUMS mode (pads play kit) never moves FX pad levels.
            if !self.punch_aftertouch || !self.punch_pads_fx {
                return false;
            }
            let Some(index) = self.punch_aftertouch_pad else {
                return false;
            };
            let unit = (notice.value.unwrap_or(0) as f32 / 127.0).clamp(0.0, 1.0);
            self.set_punch_amount_unit(index, unit, outbox);
            return true;
        }
        if !self.punch_pads_fx {
            return false;
        }
        let note = notice.note.unwrap_or(255);
        if !profile.is_fx_pad_hit(notice.channel, note) {
            return false;
        }
        if kind == "note_on" || kind == "noteon" {
            if notice.velocity.unwrap_or(0) == 0 {
                return true;
            }
            if let Some(index) = profile.punch_index_for_pad(note) {
                self.punch_aftertouch_pad = Some(index);
                self.toggle_punch_arm(index, outbox);
                return true;
            }
        }
        if kind == "note_off" || kind == "noteoff" {
            return true;
        }
        if kind == "poly_pressure" || kind == "polypressure" || kind == "polyaftertouch" {
            if !profile.is_fx_pad_hit(notice.channel, note) {
                return false;
            }
            let Some(index) = profile.punch_index_for_pad(note) else {
                return false;
            };
            self.punch_aftertouch_pad = Some(index);
            if !self.punch_aftertouch {
                // Still consume so the FX page does not leak pad pressure elsewhere.
                return true;
            }
            let unit = (notice.value.unwrap_or(0) as f32 / 127.0).clamp(0.0, 1.0);
            self.set_punch_amount_unit(index, unit, outbox);
            return true;
        }
        false
    }

    fn set_punch_amount(&mut self, index: usize, py: i32, outbox: &mut Outbox) {
        if index >= Layout::PUNCH_PAD_COUNT {
            return;
        }
        let amount = self.layout.punch_amount_at(index, py);
        self.set_punch_amount_unit(index, amount, outbox);
    }

    fn set_punch_amount_unit(&mut self, index: usize, amount: f32, outbox: &mut Outbox) {
        if index >= Layout::PUNCH_PAD_COUNT {
            return;
        }
        let amount = amount.clamp(0.0, 1.0);
        self.punch_amount[index] = amount;
        self.sync_punch_bank();
        if self.punch_armed[index] {
            self.push_punch_fx_amount(index as u8, amount, outbox);
        }
        let division = if self.punch_grid_mode == jambox_core::PunchGridMode::Beat
            && jambox_core::punch_slot_has_grid(index)
        {
            format!(" {}", jambox_core::punch_grid_label(amount))
        } else {
            String::new()
        };
        self.status_line = format!(
            "{} {}{} {:.0}%{}",
            jambox_core::PunchSource::from_u8(self.punch_source).label(),
            jambox_core::PUNCH_LABELS[index],
            division,
            amount * 100.0,
            if self.punch_armed[index] { " on" } else { "" }
        );
    }

    fn toggle_punch_arm(&mut self, index: usize, outbox: &mut Outbox) {
        if index >= Layout::PUNCH_PAD_COUNT {
            return;
        }
        self.punch_armed[index] = !self.punch_armed[index];
        let amount = if self.punch_armed[index] {
            self.punch_amount[index]
        } else {
            0.0
        };
        self.sync_punch_bank();
        self.push_punch_fx_amount(index as u8, amount, outbox);
        self.status_line = format!(
            "{} {} {} {:.0}%",
            jambox_core::PunchSource::from_u8(self.punch_source).label(),
            jambox_core::PUNCH_LABELS[index],
            if self.punch_armed[index] { "on" } else { "off" },
            self.punch_amount[index] * 100.0
        );
    }

    /// Cycle OFF → each Punch rack slot → OFF.
    ///
    /// Product rule: KAOSS pad = gesture instrument; Punch = FX rack.
    /// Linking exposes a right-edge strip — never clone Punch into PROG.
    fn cycle_kaoss_punch_link(&mut self) {
        let next = match self.kaoss_punch_link {
            None => Some(0),
            Some(i) if i + 1 < Layout::PUNCH_PAD_COUNT => Some(i + 1),
            Some(_) => None,
        };
        self.kaoss_punch_link = next;
        self.kaoss_punch_strip_momentary = false;
        self.status_line = match next {
            None => "pad=notes · Punch=rack — link OFF".into(),
            Some(i) => format!(
                "pad=notes · Punch=rack — link {} (right strip)",
                jambox_core::PUNCH_LABELS[i]
            ),
        };
        self.mark_dirty();
    }

    fn begin_kaoss_punch_strip(&mut self, index: usize, py: i32, outbox: &mut Outbox) {
        if index >= Layout::PUNCH_PAD_COUNT {
            return;
        }
        // Momentary: arm while the strip is held, then release on lift.
        // If already latched on the FX page, strip only sculpts amount.
        self.kaoss_punch_strip_momentary = !self.punch_armed[index];
        if self.kaoss_punch_strip_momentary {
            self.punch_armed[index] = true;
        }
        let amount = self.layout.kaoss_punch_strip_amount(py);
        self.set_punch_amount_unit(index, amount, outbox);
        self.status_line = format!(
            "pad strip → {} {:.0}%",
            jambox_core::PUNCH_LABELS[index],
            amount * 100.0
        );
    }

    fn move_kaoss_punch_strip(&mut self, index: usize, py: i32, outbox: &mut Outbox) {
        if index >= Layout::PUNCH_PAD_COUNT {
            return;
        }
        let amount = self.layout.kaoss_punch_strip_amount(py);
        self.set_punch_amount_unit(index, amount, outbox);
    }

    fn end_kaoss_punch_strip(&mut self, index: usize, outbox: &mut Outbox) {
        if index >= Layout::PUNCH_PAD_COUNT {
            return;
        }
        if self.kaoss_punch_strip_momentary {
            self.kaoss_punch_strip_momentary = false;
            self.punch_armed[index] = false;
            self.push_kaoss_voice_punch_fx(index as u8, 0.0, outbox);
            self.sync_punch_bank();
            self.status_line = format!(
                "pad strip · {} off (amount kept {:.0}%)",
                jambox_core::PUNCH_LABELS[index],
                self.punch_amount[index] * 100.0
            );
            self.mark_dirty();
        }
    }

    fn is_punch_destroy_param(name: &str) -> bool {
        matches!(
            name,
            "punch_slice" | "punch_crush" | "punch_rpt" | "punch_tape" | "punch_drop"
        )
    }

    fn punch_destroy_slot(name: &str) -> Option<usize> {
        match name {
            "punch_slice" => Some(jambox_core::PUNCH_SLICE as usize),
            "punch_crush" => Some(jambox_core::PUNCH_CRUSH as usize),
            "punch_rpt" => Some(jambox_core::PUNCH_RPT as usize),
            "punch_tape" => Some(jambox_core::PUNCH_TAPE as usize),
            "punch_drop" => Some(jambox_core::PUNCH_DROP as usize),
            _ => None,
        }
    }

    /// Drive a Punch rack slot from a destroy PROG (momentary arm if needed).
    fn apply_kaoss_punch_slot(&mut self, index: usize, amount: f32, outbox: &mut Outbox) {
        if index >= Layout::PUNCH_PAD_COUNT {
            return;
        }
        let amount = amount.clamp(0.0, 1.0);
        let bit = 1u8 << (index as u8);
        if !self.punch_armed[index] {
            self.punch_armed[index] = true;
            self.kaoss_destroy_punch_mask |= bit;
        }
        self.punch_amount[index] = amount;
        self.sync_punch_bank();
        self.push_kaoss_voice_punch_fx(index as u8, amount, outbox);
    }

    fn apply_kaoss_punch_destroy(&mut self, name: &str, value: f32, outbox: &mut Outbox) {
        let Some(index) = Self::punch_destroy_slot(name) else {
            return;
        };
        let amount = kaoss_ui::apply_zero_deadzone(value, kaoss_ui::ZERO_REST_DEADZONE);
        self.apply_kaoss_punch_slot(index, amount, outbox);
        let division = if self.punch_grid_mode == jambox_core::PunchGridMode::Beat
            && jambox_core::punch_slot_has_grid(index)
            && amount > 0.04
        {
            format!(" {}", jambox_core::punch_grid_label(amount))
        } else {
            String::new()
        };
        self.status_line = format!(
            "{}{} {:.0}%",
            jambox_core::PUNCH_LABELS[index],
            division,
            amount * 100.0
        );
    }

    /// Isolator: pad X center = open; left = LPF, right = HPF (Punch filters).
    fn apply_kaoss_isolator(&mut self, x: f32, outbox: &mut Outbox) {
        let x = kaoss_ui::apply_center_deadzone(x, kaoss_ui::SWEEP_CENTER_DEADZONE);
        let (lpf, hpf) = if x < 0.5 {
            (((0.5 - x) * 2.0).clamp(0.0, 1.0), 0.0)
        } else {
            (0.0, ((x - 0.5) * 2.0).clamp(0.0, 1.0))
        };
        self.apply_kaoss_punch_slot(jambox_core::PUNCH_LPF as usize, lpf, outbox);
        self.apply_kaoss_punch_slot(jambox_core::PUNCH_HPF as usize, hpf, outbox);
        self.status_line = if lpf > 0.04 {
            format!("ISOL LPF {:.0}%", lpf * 100.0)
        } else if hpf > 0.04 {
            format!("ISOL HPF {:.0}%", hpf * 100.0)
        } else {
            "ISOL open".into()
        };
    }

    fn restore_kaoss_destroy_punch(&mut self, snap: KaossFxSpring, outbox: &mut Outbox) {
        for i in 0..Layout::PUNCH_PAD_COUNT {
            let amount_changed = (self.punch_amount[i] - snap.punch_amount[i]).abs() > 0.001;
            let armed_changed = self.punch_armed[i] != snap.punch_armed[i];
            if !amount_changed && !armed_changed {
                continue;
            }
            self.punch_amount[i] = snap.punch_amount[i];
            self.punch_armed[i] = snap.punch_armed[i];
            let send = if snap.punch_armed[i] {
                snap.punch_amount[i]
            } else {
                0.0
            };
            self.push_kaoss_voice_punch_fx(i as u8, send, outbox);
        }
        self.sync_punch_bank();
        self.kaoss_destroy_punch_mask = 0;
    }

    /// Instant PROG fav: empty→assign, same→clear, other→recall.
    fn tap_kaoss_fav(&mut self, slot: usize, outbox: &mut Outbox) {
        let slot = slot % kaoss_ui::KAOSS_FAV_SLOTS;
        let cur = kaoss_ui::fav_from_active(self.active_kaoss_ref());
        match self.kaoss_prog_favs[slot] {
            kaoss_ui::KAOSS_FAV_EMPTY => {
                self.kaoss_prog_favs[slot] = cur;
                self.status_line = format!(
                    "F{} ← {}",
                    slot + 1,
                    self.kaoss_prog_display_label()
                );
                self.session_dirty = true;
                self.mark_dirty();
            }
            fav if fav == cur => {
                self.kaoss_prog_favs[slot] = kaoss_ui::KAOSS_FAV_EMPTY;
                self.status_line = format!("F{} cleared", slot + 1);
                self.session_dirty = true;
                self.mark_dirty();
            }
            fav => {
                if let Some(target) = kaoss_ui::fav_to_active(fav) {
                    self.set_kaoss_active(target, outbox);
                    self.status_line = format!(
                        "F{} → {}",
                        slot + 1,
                        kaoss_ui::fav_program_label(fav, &self.user_kaoss_programs)
                    );
                }
            }
        }
    }

    fn set_kaoss_program(&mut self, index: usize, outbox: &mut Outbox) {
        self.set_kaoss_active(
            kaoss_ui::ActiveKaossRef::Builtin(index % KAOSS_PROGRAMS.len()),
            outbox,
        );
    }

    /// Switch the active builtin or user program (releases the old one's gestures).
    fn set_kaoss_active(&mut self, target: kaoss_ui::ActiveKaossRef, outbox: &mut Outbox) {
        let prev = self.kaoss_prog();
        let prev_user = self.active_user_kaoss().cloned();
        match target {
            kaoss_ui::ActiveKaossRef::Builtin(i) => {
                self.kaoss_program = i % KAOSS_PROGRAMS.len();
                self.kaoss_user_active = None;
            }
            kaoss_ui::ActiveKaossRef::User(i) => {
                if i >= self.user_kaoss_programs.len() {
                    return;
                }
                self.kaoss_user_active = Some(i);
            }
        }
        let p = self.kaoss_prog();
        let next_user_same = prev_user
            .as_ref()
            .zip(self.active_user_kaoss())
            .is_some_and(|(a, b)| a == b);
        if prev.y_param == "pitch_bend" && p.y_param != "pitch_bend" {
            self.reset_kaoss_pitch_bend(outbox);
        }
        if prev.y_param == "tone_lfo" && p.y_param != "tone_lfo" {
            self.reset_kaoss_tone_lfo(outbox);
        }
        if prev.uses_sweep() && !p.uses_sweep() {
            self.reset_kaoss_sweep(outbox);
        }
        if let Some(u) = prev_user.as_ref() {
            if !next_user_same {
                self.release_user_kaoss_cc(u, outbox);
            }
        } else if prev.midi_gesture() != p.midi_gesture() {
            self.release_kaoss_midi_gesture(prev, outbox);
        }
        if prev.uses_punch_destroy() && !p.uses_punch_destroy() {
            if let Some(snap) = self.kaoss_fx_spring {
                if !self.kaoss_fx_hold {
                    self.restore_kaoss_destroy_punch(snap, outbox);
                }
            }
        }
        if self.kaoss_hold
            && (self.kaoss_hold_gesture.is_some() || self.kaoss_gate_on || self.kaoss_touching)
        {
            let (x, y) = self.kaoss_latched_xy;
            self.apply_kaoss_xy(p, x, y, outbox);
        }
        self.mark_dirty();
    }

    fn set_punch_source(&mut self, source: u8) {
        self.sync_punch_bank();
        self.punch_source = jambox_core::PunchSource::from_u8(source).as_u8();
        let s = self.punch_source as usize;
        self.punch_amount = self.punch_bank[s];
        self.punch_armed = self.punch_armed_bank[s];
        self.punch_locked = self.punch_locked_bank[s];
        self.punch_grabbing = self.punch_grabbing_bank[s];
        self.status_line = format!(
            "punch buffer {}",
            jambox_core::PunchSource::from_u8(self.punch_source).label()
        );
        self.mark_dirty();
    }

    fn cycle_punch_source(&mut self) {
        self.set_punch_source(
            jambox_core::PunchSource::from_u8(self.punch_source)
                .next()
                .as_u8(),
        );
    }

    fn cycle_punch_rpt_mode(&mut self, outbox: &mut Outbox) {
        self.punch_rpt_mode = self.punch_rpt_mode.next();
        outbox.punch_rpt_mode(self.punch_rpt_mode.as_u8());
        self.status_line = match self.punch_rpt_mode {
            jambox_core::PunchRptMode::Refresh => {
                "RPT↻ — each hit loops what you just heard".into()
            }
            jambox_core::PunchRptMode::Hold => "RPTH — keeps that loop until CLEAR".into(),
        };
        self.mark_dirty();
    }

    fn cycle_punch_grid(&mut self, outbox: &mut Outbox) {
        self.punch_grid_mode = self.punch_grid_mode.next();
        outbox.punch_grid(self.punch_grid_mode.as_u8());
        self.status_line = match self.punch_grid_mode {
            jambox_core::PunchGridMode::Beat => "BEAT — 1/4 1/8 1/16 1/32".into(),
            jambox_core::PunchGridMode::Smooth => {
                "SMOOTH — full capture at the bottom, shorter toward the top".into()
            }
        };
        self.mark_dirty();
    }

    fn cycle_fx_target(&mut self) {
        self.fx_target = match self.fx_target {
            FxEditTarget::Bus => FxEditTarget::Voice,
            FxEditTarget::Voice => FxEditTarget::DrumGroup,
            FxEditTarget::DrumGroup => FxEditTarget::Bus,
        };
        self.status_line = match self.fx_target {
            FxEditTarget::Bus => "FX target: BUS".into(),
            FxEditTarget::Voice => format!(
                "FX target: VOICE — {}",
                self.fx_voice_scope.label()
            ),
            FxEditTarget::DrumGroup => "FX target: DRUM GROUP".into(),
        };
        self.mark_dirty();
    }

    fn cycle_fx_voice_scope(&mut self) {
        self.fx_target = FxEditTarget::Voice;
        let i = session::VoiceFxScope::ALL
            .iter()
            .position(|s| *s == self.fx_voice_scope)
            .unwrap_or(0);
        self.fx_voice_scope =
            session::VoiceFxScope::ALL[(i + 1) % session::VoiceFxScope::ALL.len()];
        self.status_line = format!("VOICE FX → {}", self.fx_voice_scope.label());
        self.mark_dirty();
    }

    pub fn voice_fx_sliders(&self) -> &[f32; 6] {
        match self.fx_voice_scope {
            session::VoiceFxScope::Seq => &self.fx_seq,
            session::VoiceFxScope::Live | session::VoiceFxScope::Both => &self.fx_voice,
        }
    }

    fn apply_voice_insert_fx(&mut self, index: usize, name: &str, value: f32, outbox: &mut Outbox) {
        if self.fx_voice_scope.includes_live() {
            self.fx_voice[index] = value;
        }
        if self.fx_voice_scope.includes_seq() {
            self.fx_seq[index] = value;
        }
        self.push_scoped_voice_fx(name, value, outbox);
    }

    fn push_scoped_voice_fx(&mut self, name: &str, value: f32, outbox: &mut Outbox) {
        if self.fx_voice_scope.includes_live() {
            let a = self.morph_a;
            let b = self.morph_b;
            outbox.fx_voice(a, name, value);
            if b != a {
                outbox.fx_voice(b, name, value);
            }
        }
        if self.fx_voice_scope.includes_seq() {
            outbox.fx_clip(SEQ_CLIP_SLOT, name, value);
        }
    }

    /// SLICE / destroy pads: live KEYS bus vs SEQ clip bus per VOICE scope.
    fn push_scoped_voice_punch_fx(&self, slot: u8, amount: f32, outbox: &mut Outbox) {
        if self.fx_voice_scope.includes_live() {
            outbox.punch_fx(jambox_core::PunchSource::Keys.as_u8(), slot, amount);
        }
        if self.fx_voice_scope.includes_seq() {
            outbox.punch_fx(jambox_core::PunchSource::Seq.as_u8(), slot, amount);
        }
    }

    fn push_legacy_keys_punch_fx(&self, slot: u8, amount: f32, outbox: &mut Outbox) {
        outbox.punch_fx(jambox_core::PunchSource::Keys.as_u8(), slot, amount);
        outbox.punch_fx(jambox_core::PunchSource::Seq.as_u8(), slot, amount);
    }

    fn push_punch_fx_amount(&self, slot: u8, amount: f32, outbox: &mut Outbox) {
        if self.punch_source == jambox_core::PunchSource::Keys.as_u8() {
            if self.fx_target == FxEditTarget::Voice {
                self.push_scoped_voice_punch_fx(slot, amount, outbox);
            } else {
                self.push_legacy_keys_punch_fx(slot, amount, outbox);
            }
        } else {
            outbox.punch_fx(self.punch_source, slot, amount);
        }
    }

    fn push_kaoss_voice_punch_fx(&self, slot: u8, amount: f32, outbox: &mut Outbox) {
        if self.kaoss_fx_target.includes_voice() {
            self.push_scoped_voice_punch_fx(slot, amount, outbox);
        } else {
            outbox.punch_fx(self.punch_source, slot, amount);
        }
    }

    fn each_keys_punch_source<F: Fn(&mut Outbox, u8)>(&self, outbox: &mut Outbox, f: F) {
        if self.punch_source == jambox_core::PunchSource::Keys.as_u8() {
            if self.fx_target == FxEditTarget::Voice {
                if self.fx_voice_scope.includes_live() {
                    f(outbox, jambox_core::PunchSource::Keys.as_u8());
                }
                if self.fx_voice_scope.includes_seq() {
                    f(outbox, jambox_core::PunchSource::Seq.as_u8());
                }
            } else {
                f(outbox, jambox_core::PunchSource::Keys.as_u8());
                f(outbox, jambox_core::PunchSource::Seq.as_u8());
            }
        } else {
            f(outbox, self.punch_source);
        }
    }

    fn sync_seq_clip_fx(&self, outbox: &mut Outbox) {
        for (i, name) in Self::FX_PARAM_NAMES.iter().enumerate() {
            outbox.fx_clip(SEQ_CLIP_SLOT, name, self.fx_seq[i]);
        }
        if self.fx_flanger_rate > 0.001 {
            outbox.fx_clip(SEQ_CLIP_SLOT, "flanger_rate", self.fx_flanger_rate);
        }
    }

    fn sync_punch_bank(&mut self) {
        let s = (self.punch_source as usize).min(2);
        self.punch_bank[s] = self.punch_amount;
        self.punch_armed_bank[s] = self.punch_armed;
        self.punch_locked_bank[s] = self.punch_locked;
        self.punch_grabbing_bank[s] = self.punch_grabbing;
    }

    fn mix_slider_value(track: Rect, py: i32) -> f32 {
        let y = 1.0 - ((py - track.y) as f32 / track.h.max(1) as f32);
        y.clamp(0.0, 1.0)
    }

    fn apply_mix_bus(&mut self, index: usize, py: i32, outbox: &mut Outbox) {
        let track = self.layout.mix_bus_slider(index);
        let t = Self::mix_slider_value(track, py);
        self.apply_mix_bus_unit(index, t, outbox);
    }

    /// ENV page: A/D/S/R faders. Attack/release are the same globals as SYNTH /
    /// KAOSS; decay + sustain_level are the new ADSR stages. All wavetable
    /// voices share one envelope for now (future: bass vs melody targets).
    fn apply_env_slider(&mut self, index: usize, py: i32, outbox: &mut Outbox) {
        let track = self.layout.env_slider(index);
        let Some(t) = Self::vertical_slider_t(track, py) else {
            return;
        };
        self.set_env_slider_unit(index, t, outbox);
    }

    fn set_env_slider_unit(&mut self, index: usize, t: f32, outbox: &mut Outbox) {
        let t = t.clamp(0.0, 1.0);
        match index % Layout::ENV_SLIDER_COUNT {
            0 => {
                self.synth_params[3] = t;
                outbox.synth("attack", t);
                self.status_line = format!("ATTACK {:.2}", t);
            }
            1 => {
                self.env_decay = t;
                outbox.synth("decay", t);
                self.status_line = format!("DECAY {:.2}", t);
            }
            2 => {
                self.env_sustain = t;
                outbox.synth("sustain_level", t);
                self.status_line = format!("SUSTAIN {:.2}", t);
            }
            _ => {
                self.synth_params[4] = t;
                outbox.synth("release", t);
                self.status_line = format!("RELEASE {:.2}", t);
            }
        }
        self.mark_dirty();
    }

    fn apply_mix_cc(&mut self, notice: &MidiNotice) -> bool {
        let profile = self.profile_for_notice(notice);
        if !profile.faders_on_channel(notice.channel) {
            return false;
        }
        let Some(index) = profile.fader_index(notice.control.unwrap_or(255)) else {
            return false;
        };
        let t = (notice.value.unwrap_or(0) as f32 / 127.0).clamp(0.0, 1.0);
        let mut out = Outbox::new();
        self.apply_mix_bus_unit(index, t, &mut out);
        // Engine already applied the CC; keep the MIX page in sync only.
        let _ = out.take();
        true
    }

    fn apply_mix_bus_unit(&mut self, index: usize, t: f32, outbox: &mut Outbox) {
        let t = t.clamp(0.0, 1.0);
        match index {
            Layout::MIX_LIVE => {
                self.synth_params[2] = t;
                outbox.synth("level", t);
                self.status_line = format!("KEYS {:.2}", t);
            }
            Layout::MIX_KIT => {
                self.drum_level = t;
                outbox.synth("drum_level", t);
                self.status_line = format!("DRUMS {:.2}", t);
            }
            Layout::MIX_SEQ_DRUM => {
                let gain = (t * 2.0).clamp(0.0, 2.0);
                self.seq_drum_level = gain;
                outbox.clip_gain(SEQ_DRUM_MIX_SLOT, gain);
                self.status_line = format!("SEQ DRM {:.2}", gain);
            }
            Layout::MIX_SEQ_KEY => {
                let gain = (t * 2.0).clamp(0.0, 2.0);
                self.seq_level = gain;
                outbox.clip_gain(SEQ_CLIP_SLOT, gain);
                self.status_line = format!("SEQ KEY {:.2}", gain);
            }
            Layout::MIX_SEQ_KAOSS => {
                let gain = (t * 2.0).clamp(0.0, 2.0);
                self.seq_kaoss_level = gain;
                outbox.clip_gain(SEQ_KAOSS_MIX_SLOT, gain);
                self.status_line = format!("SEQ KSS {:.2}", gain);
            }
            Layout::MIX_MIC => {
                self.input_level = t;
                outbox.synth("input_level", t);
                self.status_line = format!("MIC {:.2}", t);
            }
            _ => return,
        }
        self.mark_dirty();
    }

    fn apply_mix_pad(&mut self, index: usize, py: i32, outbox: &mut Outbox) {
        if index >= 16 || self.phrases[index].empty {
            return;
        }
        let track = self.layout.mix_pad_cell(index);
        let t = Self::mix_slider_value(track, py);
        let gain = (t * 2.0).clamp(0.1, 2.0);
        self.phrases[index].gain = gain;
        outbox.clip_gain(index as u8, gain);
        let dir = phrases::phrases_dir_from_env();
        let _ = phrases::save_pad(&dir, index, &self.phrases[index], self.bpm);
        self.status_line = format!("{} {:.1}", phrases::pad_label(index), gain);
        self.mark_dirty();
    }

    /// Apply an insert FX param to the selected VOICE scope (live / SEQ / both).
    fn push_voice_fx(&mut self, name: &str, value: f32, outbox: &mut Outbox) {
        self.push_scoped_voice_fx(name, value, outbox);
    }


    fn nudge_vibrato_depth(&mut self, delta_semis: f32, outbox: &mut Outbox) {
        self.vibrato_depth = (self.vibrato_depth + delta_semis).clamp(0.0, 2.0);
        outbox.synth("vibrato_depth", self.vibrato_depth / 2.0);
        // Tk: bumping depth with wheel-gate off arms always-on so it is audible.
        if self.vibrato_always < 0.01 && delta_semis > 0.0 {
            self.vibrato_always = 1.0;
            outbox.synth("vibrato_always", 1.0);
        }
        self.status_line = format!("vib depth {:.2} st", self.vibrato_depth);
        self.mark_dirty();
    }

    fn nudge_vibrato_rate(&mut self, delta_hz: f32, outbox: &mut Outbox) {
        self.vibrato_rate = (self.vibrato_rate + delta_hz).clamp(1.0, 9.0);
        outbox.synth(
            "vibrato_rate",
            ((self.vibrato_rate - 1.0) / 8.0).clamp(0.0, 1.0),
        );
        self.status_line = format!("vib rate {:.1} Hz", self.vibrato_rate);
        self.mark_dirty();
    }

    fn toggle_vibrato_always(&mut self, outbox: &mut Outbox) {
        self.vibrato_always = if self.vibrato_always > 0.01 { 0.0 } else { 1.0 };
        outbox.synth("vibrato_always", self.vibrato_always);
        self.status_line = if self.vibrato_always > 0.01 {
            "Vibrato ON (screen control)".into()
        } else {
            "Vibrato follows mod wheel".into()
        };
        self.mark_dirty();
    }

    fn borrow_vibrato_for_kaoss(&mut self) {
        if self.kaoss_vib_borrowed {
            return;
        }
        self.kaoss_vib_saved_depth = self.vibrato_depth;
        self.kaoss_vib_saved_rate = self.vibrato_rate;
        self.kaoss_vib_saved_always = self.vibrato_always;
        self.kaoss_vib_borrowed = true;
    }

    fn restore_borrowed_vibrato(&mut self, outbox: &mut Outbox) {
        if !self.kaoss_vib_borrowed {
            return;
        }
        self.vibrato_depth = self.kaoss_vib_saved_depth;
        self.vibrato_rate = self.kaoss_vib_saved_rate;
        self.vibrato_always = self.kaoss_vib_saved_always;
        self.kaoss_vib_borrowed = false;
        self.push_vibrato_params(outbox);
    }

    fn push_vibrato_params(&self, outbox: &mut Outbox) {
        outbox.synth("vibrato_always", self.vibrato_always);
        outbox.synth("vibrato_depth", self.vibrato_depth / 2.0);
        outbox.synth(
            "vibrato_rate",
            ((self.vibrato_rate - 1.0) / 8.0).clamp(0.0, 1.0),
        );
    }

    fn tap_ui(&mut self, slot: usize, id: i32, gesture: u32, px: i32, py: i32) {
        self.fingers[slot] = Finger {
            active: true,
            id,
            gesture,
            x: 0.0,
            y: 0.0,
            px,
            py,
            surface: Surface::UiTap,
            gate_on: false,
        };
    }

    /// Fav strip + pad height track program-select UI (not Scale/Key/etc.).
    fn sync_kaoss_prog_favs_layout(&mut self) {
        if self.kaoss_full {
            return;
        }
        let show = matches!(self.kaoss_picker, Some(KaossPicker::Program));
        self.layout.apply_kaoss_prog_favs(show);
    }

    fn toggle_kaoss_picker(&mut self, kind: KaossPicker) {
        self.kaoss_picker = match self.kaoss_picker {
            Some(open) if open == kind => None,
            _ => Some(kind),
        };
        self.kaoss_picker_scroll = 0;
        self.sync_kaoss_prog_favs_layout();
        if self.kaoss_picker.is_some() {
            self.status_line = match kind {
                KaossPicker::Program => "pick program".into(),
                KaossPicker::Scale => "pick scale".into(),
                KaossPicker::Key => "pick key".into(),
                KaossPicker::Octave => "pick range".into(),
                KaossPicker::Gate => "pick gate".into(),
            };
        }
    }

    fn apply_kaoss_picker(&mut self, index: usize, outbox: &mut Outbox) {
        let Some(kind) = self.kaoss_picker.take() else {
            return;
        };
        match kind {
            KaossPicker::Program => {
                let target = kaoss_ui::program_ref_at(
                    self.kaoss_show_all,
                    self.kaoss_prog_filter,
                    &self.user_kaoss_programs,
                    index,
                );
                self.set_kaoss_active(target, outbox);
                self.status_line = format!("program {}", self.kaoss_prog_display_label());
                self.session_dirty = true;
            }
            KaossPicker::Scale => {
                let s = kaoss_ui::scale_at(self.kaoss_show_all, index);
                self.kaoss_scale_index = jambox_core::kaoss_scale_index_by_id(s.id);
                self.push_kaoss_scale(outbox);
                self.status_line = s.label.to_string();
                self.mark_dirty();
            }
            KaossPicker::Key => {
                self.kaoss_key = (index % 12) as u8;
                self.push_kaoss_scale(outbox);
                self.status_line =
                    format!("key {}", jambox_core::NOTE_NAMES[self.kaoss_key as usize]);
                self.mark_dirty();
            }
            KaossPicker::Octave => {
                if index < kaoss_ui::ROOT_OCTAVE_MIDI.len() {
                    self.kaoss_root_midi = kaoss_ui::ROOT_OCTAVE_MIDI[index];
                    self.push_kaoss_scale(outbox);
                    self.status_line =
                        format!("start {}", kaoss_ui::midi_note_label(self.kaoss_root_midi));
                } else {
                    self.kaoss_octaves = ((index - kaoss_ui::ROOT_OCTAVE_MIDI.len()) % 4) as u8 + 1;
                    self.push_kaoss_scale(outbox);
                    self.status_line = format!("{} oct wide", self.kaoss_octaves);
                }
                // Keep picker open so you can set start and width together.
                self.kaoss_picker = Some(KaossPicker::Octave);
                self.mark_dirty();
            }
            KaossPicker::Gate => {
                self.kaoss_gate = index % kaoss_ui::GATE_PATTERNS.len();
                self.kaoss_gate_t0 = Some(Instant::now());
                self.kaoss_gate_on = false;
                self.status_line = kaoss_ui::gate(self.kaoss_gate).label.to_string();
                self.mark_dirty();
            }
        }
        self.sync_kaoss_prog_favs_layout();
    }

    fn push_kaoss_scale(&mut self, outbox: &mut Outbox) {
        outbox.kaoss_scale(
            self.kaoss_scale_index,
            self.kaoss_key,
            self.kaoss_root_midi(),
            self.kaoss_octaves,
        );
    }

    pub(crate) fn nudge_kaoss_bpm(&mut self, delta: f32, outbox: &mut Outbox) {
        // Whole-BPM steps so ±1 can land on 120 after coarse song tempos, etc.
        self.commit_kaoss_bpm(self.bpm.round() + delta, outbox);
    }

    fn commit_kaoss_bpm(&mut self, bpm: f32, outbox: &mut Outbox) {
        self.bpm = bpm.clamp(KAOSS_BPM_MIN, KAOSS_BPM_MAX);
        self.seq.bpm = self.bpm;
        outbox.tempo(self.bpm);
        self.status_line = format!("tempo {:.0}", self.bpm);
        self.mark_dirty();
    }

    fn apply_kaoss_bpm_entry(&mut self, outbox: &mut Outbox) {
        let parsed = self.kaoss_bpm_digits.parse::<f32>().ok();
        if let Some(bpm) = parsed {
            if (KAOSS_BPM_MIN..=KAOSS_BPM_MAX).contains(&bpm) {
                self.kaoss_bpm_numpad = false;
                self.kaoss_bpm_digits.clear();
                self.commit_kaoss_bpm(bpm, outbox);
                return;
            }
        }
        self.status_line = format!("BPM {:.0}-{:.0}", KAOSS_BPM_MIN, KAOSS_BPM_MAX);
        self.mark_dirty();
    }

    fn toggle_kaoss_hold(&mut self, outbox: &mut Outbox) {
        self.kaoss_hold = !self.kaoss_hold;
        if !self.kaoss_hold {
            if let Some(gesture) = self.kaoss_hold_gesture.take() {
                self.kaoss_touch_edge(gesture, TouchPhase::Up, 0.0, 0.0, outbox);
            }
            if !self.kaoss_touching {
                self.release_kaoss_gate(outbox);
            }
            self.kaoss_usb_silence(outbox, true);
            if !self.kaoss_touching && !self.kaoss_fx_hold {
                let prog = self.kaoss_prog();
                self.spring_kaoss_fx(prog, outbox);
            }
            self.status_line = "HOLD off".into();
        } else {
            self.status_line = "HOLD on — latch last pad".into();
        }
        self.mark_dirty();
    }

    fn toggle_kaoss_fx_hold(&mut self, outbox: &mut Outbox) {
        self.kaoss_fx_hold = !self.kaoss_fx_hold;
        if !self.kaoss_fx_hold && !self.kaoss_touching && !self.kaoss_hold {
            let prog = self.kaoss_prog();
            self.spring_kaoss_fx(prog, outbox);
        }
        self.status_line = if self.kaoss_fx_hold {
            "HOLD FX on — stays after lift".into()
        } else {
            "HOLD FX off — springs back".into()
        };
        self.mark_dirty();
    }

    fn kaoss_active_count(&self) -> usize {
        self.fingers
            .iter()
            .filter(|f| f.active && f.surface == Surface::Kaoss)
            .count()
    }

    /// Sounding notes come from live contacts, not only the last start/stop edge.
    fn reconcile_kaoss_from_fingers(&mut self, outbox: &mut Outbox) {
        let prog = self.kaoss_prog();
        if !prog.note || kaoss_ui::gate(self.kaoss_gate).beats > 0.0 {
            return;
        }
        for slot in 0..MAX_FINGERS {
            let finger = self.fingers[slot];
            if finger.active && finger.surface == Surface::Kaoss {
                if self.kaoss_usb_notes[slot].is_none() {
                    self.kaoss_usb_assign_slot(slot, finger.x, finger.y, outbox);
                }
            } else if self.kaoss_usb_notes[slot].is_some() {
                self.kaoss_usb_release_slot(slot, outbox);
            }
        }
    }

    fn begin_kaoss_touch(&mut self, gesture: u32, x: f32, y: f32, outbox: &mut Outbox) {
        let x = self.kaoss_play_x(gesture, x);
        let (x, y) = self.kaoss_user_remap_xy(x, y);
        // Count excludes this contact only if it isn't registered yet — callers
        // always arm the Finger slot before invoking us, so subtract one.
        let others = self.kaoss_active_count().saturating_sub(1);
        let prog = self.kaoss_prog();
        // HOLD + FX program: keep the latched lead drone so FILTER/FLANGE can
        // audition on top of it (Tk `_kaoss_apply_program` keep_hold path).
        let keep_hold_drone = self.kaoss_hold
            && !prog.note
            && (self.kaoss_hold_gesture.is_some() || self.kaoss_gate_on);
        if others == 0 && !keep_hold_drone {
            if let Some(held) = self.kaoss_hold_gesture.take() {
                self.kaoss_touch_edge(held, TouchPhase::Up, 0.0, 0.0, outbox);
            }
            // Fresh pad press: clear prior gate latch + USB note. Extra fingers
            // must not steal/kill voices already sounding under GATE.
            self.release_kaoss_gate(outbox);
            self.kaoss_usb_silence(outbox, true);
            self.kaoss_gate_t0 = Some(Instant::now());
            self.kaoss_gate_on = false;
        }
        self.kaoss_touching = true;
        self.kaoss_latched_xy = (x, y);
        self.push_kaoss_trail(x, y);
        let gated = prog.note && kaoss_ui::gate(self.kaoss_gate).beats > 0.0;
        if prog.note && !gated {
            self.kaoss_touch_edge(gesture, TouchPhase::Down, x, y, outbox);
            self.record_kaoss_note(true, x, y);
            self.record_kaoss_gesture(crate::seq::GesturePhase::Down, gesture, x, y);
            if let Some(slot) = self
                .fingers
                .iter()
                .position(|f| f.active && f.gesture == gesture)
            {
                self.kaoss_usb_assign_slot(slot, x, y, outbox);
            }
        } else if gated {
            // Shared clock; this gesture joins on the next tick. Mark ownership
            // so HOLD can latch the last contact.
            self.kaoss_gate_gesture = Some(gesture);
            if let Some(slot) = self
                .fingers
                .iter()
                .position(|f| f.active && f.gesture == gesture)
            {
                self.fingers[slot].gate_on = false;
            }
        }
        if others == 0 {
            self.kaoss_usb_pad_down(x, y, outbox);
            // Fresh contact wins over any soft-release still decaying.
            self.kaoss_fx_release = None;
            self.kaoss_fx_spring = Some(self.capture_kaoss_fx_spring());
            // SPIKE 1 — FX-class: engage wet mixes XY does not own (DUB/RESO…).
            self.engage_kaoss_wet_fx(prog, outbox);
        } else {
            self.kaoss_usb_xy(x, y, outbox);
        }
        self.apply_kaoss_xy(prog, x, y, outbox);
    }

    fn move_kaoss_touch(&mut self, gesture: u32, x: f32, y: f32, outbox: &mut Outbox) {
        let x = self.kaoss_play_x(gesture, x);
        let (x, y) = self.kaoss_user_remap_xy(x, y);
        self.kaoss_latched_xy = (x, y);
        self.push_kaoss_trail(x, y);
        let prog = self.kaoss_prog();
        let gated = prog.note && kaoss_ui::gate(self.kaoss_gate).beats > 0.0;
        if prog.note && !gated {
            self.kaoss_touch_edge(gesture, TouchPhase::Move, x, y, outbox);
            self.record_kaoss_gesture(crate::seq::GesturePhase::Move, gesture, x, y);
            if let Some(slot) = self
                .fingers
                .iter()
                .position(|f| f.active && f.gesture == gesture)
            {
                self.kaoss_usb_assign_slot(slot, x, y, outbox);
            }
        } else if gated {
            // While the shared gate is in the on phase, slide this voice.
            if let Some(slot) = self
                .fingers
                .iter()
                .position(|f| f.active && f.gesture == gesture)
            {
                if self.fingers[slot].gate_on {
                    self.kaoss_touch_edge(gesture, TouchPhase::Move, x, y, outbox);
                    self.record_kaoss_gesture(crate::seq::GesturePhase::Move, gesture, x, y);
                    self.kaoss_usb_assign_slot(slot, x, y, outbox);
                }
            } else if self.kaoss_hold
                && self.kaoss_gate_on
                && self.kaoss_gate_gesture == Some(gesture)
            {
                self.kaoss_touch_edge(gesture, TouchPhase::Move, x, y, outbox);
                self.record_kaoss_gesture(crate::seq::GesturePhase::Move, gesture, x, y);
                self.kaoss_usb_assign_hold(x, y, outbox);
            }
        }
        self.kaoss_usb_xy(x, y, outbox);
        self.apply_kaoss_xy(prog, x, y, outbox);
    }

    fn end_kaoss_touch(
        &mut self,
        slot: usize,
        gesture: u32,
        x: f32,
        y: f32,
        was_gate_on: bool,
        outbox: &mut Outbox,
    ) {
        // Finger slot already cleared by caller — remaining Kaoss contacts only.
        let remaining = self.kaoss_active_count();
        let prog = self.kaoss_prog();
        let gated = prog.note && kaoss_ui::gate(self.kaoss_gate).beats > 0.0;
        if self.kaoss_hold && remaining == 0 {
            if prog.note {
                if !gated {
                    self.kaoss_usb_slot_to_hold(slot, outbox);
                    self.kaoss_hold_gesture = Some(gesture);
                    self.kaoss_latched_xy = (x, y);
                } else {
                    // Preserve on-phase across the latch so HOLD doesn't click off.
                    if was_gate_on {
                        self.kaoss_usb_slot_to_hold(slot, outbox);
                    } else {
                        self.kaoss_usb_release_slot(slot, outbox);
                    }
                    self.kaoss_gate_gesture = Some(gesture);
                    self.kaoss_latched_xy = (x, y);
                    self.kaoss_gate_on = was_gate_on;
                }
                self.kaoss_touching = false;
                self.status_line = "HOLD latched".into();
                return;
            }
            // Switched to FILTER/FLANGE (etc.) while the finger was still down:
            // keep the sounding drone under HOLD and remember ownership.
            if self.kaoss_hold_gesture.is_none() && !gated {
                self.kaoss_hold_gesture = Some(gesture);
            }
            self.kaoss_latched_xy = (x, y);
            self.kaoss_touching = false;
            self.status_line = "HOLD latched".into();
            return;
        }
        if gated {
            if was_gate_on {
                self.kaoss_touch_edge(gesture, TouchPhase::Up, x, y, outbox);
                self.record_kaoss_note(false, x, y);
                self.record_kaoss_gesture(crate::seq::GesturePhase::Up, gesture, x, y);
                self.kaoss_usb_release_slot(slot, outbox);
            }
            if remaining == 0 {
                self.kaoss_usb_release_hold(outbox);
                self.kaoss_gate_on = false;
                if !self.kaoss_hold {
                    self.kaoss_gate_gesture = None;
                }
            } else if self.kaoss_gate_gesture == Some(gesture) {
                // Point ownership at another live contact for HOLD/status.
                self.kaoss_gate_gesture = self
                    .fingers
                    .iter()
                    .find(|f| f.active && f.surface == Surface::Kaoss)
                    .map(|f| f.gesture);
            }
        } else if prog.note {
            self.kaoss_touch_edge(gesture, TouchPhase::Up, x, y, outbox);
            self.record_kaoss_note(false, x, y);
            self.record_kaoss_gesture(crate::seq::GesturePhase::Up, gesture, x, y);
            self.kaoss_usb_release_slot(slot, outbox);
        }
        self.reconcile_kaoss_from_fingers(outbox);
        self.kaoss_touching = remaining > 0;
        if remaining == 0 {
            self.kaoss_usb_pad_up(outbox);
            // Center the wheel for the next note. The engine already copied the
            // bend onto the voice that is decaying, so this does not snap the tail.
            if !self.kaoss_hold && !self.kaoss_fx_hold {
                self.spring_kaoss_fx(prog, outbox);
            }
        }
    }

    fn release_kaoss_gate(&mut self, outbox: &mut Outbox) {
        let (x, y) = self.kaoss_latched_xy;
        for slot in 0..MAX_FINGERS {
            if self.fingers[slot].active
                && self.fingers[slot].surface == Surface::Kaoss
                && self.fingers[slot].gate_on
            {
                let g = self.fingers[slot].gesture;
                let fx = self.fingers[slot].x;
                let fy = self.fingers[slot].y;
                self.kaoss_touch_edge(g, TouchPhase::Up, fx, fy, outbox);
                self.kaoss_usb_release_slot(slot, outbox);
                self.fingers[slot].gate_on = false;
            }
        }
        if self.kaoss_gate_on {
            if let Some(g) = self.kaoss_gate_gesture {
                // Avoid double-Up if that gesture was already cleared above.
                let already = self
                    .fingers
                    .iter()
                    .any(|f| f.active && f.gesture == g && f.surface == Surface::Kaoss);
                if !already {
                    self.kaoss_touch_edge(g, TouchPhase::Up, x, y, outbox);
                }
            }
            self.kaoss_usb_release_hold(outbox);
            self.kaoss_gate_on = false;
        }
        if self.kaoss_active_count() == 0 {
            self.kaoss_gate_gesture = None;
        }
    }

    fn tick_kaoss_gate(&mut self, outbox: &mut Outbox) {
        let prog = self.kaoss_prog();
        let gate = kaoss_ui::gate(self.kaoss_gate);
        if !prog.note || gate.beats <= 0.0 {
            return;
        }
        let live: Vec<(u32, f32, f32, usize)> = self
            .fingers
            .iter()
            .enumerate()
            .filter(|(_, f)| f.active && f.surface == Surface::Kaoss)
            .map(|(i, f)| (f.gesture, f.x, f.y, i))
            .collect();
        let hold_only = live.is_empty() && self.kaoss_hold;
        if live.is_empty() && !hold_only {
            if self.kaoss_gate_on || self.fingers.iter().any(|f| f.gate_on) {
                self.release_kaoss_gate(outbox);
            }
            return;
        }
        let period = kaoss_ui::gate_period_sec(gate, self.bpm);
        if period <= 0.0 {
            return;
        }
        let t0 = match self.kaoss_gate_t0 {
            Some(t) => t,
            None => {
                self.kaoss_gate_t0 = Some(Instant::now());
                return;
            }
        };
        let elapsed = t0.elapsed().as_secs_f64();
        let phase = (elapsed % period) / period;
        let want_on = phase < gate.duty;

        if hold_only {
            let (x, y) = self.kaoss_latched_xy;
            let gesture = match self.kaoss_gate_gesture {
                Some(g) => g,
                None => {
                    let g = self.next_gesture;
                    self.next_gesture = self.next_gesture.wrapping_add(1).max(1);
                    self.kaoss_gate_gesture = Some(g);
                    g
                }
            };
            if want_on && !self.kaoss_gate_on {
                self.kaoss_touch_edge(gesture, TouchPhase::Down, x, y, outbox);
                self.record_kaoss_note(true, x, y);
                self.record_kaoss_gesture(crate::seq::GesturePhase::Down, gesture, x, y);
                self.kaoss_usb_assign_hold(x, y, outbox);
                self.kaoss_gate_on = true;
            } else if !want_on && self.kaoss_gate_on {
                self.kaoss_touch_edge(gesture, TouchPhase::Up, x, y, outbox);
                self.record_kaoss_note(false, x, y);
                self.record_kaoss_gesture(crate::seq::GesturePhase::Up, gesture, x, y);
                self.kaoss_usb_release_hold(outbox);
                self.kaoss_gate_on = false;
            } else if want_on && self.kaoss_gate_on {
                self.kaoss_touch_edge(gesture, TouchPhase::Move, x, y, outbox);
                self.record_kaoss_gesture(crate::seq::GesturePhase::Move, gesture, x, y);
                self.kaoss_usb_assign_hold(x, y, outbox);
            }
            return;
        }

        // Every live Kaoss contact shares the gate clock, including USB notes.
        let mut any_on = false;
        for (gesture, x, y, slot) in live {
            let was = self.fingers[slot].gate_on;
            if want_on && !was {
                self.kaoss_touch_edge(gesture, TouchPhase::Down, x, y, outbox);
                self.record_kaoss_note(true, x, y);
                self.record_kaoss_gesture(crate::seq::GesturePhase::Down, gesture, x, y);
                self.kaoss_usb_assign_slot(slot, x, y, outbox);
                self.fingers[slot].gate_on = true;
            } else if !want_on && was {
                self.kaoss_touch_edge(gesture, TouchPhase::Up, x, y, outbox);
                self.record_kaoss_note(false, x, y);
                self.record_kaoss_gesture(crate::seq::GesturePhase::Up, gesture, x, y);
                self.kaoss_usb_release_slot(slot, outbox);
                self.fingers[slot].gate_on = false;
            } else if want_on && was {
                self.kaoss_touch_edge(gesture, TouchPhase::Move, x, y, outbox);
                self.record_kaoss_gesture(crate::seq::GesturePhase::Move, gesture, x, y);
                self.kaoss_usb_assign_slot(slot, x, y, outbox);
            }
            any_on |= self.fingers[slot].gate_on;
        }
        self.kaoss_gate_on = any_on;
    }

    fn record_kaoss_note(&mut self, on: bool, x: f32, y: f32) {
        if !self.kaoss_out.includes_local() {
            return;
        }
        if !self.kaoss_prog().note {
            return;
        }
        let note = self.kaoss_note_at(x);
        let velocity = if on {
            if self.kaoss_prog().y_param == "pitch_bend" {
                100
            } else {
                velocity_at_y(y)
            }
        } else {
            0
        };
        // SEQ captures the XY gesture instead of flattening to MIDI notes.
        self.push_pad_rec(on, self.kaoss_channel, note, velocity);
    }

    fn kaoss_gesture_mode(&self) -> u8 {
        if self.kaoss_prog().y_param == "pitch_bend" {
            1
        } else {
            0
        }
    }

    fn record_kaoss_gesture(
        &mut self,
        phase: crate::seq::GesturePhase,
        owner: u32,
        x: f32,
        y: f32,
    ) {
        if !self.kaoss_out.includes_local() {
            return;
        }
        if !self.kaoss_prog().note {
            return;
        }
        self.seq
            .push_gesture(phase, (owner % 32) as u8, x, y, self.kaoss_gesture_mode());
    }

    fn kaoss_touch_edge(
        &self,
        gesture: u32,
        phase: TouchPhase,
        x: f32,
        y: f32,
        outbox: &mut Outbox,
    ) {
        if self.kaoss_out.includes_local() {
            // BEND owns Y for pitch bend — send midline Y so engine velocity stays full.
            let touch_y = if self.kaoss_prog().y_param == "pitch_bend" {
                0.5
            } else {
                y
            };
            outbox.touch(gesture, phase, x, touch_y, self.kaoss_channel);
        }
    }

    fn kaoss_root_midi(&self) -> u8 {
        kaoss_ui::clamp_root_midi(self.kaoss_root_midi)
    }

    fn nudge_kaoss_root_octave(&mut self, step: i8, outbox: &mut Outbox) {
        let next = (self.kaoss_root_midi() as i16 + step as i16 * 12).clamp(
            kaoss_ui::ROOT_OCTAVE_MIDI[0] as i16,
            kaoss_ui::ROOT_OCTAVE_MIDI[kaoss_ui::ROOT_OCTAVE_MIDI.len() - 1] as i16,
        ) as u8;
        if next == self.kaoss_root_midi() {
            return;
        }
        self.kaoss_root_midi = next;
        self.push_kaoss_scale(outbox);
        self.status_line = format!(
            "kaoss {} · {} oct",
            kaoss_ui::midi_note_label(self.kaoss_root_midi),
            self.kaoss_octaves
        );
        self.mark_dirty();
    }

    fn kaoss_n_notes(&self) -> usize {
        let scale = kaoss_scale(self.kaoss_scale_index as usize);
        let notes = scale_notes(
            scale.degrees,
            self.kaoss_key,
            self.kaoss_root_midi(),
            self.kaoss_octaves,
        );
        notes
            .iter()
            .rposition(|&n| n != 0)
            .map(|i| i + 1)
            .unwrap_or(1)
    }

    fn kaoss_play_x(&mut self, gesture: u32, x: f32) -> f32 {
        if self.kaoss_prog().y_param != "pitch_bend" {
            return x;
        }
        let n = self.kaoss_n_notes();
        let slot = self
            .fingers
            .iter()
            .position(|f| f.active && f.gesture == gesture);
        let prev = slot.and_then(|s| self.kaoss_bend_note_x[s]).unwrap_or(x);
        let stuck = stick_note_x(prev, x, n);
        if let Some(s) = slot {
            self.kaoss_bend_note_x[s] = Some(stuck);
        }
        stuck
    }

    /// MIDI note under pad X (scale + key + octave span).
    pub fn kaoss_note_at(&self, x: f32) -> u8 {
        let scale = kaoss_scale(self.kaoss_scale_index as usize);
        let notes = scale_notes(
            scale.degrees,
            self.kaoss_key,
            self.kaoss_root_midi(),
            self.kaoss_octaves,
        );
        let n = notes
            .iter()
            .rposition(|&n| n != 0)
            .map(|i| i + 1)
            .unwrap_or(1);
        note_at_x(x, &notes[..n], n)
    }

    fn midi_cc01(value: f32) -> u8 {
        (value.clamp(0.0, 1.0) * 127.0).round() as u8
    }

    fn kaoss_emit_cc(&mut self, control: u8, value: u8, outbox: &mut Outbox) {
        if !self.kaoss_out.includes_usb() {
            return;
        }
        let changed = match control {
            KAOSS_CC_X => {
                if self.kaoss_cc_x_sent == Some(value) {
                    false
                } else {
                    self.kaoss_cc_x_sent = Some(value);
                    true
                }
            }
            KAOSS_CC_Y => {
                if self.kaoss_cc_y_sent == Some(value) {
                    false
                } else {
                    self.kaoss_cc_y_sent = Some(value);
                    true
                }
            }
            KAOSS_CC_TOUCH => {
                if self.kaoss_cc_touch_sent == Some(value) {
                    false
                } else {
                    self.kaoss_cc_touch_sent = Some(value);
                    true
                }
            }
            _ => true,
        };
        if changed {
            outbox.midi_emit(
                "cc",
                self.kaoss_channel,
                None,
                None,
                Some(control),
                Some(value as u16),
            );
        }
    }

    fn kaoss_usb_pad_down(&mut self, x: f32, y: f32, outbox: &mut Outbox) {
        self.kaoss_emit_cc(KAOSS_CC_TOUCH, 127, outbox);
        self.kaoss_usb_xy(x, y, outbox);
    }

    fn kaoss_usb_pad_up(&mut self, outbox: &mut Outbox) {
        self.kaoss_emit_cc(KAOSS_CC_TOUCH, 0, outbox);
        self.kaoss_cc_x_sent = None;
        self.kaoss_cc_y_sent = None;
    }

    fn kaoss_usb_xy(&mut self, x: f32, y: f32, outbox: &mut Outbox) {
        self.kaoss_emit_cc(KAOSS_CC_X, Self::midi_cc01(x), outbox);
        self.kaoss_emit_cc(KAOSS_CC_Y, Self::midi_cc01(y), outbox);
    }

    fn kaoss_usb_velocity(&self, y: f32) -> u8 {
        if self.kaoss_prog().y_param == "pitch_bend" {
            100
        } else {
            velocity_at_y(y)
        }
    }

    /// True when some other finger or the HOLD latch is already sounding `note`.
    fn kaoss_usb_note_live(&self, except_slot: Option<usize>, except_hold: bool, note: u8) -> bool {
        if !except_hold && self.kaoss_usb_hold == Some(note) {
            return true;
        }
        self.kaoss_usb_notes
            .iter()
            .enumerate()
            .any(|(i, held)| Some(i) != except_slot && *held == Some(note))
    }

    fn kaoss_usb_emit_on(&self, note: u8, velocity: u8, outbox: &mut Outbox) {
        if !self.kaoss_out.includes_usb() {
            return;
        }
        outbox.midi_emit(
            "note_on",
            self.kaoss_channel,
            Some(note),
            Some(velocity),
            None,
            None,
        );
    }

    fn kaoss_usb_emit_off(&self, note: u8, outbox: &mut Outbox) {
        if !self.kaoss_out.includes_usb() {
            return;
        }
        outbox.midi_emit(
            "note_off",
            self.kaoss_channel,
            Some(note),
            Some(0),
            None,
            None,
        );
    }

    fn kaoss_usb_assign_slot(&mut self, slot: usize, x: f32, y: f32, outbox: &mut Outbox) {
        if !self.kaoss_out.includes_usb() {
            return;
        }
        let note = self.kaoss_note_at(x);
        if self.kaoss_usb_notes[slot] == Some(note) {
            return;
        }
        if let Some(old) = self.kaoss_usb_notes[slot].take() {
            if !self.kaoss_usb_note_live(None, false, old) {
                self.kaoss_usb_emit_off(old, outbox);
            }
        }
        let already = self.kaoss_usb_note_live(None, false, note);
        self.kaoss_usb_notes[slot] = Some(note);
        if !already {
            self.kaoss_usb_emit_on(note, self.kaoss_usb_velocity(y), outbox);
        }
    }

    fn kaoss_usb_release_slot(&mut self, slot: usize, outbox: &mut Outbox) {
        if let Some(note) = self.kaoss_usb_notes[slot].take() {
            if !self.kaoss_usb_note_live(None, false, note) {
                self.kaoss_usb_emit_off(note, outbox);
            }
        }
    }

    fn kaoss_usb_assign_hold(&mut self, x: f32, y: f32, outbox: &mut Outbox) {
        if !self.kaoss_out.includes_usb() {
            return;
        }
        let note = self.kaoss_note_at(x);
        if self.kaoss_usb_hold == Some(note) {
            return;
        }
        if let Some(old) = self.kaoss_usb_hold.take() {
            if !self.kaoss_usb_note_live(None, true, old) {
                self.kaoss_usb_emit_off(old, outbox);
            }
        }
        let already = self.kaoss_usb_note_live(None, true, note);
        self.kaoss_usb_hold = Some(note);
        if !already {
            self.kaoss_usb_emit_on(note, self.kaoss_usb_velocity(y), outbox);
        }
    }

    fn kaoss_usb_release_hold(&mut self, outbox: &mut Outbox) {
        if let Some(note) = self.kaoss_usb_hold.take() {
            if !self.kaoss_usb_note_live(None, true, note) {
                self.kaoss_usb_emit_off(note, outbox);
            }
        }
    }

    /// Move a lifted finger's note onto the HOLD latch without a note-off.
    fn kaoss_usb_slot_to_hold(&mut self, slot: usize, outbox: &mut Outbox) {
        let note = self.kaoss_usb_notes[slot].take();
        if self.kaoss_usb_hold == note {
            return;
        }
        if let Some(old) = self.kaoss_usb_hold.take() {
            if !self.kaoss_usb_note_live(None, true, old) {
                self.kaoss_usb_emit_off(old, outbox);
            }
        }
        self.kaoss_usb_hold = note;
    }

    fn kaoss_usb_silence(&mut self, outbox: &mut Outbox, clear_touch_cc: bool) {
        for slot in 0..MAX_FINGERS {
            self.kaoss_usb_release_slot(slot, outbox);
        }
        self.kaoss_usb_release_hold(outbox);
        if clear_touch_cc {
            self.kaoss_usb_pad_up(outbox);
        }
    }

    fn apply_kaoss_xy(
        &mut self,
        prog: kaoss_ui::KaossProgram,
        x: f32,
        y: f32,
        outbox: &mut Outbox,
    ) {
        if let Some(user) = self.active_user_kaoss().cloned() {
            self.apply_user_kaoss_cc(&user, x, y, outbox);
            if !user.note {
                if user.x.clipper_knob().is_some() {
                    self.apply_user_axis_source(&user.x, x, outbox);
                }
            }
            if user.y.clipper_knob().is_some() {
                self.apply_user_axis_source(&user.y, y, outbox);
            }
        }
        // Engine touch path only handles pitch; Y (and FX X) are driven here so
        // LEAD/MORPH/VIB/BEND each own their axis without fighting a hardwired tone map.
        if prog.note {
            if prog.y_param == "sweep" {
                self.apply_kaoss_sweep(y, outbox);
            } else if prog.y_param == "tone" {
                outbox.synth("tone", y);
                self.synth_params[1] = y;
                self.mark_dirty();
            } else if prog.y_param == "vib" {
                // Tk parity: Y raises depth and gates always-on vibrato.
                // Bottom dead zone so a rest finger does not engage VIB.
                // Borrow the panel so this live depth is not the saved wheel.
                let y = kaoss_ui::apply_zero_deadzone(y, kaoss_ui::ZERO_REST_DEADZONE);
                self.borrow_vibrato_for_kaoss();
                self.vibrato_depth = (y * 2.0).clamp(0.0, 2.0);
                self.vibrato_always = if y > 0.0 { 1.0 } else { 0.0 };
                outbox.synth("vibrato_depth", y.clamp(0.0, 1.0));
                outbox.synth("vibrato_always", self.vibrato_always);
                self.mark_dirty();
            } else if prog.y_param == "tone_lfo" {
                // X plays the scale; Y is BPM-synced auto-wah rate (1/4..1/32).
                self.apply_kaoss_tone_lfo(y, prog.label, outbox);
                self.mark_dirty();
            } else if prog.y_param == "pitch_bend" {
                self.apply_kaoss_pitch_bend(y, outbox);
            } else {
                self.apply_named_param(prog.y_param, y, outbox);
                self.mark_dirty();
            }
        } else if prog.midi_gesture().is_some() {
            self.apply_kaoss_midi_gesture(prog, x, y, false, outbox);
            self.mark_dirty();
        } else {
            if let Some(xp) = prog.x_param {
                if xp == "sweep" {
                    self.apply_kaoss_sweep(x, outbox);
                } else if xp == "isolator" {
                    self.apply_kaoss_isolator(x, outbox);
                } else if Self::is_punch_destroy_param(xp) {
                    self.apply_kaoss_punch_destroy(xp, x, outbox);
                } else {
                    self.apply_named_param(xp, x, outbox);
                }
            }
            if prog.y_param == "sweep" {
                // Same param on both axes: pad X is left/right, so skip Y.
                if prog.x_param != Some("sweep") {
                    self.apply_kaoss_sweep(y, outbox);
                }
            } else if prog.y_param == "vib" {
                let y = kaoss_ui::apply_zero_deadzone(y, kaoss_ui::ZERO_REST_DEADZONE);
                self.borrow_vibrato_for_kaoss();
                self.vibrato_depth = (y * 2.0).clamp(0.0, 2.0);
                self.vibrato_always = if y > 0.0 { 1.0 } else { 0.0 };
                outbox.synth("vibrato_depth", y.clamp(0.0, 1.0));
                outbox.synth("vibrato_always", self.vibrato_always);
            } else if prog.y_param == "tone_lfo" {
                self.apply_kaoss_tone_lfo(y, prog.label, outbox);
            } else if prog.y_param == "pitch_bend" {
                self.apply_kaoss_pitch_bend(y, outbox);
            } else if prog.y_param == "isolator" {
                self.apply_kaoss_isolator(y, outbox);
            } else if Self::is_punch_destroy_param(prog.y_param) {
                self.apply_kaoss_punch_destroy(prog.y_param, y, outbox);
            } else {
                self.apply_named_param(prog.y_param, y, outbox);
            }
            self.mark_dirty();
        }
    }

    /// User MIDI-CC axes ride the gesture CC path (USB / channel from KAOSS settings).
    fn apply_user_kaoss_cc(
        &mut self,
        user: &kaoss_ui::UserKaossProgram,
        x: f32,
        y: f32,
        outbox: &mut Outbox,
    ) {
        if !user.note {
            if let Some((cc, _)) = user.x.midi_cc() {
                self.emit_gesture_cc(cc, Self::midi_cc01(x), outbox);
            }
        }
        if let Some((cc, _)) = user.y.midi_cc() {
            self.emit_gesture_cc(cc, Self::midi_cc01(y), outbox);
        }
        self.mark_dirty();
    }

    fn apply_user_axis_source(
        &mut self,
        src: &kaoss_ui::KaossAxisSource,
        value: f32,
        outbox: &mut Outbox,
    ) {
        if let Some(i) = src.clipper_knob() {
            self.set_eng_slider_unit(i as usize, value, outbox);
        }
    }

    fn apply_user_axis_full(
        &mut self,
        src: &kaoss_ui::KaossAxisSource,
        value: f32,
        outbox: &mut Outbox,
    ) {
        match src {
            kaoss_ui::KaossAxisSource::None => {}
            kaoss_ui::KaossAxisSource::Param { id } => {
                self.apply_named_param(id.engine_name(), value, outbox);
                self.mark_dirty();
            }
            kaoss_ui::KaossAxisSource::MidiCc { cc, .. } => {
                self.emit_gesture_cc(*cc, Self::midi_cc01(value), outbox);
                self.mark_dirty();
            }
            kaoss_ui::KaossAxisSource::ClipperKnob { index } => {
                self.set_eng_slider_unit(*index as usize, value, outbox);
            }
        }
    }

    fn apply_user_prog_slider(&mut self, value: f32, outbox: &mut Outbox) {
        let Some(user) = self.active_user_kaoss().cloned() else {
            return;
        };
        self.apply_user_axis_full(&user.slider, value, outbox);
    }

    fn begin_kaoss_prog_slider(&mut self, py: i32, outbox: &mut Outbox) {
        let raw = self.layout.kaoss_punch_strip_amount(py);
        let mapped = self
            .active_user_kaoss()
            .map(|u| kaoss_ui::map_axis_raw(raw, u.slider_range_idx))
            .unwrap_or(raw);
        self.kaoss_slider_value = mapped;
        self.apply_user_prog_slider(mapped, outbox);
    }

    fn move_kaoss_prog_slider(&mut self, py: i32, outbox: &mut Outbox) {
        let raw = self.layout.kaoss_punch_strip_amount(py);
        let mapped = self
            .active_user_kaoss()
            .map(|u| kaoss_ui::map_axis_raw(raw, u.slider_range_idx))
            .unwrap_or(raw);
        self.kaoss_slider_value = mapped;
        self.apply_user_prog_slider(mapped, outbox);
    }

    fn end_kaoss_prog_slider(&mut self, outbox: &mut Outbox) {
        if let Some(user) = self.active_user_kaoss().cloned() {
            if let Some((cc, rest)) = user.slider.midi_cc() {
                if rest != kaoss_ui::KaossCcRest::Hold {
                    self.emit_gesture_cc(cc, rest.value(), outbox);
                }
            }
        }
    }

    /// Lift / program change: CC axes return to their rest value (HOLD rest keeps last).
    fn release_user_kaoss_cc(&mut self, user: &kaoss_ui::UserKaossProgram, outbox: &mut Outbox) {
        let mut pairs: Vec<(u8, kaoss_ui::KaossCcRest)> = Vec::new();
        if !user.note {
            if let Some(p) = user.x.midi_cc() {
                pairs.push(p);
            }
        }
        if let Some(p) = user.y.midi_cc() {
            pairs.push(p);
        }
        if let Some(p) = user.slider.midi_cc() {
            pairs.push(p);
        }
        for (cc, rest) in pairs {
            if rest != kaoss_ui::KaossCcRest::Hold {
                self.emit_gesture_cc(cc, rest.value(), outbox);
            }
        }
    }

    fn emit_gesture_cc(&mut self, cc: u8, value: u8, outbox: &mut Outbox) {
        if !self.kaoss_out.includes_usb() {
            return;
        }
        let cc = cc & 0x7f;
        let value = value & 0x7f;
        if self.kaoss_gesture_cc[cc as usize] == Some(value) {
            return;
        }
        self.kaoss_gesture_cc[cc as usize] = Some(value);
        outbox.midi_emit(
            "cc",
            self.kaoss_channel,
            None,
            None,
            Some(cc),
            Some(u16::from(value)),
        );
    }

    fn emit_gesture_pressure(&mut self, value: u8, outbox: &mut Outbox) {
        if !self.kaoss_out.includes_usb() {
            return;
        }
        let value = value & 0x7f;
        if self.kaoss_gesture_pressure == Some(value) {
            return;
        }
        self.kaoss_gesture_pressure = Some(value);
        outbox.midi_emit(
            "channel_pressure",
            self.kaoss_channel,
            None,
            None,
            None,
            Some(u16::from(value)),
        );
    }

    /// `release` is a finger-up or program change. Every gesture returns to rest.
    /// HOLD FX skips this on lift so the last value stays.
    fn apply_kaoss_midi_gesture(
        &mut self,
        prog: kaoss_ui::KaossProgram,
        x: f32,
        y: f32,
        release: bool,
        outbox: &mut Outbox,
    ) {
        let Some(gesture) = prog.midi_gesture() else {
            return;
        };
        match gesture {
            kaoss_ui::KaossMidiGesture::Expression => {
                let value = if release { 127 } else { Self::midi_cc01(y) };
                self.emit_gesture_cc(11, value, outbox);
            }
            kaoss_ui::KaossMidiGesture::Brightness => {
                if release {
                    self.emit_gesture_cc(74, 127, outbox);
                    self.emit_gesture_cc(71, 0, outbox);
                } else {
                    self.emit_gesture_cc(74, Self::midi_cc01(y), outbox);
                    self.emit_gesture_cc(71, Self::midi_cc01(x), outbox);
                }
            }
            kaoss_ui::KaossMidiGesture::Pressure => {
                let value = if release { 0 } else { Self::midi_cc01(y) };
                self.emit_gesture_pressure(value, outbox);
            }
            kaoss_ui::KaossMidiGesture::Glide => {
                if release {
                    self.emit_gesture_cc(65, 0, outbox);
                } else {
                    self.emit_gesture_cc(65, 127, outbox);
                    self.emit_gesture_cc(5, Self::midi_cc01(y), outbox);
                }
            }
            kaoss_ui::KaossMidiGesture::Pan => {
                let value = if release { 64 } else { Self::midi_cc01(x) };
                self.emit_gesture_cc(10, value, outbox);
            }
            kaoss_ui::KaossMidiGesture::ModWheel => {
                let value = if release { 0 } else { Self::midi_cc01(y) };
                self.emit_gesture_cc(1, value, outbox);
            }
        }
    }

    fn release_kaoss_midi_gesture(&mut self, prog: kaoss_ui::KaossProgram, outbox: &mut Outbox) {
        if prog.id == "user" {
            if let Some(user) = self.active_user_kaoss().cloned() {
                self.release_user_kaoss_cc(&user, outbox);
            }
            return;
        }
        if prog.midi_gesture().is_none() {
            return;
        }
        self.apply_kaoss_midi_gesture(prog, 0.0, 0.0, true, outbox);
    }

    /// WAH / WAH FX: snap tone-LFO rate to the transport BPM grid.
    fn apply_kaoss_tone_lfo(&mut self, y: f32, label: &str, outbox: &mut Outbox) {
        let y = y.clamp(0.0, 1.0);
        let rate = tempo_fx_tone_lfo_unit(y, self.bpm);
        outbox.synth("tone_lfo_rate", rate);
        outbox.synth("tone_lfo_amount", 1.0);
        self.kaoss_tone_lfo_amount = 1.0;
        self.status_line = format!(
            "{} {} @ {:.0}",
            label,
            tempo_fx_grid_label(y),
            self.bpm
        );
    }

    fn apply_named_param(&mut self, name: &str, value: f32, outbox: &mut Outbox) {
        if name == "none" || name.is_empty() {
            return;
        }
        let mut v = value.clamp(0.0, 1.0);
        // Kaoss delay time / flanger rate snap to beat divisions from transport BPM.
        if name == "delay_time" {
            let label = tempo_fx_grid_label(v);
            v = tempo_fx_delay_unit(v, self.bpm);
            self.status_line = format!("DELAY {} @ {:.0}", label, self.bpm);
        } else if name == "flanger_rate" {
            let label = tempo_fx_grid_label(v);
            v = tempo_fx_flanger_rate_unit(v, self.bpm);
            self.status_line = format!("FL RATE {} @ {:.0}", label, self.bpm);
        }
        if Self::is_pad_fx_param(name) {
            self.push_kaoss_fx(name, v, outbox);
            return;
        }
        outbox.synth(name, v);
        if name == "width" {
            self.synth_width = v;
        }
        if name == "vibrato_rate" {
            // Engine maps 0..1 to 1–9 Hz. MIDI vibrato uses the Hz field.
            self.borrow_vibrato_for_kaoss();
            self.vibrato_rate = 1.0 + v * 8.0;
        }
        if let Some(i) = Self::synth_param_index(name) {
            self.synth_params[i] = v;
            if i == 0 {
                self.sync_wave_bank();
            }
        }
    }

    fn push_kaoss_fx(&mut self, name: &str, value: f32, outbox: &mut Outbox) {
        match name {
            "delay_time" => self.kaoss_delay_time = value,
            "delay_fb" => self.kaoss_delay_fb = value,
            "reverb_size" => self.kaoss_reverb_size = value,
            _ => {}
        }
        if self.kaoss_fx_target.includes_voice() {
            if let Some(i) = Self::voice_fx_slider_index(name) {
                if self.fx_voice_scope.includes_live() {
                    self.fx_voice[i] = value;
                }
                if self.fx_voice_scope.includes_seq() {
                    self.fx_seq[i] = value;
                }
            }
            if name == "flanger_rate" {
                self.fx_flanger_rate = value;
                self.fx_detail[FxEditTarget::Voice.index()].flanger_rate = value;
            }
            self.push_scoped_voice_fx(name, value, outbox);
        }
        if self.kaoss_fx_target.includes_drums() {
            if let Some(i) = Self::voice_fx_slider_index(name) {
                self.fx_drum[i] = value;
            }
            outbox.fx_drum_group(name, value);
        }
    }

    fn note_midi_held(&mut self, channel: u8, on: bool) {
        if channel == DRUM_CHANNEL {
            return;
        }
        let slot = &mut self.midi_held[(channel & 0x0f) as usize];
        if on {
            *slot = slot.saturating_add(1);
        } else {
            *slot = slot.saturating_sub(1);
        }
    }

    /// VIB is a local pitch LFO. Mirror it as pitch bend so USB MIDI notes wobble
    /// the same way. Bend already sends its own wheel; this rides on top of it.
    fn tick_kaoss_midi_expression(&mut self, dt: f32, outbox: &mut Outbox) {
        let vib_on = self.vibrato_always > 0.01 && self.vibrato_depth > 0.001;
        if !vib_on {
            if self.kaoss_expr_vib {
                self.kaoss_expr_vib = false;
                let wheel = kaoss_ui::semis_to_pitch_bend_midi(self.kaoss_expr_bend);
                self.emit_expr_wheel(wheel, outbox);
            }
            return;
        }
        self.kaoss_expr_vib = true;
        self.kaoss_expr_phase = (self.kaoss_expr_phase
            + std::f32::consts::TAU * self.vibrato_rate.max(0.1) * dt)
            % std::f32::consts::TAU;
        let semis = (self.kaoss_expr_bend
            + self.kaoss_expr_phase.sin()
                * self.vibrato_depth
                * self.vibrato_always.clamp(0.0, 1.0))
        .clamp(-12.0, 12.0);
        let wheel = kaoss_ui::semis_to_pitch_bend_midi(semis);
        self.emit_expr_wheel(wheel, outbox);
    }

    fn emit_expr_wheel(&mut self, wheel: u16, outbox: &mut Outbox) {
        let mut mask = 0u16;
        if self.kaoss_out.includes_usb() {
            mask |= 1u16 << (self.kaoss_channel & 0x0f);
        }
        for ch in 0..16 {
            if self.midi_held[ch] > 0 {
                mask |= 1u16 << ch;
            }
        }
        for ch in 0..16u8 {
            if mask & (1u16 << ch) == 0 {
                continue;
            }
            if self.kaoss_expr_wheel[ch as usize] == wheel {
                continue;
            }
            outbox.midi_emit("pitch_bend", ch, None, None, None, Some(wheel));
            self.kaoss_expr_wheel[ch as usize] = wheel;
        }
    }

    /// While a bend-program finger is down, keep the engine's bend target on
    /// that Y. A stationary contact does not generate moves, and a single
    /// near-zero `pitch_bend` snaps the wheel home.
    fn tick_kaoss_held_bend(&mut self, outbox: &mut Outbox) {
        if self.mode != UiMode::Kaoss || !self.kaoss_touching {
            return;
        }
        if self.kaoss_prog().y_param != "pitch_bend" {
            return;
        }
        let Some((_, y)) = self.kaoss_finger() else {
            return;
        };
        self.apply_kaoss_pitch_bend(y, outbox);
    }

    fn apply_kaoss_pitch_bend(&mut self, y: f32, outbox: &mut Outbox) {
        let semis = kaoss_ui::y_to_pitch_bend_semis(y);
        let changed = (self.kaoss_expr_bend - semis).abs() > 0.001;
        self.kaoss_expr_bend = semis;
        outbox.synth("pitch_bend", semis);
        if self.kaoss_out.includes_usb() {
            let wheel = kaoss_ui::y_to_pitch_bend_midi(y);
            outbox.midi_emit(
                "pitch_bend",
                self.kaoss_channel,
                None,
                None,
                None,
                Some(wheel),
            );
        }
        if changed {
            self.mark_dirty();
        }
    }

    fn reset_kaoss_pitch_bend(&mut self, outbox: &mut Outbox) {
        self.kaoss_expr_bend = 0.0;
        outbox.synth("pitch_bend", 0.0);
        if self.kaoss_out.includes_usb() {
            outbox.midi_emit(
                "pitch_bend",
                self.kaoss_channel,
                None,
                None,
                None,
                Some(8192),
            );
        }
    }

    fn reset_kaoss_tone_lfo(&mut self, outbox: &mut Outbox) {
        self.kaoss_tone_lfo_amount = 0.0;
        outbox.synth("tone_lfo_amount", 0.0);
    }

    fn apply_kaoss_sweep(&mut self, value: f32, outbox: &mut Outbox) {
        let shaped = kaoss_ui::apply_center_deadzone(value, kaoss_ui::SWEEP_CENTER_DEADZONE);
        self.sweep = shaped;
        outbox.synth("sweep", shaped);
        self.kaoss_emit_cc(KAOSS_CC_PAN, Self::midi_cc01(shaped), outbox);
        self.mark_dirty();
    }

    fn reset_kaoss_sweep(&mut self, outbox: &mut Outbox) {
        self.sweep = 0.5;
        outbox.synth("sweep", 0.5);
        self.kaoss_emit_cc(KAOSS_CC_PAN, 64, outbox);
    }

    fn capture_kaoss_fx_spring(&self) -> KaossFxSpring {
        KaossFxSpring {
            synth_params: self.synth_params,
            vibrato_depth: self.vibrato_depth,
            vibrato_always: self.vibrato_always,
            vibrato_rate: self.vibrato_rate,
            fx_voice: self.fx_voice,
            fx_drum: self.fx_drum,
            fx_flanger_rate: self.fx_flanger_rate,
            delay_time: self.kaoss_delay_time,
            delay_fb: self.kaoss_delay_fb,
            reverb_size: self.kaoss_reverb_size,
            tone_lfo_amount: self.kaoss_tone_lfo_amount,
            bend: self.kaoss_expr_bend,
            sweep: self.sweep,
            punch_amount: self.punch_amount,
            punch_armed: self.punch_armed,
        }
    }

    /// SPIKE 1 — finger-down wet engage for FX-class programs.
    ///
    /// Bumps insert mixes listed by `KaossProgram::wet_engage_mixes` up to at
    /// least `KAOSS_WET_ENGAGE` so DUB (time) / RESO (feedback) etc. are
    /// audible without requiring the FX panel to already be wet. HOLD FX does
    /// not change engage — latch only affects lift.
    fn engage_kaoss_wet_fx(&mut self, prog: kaoss_ui::KaossProgram, outbox: &mut Outbox) {
        for name in prog.wet_engage_mixes() {
            let Some(i) = Self::voice_fx_slider_index(name) else {
                continue;
            };
            let current = if self.kaoss_fx_target.includes_voice() {
                self.fx_voice[i]
            } else if self.kaoss_fx_target.includes_drums() {
                self.fx_drum[i]
            } else {
                0.0
            };
            let engaged = current.max(kaoss_ui::KAOSS_WET_ENGAGE);
            if (engaged - current).abs() > 0.001 {
                self.push_kaoss_fx(name, engaged, outbox);
            }
        }
    }

    /// Last finger up with HOLD FX off: put pad FX back where it was before the touch.
    ///
    /// SPIKE 1 — wet mixes soft-release (ramp) so delay/reverb tanks keep
    /// speaking briefly; everything else snaps. HOLD FX skips this path.
    fn spring_kaoss_fx(&mut self, prog: kaoss_ui::KaossProgram, outbox: &mut Outbox) {
        if let Some(snap) = self.kaoss_fx_spring.take() {
            self.restore_kaoss_fx_spring_hard(snap, outbox);
            self.begin_kaoss_fx_release(snap, outbox);
        } else {
            if prog.y_param == "pitch_bend" {
                self.reset_kaoss_pitch_bend(outbox);
            }
            if prog.y_param == "tone_lfo" {
                self.reset_kaoss_tone_lfo(outbox);
            }
            if prog.uses_sweep() {
                self.reset_kaoss_sweep(outbox);
            }
        }
        self.release_kaoss_midi_gesture(prog, outbox);
    }

    /// SPIKE 1 — start (or replace) a soft FX Release ramp for insert wet mixes.
    fn begin_kaoss_fx_release(&mut self, snap: KaossFxSpring, outbox: &mut Outbox) {
        let voice_from = self.fx_voice;
        let drum_from = self.fx_drum;
        let voice_to = snap.fx_voice;
        let drum_to = snap.fx_drum;
        let needs_ramp = (0..6).any(|i| {
            (voice_from[i] - voice_to[i]).abs() > 0.001
                || (drum_from[i] - drum_to[i]).abs() > 0.001
        });
        if !needs_ramp {
            self.kaoss_fx_release = None;
            // Already at spring mixes — still push so the engine matches UI.
            self.apply_fx_mix_sextet(voice_to, drum_to, outbox);
            return;
        }
        self.kaoss_fx_release = Some(KaossFxReleaseTail {
            voice_from,
            voice_to,
            drum_from,
            drum_to,
            elapsed: 0.0,
        });
        // First sample of the ramp is the live (from) value — no jump yet.
    }

    /// SPIKE 1 — ease wet mixes toward the spring target each frame.
    fn tick_kaoss_fx_release(&mut self, dt: f32, outbox: &mut Outbox) {
        let Some(mut tail) = self.kaoss_fx_release else {
            return;
        };
        let dur = kaoss_ui::KAOSS_FX_RELEASE_SEC.max(0.001);
        tail.elapsed = (tail.elapsed + dt.max(0.0)).min(dur);
        let t = (tail.elapsed / dur).clamp(0.0, 1.0);
        // Smoothstep — softer than a linear cut at the start of the release.
        let u = t * t * (3.0 - 2.0 * t);
        let mut voice = [0.0f32; 6];
        let mut drum = [0.0f32; 6];
        for i in 0..6 {
            voice[i] = tail.voice_from[i] + (tail.voice_to[i] - tail.voice_from[i]) * u;
            drum[i] = tail.drum_from[i] + (tail.drum_to[i] - tail.drum_from[i]) * u;
        }
        self.apply_fx_mix_sextet(voice, drum, outbox);
        if t >= 1.0 - f32::EPSILON {
            self.kaoss_fx_release = None;
            // Final snap to exact spring targets (kill float drift).
            self.apply_fx_mix_sextet(tail.voice_to, tail.drum_to, outbox);
        } else {
            self.kaoss_fx_release = Some(tail);
        }
        self.mark_dirty();
    }

    fn apply_fx_mix_sextet(&mut self, voice: [f32; 6], drum: [f32; 6], outbox: &mut Outbox) {
        for i in 0..6 {
            let live_changed =
                self.fx_voice_scope.includes_live() && (self.fx_voice[i] - voice[i]).abs() > 0.0005;
            let seq_changed =
                self.fx_voice_scope.includes_seq() && (self.fx_seq[i] - voice[i]).abs() > 0.0005;
            if live_changed {
                self.fx_voice[i] = voice[i];
            }
            if seq_changed {
                self.fx_seq[i] = voice[i];
            }
            if live_changed || seq_changed {
                self.push_scoped_voice_fx(Self::FX_PARAM_NAMES[i], voice[i], outbox);
            }
            if (self.fx_drum[i] - drum[i]).abs() > 0.0005 {
                self.fx_drum[i] = drum[i];
                outbox.fx_drum_group(Self::FX_PARAM_NAMES[i], drum[i]);
            }
        }
    }

    /// Restore non-mix spring fields immediately. Wet mixes are owned by the
    /// soft-release ramp (`begin_kaoss_fx_release`) so they are skipped here.
    fn restore_kaoss_fx_spring_hard(&mut self, snap: KaossFxSpring, outbox: &mut Outbox) {
        const SYNTH: [&str; 5] = ["morph", "tone", "level", "attack", "release"];
        for i in 0..5 {
            if (self.synth_params[i] - snap.synth_params[i]).abs() <= 0.001 {
                continue;
            }
            self.synth_params[i] = snap.synth_params[i];
            outbox.synth(SYNTH[i], snap.synth_params[i]);
            if i == 0 {
                self.sync_wave_bank();
            }
        }
        if (self.vibrato_depth - snap.vibrato_depth).abs() > 0.001
            || (self.vibrato_always - snap.vibrato_always).abs() > 0.001
        {
            self.vibrato_depth = snap.vibrato_depth;
            self.vibrato_always = snap.vibrato_always;
            outbox.synth("vibrato_depth", (snap.vibrato_depth * 0.5).clamp(0.0, 1.0));
            outbox.synth("vibrato_always", snap.vibrato_always);
        }
        if (self.vibrato_rate - snap.vibrato_rate).abs() > 0.001 {
            self.vibrato_rate = snap.vibrato_rate;
            outbox.synth(
                "vibrato_rate",
                ((snap.vibrato_rate - 1.0) / 8.0).clamp(0.0, 1.0),
            );
        }
        // SPIKE 1 — skip drive/delay/reverb/flange mixes here; soft release owns them.
        if (self.fx_flanger_rate - snap.fx_flanger_rate).abs() > 0.001 {
            self.fx_flanger_rate = snap.fx_flanger_rate;
            self.fx_detail[FxEditTarget::Voice.index()].flanger_rate = snap.fx_flanger_rate;
            self.push_voice_fx("flanger_rate", snap.fx_flanger_rate, outbox);
        }
        for (name, current, saved) in [
            ("delay_time", self.kaoss_delay_time, snap.delay_time),
            ("delay_fb", self.kaoss_delay_fb, snap.delay_fb),
            ("reverb_size", self.kaoss_reverb_size, snap.reverb_size),
        ] {
            if (current - saved).abs() > 0.001 {
                self.push_kaoss_fx(name, saved, outbox);
            }
        }
        if (self.kaoss_tone_lfo_amount - snap.tone_lfo_amount).abs() > 0.001 {
            self.kaoss_tone_lfo_amount = snap.tone_lfo_amount;
            outbox.synth("tone_lfo_amount", snap.tone_lfo_amount);
        }
        if (self.kaoss_expr_bend - snap.bend).abs() > 0.01 {
            if snap.bend.abs() < 0.01 {
                self.reset_kaoss_pitch_bend(outbox);
            } else {
                self.kaoss_expr_bend = snap.bend;
                outbox.synth("pitch_bend", snap.bend);
                if self.kaoss_out.includes_usb() {
                    let wheel = kaoss_ui::semis_to_pitch_bend_midi(snap.bend);
                    outbox.midi_emit(
                        "pitch_bend",
                        self.kaoss_channel,
                        None,
                        None,
                        None,
                        Some(wheel),
                    );
                }
            }
        }
        if (self.sweep - snap.sweep).abs() > 0.001 {
            if (snap.sweep - 0.5).abs() < 0.001 {
                self.reset_kaoss_sweep(outbox);
            } else {
                self.apply_kaoss_sweep(snap.sweep, outbox);
            }
        }
        // SPIKE 4 — restore Punch amounts/arms touched by destroy PROG gestures.
        if self.kaoss_destroy_punch_mask != 0
            || snap.punch_amount != self.punch_amount
            || snap.punch_armed != self.punch_armed
        {
            self.restore_kaoss_destroy_punch(snap, outbox);
        }
        // Finger-up put the panel back. Later autosaves must keep that panel,
        // not the pad depth this gesture borrowed.
        self.kaoss_vib_borrowed = false;
    }

    fn synth_param_index(name: &str) -> Option<usize> {
        match name {
            "morph" => Some(0),
            "tone" => Some(1),
            "level" => Some(2),
            "attack" => Some(3),
            "release" => Some(4),
            _ => None,
        }
    }

    fn voice_fx_slider_index(name: &str) -> Option<usize> {
        match name {
            "drive" => Some(0),
            "delay_mix" => Some(1),
            "reverb_mix" => Some(2),
            "flanger_mix" => Some(3),
            "chorus_mix" => Some(4),
            "phaser_mix" => Some(5),
            _ => None,
        }
    }

    /// Pad XY FX (echo / reverb / drive / flange). Destination is SET → PAD FX
    /// (voice insert, kit-group insert, or both). Master-bus wet is FX MODE → BUS.
    fn is_pad_fx_param(name: &str) -> bool {
        matches!(
            name,
            "drive"
                | "delay_mix"
                | "delay_time"
                | "delay_fb"
                | "reverb_mix"
                | "reverb_size"
                | "flanger_mix"
                | "chorus_mix"
                | "phaser_mix"
                | "flanger_rate"
                | "flanger_depth"
                | "flanger_fb"
        )
    }

    fn apply_seq_action(&mut self, action: SeqAction, outbox: &mut Outbox) {
        match action {
            SeqAction::None => {}
            SeqAction::CueBeep(enabled) => {
                outbox.seq_cue_beep(enabled);
            }
            SeqAction::Stop => {
                outbox.clip_stop(SEQ_CLIP_SLOT, "off");
                if !self.seq.is_recording() {
                    self.clear_drum_repeats(outbox);
                }
            }
            SeqAction::Clear => {
                outbox.clip_clear(SEQ_CLIP_SLOT);
                outbox.clip_stop(SEQ_CLIP_SLOT, "off");
            }
            SeqAction::Upload {
                events,
                length_ticks,
                launch,
                immediate,
                voice_commit,
            } => {
                outbox.seq_cue_beep(self.seq.cue_beep);
                if launch && !self.seq.is_recording() {
                    self.clear_drum_repeats(outbox);
                }
                outbox.tempo(self.seq.bpm);
                self.bpm = self.seq.bpm;
                let melody = crate::seq::SeqModel::wire_has_melody_keys(&events);
                if voice_commit && melody {
                    if self.seq.state == crate::seq::SeqState::Review {
                        self.seq.stage_voice_fm(self.melody_fm);
                    } else if self.seq.baked_tone.is_none() && self.seq.layer_count() >= 1 {
                        self.seq.baked_tone = Some(self.synth_params[1].clamp(0.0, 1.0));
                        self.seq.baked_fm = Some(self.melody_fm);
                    }
                } else if self.seq.baked_tone.is_none() && self.seq.layer_count() >= 1 {
                    self.seq.baked_tone = Some(self.synth_params[1].clamp(0.0, 1.0));
                }
                outbox.clip_load_voice(
                    SEQ_CLIP_SLOT,
                    length_ticks,
                    "loop",
                    events,
                    self.seq.baked_tone.unwrap_or(1.0),
                    Some(jambox_protocol::WireClipVoice {
                        fm: melody && self.seq.clip_melody_fm(),
                        ..Default::default()
                    }),
                );
                outbox.clip_gain(SEQ_CLIP_SLOT, self.seq_level);
                outbox.clip_gain(SEQ_DRUM_MIX_SLOT, self.seq_drum_level);
                outbox.clip_gain(SEQ_KAOSS_MIX_SLOT, self.seq_kaoss_level);
                self.sync_seq_clip_fx(outbox);
                if launch {
                    let grid = if immediate {
                        "off"
                    } else {
                        self.clip_quantize.wire()
                    };
                    outbox.clip_launch(SEQ_CLIP_SLOT, grid);
                }
            }
        }
        self.status_line = self.seq.status.clone();
        self.leave_seq_grid_if_disallowed(outbox);
    }

    fn synth_key_base(&self) -> u8 {
        (60i16 + self.synth_octave as i16 * 12).clamp(24, 108) as u8
    }

    /// Map a C4-relative keyboard note (60..71) onto the selected octave.
    pub(crate) fn transpose_synth_key(&self, c4_note: u8) -> u8 {
        let deg = c4_note.saturating_sub(Layout::SYNTH_KEY_BASE);
        self.synth_key_base().saturating_add(deg).min(127)
    }

    /// True when another active synth-key contact still owns `note`.
    fn synth_note_held_elsewhere(&self, except_slot: usize, note: u8) -> bool {
        self.fingers.iter().enumerate().any(|(i, f)| {
            i != except_slot
                && f.active
                && matches!(f.surface, Surface::SynthKey { note: n } if n == note)
        })
    }

    fn nudge_synth_octave(&mut self, delta: i8) {
        let next =
            (self.synth_octave + delta).clamp(Layout::SYNTH_OCTAVE_MIN, Layout::SYNTH_OCTAVE_MAX);
        if next == self.synth_octave {
            return;
        }
        self.synth_octave = next;
        self.status_line = format!("keyboard {}", Self::c_note_label(self.synth_key_base()));
        self.mark_dirty();
    }

    fn c_note_label(midi: u8) -> String {
        let octave = (midi as i32 / 12) - 1;
        format!("C{octave}")
    }

    fn open_synth_pick(&mut self, pick_a: bool) {
        self.synth_vib_open = false;
        self.synth_pick_a = Some(pick_a);
        self.synth_pick_scroll = 0;
        self.status_line = if pick_a {
            "pick wave A · drag to scroll".into()
        } else {
            "pick wave B · drag to scroll".into()
        };
    }

    fn open_vib_menu(&mut self) {
        self.synth_pick_a = None;
        self.synth_vib_open = true;
        self.status_line = format!(
            "VIB {:.2} st · {:.1} Hz · {}",
            self.vibrato_depth,
            self.vibrato_rate,
            if self.vibrato_always > 0.01 {
                "ON"
            } else {
                "WHEEL"
            }
        );
        self.mark_dirty();
    }

    fn home_grid(&self) -> crate::scroll::GridScroll {
        self.layout.home_grid_for(self.home_tile_order.len())
    }

    fn reorder_home_tile(&mut self, from: usize, to: usize) {
        let len = self.home_tile_order.len();
        if from >= len || to >= len || from == to {
            return;
        }
        let mode = self.home_tile_order.remove(from);
        self.home_tile_order.insert(to, mode);
        self.status_line = format!(
            "{} → slot {}",
            crate::layout::home_tile_meta(mode)
                .map(|(t, _)| t)
                .unwrap_or("TILE"),
            to + 1
        );
    }

    fn scroll_offset(&self, kind: ScrollKind) -> i32 {
        match kind {
            ScrollKind::SynthMorphPick => self.synth_pick_scroll,
            ScrollKind::KaossPicker => self.kaoss_picker_scroll,
            ScrollKind::KaossSettings => self.kaoss_settings_scroll,
            ScrollKind::KaossProgEditor => self.kaoss_prog_editor_scroll,
            ScrollKind::Home => self.home_scroll,
            ScrollKind::Log => self.log_scroll as i32,
            ScrollKind::FmPatches => self.fm_patch_scroll,
            ScrollKind::SettingsPicker => self.settings_picker_scroll,
        }
    }

    fn set_scroll_offset(&mut self, kind: ScrollKind, value: i32) {
        match kind {
            ScrollKind::SynthMorphPick => {
                let grid = self.layout.synth_voice_grid(self.wave_names.len());
                self.synth_pick_scroll = grid.clamp_scroll(value);
            }
            ScrollKind::KaossPicker => {
                if let Some(kind) = self.kaoss_picker {
                    let n = self.kaoss_picker_count(kind);
                    let grid = self.layout.kaoss_picker_grid(kind, n, self.kaoss_show_all);
                    self.kaoss_picker_scroll = grid.clamp_scroll(value);
                }
            }
            ScrollKind::KaossSettings => {
                self.kaoss_settings_scroll =
                    value.clamp(0, self.layout.kaoss_settings_max_scroll());
            }
            ScrollKind::KaossProgEditor => {
                let max = self.layout.kaoss_prog_editor_max_scroll(
                    self.kaoss_prog_editor_edit_index.is_some(),
                    self.kaoss_axis_picker_open,
                );
                self.kaoss_prog_editor_scroll = value.clamp(0, max);
            }
            ScrollKind::Home => {
                let max = self
                    .layout
                    .home_max_scroll(self.home_tile_order.len());
                self.home_scroll = value.clamp(0, max);
            }
            ScrollKind::Log => {
                let list = self.layout.log_list_scroll(self.log_lines.len());
                self.log_scroll = list.clamp_scroll(value.max(0) as usize);
            }
            ScrollKind::FmPatches => {
                let n = jambox_core::FM_RECIPE_COUNT + self.fm_patches.len();
                let grid = self.layout.fm_patch_grid(n);
                self.fm_patch_scroll = grid.clamp_scroll(value);
            }
            ScrollKind::SettingsPicker => {
                if let Some(kind) = self.settings_picker {
                    let n = self.settings_picker_count(kind);
                    let grid = self.layout.settings_picker_grid(n);
                    self.settings_picker_scroll = grid.clamp_scroll(value);
                }
            }
        }
        self.mark_dirty();
    }

    fn apply_scroll_drag(
        &mut self,
        kind: ScrollKind,
        start_py: i32,
        py: i32,
        scroll_at_start: i32,
    ) {
        match kind {
            ScrollKind::SynthMorphPick
            | ScrollKind::KaossPicker
            | ScrollKind::KaossSettings
            | ScrollKind::KaossProgEditor
            | ScrollKind::Home
            | ScrollKind::FmPatches
            | ScrollKind::SettingsPicker => {
                let delta = start_py - py;
                self.set_scroll_offset(kind, scroll_at_start + delta);
            }
            ScrollKind::Log => {
                let list = self.layout.log_list_scroll(self.log_lines.len());
                let next = scroll::ListScroll::scroll_from_drag(
                    scroll_at_start as usize,
                    start_py,
                    py,
                    list.row_h,
                    list.max_scroll(),
                );
                if next != self.log_scroll {
                    self.log_scroll = next;
                    self.mark_dirty();
                }
            }
        }
    }

    fn resolve_scroll_tap(&mut self, kind: ScrollKind, px: i32, py: i32, outbox: &mut Outbox) {
        match kind {
            ScrollKind::SynthMorphPick => {
                let grid = self.layout.synth_voice_grid(self.wave_names.len());
                if let Some(index) = grid.index_at(px, py, self.synth_pick_scroll) {
                    self.assign_morph_endpoint(index, outbox);
                }
            }
            ScrollKind::KaossPicker => {
                if let Some(picker) = self.kaoss_picker {
                    let n = self.kaoss_picker_count(picker);
                    let grid = self
                        .layout
                        .kaoss_picker_grid(picker, n, self.kaoss_show_all);
                    if let Some(index) = grid.index_at(px, py, self.kaoss_picker_scroll) {
                        self.apply_kaoss_picker(index, outbox);
                    }
                }
            }
            ScrollKind::Log => {}
            ScrollKind::KaossProgEditor => self.apply_kaoss_prog_editor_tap(px, py, outbox),
            ScrollKind::KaossSettings => {
                let hit = self.layout.kaoss_settings_control_at(
                    px,
                    py,
                    self.kaoss_settings_scroll,
                );
                self.apply_kaoss_settings_control(hit, outbox);
            }
            ScrollKind::Home => {
                let edit = self.layout.home_edit_btn(self.home_scroll);
                if edit.intersects(self.layout.content) && edit.contains(px, py) {
                    self.home_edit = !self.home_edit;
                    self.status_line = if self.home_edit {
                        "drag tiles — top = first".into()
                    } else {
                        "home layout saved".into()
                    };
                    if !self.home_edit {
                        self.mark_dirty();
                    }
                    return;
                }
                let grid = self.home_grid();
                if let Some(index) = grid.index_at(px, py, self.home_scroll) {
                    if let Some(mode) = self.home_tile_order.get(index).copied() {
                        self.push_nav_history(mode);
                        self.switch_mode(mode, outbox);
                    }
                }
            }
            ScrollKind::FmPatches => {
                let n = jambox_core::FM_RECIPE_COUNT + self.fm_patches.len();
                let grid = self.layout.fm_patch_grid(n);
                if let Some(index) = grid.index_at(px, py, self.fm_patch_scroll) {
                    self.load_fm_patch_index(index, outbox);
                }
            }
            ScrollKind::SettingsPicker => {
                if let Some(kind) = self.settings_picker {
                    let n = self.settings_picker_count(kind);
                    let grid = self.layout.settings_picker_grid(n);
                    if let Some(index) = grid.index_at(px, py, self.settings_picker_scroll) {
                        self.apply_settings_picker(index, outbox);
                    }
                }
            }
        }
    }

    fn in_kaoss_full_exit_zone(py: i32) -> bool {
        py > SCREEN_H - NAV_H - KAOSS_FULL_EXIT_EDGE_PX
    }

    fn watch_kaoss_full_exit(&mut self, py: i32, touching: bool) {
        if !self.kaoss_full {
            self.kaoss_full_exit_since = None;
            return;
        }
        if !touching {
            self.kaoss_full_exit_since = None;
            return;
        }
        if Self::in_kaoss_full_exit_zone(py) {
            if self.kaoss_full_exit_since.is_none() {
                self.kaoss_full_exit_since = Some(Instant::now());
            }
        } else {
            self.kaoss_full_exit_since = None;
        }
    }

    fn tick_kaoss_full_exit(&mut self) {
        if !self.kaoss_full {
            return;
        }
        let Some(t0) = self.kaoss_full_exit_since else {
            return;
        };
        if t0.elapsed().as_millis() as u64 >= KAOSS_PLAY_EXIT_MS {
            self.leave_kaoss_full();
        }
    }

    fn leave_kaoss_full(&mut self) {
        self.kaoss_full = false;
        self.kaoss_full_exit_since = None;
        self.layout.apply_kaoss_full(false);
        self.sync_kaoss_prog_favs_layout();
        self.status_line = "split pad".into();
        self.mark_dirty();
    }

    fn save_voice_as(&mut self, outbox: &mut Outbox) {
        self.ensure_library_loaded();
        let name_a = self
            .wave_names
            .get(self.morph_a as usize)
            .cloned()
            .unwrap_or_else(|| "a".into());
        let name_b = self
            .wave_names
            .get(self.morph_b as usize)
            .cloned()
            .unwrap_or_else(|| "b".into());
        let morph = self.synth_params[0];
        let drive = self.fx_bus[0];
        let tone = self.synth_params[1];
        let delay_mix = self.fx_bus[1];
        let reverb_mix = self.fx_bus[2];
        let flanger_mix = self.fx_voice[3];
        let existing = self.wave_names.clone();
        let morph_a = self.morph_a as usize;
        let morph_b = self.morph_b as usize;
        let Some(bank) = self.wave_bank.as_mut() else {
            self.status_line = "SAVE AS failed — no wave bank".into();
            return;
        };
        bank.set_morph_pair(morph_a, morph_b);
        bank.set_morph(morph);
        match voice_bake::save_as(
            bank,
            &existing,
            &name_a,
            &name_b,
            morph,
            drive,
            tone,
            delay_mix,
            reverb_mix,
            flanger_mix,
        ) {
            Ok(baked) => {
                self.wave_names = waves::list_wave_names(&waves::waves_dirs_from_env());
                if !self.wave_names.iter().any(|n| n == &baked.name) {
                    self.wave_names.push(baked.name.clone());
                }
                let idx = self
                    .wave_names
                    .iter()
                    .position(|n| n == &baked.name)
                    .unwrap_or(baked.index);
                self.morph_a = idx as u16;
                self.morph_b = idx as u16;
                self.synth_params[0] = 0.0;
                outbox.morph_pair(self.morph_a, self.morph_b);
                outbox.synth("morph", 0.0);
                self.sync_wave_bank();
                self.synth_pick_a = None;
                self.status_line = format!("saved {}", baked.name);
                self.push_log(format!(
                    "SAVE AS {} → {} + {} (dly={} rvb={})",
                    baked.name,
                    baked
                        .wav_path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("?"),
                    baked
                        .fx_path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("?"),
                    (delay_mix * 127.0) as i32,
                    (reverb_mix * 127.0) as i32,
                ));
                self.mark_dirty();
            }
            Err(e) => {
                self.status_line = format!("SAVE AS failed: {e}");
                self.push_log(format!("SAVE AS failed: {e}"));
            }
        }
    }

    fn swap_morph_pair(&mut self, outbox: &mut Outbox) {
        std::mem::swap(&mut self.morph_a, &mut self.morph_b);
        self.synth_params[0] = 1.0 - self.synth_params[0];
        outbox.morph_pair(self.morph_a, self.morph_b);
        outbox.synth("morph", self.synth_params[0]);
        self.push_voice_fx("flanger_mix", self.fx_voice[3], outbox);
        self.sync_wave_bank();
        self.status_line = format!(
            "swap {} ↔ {}",
            self.wave_label(self.morph_a),
            self.wave_label(self.morph_b)
        );
    }

    fn assign_morph_endpoint(&mut self, index: usize, outbox: &mut Outbox) {
        if index >= self.wave_names.len() {
            return;
        }
        let pick_a = self.synth_pick_a.unwrap_or(true);
        if pick_a {
            self.morph_a = index as u16;
        } else {
            self.morph_b = index as u16;
        }
        outbox.morph_pair(self.morph_a, self.morph_b);
        self.push_voice_fx("flanger_mix", self.fx_voice[3], outbox);
        self.sync_wave_bank();
        self.status_line = format!(
            "{} = {}",
            if pick_a { "A" } else { "B" },
            self.wave_label(index as u16)
        );
    }

    fn load_preset(&mut self, index: usize, outbox: &mut Outbox) {
        self.preset_selected = index.min(7);
        let dir = presets::presets_dir_from_env();
        let Some(p) = presets::load_slot(&dir, self.preset_selected) else {
            self.status_line = format!("slot {} empty — SAVE first", self.preset_selected + 1);
            return;
        };
        self.synth_params = [p.morph, p.tone, p.level, p.attack, p.release];
        self.env_decay = p.env_decay.clamp(0.0, 1.0);
        self.env_sustain = p.env_sustain.clamp(0.0, 1.0);
        self.morph_a = p.morph_a;
        self.morph_b = p.morph_b;
        outbox.morph_pair(p.morph_a, p.morph_b);
        outbox.synth("morph", p.morph);
        outbox.synth("tone", p.tone);
        outbox.synth("level", p.level);
        outbox.synth("attack", p.attack);
        outbox.synth("decay", self.env_decay);
        outbox.synth("sustain_level", self.env_sustain);
        outbox.synth("release", p.release);
        self.sync_wave_bank();
        self.apply_preset_drum_repeat(&p, outbox);
        if let Some(files) = p.phrases.as_deref() {
            let bpm = p.bpm.unwrap_or(self.bpm).clamp(40.0, 240.0);
            self.bpm = bpm;
            self.seq.bpm = bpm;
            outbox.tempo(bpm);
            self.apply_preset_phrases(files, bpm, outbox);
            let n = self.phrases.iter().filter(|pad| !pad.empty).count();
            self.status_line = format!("loaded {} · {} pads", p.name, n);
        } else {
            self.status_line = format!("loaded {}", p.name);
        }
    }

    /// Restore note-repeat settings saved with a preset (older presets: untouched).
    fn apply_preset_drum_repeat(&mut self, p: &PresetSnapshot, outbox: &mut Outbox) {
        if p.drum_repeat.is_none() && p.drum_repeat_lock.is_none() {
            return;
        }
        if let Some(slots) = p.drum_repeat.as_deref() {
            self.set_drum_repeat_slots(slots);
        }
        if let Some(lock) = p.drum_repeat_lock {
            self.drum_repeat_lock = lock;
        }
        for index in 0..DRUM_MODEL_COUNT {
            if self.repeat_voice_active(index) && !self.drum_repeat[index].is_on() {
                self.stop_repeat_voice(index, outbox);
            }
        }
        self.sync_drum_repeat_map(outbox);
        self.mark_dirty();
    }

    fn apply_preset_phrases(
        &mut self,
        files: &[Option<phrases::PhraseFile>],
        bpm: f32,
        outbox: &mut Outbox,
    ) {
        self.phrases = phrases::bank_from_snapshot(files, bpm);
        self.phrase_playing = [false; 16];
        self.phrases_loaded = true;
        let dir = phrases::phrases_dir_from_env();
        let _ = phrases::persist_bank(&dir, &self.phrases, bpm);
        for slot in 0..16 {
            outbox.clip_stop(slot as u8, "off");
            self.send_phrase_clip(slot, outbox);
        }
    }

    fn save_preset(&mut self, index: usize) {
        let index = index.min(7);
        let dir = presets::presets_dir_from_env();
        let name = presets::load_slot(&dir, index)
            .map(|existing| existing.name)
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| format!("SLOT {}", index + 1));
        let phrases = phrases::snapshot_bank(&self.phrases, self.bpm);
        let n = phrases.iter().filter(|pad| pad.is_some()).count();
        let preset = PresetSnapshot {
            version: 3,
            name,
            morph: self.synth_params[0],
            tone: self.synth_params[1],
            level: self.synth_params[2],
            attack: self.synth_params[3],
            env_decay: self.env_decay,
            env_sustain: self.env_sustain,
            release: self.synth_params[4],
            morph_a: self.morph_a,
            morph_b: self.morph_b,
            bpm: Some(self.bpm),
            phrases: Some(phrases),
            drum_repeat: Some(self.drum_repeat_save_slots()),
            drum_repeat_lock: Some(self.drum_repeat_lock),
        };
        if presets::save_slot(&dir, index, &preset) {
            self.preset_occupied[index] = true;
            self.preset_selected = index;
            self.status_line = format!("saved {} · {} pads", preset.name, n);
        } else {
            self.status_line = "preset save failed".into();
        }
    }

    fn delete_preset(&mut self, index: usize) {
        let dir = presets::presets_dir_from_env();
        let index = index.min(7);
        if presets::delete_slot(&dir, index) {
            self.preset_occupied[index] = false;
            self.status_line = format!("slot {} deleted", index + 1);
        } else {
            self.status_line = "preset delete failed".into();
        }
    }

    fn factory_reset_synth(&mut self, outbox: &mut Outbox) {
        self.synth_params = [0.5, 0.5, 0.8, 0.05, 0.3];
        self.env_decay = 0.35;
        self.env_sustain = 1.0;
        self.release_drift = 0.5;
        self.drum_level = 1.0;
        self.input_level = 0.0;
        self.sweep = 0.5;
        self.synth_width = 0.6;
        self.vibrato_always = 0.0;
        self.vibrato_depth = 0.5;
        self.vibrato_rate = 5.0;
        self.morph_a = 0;
        self.morph_b = 1;
        outbox.morph_pair(self.morph_a, self.morph_b);
        outbox.synth("morph", self.synth_params[0]);
        outbox.synth("tone", self.synth_params[1]);
        outbox.synth("level", self.synth_params[2]);
        outbox.synth("drum_level", self.drum_level);
        outbox.synth("input_level", self.input_level);
        outbox.synth("sweep", self.sweep);
        outbox.synth("width", self.synth_width);
        outbox.synth("attack", self.synth_params[3]);
        outbox.synth("decay", self.env_decay);
        outbox.synth("sustain_level", self.env_sustain);
        outbox.synth("release", self.synth_params[4]);
        outbox.synth("release_drift", self.release_drift);
        self.push_vibrato_params(outbox);
        self.sync_wave_bank();
        self.status_line = "synth factory defaults".into();
        self.mark_dirty();
    }

    fn toggle_pads_voice(&mut self, outbox: &mut Outbox) {
        if !self.pads_edit {
            self.status_line = "switch to EDIT first".into();
            return;
        }
        let index = self.pads_selected.min(15);
        if self.phrases[index].empty {
            self.status_line = format!("{} empty", phrases::pad_label(index));
            return;
        }
        self.phrases[index].voice_locked = !self.phrases[index].voice_locked;
        if self.phrases[index].voice_locked {
            self.apply_live_voice_snapshot_at(index);
        }
        let dir = phrases::phrases_dir_from_env();
        let _ = phrases::save_pad(&dir, index, &self.phrases[index], self.bpm);
        self.send_phrase_clip(index, outbox);
        if self.phrase_playing[index] && !self.phrases[index].empty {
            // Reloading the clip stops it in the engine. Keep a playing pad playing
            // so the switch is audible and the pad button stays truthful.
            outbox.clip_launch(index as u8, self.clip_quantize.wire());
        }
        self.status_line = if self.phrases[index].voice_locked {
            format!("{} VOICE LOCK", phrases::pad_label(index))
        } else {
            format!("{} VOICE FOLLOW", phrases::pad_label(index))
        };
    }

    fn open_pad_name(&mut self) {
        if !self.pads_edit {
            self.status_line = "switch to EDIT first".into();
            return;
        }
        let index = self.pads_selected.min(15);
        if self.phrases[index].empty {
            self.status_line = format!("{} empty — nothing to name", phrases::pad_label(index));
            return;
        }
        self.pad_name_open = true;
        self.pad_name_buf = self.phrases[index].name.clone();
        self.status_line = format!("name {}", phrases::pad_label(index));
        self.mark_dirty();
    }

    fn type_pad_name(&mut self, index: u8) {
        let label = crate::layout::fm_name_key_label(index as usize);
        match label {
            "DEL" => {
                self.pad_name_buf.pop();
            }
            "SP" => {
                if !self.pad_name_buf.is_empty()
                    && !self.pad_name_buf.ends_with(' ')
                    && self.pad_name_buf.len() < 12
                {
                    self.pad_name_buf.push(' ');
                }
            }
            "" => {}
            other => {
                if self.pad_name_buf.len() < 12 {
                    self.pad_name_buf.push_str(other);
                }
            }
        }
        self.mark_dirty();
    }

    fn commit_pad_name(&mut self) {
        let index = self.pads_selected.min(15);
        if self.phrases[index].empty {
            self.pad_name_open = false;
            self.status_line = format!("{} empty", phrases::pad_label(index));
            self.mark_dirty();
            return;
        }
        self.phrases[index].name = phrases::clean_pad_name(&self.pad_name_buf);
        let dir = phrases::phrases_dir_from_env();
        let _ = phrases::save_pad(&dir, index, &self.phrases[index], self.bpm);
        self.pad_name_open = false;
        self.status_line = phrases::pad_title(index, &self.phrases[index]);
        self.mark_dirty();
    }

    fn toggle_pads_local_synth(&mut self) {
        if !self.pads_edit {
            self.status_line = "switch to EDIT first".into();
            return;
        }
        let index = self.pads_selected.min(15);
        self.phrases[index].local_synth = !self.phrases[index].local_synth;
        let dir = phrases::phrases_dir_from_env();
        let _ = phrases::save_pad(&dir, index, &self.phrases[index], self.bpm);
        self.status_line = if self.phrases[index].local_synth {
            format!("{} SYNTH", phrases::pad_label(index))
        } else {
            format!("{} MIDI", phrases::pad_label(index))
        };
    }

    fn hit_chords_overlay(&self, px: i32, py: i32) -> Hit {
        if self.layout.chords_overlay_close().contains(px, py) {
            return Hit::ChordsOverlayClose;
        }
        match self.chords_overlay {
            Some(ChordsOverlay::Key) => {
                for pc in 0..12u8 {
                    if self
                        .layout
                        .chords_overlay_cell(pc as usize, 12)
                        .contains(px, py)
                    {
                        return Hit::ChordsKeyPick(pc);
                    }
                }
            }
            Some(ChordsOverlay::Changes) => {
                let n = chords::PROGRESSIONS.len();
                for i in 0..n {
                    if self.layout.chords_overlay_cell(i, n).contains(px, py) {
                        return Hit::ChordsChangesPick(i);
                    }
                }
            }
            None => {}
        }
        Hit::ChordsOverlayClose
    }

    fn chords_press_button(
        &mut self,
        gesture: u32,
        col: usize,
        row: QualityRow,
        outbox: &mut Outbox,
    ) {
        if let Some(slot) = self.chords_held.iter().position(|(g, _, _)| g.is_none()) {
            self.chords_held[slot] = (Some(gesture), col, row);
        }
        // GT911 (and two-finger lifts) often re-down the leftover contact as a
        // new id. During the combo-lift window that is still the same m7/M7,
        // not a new single-button chord.
        if self.chords_combo_grace > 0.0 && self.chords_held_is_subset_of_current() {
            self.chords_combo_grace = CHORDS_COMBO_RELEASE_S;
            return;
        }
        self.chords_sync_from_held(outbox);
    }

    fn chords_release_button(
        &mut self,
        gesture: u32,
        _col: usize,
        _row: QualityRow,
        outbox: &mut Outbox,
    ) {
        for slot in &mut self.chords_held {
            if slot.0 == Some(gesture) {
                *slot = (None, 0, QualityRow::Maj);
            }
        }
        // Staggered lift of a combo (Gm7 = min+7, etc.): don't let whichever
        // finger came up last rewrite the strum-pad chord to Gm or G7.
        if self.chords_current_is_combo() && self.chords_held_is_subset_of_current() {
            if self.chords_combo_grace <= 0.0 {
                self.chords_combo_grace = CHORDS_COMBO_RELEASE_S;
            }
            if !self.chords_hold && !self.chords_contact_held() {
                self.chords_block_off(outbox);
            }
            return;
        }
        if self.chords_hold {
            // Memory: keep last resolved chord sounding until a new one is chosen.
            return;
        }
        self.chords_sync_from_held(outbox);
        if !self.chords_contact_held() {
            self.chords_block_off(outbox);
        }
    }

    /// True while a grid button or palette pad finger is still down.
    fn chords_contact_held(&self) -> bool {
        self.chords_held.iter().any(|(g, _, _)| g.is_some())
            || self.fingers.iter().any(|f| {
                f.active
                    && matches!(
                        f.surface,
                        Surface::ChordsButton { .. } | Surface::ChordsPalette { .. }
                    )
            })
    }

    fn chords_held_list(&self) -> Vec<(usize, QualityRow)> {
        self.chords_held
            .iter()
            .filter_map(|(g, col, row)| g.map(|_| (*col, *row)))
            .collect()
    }

    fn chords_current_is_combo(&self) -> bool {
        self.chords_current.map(chords::is_combo).unwrap_or(false)
    }

    fn chords_held_is_subset_of_current(&self) -> bool {
        let Some(spec) = self.chords_current else {
            return false;
        };
        chords::held_is_subset_of(&self.chords_held_list(), spec)
    }

    fn tick_chords_combo_grace(&mut self, dt: f32, outbox: &mut Outbox) {
        if self.chords_combo_grace <= 0.0 {
            return;
        }
        self.chords_combo_grace = (self.chords_combo_grace - dt).max(0.0);
        if self.chords_combo_grace > 0.0 {
            return;
        }
        // Window closed: leftover button(s) still down → they meant that chord.
        if !self.chords_held_list().is_empty() {
            self.chords_sync_from_held(outbox);
        }
    }

    /// Buttons currently held (for chord-grid highlight). Empty → use resolved chord.
    pub fn chords_held_buttons(&self) -> Vec<(usize, QualityRow)> {
        if self.chords_combo_grace > 0.0 {
            if let Some(spec) = self.chords_current {
                return chords::lit_buttons_for_chord(spec);
            }
        }
        self.chords_held_list()
    }

    fn chords_sync_from_held(&mut self, outbox: &mut Outbox) {
        let held = self.chords_held_list();
        if let Some(spec) = chords::resolve_held(&held) {
            self.chords_select(spec, true, outbox);
        }
    }

    /// Fingered chords: keys held on the keybed in Chords mode pick the chord.
    /// The keys already sound through the engine, so no extra block is played.
    fn chords_fingered_edge(&mut self, channel: u8, note: u8, on: bool, outbox: &mut Outbox) {
        if self.mode != UiMode::Chords || channel == DRUM_CHANNEL {
            return;
        }
        if on {
            if !self.chords_fingered.contains(&note) {
                self.chords_fingered.push(note);
            }
            if let Some(spec) = chords::recognize_fingered(&self.chords_fingered) {
                if self.chords_current != Some(spec) {
                    self.chords_select(spec, false, outbox);
                    self.mark_dirty();
                }
            }
        } else {
            self.chords_fingered.retain(|n| *n != note);
        }
    }

    fn chords_select(&mut self, spec: ChordSpec, play_block: bool, outbox: &mut Outbox) {
        self.chords_combo_grace = 0.0;
        self.chords_current = Some(spec);
        self.status_line = spec.name();
        if play_block {
            self.chords_block_on(spec, outbox);
        }
    }

    fn chords_block_on(&mut self, spec: ChordSpec, outbox: &mut Outbox) {
        self.chords_block_off(outbox);
        let base = chords::block_base_for_octave(self.chords_octave);
        let notes = spec.block_notes_at(base);
        self.chords_block = notes;
        for note in notes.into_iter().flatten() {
            self.chords_note_on(note, 110, outbox);
        }
    }

    /// Transpose the live chord, palette, and any sounding block/strum when the song key changes.
    fn set_chords_key(&mut self, new_key: u8, outbox: &mut Outbox) {
        let new_key = new_key.min(11);
        let old_key = self.chords_key;
        if new_key == old_key {
            self.chords_overlay = None;
            self.status_line = format!("key {}", chords::KEY_NAMES[new_key as usize]);
            self.mark_dirty();
            return;
        }
        let delta = ((new_key as i16 - old_key as i16).rem_euclid(12)) as u8;
        self.chords_key = new_key;
        self.push_scale_lock(outbox);
        if let Some(spec) = self.chords_current {
            self.chords_current = Some(spec.transpose(delta));
        }
        for slot in &mut self.chords_palette {
            *slot = slot.map(|spec| spec.transpose(delta));
        }
        self.chords_overlay = None;
        self.status_line = format!("key {}", chords::KEY_NAMES[new_key as usize]);
        self.mark_dirty();
        if self.chords_block.iter().any(|n| n.is_some()) {
            if let Some(spec) = self.chords_current {
                self.chords_block_on(spec, outbox);
            }
        }
        if let Some(slot) = self
            .fingers
            .iter()
            .position(|f| f.active && matches!(f.surface, Surface::ChordsStrum))
        {
            let y = self.fingers[slot].y;
            self.chords_strum_note = None;
            self.chords_strum_to(y, outbox);
        }
    }

    fn chords_block_off(&mut self, outbox: &mut Outbox) {
        let notes = self.chords_block;
        self.chords_block = [None; 4];
        for note in notes.into_iter().flatten() {
            self.chords_release_if_free(note, outbox);
        }
    }

    fn nudge_chords_octave(&mut self, delta: i8, outbox: &mut Outbox) {
        let next = (self.chords_octave + delta).clamp(chords::OCTAVE_MIN, chords::OCTAVE_MAX);
        if next == self.chords_octave {
            return;
        }
        self.chords_octave = next;
        self.status_line = format!(
            "chords {}",
            Self::c_note_label(chords::block_base_for_octave(next))
        );
        self.mark_dirty();
        if self.chords_block.iter().any(|n| n.is_some()) {
            if let Some(spec) = self.chords_current {
                self.chords_block_on(spec, outbox);
            }
        }
        if let Some(slot) = self
            .fingers
            .iter()
            .position(|f| f.active && matches!(f.surface, Surface::ChordsStrum))
        {
            let y = self.fingers[slot].y;
            self.chords_strum_note = None;
            self.chords_strum_to(y, outbox);
        }
    }

    fn chords_strum_to(&mut self, y: f32, outbox: &mut Outbox) {
        let Some(spec) = self.chords_current else {
            return;
        };
        let base = chords::strum_base_for_octave(self.chords_octave);
        let strings = spec.strum_strings_at(base);
        let note = chords::string_at(y, strings.as_slice());
        if self.chords_strum_note == Some(note) {
            return;
        }
        if let Some(prev) = self.chords_strum_note.take() {
            self.chords_release_if_free(prev, outbox);
        }
        self.chords_strum_note = Some(note);
        self.chords_note_on(note, 118, outbox);
    }

    fn chords_strum_off(&mut self, outbox: &mut Outbox) {
        if let Some(note) = self.chords_strum_note.take() {
            self.chords_release_if_free(note, outbox);
        }
    }

    /// Strum and the held block can be the same pitch. Note-off only when neither still owns it.
    fn chords_release_if_free(&mut self, note: u8, outbox: &mut Outbox) {
        if self.chords_block.contains(&Some(note)) || self.chords_strum_note == Some(note) {
            return;
        }
        self.chords_note_off(note, outbox);
    }

    fn chords_palette_tap(&mut self, slot: usize, outbox: &mut Outbox) {
        if slot >= PALETTE_SLOTS {
            return;
        }
        if self.chords_arm {
            self.chords_palette[slot] = self.chords_current;
            self.chords_arm = false;
            self.status_line = match self.chords_current {
                Some(c) => format!("palette {} ← {}", slot + 1, c.name()),
                None => format!("palette {} empty", slot + 1),
            };
            return;
        }
        if let Some(spec) = self.chords_palette[slot] {
            self.chords_select(spec, true, outbox);
        } else if let Some(spec) = self.chords_current {
            self.chords_palette[slot] = Some(spec);
            self.status_line = format!("palette {} ← {}", slot + 1, spec.name());
        }
    }

    fn chords_palette_press(&mut self, slot: usize, outbox: &mut Outbox) {
        if let Some(spec) = self.chords_palette.get(slot).copied().flatten() {
            self.chords_select(spec, true, outbox);
        }
    }

    fn chords_palette_release(&mut self, outbox: &mut Outbox) {
        if self.chords_hold {
            // Latch like the Omnichord memory / grid HOLD path.
            return;
        }
        if !self.chords_contact_held() {
            self.chords_block_off(outbox);
        }
    }

    fn load_changes(&mut self, index: usize) {
        let Some(prog) = chords::PROGRESSIONS.get(index) else {
            return;
        };
        self.chords_palette = chords::progression_in_key(prog, self.chords_key);
        self.chords_current = self.chords_palette.iter().copied().flatten().next();
        self.status_line = format!(
            "{} in {}",
            prog.name,
            chords::KEY_NAMES[self.chords_key as usize]
        );
        self.mark_dirty();
    }

    fn chords_note_on(&mut self, note: u8, vel: u8, outbox: &mut Outbox) {
        if self.chords_out.includes_local() {
            outbox.note_on(0, note, vel);
        }
        if self.chords_out.includes_usb() {
            outbox.midi_emit("note_on", 0, Some(note), Some(vel), None, None);
        }
        self.seq.push_note(true, 0, note, vel);
        self.push_pad_rec(true, 0, note, vel);
    }

    fn chords_note_off(&mut self, note: u8, outbox: &mut Outbox) {
        if self.chords_out.includes_local() {
            outbox.note_off(0, note);
        }
        if self.chords_out.includes_usb() {
            outbox.midi_emit("note_off", 0, Some(note), Some(0), None, None);
        }
        self.seq.push_note(false, 0, note, 0);
        self.push_pad_rec(false, 0, note, 0);
    }

    fn wipe_kaoss_fx(&mut self, outbox: &mut Outbox) {
        // SPIKE 1 — abort any soft FX Release; wipe is an immediate dry cut.
        self.kaoss_fx_release = None;
        self.kaoss_fx_spring = None;
        self.fx_voice = [0.0; 6];
        self.fx_drum = [0.0; 6];
        for name in [
            "drive",
            "delay_mix",
            "delay_time",
            "delay_fb",
            "reverb_mix",
            "reverb_size",
            "flanger_mix",
            "chorus_mix",
            "phaser_mix",
            "flanger_rate",
        ] {
            self.push_voice_fx(name, 0.0, outbox);
            outbox.fx_drum_group(name, 0.0);
        }
        // Also dry the master bus so leftover pad wet from the old mix-bus
        // routing (echo/reverb used to smear drums) is gone in one tap.
        self.fx_bus = [0.0; 6];
        for name in Self::FX_PARAM_NAMES {
            outbox.fx_bus(name, 0.0);
        }
        let defaults = session::SessionState::default();
        self.synth_params[0] = defaults.morph;
        self.synth_params[1] = defaults.tone;
        outbox.synth("morph", defaults.morph);
        outbox.synth("tone", defaults.tone);
        outbox.synth("tone_lfo_amount", 0.0);
        self.sync_wave_bank();
        if self.kaoss_hold {
            self.kaoss_hold = false;
            if let Some(gesture) = self.kaoss_hold_gesture.take() {
                self.kaoss_touch_edge(gesture, TouchPhase::Up, 0.0, 0.0, outbox);
            }
            if !self.kaoss_touching {
                self.release_kaoss_gate(outbox);
            }
            self.kaoss_usb_silence(outbox, true);
        }
        self.wipe_kaoss_midi_gestures(outbox);
        self.status_line = "KAOSS FX wiped".into();
        self.push_log("KAOSS FX wiped");
        self.mark_dirty();
    }

    /// Return channel-wide Kaoss MIDI to rest: expression full, filter open,
    /// resonance off, pressure off, glide off, pan centered, mod wheel down.
    fn wipe_kaoss_midi_gestures(&mut self, outbox: &mut Outbox) {
        let rests = [
            (11u8, 127u8),
            (74, 127),
            (71, 0),
            (65, 0),
            (5, 0),
            (10, 64),
            (1, 0),
        ];
        for (cc, value) in rests {
            self.kaoss_gesture_cc[cc as usize] = None;
            self.emit_gesture_cc(cc, value, outbox);
        }
        self.kaoss_gesture_pressure = None;
        self.emit_gesture_pressure(0, outbox);
    }


    pub(crate) fn save_seq_as_song(&mut self) {
        let Some((events, length_ticks, _)) = self.seq.snapshot() else {
            self.status_line = "SEQ empty — record first".into();
            return;
        };
        let dir = songs::songs_dir_from_env();
        let path = songs::next_seq_export_path(&dir);
        if songs::write_smf_type0(&path, &events, length_ticks, self.bpm) {
            self.refresh_song_list();
            if let Some(pos) = self.song_files.iter().position(|p| p == &path) {
                self.song_selected = pos;
            }
            self.status_line = format!(
                "saved {}",
                path.file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("seq.mid")
            );
            self.push_log(self.status_line.clone());
        } else {
            self.status_line = "SAVE SEQ failed".into();
        }
    }

    pub(crate) fn delete_selected_song(&mut self) {
        if self.song_selected >= self.song_files.len() {
            self.status_line = "no song selected".into();
            return;
        }
        let path = self.song_files[self.song_selected].clone();
        if songs::delete_song(&path) {
            self.refresh_song_list();
            self.status_line = "song deleted".into();
        } else {
            self.status_line = "song delete failed".into();
        }
    }

    pub(crate) fn select_song(&mut self, idx: usize, outbox: &mut Outbox) {
        if idx >= self.song_files.len() {
            return;
        }
        self.song_selected = idx;
        let path = self.song_files[idx].clone();
        self.apply_song_file_tempo(&path, outbox);
        if let Some((events, length_ticks, _)) = songs::load_smf_as_clip(&path) {
            self.arm_song_viz(&path, &events, length_ticks);
        }
        self.status_line = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("song")
            .to_string();
        self.mark_dirty();
    }

    fn apply_song_file_tempo(&mut self, path: &std::path::Path, outbox: &mut Outbox) {
        let Some(bpm) = songs::load_smf_bpm(path) else {
            return;
        };
        self.bpm = bpm.clamp(40.0, 240.0);
        self.seq.bpm = self.bpm;
        outbox.tempo(self.bpm);
    }

    pub(crate) fn play_selected_song(&mut self, outbox: &mut Outbox) {
        let Some(path) = self.song_files.get(self.song_selected).cloned() else {
            self.status_line = "no songs in songs/".into();
            return;
        };
        let Some((events, length_ticks, bpm)) = songs::load_smf_as_clip(&path) else {
            self.status_line = "could not parse SMF".into();
            return;
        };
        self.arm_song_viz(&path, &events, length_ticks);
        outbox.tempo(bpm);
        let mode = if self.song_loop { "loop" } else { "oneshot" };
        // Imported SMF has no baked take tone. Follow the live brightness knob
        // (1.0 bypasses the key filter and makes wavetable songs sound scratchy).
        let tone = self.synth_params[1].clamp(0.0, 1.0);
        outbox.clip_load(SONG_CLIP_SLOT, length_ticks, mode, events, tone);
        outbox.clip_gain(SONG_CLIP_SLOT, self.seq_level);
        outbox.clip_gain(SEQ_DRUM_MIX_SLOT, self.seq_drum_level);
        outbox.clip_launch(SONG_CLIP_SLOT, self.clip_quantize.wire());
        self.song_playing = true;
        self.bpm = bpm.clamp(40.0, 240.0);
        self.seq.bpm = self.bpm;
        self.start_song_clock();
        self.status_line = format!(
            "play {}",
            path.file_name().and_then(|n| n.to_str()).unwrap_or("song")
        );
    }

    fn arm_song_viz(
        &mut self,
        path: &std::path::Path,
        events: &[WireClipEvent],
        length_ticks: u32,
    ) {
        self.song_viz_notes = song_viz::pair_notes(events, length_ticks);
        self.song_viz_length = length_ticks.max(1);
        self.song_viz_name = path
            .file_stem()
            .and_then(|n| n.to_str())
            .unwrap_or("song")
            .replace('-', " ")
            .replace('_', " ");
    }

    fn load_selected_song_viz(&mut self) -> bool {
        let Some(path) = self.song_files.get(self.song_selected).cloned() else {
            return false;
        };
        let Some((events, length_ticks, _)) = songs::load_smf_as_clip(&path) else {
            return false;
        };
        self.arm_song_viz(&path, &events, length_ticks);
        true
    }

    pub(crate) fn toggle_song_viz(&mut self) {
        if self.song_viz_open {
            self.close_song_viz();
            return;
        }
        if self.song_viz_notes.is_empty() && !self.load_selected_song_viz() {
            self.status_line = if self.song_files.is_empty() {
                "no songs in songs/".into()
            } else {
                "could not parse SMF".into()
            };
            return;
        }
        self.song_viz_open = true;
        self.status_line = "song visualizer".into();
        self.mark_dirty();
    }

    fn close_song_viz(&mut self) {
        self.song_viz_open = false;
        self.status_line = if self.song_playing {
            "song playing".into()
        } else {
            "SONGS".into()
        };
        self.mark_dirty();
    }

    fn start_song_clock(&mut self) {
        self.song_elapsed_ticks = 0.0;
        self.song_origin = Some(Instant::now() + self.song_launch_delay());
    }

    pub(crate) fn stop_song_clock(&mut self) {
        self.song_playing = false;
        self.song_origin = None;
        self.song_elapsed_ticks = 0.0;
    }

    /// Headphones on the lab Pi open at 44.1 kHz (not 48 k).
    fn audio_sample_rate(&self) -> f64 {
        44_100.0
    }

    /// Estimate how long the engine will wait for the clip quantize grid.
    fn song_launch_delay(&self) -> Duration {
        match self.clip_quantize {
            ClipQuantize::Off => Duration::ZERO,
            q => {
                let sr = self.audio_sample_rate();
                let bpm = self.bpm.max(20.0) as f64;
                let beat = 60.0 / bpm * sr;
                let grid = match q {
                    ClipQuantize::Beat => beat,
                    ClipQuantize::Bar => beat * 4.0,
                    ClipQuantize::Off => return Duration::ZERO,
                };
                if grid <= 1.0 {
                    return Duration::ZERO;
                }
                let pos = self.status.position as f64;
                let next = (pos / grid).ceil() * grid;
                let wait = ((next - pos) / sr).clamp(0.0, 8.0);
                Duration::from_secs_f64(wait)
            }
        }
    }

    fn tick_song_playhead(&mut self, dt: f32) {
        let _ = dt;
        if !self.song_playing {
            return;
        }
        let Some(origin) = self.song_origin else {
            return;
        };
        if Instant::now() < origin {
            self.song_elapsed_ticks = 0.0;
            return;
        }
        let ticks_per_sec = (self.bpm.max(20.0) as f64) / 60.0 * (phrases::PPQ as f64);
        self.song_elapsed_ticks = origin.elapsed().as_secs_f64() * ticks_per_sec;
        let length = self.song_viz_length.max(1) as f64;
        if self.song_loop {
            self.song_elapsed_ticks %= length;
        } else if self.song_elapsed_ticks >= length {
            self.stop_song_clock();
        }
        if self.song_viz_open && !self.screensaver.active {
            let _ = self.screensaver.poke();
        }
    }

    pub fn song_viz_notes(&self) -> &[VizNote] {
        &self.song_viz_notes
    }

    pub fn song_viz_length(&self) -> u32 {
        self.song_viz_length
    }

    pub fn song_viz_name(&self) -> &str {
        &self.song_viz_name
    }

    pub fn song_playhead_tick(&self) -> u32 {
        self.song_elapsed_ticks.max(0.0) as u32
    }

    fn paint_cells(&mut self) {
        let t = self.kaoss_viz_time;
        let mut finger_buf = [(0.0_f32, 0.0_f32); MAX_FINGERS];
        let n = self.copy_kaoss_fingers(&mut finger_buf);
        let fingers = &finger_buf[..n];
        let hold = self.kaoss_hold && self.kaoss_touching;
        let gate_flash = self.kaoss_gate_flash();
        let hue_shift = crate::kaoss_viz::program_hue(self.kaoss_prog().id);
        let rainbow = crate::kaoss_viz::pad_color_is_rainbow(self.kaoss_mono_color);
        let solid = crate::kaoss_viz::pad_color_hs(self.kaoss_mono_color);
        for row in 0..LED_ROWS {
            for col in 0..LED_COLS {
                let excit = self.cell_amp[row][col];
                self.cells[row][col] = if rainbow {
                    crate::kaoss_viz::pad_led_rgb(
                        col, row, t, fingers, excit, hold, gate_flash, hue_shift,
                    )
                } else {
                    let (h, s) = solid.unwrap_or((0.93, 0.88));
                    crate::kaoss_viz::pad_led_mono(col, row, t, excit, hold, gate_flash, h, s)
                };
            }
        }
    }

    fn push_kaoss_trail(&mut self, x: f32, y: f32) {
        // Prefer updating the nearest recent spark so two fingers don't thrash
        // a single shared "last" point.
        const NEAR: f32 = 0.0004;
        let mut best: Option<usize> = None;
        let mut best_d2 = NEAR;
        for (i, p) in self.kaoss_trail.iter().enumerate() {
            let dx = p.0 - x;
            let dy = p.1 - y;
            let d2 = dx * dx + dy * dy;
            if d2 < best_d2 {
                best_d2 = d2;
                best = Some(i);
            }
        }
        if let Some(i) = best {
            self.kaoss_trail[i].0 = x;
            self.kaoss_trail[i].1 = y;
            self.kaoss_trail[i].2 = 1.0;
            return;
        }
        self.kaoss_trail.push((x, y, 1.0));
        if self.kaoss_trail.len() > 24 {
            let drop = self.kaoss_trail.len() - 24;
            self.kaoss_trail.drain(0..drop);
        }
    }

    fn age_kaoss_viz(&mut self, dt: f32) {
        self.kaoss_viz_time += dt;
        let trail_life = 0.45_f32;
        for p in &mut self.kaoss_trail {
            p.2 -= dt / trail_life;
        }
        self.kaoss_trail.retain(|p| p.2 > 0.0);
        // Expanding touch rings removed — they punched a black hole into the pad.
        self.kaoss_ripples.clear();
        if self.kaoss_viz_style.is_cells() {
            let mut finger_buf = [(0.0_f32, 0.0_f32); MAX_FINGERS];
            let n = self.copy_kaoss_fingers(&mut finger_buf);
            let fingers = &finger_buf[..n];
            let trail = self.kaoss_trail.clone();
            let mut cell_dt = dt;
            // First frame after a touch can be dt≈0 — still nudge attack forward.
            if n > 0 && cell_dt <= 0.0 {
                cell_dt = 0.02;
            }
            for row in 0..LED_ROWS {
                for col in 0..LED_COLS {
                    let target = crate::kaoss_viz::cell_excit_target(col, row, fingers, &trail);
                    self.cell_amp[row][col] =
                        crate::kaoss_viz::cell_step(self.cell_amp[row][col], target, cell_dt);
                }
            }
        }
        if self.kaoss_viz_style.is_glow() {
            let mut peak = 0.0_f32;
            for slot in 0..MAX_FINGERS {
                let touching =
                    self.fingers[slot].active && self.fingers[slot].surface == Surface::Kaoss;
                let target = if touching { 1.0 } else { 0.0 };
                let glow = &mut self.kaoss_glow[slot];
                let was_idle = glow.amp < 0.05;
                let mut glow_dt = dt;
                if target > glow.amp && glow_dt <= 0.0 {
                    glow_dt = 0.02;
                }
                glow.amp = crate::kaoss_viz::glow_step(glow.amp, target, glow_dt);
                if touching {
                    let x = self.fingers[slot].x;
                    let y = self.fingers[slot].y;
                    glow.xy = (x, y);
                    // Fresh contact: park shells under the fingertip (no leftover smear).
                    if was_idle {
                        glow.shells = [(x, y); crate::kaoss_viz::GLOW_LAG_COUNT];
                    } else {
                        for (i, shell) in glow.shells.iter_mut().enumerate() {
                            *shell = crate::kaoss_viz::glow_lag_step(
                                *shell,
                                (x, y),
                                glow_dt.max(dt),
                                crate::kaoss_viz::glow_lag_tau(i),
                            );
                        }
                    }
                } else if glow.amp > 0.01 {
                    // Release: shells ease toward last XY while amp fades.
                    let target_xy = glow.xy;
                    for (i, shell) in glow.shells.iter_mut().enumerate() {
                        *shell = crate::kaoss_viz::glow_lag_step(
                            *shell,
                            target_xy,
                            glow_dt.max(dt),
                            crate::kaoss_viz::glow_lag_tau(i),
                        );
                    }
                }
                peak = peak.max(glow.amp);
            }
            self.kaoss_glow_amp = peak;
        }
    }
}

fn downsample_wave(src: &[f32], dst: &mut [f32]) {
    let points = dst.len();
    if points == 0 || src.is_empty() {
        return;
    }
    let bucket = src.len() as f32 / points as f32;
    for i in 0..points {
        let a = ((i as f32) * bucket) as usize;
        let mut b = (((i + 1) as f32) * bucket) as usize;
        if b <= a {
            b = a + 1;
        }
        let b = b.min(src.len());
        let chunk = &src[a..b];
        let v = if (i & 1) == 0 {
            chunk.iter().copied().fold(f32::NEG_INFINITY, f32::max)
        } else {
            chunk.iter().copied().fold(f32::INFINITY, f32::min)
        };
        dst[i] = if v.is_finite() {
            v.clamp(-1.0, 1.0)
        } else {
            0.0
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::Outbox;
    use jambox_protocol::Request;

    fn model_on_kaoss() -> NativeModel {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Kaoss);
        model
    }

    #[test]
    fn kaoss_note_at_tracks_pad_x() {
        let model = NativeModel::new();
        let left = model.kaoss_note_at(0.05);
        let right = model.kaoss_note_at(0.95);
        assert_ne!(
            left, right,
            "left and right edges should map to different notes"
        );
        assert_eq!(
            kaoss_ui::midi_note_label(left),
            format!(
                "{}{}",
                jambox_core::NOTE_NAMES[(left % 12) as usize],
                (left as i32 / 12) - 1
            )
        );
    }

    #[test]
    fn octave_picker_allows_c8_one_octave() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.kaoss_picker = Some(KaossPicker::Octave);
        model.apply_kaoss_picker(7, &mut out); // C8
        assert_eq!(model.kaoss_root_midi, 108);
        assert_eq!(kaoss_ui::midi_note_label(model.kaoss_root_midi), "C8");
        model.kaoss_picker = Some(KaossPicker::Octave);
        model.apply_kaoss_picker(8, &mut out); // 1 OCT
        assert_eq!(model.kaoss_octaves, 1);
        assert_eq!(model.kaoss_note_at(0.0), 108);
        assert_eq!(model.kaoss_note_at(1.0), 120);
        model.nudge_kaoss_root_octave(1, &mut out);
        assert_eq!(model.kaoss_root_midi, 108, "C8 is the top start");
        model.nudge_kaoss_root_octave(-1, &mut out);
        assert_eq!(model.kaoss_root_midi, 96);
    }

    #[test]
    fn kaoss_gesture_emits_touch_edges() {
        let mut model = model_on_kaoss();
        let mut out = Outbox::new();
        let cell = model.layout.kaoss_cell(0, 0);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        for i in 0..8 {
            model.finger_move(1, cell.x + 4 + i, cell.y + 4, &mut out);
        }
        model.finger_up(1, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(r, Request::Touch { .. })));
    }

    #[test]
    fn kaoss_hold_survives_filter_pad_touch() {
        // HOLD a LEAD note, switch to FILTER, touch the pad — drone must stay.
        let mut model = model_on_kaoss();
        model.kaoss_out = OutMode::Local;
        model.kaoss_hold = true;
        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "lead")
            .expect("lead");
        let mut out = Outbox::new();
        let cell = model.layout.kaoss_cell(4, 3);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        let down = out.take();
        let hold_gesture = down.iter().find_map(|r| match r {
            Request::Touch {
                phase: TouchPhase::Down,
                gesture,
                ..
            } => Some(*gesture),
            _ => None,
        });
        assert!(
            hold_gesture.is_some(),
            "LEAD press should start a touch: {down:?}"
        );
        model.finger_up(1, &mut out);
        let lift = out.take();
        assert!(
            lift.iter().all(|r| !matches!(
                r,
                Request::Touch {
                    phase: TouchPhase::Up,
                    ..
                }
            )),
            "HOLD lift must not note-off: {lift:?}"
        );
        assert!(model.kaoss_hold_gesture.is_some());

        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "filter")
            .expect("filter");
        let filter_cell = model.layout.kaoss_cell(2, 2);
        model.finger_down(2, filter_cell.x + 4, filter_cell.y + 4, &mut out);
        let fx = out.take();
        assert!(
            fx.iter().all(|r| !matches!(
                r,
                Request::Touch {
                    phase: TouchPhase::Up,
                    ..
                }
            )),
            "FILTER press must not release the HOLD drone: {fx:?}"
        );
        assert_eq!(model.kaoss_hold_gesture, hold_gesture);
        assert!(
            fx.iter().any(|r| matches!(
                r,
                Request::Synth { param, .. } if param == "tone" || param == "morph"
            )) || fx.iter().any(|r| matches!(r, Request::Fx { .. })),
            "FILTER XY should still drive params: {fx:?}"
        );
    }

    #[test]
    fn kaoss_bend_program_emits_pitch_bend_semis() {
        let mut model = model_on_kaoss();
        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "bend")
            .expect("bend program");
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        // Touch top of pad → +12 semis.
        model.finger_down(1, k.x + k.w / 2, k.y + 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "pitch_bend" && (*value - 12.0).abs() < 0.5
            )),
            "top of pad should bend +12 semis: {batch:?}"
        );
        // Midline → near 0.
        model.finger_move(1, k.x + k.w / 2, k.y + k.h / 2, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "pitch_bend" && value.abs() < 0.5
            )),
            "midline should be near unison: {batch:?}"
        );
        // A few pixels off center still rest in the dead zone.
        let near = k.y + k.h / 2 + (k.h as f32 * 0.03) as i32;
        model.finger_move(1, k.x + k.w / 2, near, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "pitch_bend" && value.abs() < 1e-3
            )),
            "near-center should stay unison: {batch:?}"
        );
    }

    #[test]
    fn kaoss_bend_holds_while_the_finger_stays_down() {
        let mut model = model_on_kaoss();
        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "bend")
            .expect("bend program");
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        let x = k.x + k.w / 2;
        model.finger_down(1, x, k.y + 4, &mut out);
        out.take();
        assert!(
            model.kaoss_expr_bend > 5.0,
            "top of the pad should leave a held bend, got {}",
            model.kaoss_expr_bend
        );
        let held = model.kaoss_expr_bend;
        model.tick(1.0 / 60.0, &mut out);
        let batch = out.take();
        let tick_bend = batch.iter().rev().find_map(|r| match r {
            Request::Synth { param, value, .. } if param == "pitch_bend" => Some(*value),
            _ => None,
        });
        let tick_bend = tick_bend.expect(&format!(
            "a finger that stays down must keep sending pitch_bend: {batch:?}"
        ));
        assert!(
            tick_bend.abs() > 1.0 && (tick_bend - held).abs() < 0.5,
            "tick must keep the held bend {held}, got {tick_bend}"
        );
        assert!(
            model.kaoss_touching,
            "tick must not treat the finger as lifted"
        );
        // A new Y, still off the midline (screen quarter → musical Y ~0.75).
        model.finger_move(1, x, k.y + k.h / 4, &mut out);
        let batch = out.take();
        let moved = batch.iter().rev().find_map(|r| match r {
            Request::Synth { param, value, .. } if param == "pitch_bend" => Some(*value),
            _ => None,
        });
        let moved = moved.expect(&format!("move should update pitch_bend: {batch:?}"));
        assert!(
            moved > 1.0 && (moved - held).abs() > 0.5,
            "a new Y should retune the bend, not clear it (was {held}, now {moved})"
        );
        model.tick(1.0 / 60.0, &mut out);
        let batch = out.take();
        let again = batch.iter().rev().find_map(|r| match r {
            Request::Synth { param, value, .. } if param == "pitch_bend" => Some(*value),
            _ => None,
        });
        let again = again.expect(&format!(
            "bend must still be sent after the move: {batch:?}"
        ));
        assert!(
            (again - moved).abs() < 0.5 && again.abs() > 1.0,
            "later tick must hold the new bend {moved}, got {again}"
        );
    }

    #[test]
    fn kaoss_bend_vertical_flick_keeps_the_note() {
        let mut model = model_on_kaoss();
        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "bend")
            .expect("bend program");
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        let mid_x = k.x + k.w / 2;
        let n = 15; // default ionian C3..C5
        let drift = (k.w as f32 / n as f32 * 0.2) as i32;
        model.finger_down(1, mid_x, k.y + k.h / 2, &mut out);
        let start_note = model.kaoss_note_at(0.5);
        out.take();
        // Flick to the top with a small X drift — used to hop a scale cell.
        model.finger_move(1, mid_x + drift, k.y + 4, &mut out);
        let batch = out.take();
        let touch_xs: Vec<f32> = batch
            .iter()
            .filter_map(|r| match r {
                Request::Touch { x, .. } => Some(*x),
                _ => None,
            })
            .collect();
        assert!(
            touch_xs
                .iter()
                .all(|&x| model.kaoss_note_at(x) == start_note),
            "vertical flick must stay on {start_note}, touch x={touch_xs:?}"
        );
        assert!(
            !batch.iter().any(|r| matches!(
                r,
                Request::MidiEmit {
                    kind,
                    note: Some(n),
                    ..
                } if kind == "note_on" && *n != start_note
            )),
            "must not retrigger a new scale note: {batch:?}"
        );
    }

    #[test]
    fn kaoss_vib_bottom_rest_does_not_engage() {
        let mut model = NativeModel::new();
        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "vib")
            .expect("vib program");
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        // Sit just above the bottom edge — inside the rest dead zone.
        model.finger_down(1, k.x + k.w / 2, k.y + k.h - 6, &mut out);
        assert!(
            model.vibrato_always < 0.01,
            "bottom rest should leave VIB off"
        );
        let batch = out.take();
        assert!(
            !batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "vibrato_always" && *value > 0.01
            )),
            "bottom rest must not gate vibrato: {batch:?}"
        );
    }

    #[test]
    fn kaoss_y_move_emits_tone_for_lead() {
        let mut model = model_on_kaoss();
        assert_eq!(kaoss_ui::program(model.kaoss_program).y_param, "tone");
        let mut out = Outbox::new();
        let cell = model.layout.kaoss_cell(6, 3);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        out.take();
        model.finger_move(1, cell.x + 4, cell.y + cell.h / 2, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, .. } if param == "tone"
            )),
            "Y drag on LEAD should drive synth tone like Tk _emit_xy"
        );
    }

    #[test]
    fn kaoss_vib_y_drives_vibrato_not_tone() {
        let mut model = model_on_kaoss();
        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "vib")
            .expect("vib program");
        assert_eq!(kaoss_ui::program(model.kaoss_program).y_param, "vib");
        let tone_before = model.synth_params[1];
        let mut out = Outbox::new();
        let cell = model.layout.kaoss_cell(6, 1); // high Y → strong vib
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, .. } if param == "vibrato_depth" || param == "vibrato_always"
            )),
            "VIB should emit vibrato params: {batch:?}"
        );
        assert!(
            !batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, .. } if param == "tone"
            )),
            "VIB must not scrub tone: {batch:?}"
        );
        assert!((model.synth_params[1] - tone_before).abs() < 1e-6);
        assert!(model.vibrato_always > 0.5);
        let saved = model.capture_session();
        assert!(
            (saved.vibrato_depth - 0.5).abs() < 0.01,
            "pad vibrato must not replace the saved wheel depth, got {}",
            saved.vibrato_depth
        );
        assert!(saved.vibrato_always < 0.01);
    }

    #[test]
    fn crushed_kaoss_vibrato_session_restores_the_wheel() {
        let mut model = NativeModel::new();
        let mut s = SessionState::default();
        s.vibrato_always = 0.0;
        s.vibrato_depth = 0.2;
        s.vibrato_rate = 1.0;
        let mut out = Outbox::new();
        model.apply_session(&s, &mut out);
        assert!((model.vibrato_depth - 0.5).abs() < 0.01);
        assert!((model.vibrato_rate - 5.0).abs() < 0.01);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Synth { param, value, .. }
                if param == "vibrato_depth" && (*value - 0.25).abs() < 0.01
        )));
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Synth { param, value, .. }
                if param == "vibrato_rate" && (*value - 0.5).abs() < 0.01
        )));
    }

    #[test]
    fn kaoss_wah_y_drives_tone_lfo_rate_not_tone() {
        let mut model = model_on_kaoss();
        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "wah")
            .expect("wah program");
        assert_eq!(kaoss_ui::program(model.kaoss_program).y_param, "tone_lfo");
        let tone_before = model.synth_params[1];
        let mut out = Outbox::new();
        let cell = model.layout.kaoss_cell(6, 6); // top of pad → fast wah
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "tone_lfo_rate" && *value > 0.5
            )),
            "WAH Y should emit tone_lfo_rate: {batch:?}"
        );
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "tone_lfo_amount" && *value > 0.5
            )),
            "WAH should arm the tone LFO: {batch:?}"
        );
        assert!(
            !batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, .. } if param == "tone"
            )),
            "WAH must not scrub the sticky tone knob: {batch:?}"
        );
        assert!((model.synth_params[1] - tone_before).abs() < 1e-6);
        model.finger_up(1, &mut out);
        let lift = out.take();
        assert!(
            lift.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "tone_lfo_amount" && *value < 0.01
            )),
            "lifting WAH should stop the tone LFO: {lift:?}"
        );
    }

    #[test]
    fn kaoss_wah_hold_keeps_tone_lfo_after_lift() {
        let mut model = model_on_kaoss();
        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "wah")
            .expect("wah program");
        let mut out = Outbox::new();
        model.toggle_kaoss_hold(&mut out);
        let cell = model.layout.kaoss_cell(4, 1); // low Y → slow wah
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        out.take();
        model.finger_up(1, &mut out);
        let lift = out.take();
        assert!(
            !lift.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "tone_lfo_amount" && *value < 0.01
            )),
            "HOLD should keep the wah running after lift: {lift:?}"
        );
    }

    #[test]
    fn kaoss_vib_fx_x_sets_rate_and_y_sets_depth() {
        let mut model = model_on_kaoss();
        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "vib_fx")
            .expect("vib_fx program");
        let prog = kaoss_ui::program(model.kaoss_program);
        assert!(!prog.note);
        assert_eq!(prog.x_param, Some("vibrato_rate"));
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        // Right edge, high on the pad: fast rate, deep vibrato.
        model.finger_down(1, k.x + k.w - 8, k.y + 8, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "vibrato_rate" && *value > 0.7
            )),
            "VIB FX X should set vibrato rate: {batch:?}"
        );
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "vibrato_depth" && *value > 0.5
            )),
            "VIB FX Y should set vibrato depth: {batch:?}"
        );
        assert!(model.vibrato_rate > 7.0, "rate field should track pad X");
        assert!(
            !batch.iter().any(|r| matches!(r, Request::Touch { .. })),
            "VIB FX must not start a pad note: {batch:?}"
        );
    }

    #[test]
    fn kaoss_wah_fx_sculpts_without_starting_a_note() {
        let mut model = model_on_kaoss();
        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "wah_fx")
            .expect("wah_fx program");
        assert!(!kaoss_ui::program(model.kaoss_program).note);
        let mut out = Outbox::new();
        let cell = model.layout.kaoss_cell(6, 6);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "tone_lfo_rate" && *value > 0.5
            )),
            "WAH FX should arm the tone LFO: {batch:?}"
        );
        assert!(
            !batch.iter().any(|r| matches!(r, Request::Touch { .. })),
            "WAH FX must not start a local pad note: {batch:?}"
        );
        assert!(
            !batch.iter().any(|r| matches!(
                r,
                Request::MidiEmit { kind, .. } if kind == "note_on"
            )),
            "WAH FX must not emit USB note_on: {batch:?}"
        );
    }

    #[test]
    fn kaoss_bend_fx_bends_without_starting_a_note() {
        let mut model = model_on_kaoss();
        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "bend_fx")
            .expect("bend_fx program");
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        model.finger_down(1, k.x + k.w / 2, k.y + 4, &mut out); // top → +bend
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "pitch_bend" && *value > 1.0
            )),
            "BEND FX should emit pitch_bend: {batch:?}"
        );
        assert!(
            !batch.iter().any(|r| matches!(r, Request::Touch { .. })),
            "BEND FX must not start a local pad note: {batch:?}"
        );
    }

    #[test]
    fn kaoss_sweep_program_pans_from_pad_x() {
        let mut model = model_on_kaoss();
        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "sweep")
            .expect("sweep program");
        assert!(kaoss_ui::program(model.kaoss_program).uses_sweep());
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        // Far left of the pad → hard left.
        model.finger_down(1, k.x + 4, k.y + k.h / 2, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "sweep" && *value < 0.05
            )),
            "left edge should sweep hard left: {batch:?}"
        );
        assert!(
            !batch.iter().any(|r| matches!(r, Request::Touch { .. })),
            "FX PAN must not start a local pad note: {batch:?}"
        );
        // Far right → hard right.
        model.finger_move(1, k.x + k.w - 4, k.y + k.h / 2, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "sweep" && *value > 0.95
            )),
            "right edge should sweep hard right: {batch:?}"
        );
        model.finger_up(1, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "sweep" && (*value - 0.5).abs() < 1e-4
            )),
            "lift should return sweep to center: {batch:?}"
        );
    }

    #[test]
    fn kaoss_vib_sends_a_pitch_wheel_wobble() {
        let mut model = model_on_kaoss();
        model.kaoss_out = OutMode::Both;
        model.vibrato_always = 1.0;
        model.vibrato_depth = 1.0;
        model.vibrato_rate = 8.0;
        let mut out = Outbox::new();
        model.tick(0.05, &mut out);
        let batch = out.take();
        let wheel = batch.iter().find_map(|r| match r {
            Request::MidiEmit {
                kind,
                value: Some(wheel),
                ..
            } if kind == "pitch_bend" => Some(*wheel),
            _ => None,
        });
        let wheel = wheel.expect(&format!("VIB should emit pitch bend: {batch:?}"));
        assert!(
            wheel != 8192,
            "a quarter-cycle of vibrato should leave center, got {wheel}"
        );
    }

    #[test]
    fn gate_multi_touch_survives_first_finger_up() {
        let mut model = model_on_kaoss();
        model.kaoss_gate = 1; // GATE 1/8
        assert!(kaoss_ui::program(model.kaoss_program).note);
        assert!(kaoss_ui::gate(model.kaoss_gate).beats > 0.0);
        let mut out = Outbox::new();
        let a = model.layout.kaoss_cell(2, 3);
        let b = model.layout.kaoss_cell(9, 3);
        model.finger_down(1, a.x + 4, a.y + 4, &mut out);
        model.finger_down(2, b.x + 4, b.y + 4, &mut out);
        assert_eq!(model.active_fingers(), 2);
        assert!(model.kaoss_touching);
        out.take();
        model.finger_up(1, &mut out);
        assert_eq!(model.active_fingers(), 1);
        assert!(
            model.kaoss_touching,
            "lifting first gated finger must not kill the second"
        );
        // Force gate clock into the on phase and tick.
        model.kaoss_gate_t0 = Some(Instant::now());
        for _ in 0..45 {
            model.tick(1.0 / 60.0, &mut out);
        }
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(r, Request::Touch { .. })),
            "remaining finger should still receive gated touches: {batch:?}"
        );
    }

    #[test]
    fn kaoss_viz_tracks_multiple_fingers() {
        let mut model = model_on_kaoss();
        model.kaoss_viz_style = crate::kaoss_viz::KaossVizStyle::Glow;
        let mut out = Outbox::new();
        let a = model.layout.kaoss_cell(1, 3);
        let b = model.layout.kaoss_cell(10, 3);
        model.finger_down(1, a.x + 4, a.y + 4, &mut out);
        model.finger_down(2, b.x + 4, b.y + 4, &mut out);
        for _ in 0..10 {
            model.tick(1.0 / 60.0, &mut out);
        }
        let lit: Vec<_> = model
            .kaoss_glow
            .iter()
            .enumerate()
            .filter(|(_, g)| g.amp > 0.2)
            .collect();
        assert!(
            lit.len() >= 2,
            "each Kaoss contact should drive its own glow bloom: {:?}",
            model.kaoss_glow.iter().map(|g| g.amp).collect::<Vec<_>>()
        );
        let dx = (lit[0].1.xy.0 - lit[1].1.xy.0).abs();
        assert!(
            dx > 0.4,
            "blooms should sit under different pad X positions"
        );

        model.kaoss_viz_style = crate::kaoss_viz::KaossVizStyle::Cells;
        for _ in 0..10 {
            model.tick(1.0 / 60.0, &mut out);
        }
        let left = model.cell(1, 3);
        let right = model.cell(10, 3);
        let mid = model.cell(5, 3);
        let bright = |c: u32| ((c >> 16) & 0xff).max((c >> 8) & 0xff).max(c & 0xff);
        assert!(
            bright(left) > bright(mid) && bright(right) > bright(mid),
            "CELLS should light both fingers, not only the first"
        );
    }

    #[test]
    fn a_snare_can_fire_while_kick_repeats() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        model.drum_repeat[jambox_core::DrumModel::Kick.index()] = RepeatDivisionChoice::Quarter;
        let mut out = Outbox::new();
        let kick = model.layout.kit_pad_cell(4);
        let snare = model.layout.kit_pad_cell(13);
        model.finger_down(1, kick.x + 4, kick.y + 4, &mut out);
        model.finger_down(2, snare.x + 4, snare.y + 4, &mut out);
        assert_eq!(model.active_fingers(), 2);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Repeat {
                note: 36,
                phase: RepeatPhase::Down,
                ..
            }
        )));
        assert!(batch
            .iter()
            .any(|r| matches!(r, Request::NoteOn { note: 45, .. })));
        assert!(!batch
            .iter()
            .any(|r| matches!(r, Request::Repeat { note: 45, .. })));
    }

    #[test]
    fn drum_edit_slider_emits_kit_macro() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        model.kit_edit_open = true;
        model.kit_selected = 4;
        let mut out = Outbox::new();
        let track = model.layout.kit_edit_slider(0);
        model.finger_down(1, track.x + 4, track.y + track.h / 4, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Synth {
                param,
                drum: Some(0),
                ..
            } if param == "drum_tone"
        )));
        assert!(model.edit_drum_macros()[0] > 0.5);
    }

    #[test]
    fn boot_and_session_load_open_home() {
        let model = NativeModel::new();
        assert_eq!(model.mode, UiMode::Home);

        let mut loaded = NativeModel::new();
        loaded.set_mode(UiMode::Kaoss);
        let mut out = Outbox::new();
        let mut s = SessionState::default();
        s.mode = "kaoss".into();
        loaded.apply_session(&s, &mut out);
        assert_eq!(loaded.mode, UiMode::Home);
        assert_eq!(NativeModel::mode_from_session("kaoss"), UiMode::Kaoss);
        assert_eq!(NativeModel::mode_from_session("home"), UiMode::Home);
    }

    #[test]
    fn nav_changes_mode() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        assert_eq!(model.mode, UiMode::Home);
        let cell = model.layout.nav_jam(3); // Pads
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        assert_eq!(model.mode, UiMode::Pads);
    }

    #[test]
    fn synth_slider_emits_synth_command() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Synth);
        let mut out = Outbox::new();
        let track = model.layout.synth_slider(0);
        model.finger_down(1, track.x + 4, track.y + track.h / 2, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Synth {
                param,
                ..
            } if param == "morph"
        )));
    }

    #[test]
    fn synth_tone_slider_ignores_snap_jumps() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Synth);
        let mut out = Outbox::new();
        let track = model.layout.synth_slider(1);
        model.finger_down(1, track.x + track.w / 2, track.y + track.h / 2, &mut out);
        out.take();
        let mid = model.synth_params[1];
        assert!((mid - 0.5).abs() < 0.08, "down on midline, got {mid}");

        // Wild coordinate (lift / capacitive glitch) used to clamp to 1.0.
        model.finger_move(1, track.x + 4, 0, &mut out);
        assert!(
            (model.synth_params[1] - mid).abs() < 1e-4,
            "outside-track jump must not snap tone, got {}",
            model.synth_params[1]
        );

        // A small slide to the right still works.
        model.finger_move(
            1,
            track.x + track.w / 2 + 16,
            track.y + track.h / 2,
            &mut out,
        );
        assert!(
            model.synth_params[1] > mid + 0.02,
            "small slide should raise tone, got {}",
            model.synth_params[1]
        );
    }

    #[test]
    fn five_contacts_are_tracked() {
        let mut model = model_on_kaoss();
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        for i in 0..5 {
            model.finger_down(i, k.x + 20 + i * 40, k.y + 40, &mut out);
        }
        assert_eq!(model.active_fingers(), 5);
        model.finger_down(99, k.x + 100, k.y + 100, &mut out);
        assert_eq!(model.active_fingers(), 5);
    }

    #[test]
    fn kaoss_two_fingers_emit_two_touch_downs() {
        let mut model = model_on_kaoss();
        assert!(kaoss_ui::program(model.kaoss_program).note);
        let mut out = Outbox::new();
        let a = model.layout.kaoss_cell(1, 3);
        let b = model.layout.kaoss_cell(10, 3);
        model.finger_down(1, a.x + 4, a.y + 4, &mut out);
        model.finger_down(2, b.x + 4, b.y + 4, &mut out);
        let batch = out.take();
        let downs: Vec<u32> = batch
            .iter()
            .filter_map(|r| match r {
                Request::Touch {
                    phase: TouchPhase::Down,
                    gesture,
                    ..
                } => Some(*gesture),
                _ => None,
            })
            .collect();
        assert_eq!(
            downs.len(),
            2,
            "each Kaoss contact must start its own engine voice: {batch:?}"
        );
        assert_ne!(downs[0], downs[1]);
        let mut buf = [(0.0, 0.0); MAX_FINGERS];
        assert_eq!(model.copy_kaoss_fingers(&mut buf), 2);
        assert!((buf[0].0 - buf[1].0).abs() > 0.4);
    }

    #[test]
    fn kaoss_lifting_one_finger_leaves_the_other_touch() {
        let mut model = model_on_kaoss();
        assert!(kaoss_ui::program(model.kaoss_program).note);
        let mut out = Outbox::new();
        let a = model.layout.kaoss_cell(1, 3);
        let b = model.layout.kaoss_cell(10, 3);
        model.finger_down(1, a.x + 4, a.y + 4, &mut out);
        model.finger_down(2, b.x + 4, b.y + 4, &mut out);
        let downs: Vec<u32> = out
            .take()
            .iter()
            .filter_map(|r| match r {
                Request::Touch {
                    phase: TouchPhase::Down,
                    gesture,
                    ..
                } => Some(*gesture),
                _ => None,
            })
            .collect();
        assert_eq!(downs.len(), 2);

        model.finger_up(1, &mut out);
        let lift = out.take();
        let ups: Vec<u32> = lift
            .iter()
            .filter_map(|r| match r {
                Request::Touch {
                    phase: TouchPhase::Up,
                    gesture,
                    ..
                } => Some(*gesture),
                _ => None,
            })
            .collect();
        assert_eq!(
            ups,
            vec![downs[0]],
            "lifting finger 1 must not Touch-Up finger 2: {lift:?}"
        );
        let mut buf = [(0.0, 0.0); MAX_FINGERS];
        assert_eq!(model.copy_kaoss_fingers(&mut buf), 1);

        model.finger_up(2, &mut out);
        let end = out.take();
        assert!(end.iter().any(|r| matches!(
            r,
            Request::Touch {
                phase: TouchPhase::Up,
                gesture,
                ..
            } if *gesture == downs[1]
        )));
    }

    #[test]
    fn kaoss_smear_lift_does_not_touch_up_the_held_finger() {
        let mut model = model_on_kaoss();
        let mut out = Outbox::new();
        let a = model.layout.kaoss_cell(1, 3);
        let b = model.layout.kaoss_cell(10, 3);
        model.finger_down(1, a.x + 4, a.y + 4, &mut out);
        model.finger_down(2, b.x + 4, b.y + 4, &mut out);
        let downs: Vec<u32> = out
            .take()
            .iter()
            .filter_map(|r| match r {
                Request::Touch {
                    phase: TouchPhase::Down,
                    gesture,
                    ..
                } => Some(*gesture),
                _ => None,
            })
            .collect();

        model.finger_move(1, b.x + 4, b.y + 4, &mut out);
        out.take();
        model.finger_up(1, &mut out);
        let lift = out.take();
        assert!(
            lift.iter().all(|r| !matches!(
                r,
                Request::Touch {
                    phase: TouchPhase::Up,
                    gesture,
                    ..
                } if *gesture == downs[1]
            )),
            "smear-lift must not send Up for the remaining finger: {lift:?}"
        );
        let mut buf = [(0.0, 0.0); MAX_FINGERS];
        assert_eq!(model.copy_kaoss_fingers(&mut buf), 1);
    }

    #[test]
    fn kaoss_usb_sends_a_note_per_finger() {
        let mut model = model_on_kaoss();
        model.kaoss_out = OutMode::Usb;
        let mut out = Outbox::new();
        let a = model.layout.kaoss_cell(1, 3);
        let b = model.layout.kaoss_cell(10, 3);
        let note_a = model.kaoss_note_at(model.layout.kaoss.pad_xy(a.x + 4, a.y + 4).0);
        let note_b = model.kaoss_note_at(model.layout.kaoss.pad_xy(b.x + 4, b.y + 4).0);
        assert_ne!(
            note_a, note_b,
            "the two pad cells must be different pitches"
        );

        model.finger_down(1, a.x + 4, a.y + 4, &mut out);
        model.finger_down(2, b.x + 4, b.y + 4, &mut out);
        let downs = out.take();
        let ons: Vec<u8> = downs
            .iter()
            .filter_map(|r| match r {
                Request::MidiEmit {
                    kind,
                    note: Some(n),
                    ..
                } if kind == "note_on" => Some(*n),
                _ => None,
            })
            .collect();
        assert!(
            ons.contains(&note_a) && ons.contains(&note_b),
            "each finger should send its own note-on: {downs:?}"
        );
        assert!(
            downs.iter().all(|r| !matches!(
                r,
                Request::MidiEmit { kind, .. } if kind == "note_off"
            )),
            "the second finger must not silence the first: {downs:?}"
        );

        model.finger_up(2, &mut out);
        let lift = out.take();
        assert!(
            lift.iter().any(|r| matches!(
                r,
                Request::MidiEmit {
                    kind,
                    note: Some(n),
                    ..
                } if kind == "note_off" && *n == note_b
            )),
            "lifting one finger releases only that pitch: {lift:?}"
        );
        assert!(
            lift.iter().all(|r| !matches!(
                r,
                Request::MidiEmit {
                    kind,
                    note: Some(n),
                    ..
                } if (kind == "note_off" || kind == "note_on") && *n == note_a
            )),
            "the remaining pitch stays held: {lift:?}"
        );
    }

    #[test]
    fn curated_program_pick_stores_absolute_index() {
        let mut model = NativeModel::new();
        model.kaoss_show_all = false;
        // ALL so picker indices match the curated table order used below.
        model.kaoss_prog_filter = KaossProgramFilter::All;
        model.kaoss_picker = Some(KaossPicker::Program);
        let curated: Vec<_> = KAOSS_PROGRAMS
            .iter()
            .enumerate()
            .filter(|(_, p)| p.curated)
            .collect();
        assert!(curated.len() >= 2);
        let (abs_idx, prog) = curated[1];
        let mut out = Outbox::new();
        model.apply_kaoss_picker(1, &mut out);
        assert_eq!(model.kaoss_program, abs_idx);
        assert_eq!(KAOSS_PROGRAMS[model.kaoss_program].id, prog.id);
    }

    #[test]
    fn kaoss_prog_filter_defaults_note_and_persists() {
        let mut model = NativeModel::new();
        assert_eq!(model.kaoss_prog_filter, KaossProgramFilter::Note);
        model.kaoss_prog_filter = KaossProgramFilter::Midi;
        let snap = model.capture_session();
        assert_eq!(snap.kaoss_prog_filter, "midi");
        let mut loaded = NativeModel::new();
        loaded.apply_session(&snap, &mut Outbox::new());
        assert_eq!(loaded.kaoss_prog_filter, KaossProgramFilter::Midi);
        // Filter pick keeps absolute program index when choosing from MIDI list.
        model.kaoss_show_all = true;
        model.kaoss_picker = Some(KaossPicker::Program);
        let mut out = Outbox::new();
        model.apply_kaoss_picker(0, &mut out);
        assert_eq!(kaoss_ui::program(model.kaoss_program).id, "expr");
        assert_eq!(
            kaoss_ui::program(model.kaoss_program).category(),
            kaoss_ui::KaossProgramCategory::Midi
        );
    }

    #[test]
    fn locked_pad_launch_does_not_stomp_live_morph() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.phrases[0].empty = false;
        model.phrases[0].voice_locked = true;
        model.phrases[0].morph_a = 2;
        model.phrases[0].morph_b = 3;
        model.phrases[0].morph = 0.25;
        model.phrases[0].length_ticks = 960;
        model.toggle_phrase(0, &mut out);
        let batch = out.take();
        assert!(
            batch
                .iter()
                .all(|r| !matches!(r, Request::MorphPair { .. })),
            "locked pad playback must not rewrite the live morph: {batch:?}"
        );
        assert!(batch
            .iter()
            .any(|r| matches!(r, Request::ClipLaunch { slot: 0, .. })));
    }

    #[test]
    fn seq_record_source_segments_select_voice_filter() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Seq);
        let mut out = Outbox::new();
        assert_eq!(model.seq.record_source, crate::seq::SeqRecordSource::Both);
        let voice = model.layout.seq_rec_source_seg(1);
        assert_eq!(
            model.layout.hit(UiMode::Seq, voice.x + 4, voice.y + 4),
            Hit::SeqRecSource(1)
        );
        model.finger_down(1, voice.x + 4, voice.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.seq.record_source, crate::seq::SeqRecordSource::Voice);
        assert!(model.status_line.contains("voice"));
    }

    #[test]
    fn clip_quantize_button_cycles_launch_grid() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Pads);
        model.phrases[0].empty = false;
        let mut out = Outbox::new();
        let qnt = model.layout.pads_qnt;
        assert_eq!(
            model.layout.hit(UiMode::Pads, qnt.x + 4, qnt.y + 4),
            Hit::ClipQuantize
        );
        model.finger_down(1, qnt.x + 4, qnt.y + 4, &mut out);
        model.finger_up(1, &mut out);
        out.take();
        assert_eq!(model.clip_quantize, ClipQuantize::Beat);
        assert!(model.settings_picker.is_none());
        model.toggle_phrase(0, &mut out);
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::ClipLaunch {
                slot: 0,
                quantize: Some(q)
            } if q == "beat"
        )));
        let seq_qnt = model.layout.seq_qnt;
        assert_eq!(
            model.layout.hit(UiMode::Seq, seq_qnt.x + 4, seq_qnt.y + 4),
            Hit::ClipQuantize
        );
    }

    #[test]
    fn pad_record_snapshots_voice_and_fx() {
        let mut model = NativeModel::new();
        model.pads_edit = true;
        model.pads_selected = 0;
        model.morph_a = 2;
        model.morph_b = 3;
        model.synth_params[0] = 0.4;
        model.synth_params[1] = 0.25;
        model.fx_voice = [0.1, 0.55, 0.35, 0.2, 0.0, 0.0];
        let mut out = Outbox::new();
        model.set_mode(UiMode::Pads);
        let rec = model.layout.pads_rec;
        model.finger_down(1, rec.x + 4, rec.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.pads_recording.is_some());
        model.push_pad_rec_at(true, 0, 60, 100, 0.0);
        model.push_pad_rec_at(false, 0, 60, 0, 0.4);
        model.finger_down(2, rec.x + 4, rec.y + 4, &mut out);
        model.finger_up(2, &mut out);
        let pad = &model.phrases[0];
        assert!(!pad.empty);
        assert!(pad.voice_locked);
        assert_eq!((pad.morph_a, pad.morph_b), (2, 3));
        assert!((pad.morph - 0.4).abs() < 1e-6);
        assert!((pad.tone - 0.25).abs() < 1e-6);
        assert!((pad.fx_delay_mix - 0.55).abs() < 1e-6);
        assert!((pad.fx_flanger_mix - 0.2).abs() < 1e-6);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::ClipLoad {
                    voice: Some(v),
                    ..
                } if v.locked && v.morph_a == 2 && (v.delay_mix - 0.55).abs() < 1e-6
            )),
            "recorded pad should upload a locked voice snapshot: {batch:?}"
        );
    }

    #[test]
    fn fx_target_routes_to_voice() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Effects);
        model.fx_target = FxEditTarget::Voice;
        let mut out = Outbox::new();
        let track = model.layout.settings_fx_slider(0);
        model.finger_down(1, track.x + 4, track.y + track.h / 2, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Fx {
                target: jambox_protocol::FxTargetSpec::Voice { index: 0 },
                param,
                ..
            } if param == "drive"
        )));
    }

    #[test]
    fn fx_voice_scope_seq_routes_to_seq_clip_insert() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Effects);
        model.fx_target = FxEditTarget::Voice;
        model.fx_voice_scope = session::VoiceFxScope::Seq;
        let mut out = Outbox::new();
        let track = model.layout.settings_fx_slider(1);
        model.finger_down(1, track.x + 4, track.y + track.h / 2, &mut out);
        let batch = out.take();
        assert!(
            !batch.iter().any(|r| matches!(
                r,
                Request::Fx {
                    target: jambox_protocol::FxTargetSpec::Voice { .. },
                    ..
                }
            )),
            "SEQ scope must not hit live voice insert"
        );
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Fx {
                target: jambox_protocol::FxTargetSpec::Clip { slot },
                param,
                ..
            } if *slot == SEQ_CLIP_SLOT && param == "delay_mix"
        )));
    }

    #[test]
    fn fx_voice_scope_seq_routes_slice_punch_to_seq_bus() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        model.fx_target = FxEditTarget::Voice;
        model.fx_voice_scope = session::VoiceFxScope::Seq;
        model.punch_armed[jambox_core::PUNCH_SLICE as usize] = true;
        let mut out = Outbox::new();
        let track = model.layout.punch_pad_track(jambox_core::PUNCH_SLICE as usize);
        // Slide enough to engage amount (tap alone toggles arm, does not send).
        model.finger_down(1, track.x + 4, track.y + track.h / 2, &mut out);
        model.finger_move(1, track.x + 4, track.y + 8, &mut out);
        let batch = out.take();
        assert!(
            !batch.iter().any(|r| matches!(
                r,
                Request::PunchFx {
                    source: 0,
                    slot,
                    ..
                } if *slot == jambox_core::PUNCH_SLICE
            )),
            "SEQ scope must not punch live KEYS bus: {batch:?}"
        );
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::PunchFx {
                    source: 3,
                    slot,
                    amount,
                    ..
                } if *slot == jambox_core::PUNCH_SLICE && *amount > 0.5
            )),
            "SEQ scope should punch SEQ clip bus: {batch:?}"
        );
    }

    fn midi_ccs(batch: &[Request], cc: u8) -> Vec<u16> {
        batch
            .iter()
            .filter_map(|r| match r {
                Request::MidiEmit {
                    kind,
                    control: Some(c),
                    value: Some(v),
                    ..
                } if kind == "cc" && *c == cc => Some(*v),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn kaoss_midi_gesture_programs() {
        let mut model = model_on_kaoss();
        model.kaoss_out = OutMode::Usb;
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        let top = k.y + 6;
        let bottom = k.y + k.h - 6;
        let left = k.x + 4;
        let right = k.x + k.w - 6;
        let mid_x = k.x + k.w / 2;

        select_kaoss_program(&mut model, "expr");
        model.finger_down(1, mid_x, bottom, &mut out);
        let down = out.take();
        assert!(
            midi_ccs(&down, 11).iter().any(|v| *v < 20),
            "low Y ducks expression: {down:?}"
        );
        assert!(
            !down.iter().any(|r| matches!(r, Request::Touch { .. })),
            "EXPR must not start a pad note"
        );
        model.finger_up(1, &mut out);
        let lift = out.take();
        assert!(
            midi_ccs(&lift, 11).contains(&127),
            "expression springs back to full: {lift:?}"
        );

        select_kaoss_program(&mut model, "bright");
        model.finger_down(1, right, top, &mut out);
        let down = out.take();
        assert!(
            midi_ccs(&down, 74).iter().any(|v| *v > 100),
            "Y opens brightness: {down:?}"
        );
        assert!(
            midi_ccs(&down, 71).iter().any(|v| *v > 100),
            "X raises resonance: {down:?}"
        );
        model.finger_up(1, &mut out);
        let lift = out.take();
        assert!(
            midi_ccs(&lift, 74).contains(&127) && midi_ccs(&lift, 71).contains(&0),
            "brightness springs back when HOLD FX is off: {lift:?}"
        );

        select_kaoss_program(&mut model, "press");
        model.finger_down(1, mid_x, top, &mut out);
        let down = out.take();
        assert!(
            down.iter().any(|r| matches!(
                r,
                Request::MidiEmit {
                    kind,
                    value: Some(v),
                    ..
                } if kind == "channel_pressure" && *v > 100
            )),
            "Y is channel pressure: {down:?}"
        );
        model.finger_up(1, &mut out);
        let lift = out.take();
        assert!(
            lift.iter().any(|r| matches!(
                r,
                Request::MidiEmit {
                    kind,
                    value: Some(0),
                    ..
                } if kind == "channel_pressure"
            )),
            "pressure springs to zero: {lift:?}"
        );

        select_kaoss_program(&mut model, "glide");
        model.finger_down(1, mid_x, top, &mut out);
        let down = out.take();
        assert!(
            midi_ccs(&down, 65).contains(&127),
            "glide switch turns on: {down:?}"
        );
        assert!(
            midi_ccs(&down, 5).iter().any(|v| *v > 100),
            "Y is glide time: {down:?}"
        );
        model.finger_up(1, &mut out);
        let lift = out.take();
        assert!(
            midi_ccs(&lift, 65).contains(&0),
            "glide turns off on lift: {lift:?}"
        );

        select_kaoss_program(&mut model, "pan");
        model.finger_down(1, mid_x, top, &mut out);
        let down = out.take();
        assert!(
            midi_ccs(&down, 10).contains(&64),
            "center of the pad is center pan: {down:?}"
        );
        model.finger_up(1, &mut out);
        out.take();
        model.finger_down(1, left, top, &mut out);
        let down = out.take();
        assert!(
            midi_ccs(&down, 10).iter().any(|v| *v < 10),
            "left edge pans left: {down:?}"
        );
        model.finger_up(1, &mut out);
        let lift = out.take();
        assert!(
            midi_ccs(&lift, 10).contains(&64),
            "pan springs back to center when HOLD FX is off: {lift:?}"
        );

        select_kaoss_program(&mut model, "mod");
        model.finger_down(1, mid_x, top, &mut out);
        let down = out.take();
        assert!(
            midi_ccs(&down, 1).iter().any(|v| *v > 100),
            "Y is the mod wheel: {down:?}"
        );
        model.finger_up(1, &mut out);
        let lift = out.take();
        assert!(
            midi_ccs(&lift, 1).contains(&0),
            "mod wheel springs back when HOLD FX is off: {lift:?}"
        );
    }

    #[test]
    fn kaoss_hold_fx_keeps_the_pad_and_springs_when_off() {
        let mut model = model_on_kaoss();
        model.kaoss_out = OutMode::Usb;
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        let top = k.y + 6;
        let right = k.x + k.w - 6;
        let btn = model.layout.kaoss_fx_hold;

        model.finger_down(1, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        out.take();
        assert!(model.kaoss_fx_hold, "HFX button turns HOLD FX on");

        select_kaoss_program(&mut model, "bright");
        model.finger_down(1, right, top, &mut out);
        out.take();
        model.finger_up(1, &mut out);
        let lift = out.take();
        assert!(
            midi_ccs(&lift, 74).is_empty() && midi_ccs(&lift, 71).is_empty(),
            "HOLD FX keeps brightness: {lift:?}"
        );

        select_kaoss_program(&mut model, "echo");
        model.finger_down(1, right, top, &mut out);
        let down = out.take();
        assert!(
            down.iter().any(|r| matches!(
                r,
                Request::Fx { param, value, .. } if param == "delay_mix" && *value > 0.5
            )),
            "echo raises delay mix: {down:?}"
        );
        model.finger_up(1, &mut out);
        let lift = out.take();
        assert!(
            !lift.iter().any(|r| matches!(
                r,
                Request::Fx { param, .. } if param == "delay_mix"
            )),
            "HOLD FX keeps the echo: {lift:?}"
        );
        assert!(
            model.fx_voice[1] > 0.5,
            "HOLD FX leaves delay mix latched after lift"
        );

        model.finger_down(1, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        out.take();
        assert!(!model.kaoss_fx_hold, "HFX button turns HOLD FX off");
        // SPIKE 1 — soft FX Release ramps wet; drain the tail before asserting dry.
        drain_kaoss_fx_release(&mut model, &mut out);
        assert!(
            model.fx_voice[1] < 0.01,
            "turning HOLD FX off soft-releases the stuck echo"
        );

        model.finger_down(1, right, top, &mut out);
        out.take();
        model.finger_up(1, &mut out);
        out.take();
        assert!(
            model.kaoss_fx_release.is_some() || model.fx_voice[1] > 0.01,
            "lift starts soft FX Release (wet still audible)"
        );
        drain_kaoss_fx_release(&mut model, &mut out);
        assert!(
            model.fx_voice[1] < 0.01,
            "echo soft-releases to dry when HOLD FX is off"
        );
    }

    /// SPIKE 1 — run soft FX Release to completion (or no-op if already done).
    fn drain_kaoss_fx_release(model: &mut NativeModel, out: &mut Outbox) {
        for _ in 0..40 {
            if model.kaoss_fx_release.is_none() {
                break;
            }
            model.tick(0.05, out);
            out.take();
        }
    }

    /// SPIKE 1 — DUB only drives delay_time on Y; touch must still engage delay_mix.
    #[test]
    fn kaoss_dub_touch_engages_wet_delay_and_releases_on_lift() {
        let mut model = model_on_kaoss();
        select_kaoss_program(&mut model, "dub");
        model.fx_voice = [0.0; 6];
        model.fx_drum = [0.0; 6];
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        // Mid pad: time/tone mid; wet engage must still bump delay_mix.
        model.finger_down(1, k.x + k.w / 2, k.y + k.h / 2, &mut out);
        let down = out.take();
        assert!(
            down.iter().any(|r| matches!(
                r,
                Request::Fx { param, value, .. }
                    if param == "delay_mix" && *value >= kaoss_ui::KAOSS_WET_ENGAGE - 0.001
            )),
            "DUB touch engages delay_mix: {down:?}"
        );
        assert!(
            !down.iter().any(|r| matches!(r, Request::Touch { .. })),
            "DUB is FX-class — no pad note"
        );
        assert!(model.fx_voice[1] >= kaoss_ui::KAOSS_WET_ENGAGE - 0.001);

        model.finger_up(1, &mut out);
        out.take();
        assert!(
            model.kaoss_fx_release.is_some(),
            "lift starts soft FX Release for engaged wet"
        );
        assert!(
            model.fx_voice[1] > 0.2,
            "soft release keeps wet audible just after lift"
        );
        drain_kaoss_fx_release(&mut model, &mut out);
        assert!(
            model.fx_voice[1] < 0.01,
            "soft release ends dry when HOLD FX is off"
        );
        assert!(model.kaoss_fx_release.is_none());
    }

    /// SPIKE 1 — HOLD FX freezes wet; no soft-release ramp on lift.
    #[test]
    fn kaoss_dub_hold_fx_latches_engaged_wet() {
        let mut model = model_on_kaoss();
        select_kaoss_program(&mut model, "dub");
        model.kaoss_fx_hold = true;
        model.fx_voice = [0.0; 6];
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        model.finger_down(1, k.x + k.w / 2, k.y + k.h / 2, &mut out);
        out.take();
        let wet = model.fx_voice[1];
        assert!(wet >= kaoss_ui::KAOSS_WET_ENGAGE - 0.001);
        model.finger_up(1, &mut out);
        out.take();
        assert!(model.kaoss_fx_release.is_none(), "HOLD FX skips soft release");
        assert!(
            (model.fx_voice[1] - wet).abs() < 0.001,
            "HOLD FX latches engaged delay_mix"
        );
    }

    fn select_kaoss_program(model: &mut NativeModel, id: &str) {
        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == id)
            .unwrap_or_else(|| panic!("missing kaoss program {id}"));
    }

    fn assert_voice_fx(batch: &[Request], index: u16, param: &str) {
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Fx {
                    target: jambox_protocol::FxTargetSpec::Voice { index: i },
                    param: p,
                    ..
                } if *i == index && p == param
            )),
            "expected voice {index} {param}, got {batch:?}"
        );
    }

    fn assert_no_bus_fx(batch: &[Request]) {
        assert!(
            batch.iter().all(|r| !matches!(
                r,
                Request::Fx {
                    target: jambox_protocol::FxTargetSpec::Bus,
                    ..
                }
            )),
            "Kaoss pad FX must not wet the master bus: {batch:?}"
        );
    }

    fn assert_drum_group_fx(batch: &[Request], param: &str) {
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Fx {
                    target: jambox_protocol::FxTargetSpec::DrumGroup,
                    param: p,
                    ..
                } if p == param
            )),
            "expected drum group {param}, got {batch:?}"
        );
    }

    fn assert_no_voice_fx(batch: &[Request]) {
        assert!(
            batch.iter().all(|r| !matches!(
                r,
                Request::Fx {
                    target: jambox_protocol::FxTargetSpec::Voice { .. },
                    ..
                }
            )),
            "expected no voice FX: {batch:?}"
        );
    }

    fn assert_no_drum_group_fx(batch: &[Request]) {
        assert!(
            batch.iter().all(|r| !matches!(
                r,
                Request::Fx {
                    target: jambox_protocol::FxTargetSpec::DrumGroup,
                    ..
                }
            )),
            "expected no drum-group FX: {batch:?}"
        );
    }

    #[test]
    fn kaoss_echo_sends_voice_delay_not_bus() {
        let mut model = model_on_kaoss();
        select_kaoss_program(&mut model, "echo");
        model.morph_a = 2;
        model.morph_b = 5;
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        // Top-right: high delay time (X) and high delay mix (Y).
        model.finger_down(1, k.x + k.w - 8, k.y + 4, &mut out);
        let batch = out.take();
        assert_voice_fx(&batch, 2, "delay_mix");
        assert_voice_fx(&batch, 5, "delay_mix");
        assert_voice_fx(&batch, 2, "delay_time");
        assert_no_bus_fx(&batch);
        assert_no_drum_group_fx(&batch);
        assert!(model.fx_voice[1] > 0.5, "Y should raise voice delay mix");
    }

    #[test]
    fn kaoss_echo_delay_time_snaps_to_bpm_grid() {
        let mut model = model_on_kaoss();
        select_kaoss_program(&mut model, "echo");
        model.bpm = 120.0;
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        // Left third of pad X → 1/4 band at 120 BPM → 0.5 s delay.
        let x = k.x + k.w / 8;
        let y = k.y + k.h / 2;
        model.finger_down(1, x, y, &mut out);
        let batch = out.take();
        let want = jambox_core::tempo_fx_delay_unit(0.0, 120.0);
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Fx { param, value, .. }
                    if param == "delay_time" && (*value - want).abs() < 1e-4
            )),
            "ECHO X should snap delay_time to 1/4 @ 120: want {want}, got {batch:?}"
        );
        assert!(
            model.status_line.contains("1/4") && model.status_line.contains("120"),
            "status should show division + BPM, got {}",
            model.status_line
        );
        // Drag within the same band → same snapped unit.
        model.finger_move(1, k.x + k.w / 5, y, &mut out);
        let moved = out.take();
        assert!(
            moved.iter().any(|r| matches!(
                r,
                Request::Fx { param, value, .. }
                    if param == "delay_time" && (*value - want).abs() < 1e-4
            )) || moved.iter().all(|r| !matches!(
                r,
                Request::Fx { param, .. } if param == "delay_time"
            )),
            "same band should keep 1/4 snap: {moved:?}"
        );
    }

    #[test]
    fn kaoss_wah_rate_snaps_to_bpm_grid() {
        let mut model = model_on_kaoss();
        select_kaoss_program(&mut model, "wah");
        model.bpm = 120.0;
        let mut out = Outbox::new();
        // Bottom band → 1/4 → 2 Hz → tone_lfo unit via tempo_fx.
        let cell = model.layout.kaoss_cell(4, 0);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        let batch = out.take();
        let want = jambox_core::tempo_fx_tone_lfo_unit(0.0, 120.0);
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "tone_lfo_rate" && (*value - want).abs() < 1e-3
            )),
            "WAH Y should snap tone_lfo_rate to 1/4 @ 120: want {want}, got {batch:?}"
        );
        assert!(
            model.status_line.contains("1/4") && model.status_line.contains("120"),
            "status should show WAH division, got {}",
            model.status_line
        );
    }

    #[test]
    fn kaoss_fl_rate_x_snaps_to_bpm_grid() {
        let mut model = model_on_kaoss();
        select_kaoss_program(&mut model, "flange_rate");
        model.bpm = 120.0;
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        // Left → 1/4 flanger rate at 120 BPM.
        model.finger_down(1, k.x + 8, k.y + k.h / 2, &mut out);
        let batch = out.take();
        let want = jambox_core::tempo_fx_flanger_rate_unit(0.0, 120.0);
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Fx { param, value, .. }
                    if param == "flanger_rate" && (*value - want).abs() < 1e-3
            )),
            "FL RATE X should snap flanger_rate to 1/4 @ 120: want {want}, got {batch:?}"
        );
        assert!(
            model.status_line.contains("1/4"),
            "status should show FL RATE division, got {}",
            model.status_line
        );
    }

    #[test]
    fn kaoss_flange_plays_note_and_mix_not_rate() {
        let mut model = model_on_kaoss();
        select_kaoss_program(&mut model, "flange");
        model.morph_a = 0;
        model.morph_b = 0;
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        model.finger_down(1, k.x + k.w / 2, k.y + 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Touch {
                    phase: TouchPhase::Down,
                    ..
                }
            )),
            "FLANGE should play a note on touch: {batch:?}"
        );
        assert_voice_fx(&batch, 0, "flanger_mix");
        assert!(
            batch.iter().all(|r| !matches!(
                r,
                Request::Fx { param, .. } if param == "flanger_rate"
            )),
            "curated FLANGE must not drive rate: {batch:?}"
        );
        assert_no_bus_fx(&batch);
        assert!(model.fx_voice[3] > 0.5, "Y should raise flange amount");
    }

    #[test]
    fn kaoss_echo_drums_sends_kit_group_not_voice() {
        let mut model = model_on_kaoss();
        select_kaoss_program(&mut model, "echo");
        model.kaoss_fx_target = session::KaossFxTarget::Drums;
        model.morph_a = 2;
        model.morph_b = 5;
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        model.finger_down(1, k.x + k.w - 8, k.y + 4, &mut out);
        let batch = out.take();
        assert_drum_group_fx(&batch, "delay_mix");
        assert_drum_group_fx(&batch, "delay_time");
        assert_no_voice_fx(&batch);
        assert_no_bus_fx(&batch);
        assert!(model.fx_drum[1] > 0.5, "Y should raise kit delay mix");
    }

    #[test]
    fn kaoss_echo_both_sends_voice_and_kit_group() {
        let mut model = model_on_kaoss();
        select_kaoss_program(&mut model, "space");
        model.kaoss_fx_target = session::KaossFxTarget::Both;
        model.morph_a = 1;
        model.morph_b = 1;
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        model.finger_down(1, k.x + k.w / 2, k.y + 4, &mut out);
        let batch = out.take();
        assert_voice_fx(&batch, 1, "reverb_mix");
        assert_drum_group_fx(&batch, "reverb_mix");
        assert_no_bus_fx(&batch);
        assert!(model.fx_voice[2] > 0.5);
        assert!(model.fx_drum[2] > 0.5);
    }

    #[test]
    fn kaoss_set_fx_dest_selects_drums() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Kaoss);
        model.kaoss_settings_open = true;
        assert_eq!(model.kaoss_fx_target, session::KaossFxTarget::Voice);
        let mut out = Outbox::new();
        let cell = model
            .layout
            .kaoss_settings_third_row(Layout::KAOSS_SET_FX_Y, 0, 1, 48);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.kaoss_fx_target, session::KaossFxTarget::Drums);
    }

    #[test]
    fn kaoss_space_sends_voice_reverb_not_bus() {
        let mut model = model_on_kaoss();
        select_kaoss_program(&mut model, "space");
        model.morph_a = 1;
        model.morph_b = 1;
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        model.finger_down(1, k.x + k.w / 2, k.y + 4, &mut out);
        let batch = out.take();
        assert_voice_fx(&batch, 1, "reverb_mix");
        assert_voice_fx(&batch, 1, "delay_mix");
        assert_no_bus_fx(&batch);
        assert!(model.fx_voice[2] > 0.5, "Y should raise voice reverb mix");
    }

    #[test]
    fn power_menu_buttons_do_not_open_the_page_underneath() {
        let mut model = NativeModel::new();
        assert_eq!(model.mode, UiMode::Home);
        let mut out = Outbox::new();
        let power = model.layout.nav_power();
        model.finger_down(1, power.x + 8, power.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.power_menu_open, "POWER should open the menu");

        let shut = model.layout.power_shutdown;
        model.finger_down(2, shut.x + shut.w / 2, shut.y + shut.h / 2, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(
            model.mode,
            UiMode::Home,
            "shut down must not open a home tile"
        );
        assert!(
            model.power_menu_open,
            "the power menu stays up while shut down runs"
        );
        assert!(
            model.status_line.to_ascii_lowercase().contains("power"),
            "shut down should run the power action, got {}",
            model.status_line
        );

        let screen = model.layout.power_screen_off;
        model.finger_down(3, screen.x + screen.w / 2, screen.y + 8, &mut out);
        model.finger_up(3, &mut out);
        assert_eq!(model.mode, UiMode::Home);
        assert!(model.screensaver_active(), "screen off should blank");
        assert!(!model.power_menu_open);
    }

    #[test]
    fn midi_wakes_blank_screen_without_swallowing_notes() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        assert!(model.screensaver.activate());
        assert!(model.screensaver_active());

        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: 0,
                note: Some(60),
                velocity: Some(100),
                control: None,
                value: None,
                controller: None,
            },
            &mut out,
        );
        assert!(
            !model.screensaver_active(),
            "note should wake the blanked panel"
        );
        assert!(
            model.last_midi_activity.contains("n60"),
            "note should still reach the engine/UI path"
        );
    }

    #[test]
    fn panic_sends_midi_all_notes_off_on_every_channel() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.panic_ui_state(&mut out);
        let batch = out.take();
        for channel in 0..16u8 {
            for cc in [120u8, 123, 64] {
                assert!(
                    batch.iter().any(|r| matches!(
                        r,
                        Request::MidiEmit {
                            kind,
                            channel: ch,
                            control: Some(c),
                            value: Some(0),
                            ..
                        } if kind == "cc" && *ch == channel && *c == cc
                    )),
                    "channel {channel} missing CC {cc}: {batch:?}"
                );
            }
        }
    }

    #[test]
    fn kaoss_wipe_fx_clears_midi_gestures() {
        let mut model = model_on_kaoss();
        model.kaoss_out = OutMode::Usb;
        let mut out = Outbox::new();
        model.wipe_kaoss_fx(&mut out);
        let batch = out.take();
        assert!(
            midi_ccs(&batch, 11).contains(&127),
            "expression back to full: {batch:?}"
        );
        assert!(
            midi_ccs(&batch, 74).contains(&127),
            "brightness open: {batch:?}"
        );
        assert!(
            midi_ccs(&batch, 71).contains(&0),
            "resonance off: {batch:?}"
        );
        assert!(midi_ccs(&batch, 65).contains(&0), "glide off: {batch:?}");
        assert!(
            midi_ccs(&batch, 5).contains(&0),
            "glide time cleared: {batch:?}"
        );
        assert!(
            midi_ccs(&batch, 10).contains(&64),
            "pan centered: {batch:?}"
        );
        assert!(
            midi_ccs(&batch, 1).contains(&0),
            "mod wheel down: {batch:?}"
        );
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::MidiEmit {
                    kind,
                    value: Some(0),
                    ..
                } if kind == "channel_pressure"
            )),
            "pressure cleared: {batch:?}"
        );
    }

    #[test]
    fn kaoss_wipe_fx_clears_voice_delay_and_reverb() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Kaoss);
        model.kaoss_settings_open = true;
        model.fx_voice = [0.4, 0.8, 0.6, 0.5, 0.3, 0.2];
        model.fx_drum = [0.2, 0.9, 0.7, 0.1, 0.4, 0.5];
        model.fx_bus = [0.3, 0.7, 0.5, 0.2, 0.6, 0.1];
        let mut out = Outbox::new();
        model.wipe_kaoss_fx(&mut out);
        assert!(model.fx_voice.iter().all(|v| *v == 0.0));
        assert!(model.fx_drum.iter().all(|v| *v == 0.0));
        assert!(model.fx_bus.iter().all(|v| *v == 0.0));
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Fx {
                target: jambox_protocol::FxTargetSpec::Voice { .. },
                param,
                value,
            } if param == "delay_mix" && *value == 0.0
        )));
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Fx {
                target: jambox_protocol::FxTargetSpec::Voice { .. },
                param,
                value,
            } if param == "reverb_mix" && *value == 0.0
        )));
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Fx {
                target: jambox_protocol::FxTargetSpec::DrumGroup,
                param,
                value,
            } if param == "delay_mix" && *value == 0.0
        )));
    }

    #[test]
    fn drum_macro_emits_kit_param() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        model.kit_edit_open = true;
        model.ensure_library_loaded();
        let mut out = Outbox::new();
        let wave = model.layout.kit_wave;
        model.finger_down(1, wave.x + 4, wave.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.kit_edit_open);
        out.take();
        let track = model.layout.kit_edit_slider(0);
        model.finger_down(2, track.x + 4, track.y + track.h / 2, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Synth {
                param,
                drum: Some(0),
                ..
            } if param == "drum_tone"
        )));
    }

    #[test]
    fn kit_slider_on_one_drum_does_not_target_the_group() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        let mut out = Outbox::new();
        let snare = model.layout.kit_pad_cell(13);
        model.finger_down(1, snare.x + 4, snare.y + 4, &mut out);
        model.finger_up(1, &mut out);
        out.take();
        model.open_kit_edit();
        let track = model.layout.kit_edit_slider(2);
        model.finger_down(2, track.x + 4, track.y + 8, &mut out);
        let batch = out.take();
        let snare_model = jambox_core::drum_model_for_note(45).index() as u8;
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Synth {
                param,
                drum: Some(idx),
                ..
            } if param == "drum_pitch" && *idx == snare_model
        )));
        assert!(!batch.iter().any(|r| matches!(
            r,
            Request::Synth { param, drum: None, .. } if param == "drum_pitch"
        )));
    }

    #[test]
    fn hardware_snare_then_kick_keeps_independent_levels() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        let mut out = Outbox::new();
        let snare = model.layout.kit_pad_cell(13);
        model.finger_down(1, snare.x + 4, snare.y + 4, &mut out);
        model.finger_up(1, &mut out);
        out.take();
        model.open_kit_edit();
        let level = model.layout.kit_edit_slider(4);
        model.finger_down(2, level.x + 4, level.y + 8, &mut out);
        model.finger_up(2, &mut out);
        out.take();
        let snare_idx = jambox_core::drum_model_for_note(45).index();
        let kick_idx = jambox_core::DrumModel::Kick.index();
        let snare_level = model.drum_macros[snare_idx][4];
        assert!(snare_level > 0.85, "snare LEVEL high, got {snare_level}");
        assert!((model.drum_macros[kick_idx][4] - 0.5).abs() < 1e-3);

        // Hardware snare at full velocity, then soft kick — macros must not
        // cross-contaminate either direction.
        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: DRUM_CHANNEL,
                note: Some(45),
                velocity: Some(127),
                control: None,
                value: None,
                controller: None,
            },
            &mut out,
        );
        let _ = out.take();
        assert_eq!(model.kit_selected, 13, "hardware snare should focus B6");
        assert!((model.drum_macros[snare_idx][4] - snare_level).abs() < 1e-6);
        assert!((model.drum_macros[kick_idx][4] - 0.5).abs() < 1e-3);

        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: DRUM_CHANNEL,
                note: Some(36),
                velocity: Some(20),
                control: None,
                value: None,
                controller: None,
            },
            &mut out,
        );
        let _ = out.take();
        assert_eq!(model.kit_selected, 4, "hardware kick should focus A5");
        assert!(
            (model.drum_macros[snare_idx][4] - snare_level).abs() < 1e-6,
            "snare LEVEL must survive soft kick focus"
        );
        assert!(
            (model.drum_macros[kick_idx][4] - 0.5).abs() < 1e-3,
            "kick LEVEL must not inherit snare's loudness"
        );
        assert!((model.edit_drum_macros()[4] - 0.5).abs() < 1e-3);
    }

    #[test]
    fn kick_level_survives_hardware_snare_hit() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        let mut out = Outbox::new();
        let kick = model.layout.kit_pad_cell(4);
        model.finger_down(1, kick.x + 4, kick.y + 4, &mut out);
        model.finger_up(1, &mut out);
        out.take();
        model.open_kit_edit();
        let level = model.layout.kit_edit_slider(4);
        model.finger_down(2, level.x + 4, level.y + 8, &mut out);
        model.finger_up(2, &mut out);
        out.take();
        let kick_idx = jambox_core::DrumModel::Kick.index();
        let snare_idx = jambox_core::drum_model_for_note(45).index();
        let kick_level = model.drum_macros[kick_idx][4];
        assert!(kick_level > 0.85);

        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: DRUM_CHANNEL,
                note: Some(45),
                velocity: Some(127),
                control: None,
                value: None,
                controller: None,
            },
            &mut out,
        );
        assert!((model.drum_macros[kick_idx][4] - kick_level).abs() < 1e-6);
        assert!((model.drum_macros[snare_idx][4] - 0.5).abs() < 1e-3);
    }

    #[test]
    fn snare_level_keeps_after_kick_trigger_and_retargeted_drag() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        let mut out = Outbox::new();
        let snare = model.layout.kit_pad_cell(13);
        let kick = model.layout.kit_pad_cell(4);
        model.finger_down(1, snare.x + 4, snare.y + 4, &mut out);
        model.finger_up(1, &mut out);
        out.take();
        model.open_kit_edit();
        let level = model.layout.kit_edit_slider(4);
        // Grab near the top of LEVEL while snare is selected.
        model.finger_down(2, level.x + 4, level.y + 8, &mut out);
        let snare_idx = jambox_core::drum_model_for_note(45).index();
        let kick_idx = jambox_core::DrumModel::Kick.index();
        assert!(
            model.drum_macros[snare_idx][4] > 0.85,
            "snare LEVEL should latch high on grab, got {}",
            model.drum_macros[snare_idx][4]
        );
        // Selection flips to kick mid-drag (pad hit / focus change). The held
        // LEVEL finger must keep writing snare, not kick.
        model.kit_selected = 4;
        model.kit_all_drums = false;
        model.finger_move(2, level.x + 4, level.y + level.h / 5, &mut out);
        model.finger_up(2, &mut out);
        out.take();
        assert!(
            model.drum_macros[snare_idx][4] > 0.7,
            "locked snare LEVEL finger must keep writing snare, got {}",
            model.drum_macros[snare_idx][4]
        );
        assert!(
            (model.drum_macros[kick_idx][4] - 0.5).abs() < 1e-3,
            "kick LEVEL must stay at default while snare was being edited, got {}",
            model.drum_macros[kick_idx][4]
        );

        // After the gesture ends, playing kick only changes focus — stored
        // snare LEVEL is untouched.
        model.kit_edit_open = false;
        let kept = model.drum_macros[snare_idx][4];
        model.finger_down(3, kick.x + 4, kick.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert_eq!(model.kit_selected, 4);
        assert!((model.drum_macros[snare_idx][4] - kept).abs() < 1e-6);
        // Shared slider now shows kick's still-default LEVEL (focus change only).
        assert!((model.edit_drum_macros()[4] - 0.5).abs() < 1e-3);
    }

    #[test]
    fn all_drums_slider_writes_the_shared_kit_macros() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        let mut out = Outbox::new();
        let all = model.layout.kit_all;
        model.finger_down(1, all.x + 4, all.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.kit_all_drums);
        out.take();
        model.open_kit_edit();
        let track = model.layout.kit_edit_slider(0);
        model.finger_down(2, track.x + 4, track.y + 8, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Synth {
                param,
                drum: None,
                ..
            } if param == "drum_tone"
        )));
        let tone = model.drum_macros[0][0];
        assert!(model.drum_macros.iter().all(|m| (m[0] - tone).abs() < 1e-6));
    }

    #[test]
    fn holding_any_pad_starts_a_repeat_lane() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        let mut out = Outbox::new();
        let hat = model.layout.kit_pad_cell(0);
        model.finger_down(1, hat.x + 4, hat.y + 4, &mut out);
        model.finger_up(1, &mut out);
        out.take();
        let repeat_btn = model.layout.kit_note_repeat;
        model.finger_down(1, repeat_btn.x + 4, repeat_btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.kit_repeat_open);
        out.take();
        let eighth = model.layout.kit_repeat_choice_cell(2);
        model.finger_down(1, eighth.x + 4, eighth.y + 4, &mut out);
        model.finger_up(1, &mut out);
        out.take();
        model.finger_down(2, hat.x + 4, hat.y + 4, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Repeat {
                phase: RepeatPhase::Down,
                division: RepeatDivision::Eighth,
                ..
            }
        )));
    }

    #[test]
    fn note_repeat_off_sends_a_single_hit() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        let mut out = Outbox::new();
        let kick = model.layout.kit_pad_cell(4);
        model.finger_down(1, kick.x + 4, kick.y + 4, &mut out);
        model.finger_up(1, &mut out);
        let batch = out.take();
        assert!(batch
            .iter()
            .any(|r| matches!(r, Request::NoteOn { note: 36, .. })));
        assert!(batch
            .iter()
            .any(|r| matches!(r, Request::NoteOff { note: 36, .. })));
        assert!(!batch.iter().any(|r| matches!(r, Request::Repeat { .. })));
    }

    #[test]
    fn note_repeat_is_per_drum() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        let mut out = Outbox::new();
        let kick = model.layout.kit_pad_cell(4);
        let snare = model.layout.kit_pad_cell(13);
        model.finger_down(1, kick.x + 4, kick.y + 4, &mut out);
        model.finger_up(1, &mut out);
        out.take();
        let repeat_btn = model.layout.kit_note_repeat;
        model.finger_down(2, repeat_btn.x + 4, repeat_btn.y + 4, &mut out);
        model.finger_up(2, &mut out);
        let quarter = model.layout.kit_repeat_choice_cell(1);
        model.finger_down(2, quarter.x + 4, quarter.y + 4, &mut out);
        model.finger_up(2, &mut out);
        out.take();
        model.finger_down(3, snare.x + 4, snare.y + 4, &mut out);
        model.finger_up(3, &mut out);
        out.take();
        model.finger_down(3, repeat_btn.x + 4, repeat_btn.y + 4, &mut out);
        model.finger_up(3, &mut out);
        let none = model.layout.kit_repeat_choice_cell(0);
        model.finger_down(3, none.x + 4, none.y + 4, &mut out);
        model.finger_up(3, &mut out);
        out.take();
        model.finger_down(4, kick.x + 4, kick.y + 4, &mut out);
        model.finger_down(5, snare.x + 4, snare.y + 4, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Repeat {
                note: 36,
                division: RepeatDivision::Quarter,
                ..
            }
        )));
        assert!(batch
            .iter()
            .any(|r| matches!(r, Request::NoteOn { note: 45, .. })));
    }

    #[test]
    fn note_repeat_picker_half_then_off() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        let mut out = Outbox::new();
        let kick = model.layout.kit_pad_cell(4);
        model.finger_down(1, kick.x + 4, kick.y + 4, &mut out);
        model.finger_up(1, &mut out);
        let repeat_btn = model.layout.kit_note_repeat;
        model.finger_down(2, repeat_btn.x + 4, repeat_btn.y + 4, &mut out);
        model.finger_up(2, &mut out);
        let half = model.layout.kit_repeat_choice_cell(5);
        model.finger_down(2, half.x + 4, half.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(
            model.drum_repeat[jambox_core::DrumModel::Kick.index()],
            RepeatDivisionChoice::Half
        );
        out.take();
        model.finger_down(3, kick.x + 4, kick.y + 4, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Repeat {
                note: 36,
                division: RepeatDivision::Half,
                ..
            }
        )));
        assert_eq!(model.note_repeat_button_label(), "NOTE REPEAT: 1/2");
        model.finger_down(4, repeat_btn.x + 4, repeat_btn.y + 4, &mut out);
        model.finger_up(4, &mut out);
        let none = model.layout.kit_repeat_choice_cell(0);
        model.finger_down(4, none.x + 4, none.y + 4, &mut out);
        model.finger_up(4, &mut out);
        assert_eq!(
            model.drum_repeat[jambox_core::DrumModel::Kick.index()],
            RepeatDivisionChoice::Off
        );
        assert_eq!(model.note_repeat_button_label(), "NOTE REPEAT: OFF");
    }

    #[test]
    fn all_drums_note_repeat_writes_every_voice() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        let mut out = Outbox::new();
        let all = model.layout.kit_all;
        model.finger_down(1, all.x + 4, all.y + 4, &mut out);
        model.finger_up(1, &mut out);
        let repeat_btn = model.layout.kit_note_repeat;
        model.finger_down(2, repeat_btn.x + 4, repeat_btn.y + 4, &mut out);
        model.finger_up(2, &mut out);
        let sixteenth = model.layout.kit_repeat_choice_cell(4);
        model.finger_down(2, sixteenth.x + 4, sixteenth.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!(model
            .drum_repeat
            .iter()
            .all(|d| *d == RepeatDivisionChoice::Sixteenth));
        assert_eq!(model.note_repeat_button_label(), "NOTE REPEAT: 1/16");
    }

    #[test]
    fn drum_repeat_settings_survive_session_round_trip() {
        let mut model = NativeModel::new();
        let kick = jambox_core::DrumModel::Kick.index();
        model.drum_repeat[kick] = RepeatDivisionChoice::Sixteenth;
        model.drum_repeat[1] = RepeatDivisionChoice::Whole;
        model.drum_repeat_lock = true;
        let json = serde_json::to_string(&model.capture_session()).unwrap();
        let saved: SessionState = serde_json::from_str(&json).unwrap();
        let mut fresh = NativeModel::new();
        let mut out = Outbox::new();
        fresh.apply_session(&saved, &mut out);
        assert_eq!(fresh.drum_repeat, model.drum_repeat);
        assert!(fresh.drum_repeat_lock);
        let expected = model.drum_repeat_slots();
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::DrumRepeat { slots, latch: true } if *slots == expected
        )));
    }

    #[test]
    fn old_session_without_drum_repeat_loads_all_off() {
        let mut v = serde_json::to_value(NativeModel::new().capture_session()).unwrap();
        v.as_object_mut().unwrap().remove("drum_repeat");
        let s: SessionState = serde_json::from_value(v).unwrap();
        assert!(s.drum_repeat.is_empty());
        let mut model = NativeModel::new();
        model.drum_repeat = [RepeatDivisionChoice::Eighth; DRUM_MODEL_COUNT];
        model.apply_session(&s, &mut Outbox::new());
        assert!(model.drum_repeat.iter().all(|d| !d.is_on()));
        // Unknown future slot values degrade to Off instead of panicking.
        assert_eq!(RepeatDivisionChoice::from_slot(200), RepeatDivisionChoice::Off);
        assert_eq!(
            RepeatDivisionChoice::from_slot(5),
            RepeatDivisionChoice::Eighth,
            "legacy TRIPLE slot maps to 1/8"
        );
        for c in RepeatDivisionChoice::ALL {
            assert_eq!(RepeatDivisionChoice::from_slot(c.as_slot()), c);
        }
    }

    #[test]
    fn preset_restores_drum_repeat_and_old_presets_leave_it() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        let mut p = PresetSnapshot::default();
        model.drum_repeat = [RepeatDivisionChoice::Quarter; DRUM_MODEL_COUNT];
        model.apply_preset_drum_repeat(&p, &mut out);
        assert!(model.drum_repeat.iter().all(|d| *d == RepeatDivisionChoice::Quarter));
        assert!(out.take().is_empty(), "old preset sends nothing");
        p.drum_repeat = Some(vec![5]);
        p.drum_repeat_lock = Some(true);
        let p: PresetSnapshot =
            serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        model.apply_preset_drum_repeat(&p, &mut out);
        assert_eq!(model.drum_repeat[0], RepeatDivisionChoice::Eighth);
        assert!(model.drum_repeat[1..].iter().all(|d| !d.is_on()));
        assert!(model.drum_repeat_lock);
        assert!(out
            .take()
            .iter()
            .any(|r| matches!(r, Request::DrumRepeat { latch: true, .. })));
    }

    #[test]
    fn seq_playback_clears_latched_note_repeat() {
        let mut model = NativeModel::new();
        let clav = jambox_core::DrumModel::Clave.index();
        model.drum_repeat[clav] = RepeatDivisionChoice::Sixteenth;
        model.drum_repeat_lock = true;
        model.repeat_latched[clav] = true;
        model.repeat_capture_note[clav] = 50;
        model.seq.seed_playing_backbone(
            vec![crate::seq::RecEvent {
                t: 0.0,
                on: true,
                channel: 9,
                note: 50,
                velocity: 100,
            }],
            1.0,
        );
        model.seq.state = crate::seq::SeqState::Stopped;
        let mut out = Outbox::new();
        let action = model.seq.toggle_play();
        model.apply_seq_action(action, &mut out);
        let reqs = out.take();
        assert!(
            reqs.iter().any(|r| matches!(
                r,
                Request::Repeat {
                    phase: RepeatPhase::Up,
                    note: 50,
                    ..
                }
            )),
            "SEQ play must stop a latched repeat lane, got {reqs:?}"
        );
        assert!(!model.repeat_latched[clav]);
    }

    #[test]
    fn seq_stop_clears_latched_note_repeat() {
        let mut model = NativeModel::new();
        let clav = jambox_core::DrumModel::Clave.index();
        model.drum_repeat[clav] = RepeatDivisionChoice::Sixteenth;
        model.drum_repeat_lock = true;
        model.repeat_latched[clav] = true;
        model.repeat_capture_note[clav] = 50;
        model.seq.seed_playing_backbone(
            vec![crate::seq::RecEvent {
                t: 0.0,
                on: true,
                channel: 9,
                note: 50,
                velocity: 100,
            }],
            1.0,
        );
        let mut out = Outbox::new();
        let action = model.seq.toggle_play();
        assert!(matches!(action, crate::seq::SeqAction::Stop));
        model.apply_seq_action(action, &mut out);
        let reqs = out.take();
        assert!(
            reqs.iter().any(|r| matches!(
                r,
                Request::Repeat {
                    phase: RepeatPhase::Up,
                    note: 50,
                    ..
                }
            )),
            "SEQ stop must end latched repeat lanes, got {reqs:?}"
        );
        assert!(!model.repeat_latched[clav]);
    }

    #[test]
    fn repeat_lock_survives_pad_release() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        model.drum_repeat[jambox_core::DrumModel::Kick.index()] = RepeatDivisionChoice::Eighth;
        let mut out = Outbox::new();
        let lock = model.layout.kit_repeat_lock;
        model.finger_down(1, lock.x + 4, lock.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.drum_repeat_lock);
        assert!(out
            .take()
            .iter()
            .any(|r| matches!(r, Request::DrumRepeat { latch: true, .. })));
        let kick = model.layout.kit_pad_cell(4);
        model.finger_down(2, kick.x + 4, kick.y + 4, &mut out);
        model.finger_up(2, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Repeat {
                phase: RepeatPhase::Down,
                note: 36,
                ..
            }
        )));
        assert!(!batch.iter().any(|r| matches!(
            r,
            Request::Repeat {
                phase: RepeatPhase::Up,
                ..
            }
        )));
        assert!(model.repeat_latched[jambox_core::DrumModel::Kick.index()]);
        model.finger_down(3, kick.x + 4, kick.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::Repeat {
                phase: RepeatPhase::Up,
                note: 36,
                ..
            }
        )));
        assert!(!model.repeat_latched[jambox_core::DrumModel::Kick.index()]);
    }

    #[test]
    fn hardware_pad_hold_records_repeat_hits() {
        let mut model = NativeModel::new();
        model.bpm = 120.0;
        model.seq.bpm = 120.0;
        model.drum_repeat[jambox_core::DrumModel::Kick.index()] = RepeatDivisionChoice::Eighth;
        assert!(matches!(
            model.seq.toggle_record(),
            crate::seq::SeqAction::Stop
        ));
        let origin = model.seq.rec_origin().expect("take clock");
        let mut out = Outbox::new();
        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: 9,
                note: Some(36),
                velocity: Some(80),
                control: None,
                value: None,
                controller: None,
            },
            &mut out,
        );
        model.capture_held_repeats_at(origin + Duration::from_millis(260));
        model.capture_held_repeats_at(origin + Duration::from_millis(510));
        let ons = model.seq.recorded_on_notes();
        assert!(
            ons.iter().filter(|n| **n == 36).count() >= 3,
            "held MPK kick should keep landing on the 1/8 grid, got {ons:?}"
        );
        model.on_midi_notice(
            &MidiNotice {
                kind: "note_off".into(),
                channel: 9,
                note: Some(36),
                velocity: Some(0),
                control: None,
                value: None,
                controller: None,
            },
            &mut out,
        );
        model.capture_held_repeats_at(origin + Duration::from_millis(800));
        let after = model.seq.recorded_on_notes();
        assert_eq!(
            after.iter().filter(|n| **n == 36).count(),
            ons.iter().filter(|n| **n == 36).count(),
            "release should stop hardware hold-repeat"
        );
    }

    #[test]
    fn note_repeat_interval_matches_musical_division() {
        assert!((RepeatDivisionChoice::Eighth.interval_secs(120.0).unwrap() - 0.25).abs() < 1e-9);
        assert!(
            (RepeatDivisionChoice::Sixteenth
                .interval_secs(120.0)
                .unwrap()
                - 0.125)
                .abs()
                < 1e-9
        );
        assert!((RepeatDivisionChoice::Quarter.interval_secs(120.0).unwrap() - 0.5).abs() < 1e-9);
        assert!(RepeatDivisionChoice::Off.interval_secs(120.0).is_none());
    }

    #[test]
    fn note_repeat_drums_record_into_seq() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        model.bpm = 120.0;
        model.seq.bpm = 120.0;
        model.drum_repeat[jambox_core::DrumModel::Kick.index()] = RepeatDivisionChoice::Eighth;
        assert!(matches!(
            model.seq.toggle_record(),
            crate::seq::SeqAction::Stop
        ));
        let origin = model.seq.rec_origin().expect("take clock");
        let mut out = Outbox::new();
        let kick = model.layout.kit_pad_cell(4);
        model.finger_down(1, kick.x + 4, kick.y + 4, &mut out);
        assert_eq!(model.seq.recorded_on_notes(), vec![36]);

        model.capture_held_repeats_at(origin + Duration::from_millis(260));
        model.capture_held_repeats_at(origin + Duration::from_millis(510));
        let ons = model.seq.recorded_on_notes();
        assert!(
            ons.iter().filter(|n| **n == 36).count() >= 3,
            "held 1/8 note-repeat should land later hits in the take, got {ons:?}"
        );
        let times = model.seq.recorded_on_times();
        assert!(
            times.windows(2).any(|w| (w[1] - w[0] - 0.25).abs() < 0.05),
            "repeat hits should sit on the 1/8 grid, got {times:?}"
        );

        model.finger_up(1, &mut out);
        match model.seq.toggle_record() {
            crate::seq::SeqAction::Upload { events, .. } => {
                let kick_ons = events.iter().filter(|e| e.on && e.note == 36).count();
                assert_eq!(
                    kick_ons, 1,
                    "backbone quantize should collapse note-repeat to one hit per 16th, got {events:?}"
                );
            }
            _ => panic!("expected seq upload after repeat take"),
        }
    }

    #[test]
    fn note_repeat_off_grid_press_snaps_to_capture_grid() {
        let mut model = NativeModel::new();
        model.bpm = 120.0;
        model.seq.bpm = 120.0;
        model.drum_repeat[jambox_core::DrumModel::Kick.index()] = RepeatDivisionChoice::Quarter;
        assert!(matches!(
            model.seq.toggle_record(),
            crate::seq::SeqAction::Stop
        ));
        let origin = model.seq.rec_origin().expect("take clock");
        // Press 200ms into the take — free-timing would stamp 0.2 and warp
        // later 1/4 hits after trim; snap must floor onto the quarter grid.
        model.record_repeat_note_on_at(36, 110, origin + Duration::from_millis(200));
        let times = model.seq.recorded_on_times();
        assert_eq!(times, vec![0.0], "got {times:?}");
        model.hold_repeat_voice(36, origin + Duration::from_millis(200));
        model.capture_held_repeats_at(origin + Duration::from_millis(500));
        model.capture_held_repeats_at(origin + Duration::from_millis(1000));
        model.capture_held_repeats_at(origin + Duration::from_millis(1500));
        let times = model.seq.recorded_on_times();
        assert!(
            times.len() >= 4,
            "expected initial + three 1/4 hits, got {times:?}"
        );
        for (i, t) in times.iter().enumerate() {
            assert!(
                (*t - i as f64 * 0.5).abs() < 1e-6,
                "1/4 hits must stay on the take grid, got {times:?}"
            );
        }
    }

    #[test]
    fn quarter_and_half_note_repeat_backbone_stays_on_bpm() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        model.bpm = 120.0;
        model.seq.bpm = 120.0;
        model.drum_repeat[jambox_core::DrumModel::Kick.index()] = RepeatDivisionChoice::Quarter;
        model.drum_repeat[jambox_core::DrumModel::Snare.index()] = RepeatDivisionChoice::Half;
        assert!(matches!(
            model.seq.toggle_record(),
            crate::seq::SeqAction::Stop
        ));
        let origin = model.seq.rec_origin().expect("take clock");
        // Off-grid first presses (the live repro shape).
        model.record_repeat_note_on_at(36, 110, origin + Duration::from_millis(180));
        model.hold_repeat_voice(36, origin + Duration::from_millis(180));
        model.record_repeat_note_on_at(38, 110, origin + Duration::from_millis(220));
        model.hold_repeat_voice(38, origin + Duration::from_millis(220));
        for ms in [500u64, 1000, 1500, 2000] {
            model.capture_held_repeats_at(origin + Duration::from_millis(ms));
        }
        match model.seq.toggle_record() {
            crate::seq::SeqAction::Upload {
                events,
                length_ticks,
                ..
            } => {
                // One bar at 120 BPM = 4 beats * PPQ.
                assert_eq!(
                    length_ticks % (crate::phrases::PPQ * 4),
                    0,
                    "backbone length must be whole bars at SEQ bpm, ticks={length_ticks}"
                );
                assert!(
                    length_ticks >= crate::phrases::PPQ * 4,
                    "expected at least one bar, ticks={length_ticks}"
                );
                let kick_ticks: Vec<u32> = events
                    .iter()
                    .filter(|e| e.on && e.note == 36)
                    .map(|e| e.tick)
                    .collect();
                let snare_ticks: Vec<u32> = events
                    .iter()
                    .filter(|e| e.on && e.note == 38)
                    .map(|e| e.tick)
                    .collect();
                assert!(
                    kick_ticks.len() >= 2,
                    "1/4 kick should survive collapse, got {kick_ticks:?} events={events:?}"
                );
                assert!(
                    snare_ticks.len() >= 1,
                    "1/2 snare should survive collapse, got {snare_ticks:?}"
                );
                let quarter = crate::phrases::PPQ;
                for w in kick_ticks.windows(2) {
                    assert_eq!(
                        w[1] - w[0],
                        quarter,
                        "kick 1/4 spacing broken: {kick_ticks:?}"
                    );
                }
                if snare_ticks.len() >= 2 {
                    let half = crate::phrases::PPQ * 2;
                    for w in snare_ticks.windows(2) {
                        assert_eq!(
                            w[1] - w[0],
                            half,
                            "snare 1/2 spacing broken: {snare_ticks:?}"
                        );
                    }
                }
            }
            other => panic!("expected upload after 1/4+1/2 take, got {other:?}"),
        }
    }

    #[test]
    fn one_shot_drum_does_not_invent_repeat_hits_while_held() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        model.seq.bpm = 120.0;
        assert!(matches!(
            model.seq.toggle_record(),
            crate::seq::SeqAction::Stop
        ));
        let origin = model.seq.rec_origin().expect("take clock");
        let mut out = Outbox::new();
        let kick = model.layout.kit_pad_cell(4);
        model.finger_down(1, kick.x + 4, kick.y + 4, &mut out);
        model.capture_held_repeats_at(origin + Duration::from_millis(510));
        assert_eq!(model.seq.recorded_on_notes(), vec![36]);
    }

    #[test]
    fn note_repeat_drums_record_into_pad_rec() {
        let mut model = NativeModel::new();
        model.pads_edit = true;
        model.pads_selected = 0;
        model.bpm = 120.0;
        model.drum_repeat[jambox_core::DrumModel::Kick.index()] = RepeatDivisionChoice::Eighth;
        let mut out = Outbox::new();
        model.set_mode(UiMode::Pads);
        let rec = model.layout.pads_rec;
        model.finger_down(1, rec.x + 4, rec.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.pads_recording.is_some());
        let origin = model.pad_rec_started.expect("pad rec clock");
        model.set_mode(UiMode::Drums);
        let kick = model.layout.kit_pad_cell(4);
        model.finger_down(2, kick.x + 4, kick.y + 4, &mut out);
        model.capture_held_repeats_at(origin + Duration::from_millis(260));
        model.capture_held_repeats_at(origin + Duration::from_millis(510));
        model.finger_up(2, &mut out);
        model.set_mode(UiMode::Pads);
        model.pads_edit = true;
        model.finger_down(3, rec.x + 4, rec.y + 4, &mut out);
        model.finger_up(3, &mut out);
        let ons: Vec<u8> = model.phrases[0]
            .events
            .iter()
            .filter(|e| e.on)
            .map(|e| e.note)
            .collect();
        assert!(
            ons.iter().filter(|n| **n == 36).count() >= 3,
            "pad clip should capture note-repeat kicks, got {ons:?}"
        );
    }

    #[test]
    fn kit_scope_renders_a_one_shot() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        model.open_kit_edit();
        let mut out = Outbox::new();
        model.tick(1.0 / 60.0, &mut out);
        assert!(
            model.kit_wave.iter().any(|s| s.abs() > 0.01),
            "selected drum waveform should be non-silent"
        );
    }

    #[test]
    fn main_kit_view_does_not_rebuild_the_waveform_on_a_pad_tap() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        model.kit_wave = [0.0; 160];
        model.kit_wave_dirty = false;
        let mut out = Outbox::new();
        let kick = model.layout.kit_pad_cell(4);
        model.finger_down(1, kick.x + 4, kick.y + 4, &mut out);
        model.finger_up(1, &mut out);
        model.tick(1.0 / 60.0, &mut out);
        assert!(
            model.kit_wave.iter().all(|s| *s == 0.0),
            "pad trigger must not rebuild the kit waveform"
        );
    }

    #[test]
    fn settings_update_does_not_block_the_ui() {
        host::set_dry_run(true);
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Settings);
        let mut out = Outbox::new();
        let btn = model.layout.settings_update;
        let start = Instant::now();
        model.finger_down(1, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(
            start.elapsed() < std::time::Duration::from_millis(200),
            "UPDATE tap blocked for {:?}",
            start.elapsed()
        );
        assert!(model.update_panel_open);
        assert_eq!(model.host_busy(), None);
        assert!(!model.update_busy);
        let home = model.layout.nav_home();
        model.finger_down(2, home.x + 4, home.y + 4, &mut out);
        assert_eq!(model.mode, UiMode::Home);
        host::set_dry_run(false);
    }

    #[test]
    fn on_screen_keys_follow_midi_hotplug_port_snapshots() {
        let mut model = NativeModel::new();
        assert!(model.layout.show_on_screen_keys);

        model.apply_midi_ports(&MidiPortsReply {
            inputs: vec!["U2MIDI PRO:U2MIDI PRO MIDI 1 20:0".into()],
            ..MidiPortsReply::default()
        });
        assert!(model.layout.show_on_screen_keys);

        model.apply_midi_ports(&MidiPortsReply {
            inputs: vec![
                "U2MIDI PRO:U2MIDI PRO MIDI 1 20:0".into(),
                "MPK mini 3".into(),
            ],
            ..MidiPortsReply::default()
        });
        assert!(
            !model.layout.show_on_screen_keys,
            "MPK listed on the bus should hide keys off the MAP screen"
        );

        model.apply_midi_ports(&MidiPortsReply {
            inputs: vec![
                "U2MIDI PRO:U2MIDI PRO MIDI 1 20:0".into(),
                "MPK mini 3".into(),
            ],
            input_connected: "MPK mini 3".into(),
            ..MidiPortsReply::default()
        });
        assert!(!model.layout.show_on_screen_keys);

        model.apply_midi_ports(&MidiPortsReply {
            inputs: vec!["U2MIDI PRO:U2MIDI PRO MIDI 1 20:0".into()],
            input_connected: String::new(),
            ..MidiPortsReply::default()
        });
        assert!(
            model.layout.show_on_screen_keys,
            "unplug should restore the piano strip"
        );

        model.apply_midi_ports(&MidiPortsReply {
            inputs: vec![
                "U2MIDI PRO:U2MIDI PRO MIDI 1 20:0".into(),
                "MPK mini 3".into(),
            ],
            input_connected: "MPK mini 3".into(),
            ..MidiPortsReply::default()
        });
        assert!(!model.layout.show_on_screen_keys);
    }

    #[test]
    fn synth_keys_hide_when_mpk_is_connected() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Synth);
        assert!(!model.hardware_keybed_connected());
        let mut out = Outbox::new();
        let key = model.layout.synth_keyboard_white_rect(0);
        model.finger_down(1, key.x + 4, key.y + key.h - 8, &mut out);
        assert!(out
            .take()
            .iter()
            .any(|r| matches!(r, Request::NoteOn { .. })));
        model.finger_up(1, &mut out);
        out.take();

        model.apply_midi_ports(&MidiPortsReply {
            inputs: vec!["MPK mini 3".into()],
            outputs: vec!["U2MIDI PRO".into()],
            input_connected: "MPK mini 3".into(),
            ..MidiPortsReply::default()
        });
        assert!(model.hardware_keybed_connected());
        assert!(
            !model.layout.show_on_screen_keys,
            "piano strip should yield to sliders/scope"
        );
        assert!(
            model.layout.synth_play_h() > model.layout.synth_sliders.h,
            "SYNTH sliders/scope should grow into the former keybed"
        );
        let grown = model.layout.synth_slider(Layout::SYNTH_SLIDER_COUNT - 1);
        assert!(
            model
                .layout
                .synth_keys
                .contains(grown.x + 4, grown.y + grown.h / 2),
            "former key area should become slider travel"
        );
        model.finger_down(2, key.x + 4, key.y + key.h - 8, &mut out);
        assert!(
            out.take()
                .iter()
                .all(|r| !matches!(r, Request::NoteOn { .. })),
            "on-screen keys must stay silent while a keybed is connected"
        );

        model.apply_midi_ports(&MidiPortsReply {
            inputs: vec!["U2MIDI PRO:U2MIDI PRO MIDI 1 20:0".into()],
            outputs: vec!["U2MIDI PRO".into()],
            input_connected: "U2MIDI PRO:U2MIDI PRO MIDI 1 20:0".into(),
            ..MidiPortsReply::default()
        });
        assert!(!model.hardware_keybed_connected());
        assert!(model.layout.show_on_screen_keys);
        model.finger_down(3, key.x + 4, key.y + key.h - 8, &mut out);
        assert!(
            out.take()
                .iter()
                .any(|r| matches!(r, Request::NoteOn { .. })),
            "keys should return when only a DIN interface is connected"
        );
    }

    #[test]
    fn connected_mpk_selects_the_mpk_controller_profile() {
        let mut model = NativeModel::new();
        model.apply_midi_ports(&MidiPortsReply {
            inputs: vec!["MPK mini 3".into()],
            outputs: vec!["U2MIDI PRO".into()],
            input_connected: "MPK mini 3".into(),
            ..MidiPortsReply::default()
        });
        assert_eq!(model.controller_profile.id, "mpk-mini");
        assert_eq!(model.controller_profile.knob_ccs[0], 70);
    }

    #[test]
    fn synth_keys_hide_when_smk_37_elite_is_connected() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Synth);
        model.apply_midi_ports(&MidiPortsReply {
            inputs: vec!["SMK-37 Elite-Master:SMK-37 Elite-Master MIDI 1 20:0".into()],
            outputs: vec!["U2MIDI PRO".into()],
            input_connected: "SMK-37 Elite-Master:SMK-37 Elite-Master MIDI 1 20:0".into(),
            ..MidiPortsReply::default()
        });
        assert!(model.hardware_keybed_connected());
        assert!(
            !model.layout.show_on_screen_keys,
            "SMK-37 Elite already has piano keys"
        );
        assert_eq!(model.controller_profile.id, "smk-37-elite");
        assert_eq!(model.controller_profile.knob_ccs[0], 48);
        assert_eq!(model.layout.pad_notes[0], 36);
        assert_eq!(model.controller_profile.punch_index_for_pad(36), Some(0));
        assert!(
            !model.full_vel,
            "Elite velocity is usable; FULL VEL defaults off"
        );
    }

    #[test]
    fn synth_octave_shifts_keyboard_notes() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Synth);
        let mut out = Outbox::new();
        let key = model.layout.synth_keyboard_white_rect(0); // C relative to C4
        model.finger_down(1, key.x + 4, key.y + key.h - 8, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::NoteOn {
                channel: 0,
                note: 60,
                velocity: 110
            }
        )));
        model.finger_up(1, &mut out);
        out.take();

        model.nudge_synth_octave(1);
        assert_eq!(model.synth_octave, 1);
        model.finger_down(2, key.x + 4, key.y + key.h - 8, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::NoteOn {
                channel: 0,
                note: 72,
                velocity: 110
            }
        )));
    }

    #[test]
    fn synth_lift_smear_does_not_kill_second_key() {
        // Finger A on C, finger B on E; A glides onto E then lifts — E must stay on.
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Synth);
        let mut out = Outbox::new();
        let c = model.layout.synth_keyboard_white_rect(0);
        let e = model.layout.synth_keyboard_white_rect(2);
        model.finger_down(1, c.x + 4, c.y + c.h - 8, &mut out);
        model.finger_down(2, e.x + 4, e.y + e.h - 8, &mut out);
        out.take();

        model.finger_move(1, e.x + 4, e.y + e.h - 8, &mut out);
        let glide = out.take();
        assert!(
            glide
                .iter()
                .any(|r| matches!(r, Request::NoteOff { note: 60, .. })),
            "leaving C should note-off C: {glide:?}"
        );
        assert!(
            !glide
                .iter()
                .any(|r| matches!(r, Request::NoteOff { note: 64, .. })),
            "glide onto E must not note-off E while finger 2 holds it: {glide:?}"
        );
        assert!(
            !glide
                .iter()
                .any(|r| matches!(r, Request::NoteOn { note: 64, .. })),
            "E is already held — no second note-on: {glide:?}"
        );

        model.finger_up(1, &mut out);
        let lift = out.take();
        assert!(
            !lift
                .iter()
                .any(|r| matches!(r, Request::NoteOff { note: 64, .. })),
            "lifting the smeared finger must not kill E: {lift:?}"
        );

        model.finger_up(2, &mut out);
        let end = out.take();
        assert!(
            end.iter()
                .any(|r| matches!(r, Request::NoteOff { note: 64, .. })),
            "lifting the remaining finger should release E: {end:?}"
        );
    }

    #[test]
    fn chords_c_major_button_plays_local_triad() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_out = OutMode::Local;
        model.chords_hold = true;
        let mut out = Outbox::new();
        let c = crate::chords::col_for_root_pc(0);
        let cell = model.layout.chords_button(c, 0);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        let batch = out.take();
        let notes: Vec<u8> = batch
            .iter()
            .filter_map(|r| match r {
                Request::NoteOn {
                    channel: 0, note, ..
                } => Some(*note),
                _ => None,
            })
            .collect();
        assert!(notes.len() >= 3, "expected a triad, got {notes:?}");
        let pcs: Vec<u8> = notes.iter().map(|n| n % 12).collect();
        assert!(pcs.contains(&0) && pcs.contains(&4) && pcs.contains(&7));
        assert_eq!(model.chords_current.unwrap().name(), "C");
    }

    #[test]
    fn chords_hold_keeps_block_notes_through_a_strum() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_out = OutMode::Local;
        model.chords_hold = true;
        let mut out = Outbox::new();
        let c = crate::chords::col_for_root_pc(0);
        let cell = model.layout.chords_button(c, 0);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        model.finger_up(1, &mut out);
        let held: Vec<u8> = out
            .take()
            .into_iter()
            .filter_map(|r| match r {
                Request::NoteOn { note, .. } => Some(note),
                _ => None,
            })
            .collect();
        assert!(
            held.len() >= 3,
            "held chord should be sounding, got {held:?}"
        );

        let play = model.layout.chords_strum_play();
        let mid_y = play.y + play.h / 2;
        model.finger_down(
            2,
            play.x + chords::STRUM_BAND_LEFT_INSET + 2,
            mid_y,
            &mut out,
        );
        model.finger_move(
            2,
            play.x + play.w - chords::STRUM_BAND_RIGHT_INSET - 2,
            mid_y,
            &mut out,
        );
        model.finger_up(2, &mut out);
        let offs: Vec<u8> = out
            .take()
            .into_iter()
            .filter_map(|r| match r {
                Request::NoteOff { note, .. } => Some(note),
                _ => None,
            })
            .collect();
        assert!(
            offs.iter().all(|n| !held.contains(n)),
            "strum note-off must leave the held chord, offs={offs:?} held={held:?}"
        );
        assert!(!offs.is_empty(), "a strum-only string should still release");
    }

    fn press_g_min7(model: &mut NativeModel, out: &mut Outbox) {
        let g = crate::chords::col_for_root_pc(7);
        let min = model.layout.chords_button(g, 1);
        let seven = model.layout.chords_button(g, 2);
        model.finger_down(1, min.x + 4, min.y + 4, out);
        model.finger_down(2, seven.x + 4, seven.y + 4, out);
        assert_eq!(model.chords_current.unwrap().name(), "Gm7");
    }

    #[test]
    fn chords_staggered_combo_lift_keeps_gm7_on_strum() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_out = OutMode::Local;
        model.chords_hold = false;
        let mut out = Outbox::new();
        press_g_min7(&mut model, &mut out);
        out.take();
        // Lift min first, then 7 — fingers never come up in the same instant.
        model.finger_up(1, &mut out);
        assert_eq!(
            model.chords_current.unwrap().name(),
            "Gm7",
            "first finger up must not collapse m7 to the leftover 7"
        );
        model.finger_up(2, &mut out);
        assert_eq!(
            model.chords_current.unwrap().name(),
            "Gm7",
            "strum pad should keep Gm7 after a staggered two-button lift"
        );
        model.tick(0.05, &mut out);
        assert_eq!(model.chords_current.unwrap().name(), "Gm7");
        model.tick(0.2, &mut out);
        assert_eq!(
            model.chords_current.unwrap().name(),
            "Gm7",
            "grace expiry with nothing held must not rewrite the combo"
        );

        // Opposite order: 7 comes up first, min is "last".
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_hold = false;
        press_g_min7(&mut model, &mut out);
        model.finger_up(2, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(
            model.chords_current.unwrap().name(),
            "Gm7",
            "last finger up must not win over the combo"
        );
    }

    #[test]
    fn chords_combo_leftover_repress_does_not_steal_gm7() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_out = OutMode::Local;
        model.chords_hold = true;
        let mut out = Outbox::new();
        press_g_min7(&mut model, &mut out);
        out.take();
        model.finger_up(1, &mut out);
        model.finger_up(2, &mut out);
        // Driver re-assigns the last contact as a new id on the leftover 7.
        let g = crate::chords::col_for_root_pc(7);
        let seven = model.layout.chords_button(g, 2);
        model.finger_down(3, seven.x + 4, seven.y + 4, &mut out);
        assert_eq!(
            model.chords_current.unwrap().name(),
            "Gm7",
            "ghost re-down of the last combo button must not select G7"
        );
        model.finger_up(3, &mut out);
        assert_eq!(model.chords_current.unwrap().name(), "Gm7");
    }

    #[test]
    fn chords_combo_subset_commits_after_grace() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_out = OutMode::Local;
        model.chords_hold = true;
        let mut out = Outbox::new();
        press_g_min7(&mut model, &mut out);
        out.take();
        model.finger_up(2, &mut out); // lift 7, keep min
        assert_eq!(model.chords_current.unwrap().name(), "Gm7");
        model.tick(0.25, &mut out);
        assert_eq!(
            model.chords_current.unwrap().name(),
            "Gm",
            "holding the leftover min after the window should select Gm"
        );
    }

    #[test]
    fn chords_new_root_during_combo_grace_switches_immediately() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_out = OutMode::Local;
        model.chords_hold = true;
        let mut out = Outbox::new();
        press_g_min7(&mut model, &mut out);
        out.take();
        model.finger_up(1, &mut out);
        model.finger_up(2, &mut out);
        let c = crate::chords::col_for_root_pc(0);
        let maj = model.layout.chords_button(c, 0);
        model.finger_down(3, maj.x + 4, maj.y + 4, &mut out);
        assert_eq!(
            model.chords_current.unwrap().name(),
            "C",
            "a different root during the lift window is a new chord"
        );
    }

    #[test]
    fn chords_octave_shifts_block_notes() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_out = OutMode::Local;
        model.chords_hold = true;
        model.chords_octave = 0;
        let mut out = Outbox::new();
        let c = crate::chords::col_for_root_pc(0);
        let cell = model.layout.chords_button(c, 0);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        let base_notes: Vec<u8> = out
            .take()
            .into_iter()
            .filter_map(|r| match r {
                Request::NoteOn { note, .. } => Some(note),
                _ => None,
            })
            .collect();
        assert!(!base_notes.is_empty());
        let oct = model.layout.chords_oct_up();
        model.finger_down(2, oct.x + 4, oct.y + 4, &mut out);
        model.finger_up(2, &mut out);
        let shifted: Vec<u8> = out
            .take()
            .into_iter()
            .filter_map(|r| match r {
                Request::NoteOn { note, .. } => Some(note),
                _ => None,
            })
            .collect();
        assert_eq!(model.chords_octave, 1);
        assert!(
            shifted
                .iter()
                .any(|&n| base_notes.iter().any(|&b| n == b + 12)),
            "octave up should re-voice +12; base={base_notes:?} shifted={shifted:?}"
        );
    }

    #[test]
    fn chords_palette_mom_releases_on_lift() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_out = OutMode::Local;
        model.chords_hold = false;
        model.chords_palette[0] = Some(ChordSpec::new(0, chords::ChordQuality::Maj));
        let mut out = Outbox::new();
        let cell = model.layout.chords_palette_slot(0);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        let ons: Vec<_> = out
            .take()
            .into_iter()
            .filter(|r| matches!(r, Request::NoteOn { .. }))
            .collect();
        assert!(ons.len() >= 3, "palette press should sound, got {ons:?}");
        model.finger_up(1, &mut out);
        let offs: Vec<_> = out
            .take()
            .into_iter()
            .filter(|r| matches!(r, Request::NoteOff { .. }))
            .collect();
        assert!(
            offs.len() >= 3,
            "MOM palette lift should silence, got {offs:?}"
        );
        assert!(model.chords_block.iter().all(|n| n.is_none()));
    }

    #[test]
    fn chords_palette_hold_latches_after_lift() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_out = OutMode::Local;
        model.chords_hold = true;
        model.chords_palette[0] = Some(ChordSpec::new(0, chords::ChordQuality::Maj));
        let mut out = Outbox::new();
        let cell = model.layout.chords_palette_slot(0);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        out.take();
        model.finger_up(1, &mut out);
        let after = out.take();
        assert!(
            after.iter().all(|r| !matches!(r, Request::NoteOff { .. })),
            "HOLD should keep notes after lift, got {after:?}"
        );
        assert!(model.chords_block.iter().any(|n| n.is_some()));
    }

    #[test]
    fn chords_hold_survives_switch_to_kaoss() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_out = OutMode::Local;
        model.chords_hold = true;
        model.chords_palette[0] = Some(ChordSpec::new(0, chords::ChordQuality::Maj));
        let mut out = Outbox::new();
        let cell = model.layout.chords_palette_slot(0);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        out.take();
        model.finger_up(1, &mut out);
        out.take();
        assert!(model.chords_block.iter().any(|n| n.is_some()));

        let kaoss = model.layout.nav_jam(4);
        model.finger_down(2, kaoss.x + 4, kaoss.y + 4, &mut out);
        let switch = out.take();
        assert_eq!(model.mode, UiMode::Kaoss);
        assert!(
            switch.iter().all(|r| !matches!(r, Request::NoteOff { .. })),
            "HOLD chord must keep sounding in KAOSS, got {switch:?}"
        );
        assert!(model.chords_block.iter().any(|n| n.is_some()));
    }

    #[test]
    fn chords_mom_silences_when_leaving() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_out = OutMode::Local;
        model.chords_hold = false;
        model.chords_palette[0] = Some(ChordSpec::new(0, chords::ChordQuality::Maj));
        let mut out = Outbox::new();
        let cell = model.layout.chords_palette_slot(0);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        out.take();
        assert!(model.chords_block.iter().any(|n| n.is_some()));

        let kaoss = model.layout.nav_jam(4);
        model.finger_down(2, kaoss.x + 4, kaoss.y + 4, &mut out);
        let switch = out.take();
        assert_eq!(model.mode, UiMode::Kaoss);
        assert!(
            switch.iter().any(|r| matches!(r, Request::NoteOff { .. })),
            "MOM chord should drop when leaving CHORDS, got {switch:?}"
        );
        assert!(model.chords_block.iter().all(|n| n.is_none()));
    }

    #[test]
    fn kaoss_hold_survives_switch_to_chords() {
        let mut model = model_on_kaoss();
        model.kaoss_out = OutMode::Local;
        model.kaoss_hold = true;
        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "lead")
            .expect("lead");
        let mut out = Outbox::new();
        let cell = model.layout.kaoss_cell(4, 3);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        let down = out.take();
        let hold_gesture = down.iter().find_map(|r| match r {
            Request::Touch {
                phase: TouchPhase::Down,
                gesture,
                ..
            } => Some(*gesture),
            _ => None,
        });
        model.finger_up(1, &mut out);
        out.take();
        assert!(model.kaoss_hold_gesture.is_some());

        let chords = model.layout.nav_jam(5);
        model.finger_down(2, chords.x + 4, chords.y + 4, &mut out);
        let switch = out.take();
        assert_eq!(model.mode, UiMode::Chords);
        assert!(
            switch.iter().all(|r| !matches!(
                r,
                Request::Touch {
                    phase: TouchPhase::Up,
                    ..
                }
            )),
            "HOLD drone must keep sounding in CHORDS, got {switch:?}"
        );
        assert_eq!(model.kaoss_hold_gesture, hold_gesture);
    }

    #[test]
    fn chords_record_into_seq_backbone() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_out = OutMode::Local;
        model.chords_hold = false;
        assert!(matches!(
            model.seq.toggle_record(),
            crate::seq::SeqAction::Stop
        ));
        assert!(model.seq.is_recording());
        let mut out = Outbox::new();
        let c = crate::chords::col_for_root_pc(0);
        let cell = model.layout.chords_button(c, 0);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        let ons = model.seq.recorded_on_notes();
        assert!(
            ons.len() >= 3,
            "seq take should capture the triad, got {ons:?}"
        );
        let pcs: Vec<u8> = ons.iter().map(|n| n % 12).collect();
        assert!(pcs.contains(&0) && pcs.contains(&4) && pcs.contains(&7));
        model.finger_up(1, &mut out);
        std::thread::sleep(std::time::Duration::from_millis(20));
        match model.seq.toggle_record() {
            crate::seq::SeqAction::Upload { events, .. } => {
                assert!(events.iter().any(|e| e.on && e.note % 12 == 0));
            }
            _ => panic!("expected seq upload after chord take"),
        }
    }

    #[test]
    fn chords_record_into_pad_rec() {
        let mut model = NativeModel::new();
        model.pads_edit = true;
        model.pads_selected = 0;
        let mut out = Outbox::new();
        model.set_mode(UiMode::Pads);
        let rec = model.layout.pads_rec;
        model.finger_down(1, rec.x + 4, rec.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.pads_recording.is_some());
        model.set_mode(UiMode::Chords);
        model.chords_hold = false;
        let c = crate::chords::col_for_root_pc(0);
        let cell = model.layout.chords_button(c, 0);
        model.finger_down(2, cell.x + 4, cell.y + 4, &mut out);
        model.finger_up(2, &mut out);
        model.set_mode(UiMode::Pads);
        model.pads_edit = true;
        model.finger_down(3, rec.x + 4, rec.y + 4, &mut out);
        model.finger_up(3, &mut out);
        let ons: Vec<u8> = model.phrases[0]
            .events
            .iter()
            .filter(|e| e.on)
            .map(|e| e.note)
            .collect();
        assert!(
            ons.len() >= 3,
            "pad clip should capture the triad, got {ons:?}"
        );
        let pcs: Vec<u8> = ons.iter().map(|n| n % 12).collect();
        assert!(pcs.contains(&0) && pcs.contains(&4) && pcs.contains(&7));
    }

    #[test]
    fn chords_strum_sweeps_left_to_right() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_out = OutMode::Local;
        model.chords_current = Some(ChordSpec::new(0, chords::ChordQuality::Maj));
        let mut out = Outbox::new();
        let play = model.layout.chords_strum_play();
        let mid_y = play.y + play.h / 2;
        model.finger_down(
            1,
            play.x + chords::STRUM_BAND_LEFT_INSET + 2,
            mid_y,
            &mut out,
        );
        let first: Vec<u8> = out
            .take()
            .into_iter()
            .filter_map(|r| match r {
                Request::NoteOn { note, .. } => Some(note),
                _ => None,
            })
            .collect();
        let strings = model
            .chords_current
            .unwrap()
            .strum_strings_at(chords::strum_base_for_octave(0));
        assert_eq!(
            first,
            vec![strings.first()],
            "left of the plate should sound the lowest string"
        );

        model.finger_move(
            1,
            play.x + play.w - chords::STRUM_BAND_RIGHT_INSET - 2,
            mid_y,
            &mut out,
        );
        let moved: Vec<u8> = out
            .take()
            .into_iter()
            .filter_map(|r| match r {
                Request::NoteOn { note, .. } => Some(note),
                _ => None,
            })
            .collect();
        assert!(
            moved.contains(&strings.last()),
            "drag right should reach the highest string, got {moved:?}"
        );
    }

    #[test]
    fn chords_key_change_transposes_strum() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_key = 0;
        model.chords_current = Some(ChordSpec::new(0, chords::ChordQuality::Maj));
        let base = chords::strum_base_for_octave(0);
        let before = model.chords_current.unwrap().strum_strings_at(base);
        let mut out = Outbox::new();
        model.set_chords_key(7, &mut out);
        assert_eq!(model.chords_current.unwrap().name(), "G");
        let after = model.chords_current.unwrap().strum_strings_at(base);
        assert_ne!(before, after);
        assert_eq!(
            after.first() % 12,
            7,
            "lowest strum string should move to G"
        );
    }

    #[test]
    fn chords_changes_fill_palette_in_key() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_key = 0;
        let pop = crate::chords::PROGRESSIONS
            .iter()
            .position(|p| p.id == "pop")
            .unwrap();
        model.load_changes(pop);
        let names: Vec<String> = model
            .chords_palette
            .iter()
            .flatten()
            .map(|c| c.name())
            .collect();
        assert_eq!(names, ["C", "G", "Am", "F"]);
    }

    #[test]
    fn chords_progs_button_opens_progressions_overlay() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        let mut out = Outbox::new();
        let cell = model.layout.chords_tool(3);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.chords_overlay, Some(ChordsOverlay::Changes));
        assert_eq!(model.status_line, "pick progressions");
    }

    #[test]
    fn settings_update_opens_panel_without_blocking_check() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Settings);
        let mut out = Outbox::new();
        let btn = model.layout.settings_update;
        model.finger_down(1, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.update_panel_open, "UPDATE should open the submenu");
        assert!(!model.update_busy, "opening must not start a sync CHECK");
        assert!(model.update_job.is_none());
        assert!(model.update_status.contains("Running:"));
        assert!(model.update_status.contains("CHECK"));
        // CLOSE dismisses
        let close = model.layout.update_close;
        model.finger_down(2, close.x + 4, close.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!(!model.update_panel_open);
    }

    #[test]
    fn wifi_and_update_panels_request_usb_power() {
        let mut model = NativeModel::new();
        model.wifi_usb_on = false;
        model.set_mode(UiMode::Settings);
        let mut out = Outbox::new();
        let wifi = model.layout.settings_wifi;
        model.finger_down(1, wifi.x + 4, wifi.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.wifi_panel_open);
        assert!(model.wifi_usb_wanted());
        assert!(model.wifi_status.contains("Powering"));
        assert!(
            model.wifi_job.is_none(),
            "scan waits until the dongle is up"
        );

        let close = model.layout.wifi_close();
        model.finger_down(2, close.x + 4, close.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!(!model.wifi_panel_open);
        assert!(!model.wifi_usb_wanted());

        let upd = model.layout.settings_update;
        model.finger_down(3, upd.x + 4, upd.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert!(model.update_panel_open);
        assert!(model.wifi_usb_wanted());
    }

    #[test]
    fn settings_net_latches_wifi_dongle() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Settings);
        let mut out = Outbox::new();
        let net = model.layout.settings_wifi_usb;
        model.finger_down(1, net.x + 4, net.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.wifi_usb_hold);
        assert!(model.wifi_usb_wanted());
        assert!(model.capture_session().wifi_usb_hold);

        model.finger_down(2, net.x + 4, net.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!(!model.wifi_usb_hold);
        assert!(!model.wifi_usb_wanted());
    }

    #[test]
    fn successful_native_ota_schedules_kiosk_reload() {
        let mut model = NativeModel::new();
        let (tx, rx) = std::sync::mpsc::channel();
        model.update_job = Some(rx);
        model.update_job_kind = Some(host::UpdateJobKind::Apply);
        model.update_busy = true;
        tx.send(host::UpdateCheckResult {
            status: "Installed master abc1234\nReloading kiosk…".into(),
            lines: vec!["Installed pidi-native → bin/".into()],
            available: false,
            ok: true,
            reload_kiosk: true,
        })
        .unwrap();
        let mut out = Outbox::new();
        model.tick(0.0, &mut out);
        assert_eq!(model.status_line, "installed");
        assert!(model.reload_ui_in.is_some());
        assert!(!model.take_reexec());
        model.tick(2.0, &mut out);
        assert!(model.take_reexec(), "countdown should request reexec");
        assert!(model.reload_ui_in.is_none());
    }

    #[test]
    fn failed_ota_does_not_reexec() {
        let mut model = NativeModel::new();
        let (tx, rx) = std::sync::mpsc::channel();
        model.update_job = Some(rx);
        model.update_job_kind = Some(host::UpdateJobKind::Apply);
        model.update_busy = true;
        tx.send(host::UpdateCheckResult {
            status: "INSTALL failed (exit 1): network error".into(),
            lines: vec![],
            available: false,
            ok: false,
            reload_kiosk: false,
        })
        .unwrap();
        let mut out = Outbox::new();
        model.tick(0.0, &mut out);
        assert_eq!(model.status_line, "INSTALL failed");
        model.tick(2.0, &mut out);
        assert!(!model.take_reexec());
    }

    #[test]
    fn synth_width_slider_emits_width_command() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Synth);
        let mut out = Outbox::new();
        let track = model.layout.synth_slider(Layout::SYNTH_SLIDER_COUNT - 1);
        model.finger_down(1, track.x + track.w - 6, track.y + track.h / 2, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, .. } if param == "width"
            )),
            "WIDTH should emit synth width, got {batch:?}"
        );
        assert!(model.synth_width > 0.8);
    }

    #[test]
    fn fx_menu_bus_flange_sends_global_flanger_mix() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Effects);
        model.fx_target = FxEditTarget::Bus;
        let mut out = Outbox::new();
        let track = model.layout.settings_fx_slider(3);
        // Right end of the horizontal track → wet ≈ 1.
        model.finger_down(1, track.x + track.w - 8, track.y + track.h / 2, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Fx {
                    target: jambox_protocol::FxTargetSpec::Bus,
                    param,
                    ..
                } if param == "flanger_mix"
            )),
            "expected bus flanger_mix, got {batch:?}"
        );
        assert!(model.fx_bus[3] > 0.5);
    }

    #[test]
    fn mix_live_bus_sets_keys_gain() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Mix);
        let mut out = Outbox::new();
        let track = model.layout.mix_bus_slider(Layout::MIX_LIVE);
        model.finger_down(1, track.x + 8, track.y + 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "level" && *value > 0.9
            )),
            "expected keys level on MIX LIVE, got {batch:?}"
        );
        assert!(model.synth_params[2] > 0.9);
    }

    #[test]
    fn mix_kit_bus_sets_drum_gain() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Mix);
        let mut out = Outbox::new();
        let track = model.layout.mix_bus_slider(Layout::MIX_KIT);
        model.finger_down(1, track.x + 8, track.y + track.h - 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "drum_level" && *value < 0.1
            )),
            "expected drum_level on MIX KIT, got {batch:?}"
        );
        assert!(model.drum_level < 0.1);
    }

    #[test]
    fn mix_mic_bus_sets_input_level() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Mix);
        assert!((model.input_level - 0.0).abs() < 1e-5);
        let mut out = Outbox::new();
        let track = model.layout.mix_bus_slider(Layout::MIX_MIC);
        model.finger_down(1, track.x + 8, track.y + 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "input_level" && *value > 0.9
            )),
            "expected MIC level on MIX, got {batch:?}"
        );
        assert!(model.input_level > 0.9);
    }

    #[test]
    fn effects_edit_flanger_sends_secondary_params() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Effects);
        model.fx_target = FxEditTarget::Bus;
        let mut out = Outbox::new();
        let edit = model.layout.effects_edit_btn(3);
        model.finger_down(1, edit.x + 4, edit.y + edit.h / 2, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.effects_edit, Some(3));
        out.take();
        // RATE is param 0 on the flanger edit sheet.
        let track = model.layout.effects_detail_slider(0);
        model.finger_down(2, track.x + track.w - 8, track.y + track.h / 2, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Fx {
                    target: jambox_protocol::FxTargetSpec::Bus,
                    param,
                    ..
                } if param == "flanger_rate"
            )),
            "expected bus flanger_rate from edit sheet, got {batch:?}"
        );
        assert!(model.fx_detail[0].flanger_rate > 0.5);
        let done = model.layout.effects_edit_close();
        model.finger_down(3, done.x + 8, done.y + 8, &mut out);
        model.finger_up(3, &mut out);
        assert!(model.effects_edit.is_none());
    }

    #[test]
    fn kaoss_punch_link_cycles_and_status_names_the_product_rule() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Kaoss);
        let mut out = Outbox::new();
        let btn = model.layout.kaoss_punch_link;
        assert!(btn.w > 0, "PUNCH link footer control must be laid out");
        assert_eq!(
            model.layout.hit(UiMode::Kaoss, btn.x + 4, btn.y + 4),
            Hit::KaossPunchLink
        );
        model.finger_down(1, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.kaoss_punch_link, Some(0));
        assert!(
            model.status_line.contains("pad=notes")
                && model.status_line.contains("Punch=rack")
                && model.status_line.contains("RPT"),
            "status should state product rule + slot, got {}",
            model.status_line
        );
        for expected in 1..Layout::PUNCH_PAD_COUNT {
            model.finger_down(1, btn.x + 4, btn.y + 4, &mut out);
            model.finger_up(1, &mut out);
            assert_eq!(model.kaoss_punch_link, Some(expected));
        }
        model.finger_down(1, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.kaoss_punch_link, None);
        assert!(model.status_line.contains("link OFF"));
    }

    #[test]
    fn kaoss_punch_strip_momentarily_arms_linked_slot_without_notes() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Kaoss);
        model.kaoss_punch_link = Some(0); // RPT
        let mut out = Outbox::new();
        let strip = model.layout.kaoss_punch_strip();
        let py = strip.y + strip.h / 4; // high amount
        model.finger_down(1, strip.x + 4, py, &mut out);
        let down = out.take();
        assert!(
            down.iter().any(|r| matches!(
                r,
                Request::PunchFx { slot: 0, amount, .. } if *amount > 0.5
            )),
            "strip down should punch RPT, got {down:?}"
        );
        assert!(
            down.iter().all(|r| !matches!(
                r,
                Request::MidiEmit { kind, .. } if kind == "note_on"
            )),
            "strip must not play KAOSS notes, got {down:?}"
        );
        assert!(model.punch_armed[0]);
        assert!(model.kaoss_punch_strip_momentary);
        model.finger_up(1, &mut out);
        let up = out.take();
        assert!(
            up.iter()
                .any(|r| matches!(r, Request::PunchFx { slot: 0, amount, .. } if *amount == 0.0)),
            "lift should disarm momentary punch, got {up:?}"
        );
        assert!(!model.punch_armed[0]);
        assert!(!model.kaoss_punch_strip_momentary);
    }

    #[test]
    fn kaoss_main_pad_still_plays_notes_while_punch_linked() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Kaoss);
        model.kaoss_punch_link = Some(2); // LPF
        // LEAD (note program) is default index 0.
        assert!(kaoss_ui::program(model.kaoss_program).note);
        let mut out = Outbox::new();
        let pad = model.layout.kaoss;
        let strip = model.layout.kaoss_punch_strip();
        // Left half of the play surface — outside the strip.
        let px = pad.x + 24;
        let py = pad.y + pad.h / 2;
        assert!(!model.layout.in_kaoss_punch_strip(px, py));
        assert!(strip.x > px);
        model.finger_down(1, px, py, &mut out);
        let down = out.take();
        assert!(
            down.iter().any(|r| matches!(
                r,
                Request::MidiEmit { kind, .. } if kind == "note_on"
            )) || down.iter().any(|r| matches!(r, Request::Touch { .. })),
            "main pad should still play while linked, got {down:?}"
        );
        assert!(
            down.iter().all(|r| !matches!(r, Request::PunchFx { .. })),
            "main pad must not drive Punch, got {down:?}"
        );
        model.finger_up(1, &mut out);
    }

    #[test]
    fn punch_tap_arms_without_changing_stored_amount() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        let stored = model.punch_amount[0];
        let mut out = Outbox::new();
        let pad = model.layout.punch_pad_cell(0);
        model.finger_down(1, pad.x + 8, pad.y + 8, &mut out);
        assert!(
            out.take()
                .iter()
                .all(|r| !matches!(r, Request::PunchFx { .. })),
            "down must not punch until armed"
        );
        model.finger_up(1, &mut out);
        let up = out.take();
        assert!(
            up.iter().any(|r| matches!(
                r,
                Request::PunchFx { slot: 0, amount, .. } if (*amount - stored).abs() < 1e-5
            )),
            "tap should arm at the stored value, got {up:?}"
        );
        assert!(model.punch_armed[0]);
        assert!((model.punch_amount[0] - stored).abs() < 1e-5);
        model.finger_down(2, pad.x + 8, pad.y + 8, &mut out);
        model.finger_up(2, &mut out);
        let off = out.take();
        assert!(
            off.iter()
                .any(|r| matches!(r, Request::PunchFx { slot: 0, amount, .. } if *amount == 0.0)),
            "second tap should disarm, got {off:?}"
        );
        assert!(!model.punch_armed[0]);
        assert!((model.punch_amount[0] - stored).abs() < 1e-5);
    }

    #[test]
    fn punch_slide_sets_amount_while_disarmed() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        let mut out = Outbox::new();
        let pad = model.layout.punch_pad_cell(1);
        let start_y = pad.y + pad.h / 2;
        model.finger_down(1, pad.x + 8, start_y, &mut out);
        model.finger_move(1, pad.x + 8, pad.y + 6, &mut out);
        let moved = out.take();
        assert!(
            moved.iter().all(|r| !matches!(r, Request::PunchFx { .. })),
            "disarmed slide must not punch, got {moved:?}"
        );
        assert!(!model.punch_armed[1]);
        assert!(
            model.punch_amount[1] > 0.85,
            "slide to the top should raise the stored amount"
        );
    }

    #[test]
    fn punch_rpt_touch_selects_the_division_drawn_under_the_finger() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        for pad in [0usize, 5] {
            for band in 0..jambox_core::PUNCH_GRID_LABELS.len() {
                let (low, high) = jambox_core::punch_grid_band(band);
                let y = model
                    .layout
                    .punch_y_for_amount(pad, 0.5 * (low + high))
                    .round() as i32;
                let x = model.layout.punch_pad_cell(pad).x + 12;
                let mut out = Outbox::new();
                let start_y = model.layout.punch_pad_cell(pad).y + 8;
                model.finger_down(1, x, start_y, &mut out);
                model.finger_move(1, x, y, &mut out);
                model.finger_up(1, &mut out);
                let amount = model.punch_amount[pad];
                assert_eq!(
                    jambox_core::punch_grid_index(amount),
                    band,
                    "pad {pad} touch at band {band} mid gave amount {amount}"
                );
            }
        }
    }

    #[test]
    fn punch_clear_disarms_and_keeps_amounts() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        let stored = model.punch_amount[3];
        let mut out = Outbox::new();
        let pad = model.layout.punch_pad_cell(3);
        model.finger_down(1, pad.x + 8, pad.y + 8, &mut out);
        model.finger_up(1, &mut out);
        let _ = out.take();
        assert!(model.punch_armed[3]);
        let clear = model.layout.punch_clear();
        model.finger_down(2, clear.x + 8, clear.y + 8, &mut out);
        model.finger_up(2, &mut out);
        let batch = out.take();
        assert!(
            batch
                .iter()
                .any(|r| matches!(r, Request::PunchFx { slot: 3, amount, .. } if *amount == 0.0)),
            "CLEAR should disarm HPF, got {batch:?}"
        );
        assert!(!model.punch_active());
        assert!((model.punch_amount[3] - stored).abs() < 1e-5);
    }

    fn key_notice(kind: &str, note: u8, vel: u16) -> MidiNotice {
        MidiNotice {
            kind: kind.into(),
            channel: 0,
            note: Some(note),
            velocity: Some(vel),
            control: None,
            value: None,
            controller: None,
        }
    }

    #[test]
    fn fingered_chord_on_keybed_selects_chord_in_chords_mode() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Chords, &mut out);
        for n in [57u8, 60, 64, 67] {
            model.on_midi_notice(&key_notice("note_on", n, 100), &mut out);
        }
        assert_eq!(
            model.chords_current,
            Some(ChordSpec::new(9, chords::ChordQuality::Min7))
        );
        for n in [57u8, 60, 64, 67] {
            model.on_midi_notice(&key_notice("note_off", n, 0), &mut out);
        }
        assert!(model.chords_fingered.is_empty());
        // Outside Chords mode the keybed does not change the chord.
        model.switch_mode(UiMode::Synth, &mut out);
        for n in [62u8, 66, 69] {
            model.on_midi_notice(&key_notice("note_on", n, 100), &mut out);
        }
        assert_eq!(
            model.chords_current,
            Some(ChordSpec::new(9, chords::ChordQuality::Min7))
        );
    }

    #[test]
    fn settings_scale_picker_open_select_close_and_sends_scale_lock() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Settings);
        assert_eq!(model.scale_lock, 0);
        assert!(model.settings_picker.is_none());

        let btn = model.layout.settings_scale;
        model.finger_down(1, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.settings_picker, Some(SettingsPicker::Scale));

        let ionian = jambox_core::kaoss_scale_index_by_id("ionian") as usize;
        let grid = model
            .layout
            .settings_picker_grid(model.settings_picker_count(SettingsPicker::Scale));
        let cell = grid.cell_rect(ionian, 0);
        model.finger_down(2, cell.x + 4, cell.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(model.scale_lock, ionian as u8);
        let batch = out.take();
        assert!(
            batch
                .iter()
                .any(|r| matches!(r, Request::ScaleLock { on: true, root: 0, .. })),
            "got {batch:?}"
        );

        let done = model.layout.settings_picker_done();
        model.finger_down(3, done.x + 4, done.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert!(model.settings_picker.is_none());

        // OFF via picker + session round trip.
        model.open_settings_picker(SettingsPicker::Scale);
        model.apply_settings_picker(0, &mut out);
        assert_eq!(model.scale_lock, 0);
        assert!(out
            .take()
            .iter()
            .any(|r| matches!(r, Request::ScaleLock { on: false, .. })));
        model.scale_lock = 3;
        let s = model.capture_session();
        assert_eq!(s.scale_lock, 3);
    }

    #[test]
    fn settings_scale_picker_back_closes() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Settings);
        model.open_settings_picker(SettingsPicker::Scale);
        assert!(model.can_nav_back());
        model.nav_back(&mut out);
        assert!(model.settings_picker.is_none());
    }

    #[test]
    fn settings_kaoss_y_range_picker_sends_and_persists() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Settings);
        assert_eq!(model.kaoss_y_bend, 12);
        assert_eq!(model.kaoss_y_vel, (72, 127));

        let bend_btn = model.layout.settings_kaoss_y_bend;
        model.finger_down(1, bend_btn.x + 4, bend_btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.settings_picker, Some(SettingsPicker::KaossYBend));
        let grid = model
            .layout
            .settings_picker_grid(model.settings_picker_count(SettingsPicker::KaossYBend));
        // index 1 = ±7
        let cell = grid.cell_rect(1, 0);
        model.finger_down(2, cell.x + 4, cell.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(model.kaoss_y_bend, 7);
        model.close_settings_picker();

        let vel_btn = model.layout.settings_kaoss_y_vel;
        model.finger_down(3, vel_btn.x + 4, vel_btn.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert_eq!(model.settings_picker, Some(SettingsPicker::KaossYVel));
        let grid = model
            .layout
            .settings_picker_grid(model.settings_picker_count(SettingsPicker::KaossYVel));
        // index 1 = 1-127
        let cell = grid.cell_rect(1, 0);
        model.finger_down(4, cell.x + 4, cell.y + 4, &mut out);
        model.finger_up(4, &mut out);
        assert_eq!(model.kaoss_y_vel, (1, 127));
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::KaossYRange { bend_semis: 7, vel_min: 1, vel_max: 127 }
        )));
        let s = model.capture_session();
        assert_eq!((s.kaoss_y_bend, s.kaoss_y_vel_min, s.kaoss_y_vel_max), (7, 1, 127));
    }

    #[test]
    fn fm_width_slider_sends_fm_width_and_persists() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        assert_eq!(model.fm_width, 0.0);
        let track = model.layout.fm_slider(4);
        model.apply_fm_slider(4, track.y, &mut out); // top = full width
        assert!((model.fm_width - 1.0).abs() < 1e-3);
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::Synth { param, value, .. } if param == "fm_width" && (*value - 1.0).abs() < 1e-3
        )));
        // Selected op untouched.
        assert_eq!(model.fm_ops[model.fm_selected].ratio, model.fm_params[0]);
        assert!((model.capture_session().fm_width - 1.0).abs() < 1e-3);
    }

    #[test]
    fn fm_glide_slider_and_mono_toggle_send_synth_and_persist() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        let track = model.layout.fm_slider(5);
        model.apply_fm_slider(5, track.y, &mut out);
        assert!((model.fm_glide - 1.0).abs() < 1e-3);
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::Synth { param, value, .. } if param == "fm_glide" && (*value - 1.0).abs() < 1e-3
        )));
        model.toggle_fm_mono(&mut out);
        assert!(model.fm_mono);
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::Synth { param, value, .. } if param == "fm_mono" && *value >= 0.5
        )));
        let s = model.capture_session();
        assert!(s.fm_mono && (s.fm_glide - 1.0).abs() < 1e-3);
    }

    #[test]
    fn chorus_phaser_sliders_persist_in_session() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.fx_target = FxEditTarget::Voice;
        for (index, param) in [(4, "chorus_mix"), (5, "phaser_mix")] {
            let track = model.layout.settings_fx_slider(index);
            model.apply_fx_slider(index, track.x + track.w - 1, track.y + track.h / 2, false, &mut out);
            assert!(out.take().iter().any(|r| matches!(
                r,
                Request::Fx { param: p, .. } if p == param
            )));
        }
        let s = model.capture_session();
        assert!(s.fx_chorus > 0.99 && s.fx_phaser > 0.99, "insert FX uses horizontal tracks");
    }

    #[test]
    fn horizontal_synth_slider_double_tap_snaps_to_neutral() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Synth);
        let mut out = Outbox::new();
        let track = model.layout.synth_slider(1);
        let x = track.x + track.w - 4;
        let y = track.y + track.h / 2;
        model.finger_down(1, x, y, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.synth_params[1] > 0.5);
        model.finger_down(2, x, y, &mut out);
        model.finger_up(2, &mut out);
        assert!(
            model.synth_params[1] < 0.01,
            "second tap within window must zero the horizontal slider"
        );
    }

    #[test]
    fn full_synth_row_maps_horizontal_tap_to_value() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Synth);
        let mut out = Outbox::new();
        let row = model.layout.synth_slider(2);
        model.finger_down(1, row.x + row.w * 3 / 4, row.y + 2, &mut out);
        assert!(
            model.synth_params[2] > 0.6,
            "tap high in the thick row must snap level"
        );
    }

    #[test]
    fn fx_insert_slider_double_tap_neutral() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Effects);
        model.fx_target = FxEditTarget::Voice;
        model.fx_voice[0] = 0.9;
        let mut out = Outbox::new();
        let row = model.layout.settings_fx_slider(0);
        let x = row.x + row.w - 4;
        let y = row.y + row.h / 2;
        model.finger_down(1, x, y, &mut out);
        model.finger_up(1, &mut out);
        model.finger_down(2, x, y, &mut out);
        model.finger_up(2, &mut out);
        assert!(
            model.fx_voice[0] < 0.02,
            "double-tap must zero voice insert, got {}",
            model.fx_voice[0]
        );
    }

    #[test]
    fn env_knob_moves_attack_fader() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Env);
        let mut out = Outbox::new();
        model.on_midi_notice(
            &MidiNotice {
                kind: "cc".into(),
                channel: 0,
                note: None,
                velocity: None,
                control: Some(70),
                value: Some(127),
                controller: None,
            },
            &mut out,
        );
        assert!(model.synth_params[3] > 0.9);
    }

    #[test]
    fn wave_slider_double_tap_restores_default_offset() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Wave);
        model.wave_setup = true;
        model.wave_signals[0].offset = 0.1;
        let mut out = Outbox::new();
        let chrome = crate::wave_viz::chrome(model.layout.content);
        let row = chrome.cols[0].rows[0];
        let x = row.x + 4;
        let y = row.y + row.h / 2;
        model.finger_down(1, x, y, &mut out);
        model.finger_up(1, &mut out);
        model.finger_down(2, x, y, &mut out);
        model.finger_up(2, &mut out);
        assert!(
            (model.wave_signals[0].offset - 0.5).abs() < 0.02,
            "double-tap restores centred BASE, got {}",
            model.wave_signals[0].offset
        );
    }

    fn punch_midi(
        kind: &str,
        note: Option<u8>,
        velocity: Option<u16>,
        control: Option<u8>,
        value: Option<u16>,
    ) -> MidiNotice {
        MidiNotice {
            kind: kind.into(),
            channel: midi_core::WIRE_PAD_CHANNEL,
            note,
            velocity,
            control,
            value,
            controller: None,
        }
    }

    #[test]
    fn entering_dj_sends_dj_knob_map() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Dj, &mut out);
        let batch = out.take();
        assert!(
            batch
                .iter()
                .any(|r| matches!(r, Request::KnobMap { mode, .. } if mode == "dj")),
            "DJ page hands MPK pads/knobs to the engine's DJ map, got {batch:?}"
        );
    }

    #[test]
    fn dj_hardware_pads_flash_the_grid_and_reach_no_other_handler() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Dj);
        let mut out = Outbox::new();
        let pad = |note: u8, kind: &str| MidiNotice {
            kind: kind.into(),
            channel: DRUM_CHANNEL,
            note: Some(note),
            velocity: Some(100),
            control: None,
            value: None,
            controller: None,
        };
        model.on_midi_notice(&pad(36, "note_on"), &mut out);
        assert!(model.dj.pad_flash[4] > 0, "pad 1 (note 36) is the bottom-left cell");
        model.on_midi_notice(&pad(43, "note_on"), &mut out);
        assert!(model.dj.pad_flash[3] > 0, "pad 8 (note 43) is the top-right cell");
        model.on_midi_notice(&pad(36, "note_off"), &mut out);
        model.on_midi_notice(
            &MidiNotice {
                kind: "control_change".into(),
                channel: 0,
                note: None,
                velocity: None,
                control: Some(70),
                value: Some(127),
                controller: None,
            },
            &mut out,
        );
        let batch = out.take();
        assert!(
            batch.is_empty(),
            "the engine already applied DJ pads/knobs; the UI must not echo, got {batch:?}"
        );
    }

    #[test]
    fn dj_touch_pads_send_press_and_release() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Dj);
        let mut out = Outbox::new();
        let mut tap_cell = |index: usize| {
            let cell = model.layout.dj_pad_cell(index);
            model.finger_down(1, cell.x + 10, cell.y + 10, &mut out);
            model.finger_up(1, &mut out);
            out.take()
                .into_iter()
                .filter_map(|r| match r {
                    Request::DjPad { deck, button, down } => Some((deck, button, down)),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            tap_cell(0),
            vec![(0, "play".to_string(), true), (0, "play".to_string(), false)],
            "top-left cell is deck A PLAY (pad 5)"
        );
        assert_eq!(
            tap_cell(6),
            vec![(1, "sync".to_string(), true), (1, "sync".to_string(), false)],
            "bottom row is deck B"
        );
    }

    #[test]
    fn dj_xfade_slider_uses_the_middle_half_and_shows_the_effective_position() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Dj);
        let mut out = Outbox::new();
        let track = model.layout.dj_slider(0);
        let y = track.y + track.h / 2;
        let at = |frac: f32| track.x + (frac * track.w as f32).round() as i32;
        model.finger_down(1, at(0.6), y, &mut out);
        out.take();
        for (frac, want) in [(0.5, 0.5), (0.24, 0.0), (0.1, 0.0), (0.77, 1.0), (0.99, 1.0)] {
            model.finger_move(1, at(frac), y, &mut out);
            let sent: Vec<f32> = out
                .take()
                .into_iter()
                .filter_map(|r| match r {
                    Request::DjParam { param, value, .. } if param == "xfade" => Some(value),
                    _ => None,
                })
                .collect();
            assert_eq!(sent, vec![want], "finger at {frac}");
            assert_eq!(
                model.dj.shown_slider(&model.status.dj, 0),
                want,
                "slider draws the effective crossfade"
            );
        }
        model.finger_move(1, at(0.375), y, &mut out);
        let quarter = model.dj.shown_slider(&model.status.dj, 0);
        assert!((quarter - 0.25).abs() < 0.04, "{quarter}");
        model.finger_up(1, &mut out);
    }

    fn dj_seeks(out: &mut Outbox) -> Vec<(u8, f32)> {
        out.take()
            .into_iter()
            .filter_map(|r| match r {
                Request::DjSeek { deck, pos } => Some((deck, pos)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn dj_waveform_drag_seeks_once_on_release() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Dj);
        model.status.dj.decks[1].loaded = true;
        model.status.dj.decks[1].duration_sec = 200.0;
        let mut out = Outbox::new();
        let wave = model.layout.dj_overview_rect(1);
        let y = wave.y + wave.h / 2;
        model.finger_down(1, wave.x + wave.w / 4, y, &mut out);
        assert_eq!(model.dj.scrub_target(1), Some(0.25));
        model.finger_move(1, wave.x + wave.w / 2, y - 60, &mut out);
        model.finger_move(1, wave.x + wave.w * 3 / 4, y + 80, &mut out);
        assert!(dj_seeks(&mut out).is_empty(), "no seeks while dragging");
        assert_eq!(model.dj.scrub_target(1), Some(0.75), "x tracks even off the row");
        model.finger_up(1, &mut out);
        assert_eq!(dj_seeks(&mut out), vec![(1, 0.75)]);
        assert_eq!(model.dj.scrub_target(1), None);
        assert_eq!(
            model.dj.shown_position(&model.status.dj, 1),
            0.75,
            "playhead holds the target until status catches up"
        );

        // An empty deck's waveform is inert.
        let wave = model.layout.dj_overview_rect(0);
        model.finger_down(2, wave.x + 10, wave.y + 10, &mut out);
        model.finger_up(2, &mut out);
        assert!(dj_seeks(&mut out).is_empty());
    }

    #[test]
    fn dj_double_tap_load_restarts_without_opening_the_picker() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Dj);
        model.status.dj.decks[0].loaded = true;
        let mut out = Outbox::new();
        let load = model.layout.dj_load_btn(0);
        let tap = |model: &mut NativeModel, out: &mut Outbox| {
            model.finger_down(1, load.x + 10, load.y + 10, out);
            model.finger_up(1, out);
        };
        tap(&mut model, &mut out);
        assert!(model.dj.picker.is_none(), "first tap waits out the window");
        tap(&mut model, &mut out);
        assert_eq!(dj_seeks(&mut out), vec![(0, 0.0)]);
        model.poll_dj_load(Instant::now() + Duration::from_secs(1));
        assert!(model.dj.picker.is_none(), "a double-tap never leaves the picker open");

        // A lone tap opens the picker once the window passes.
        tap(&mut model, &mut out);
        model.poll_dj_load(Instant::now());
        assert!(model.dj.picker.is_none());
        model.poll_dj_load(Instant::now() + Duration::from_secs(1));
        assert_eq!(model.dj.picker, Some(0));
        assert!(dj_seeks(&mut out).is_empty());
    }

    #[test]
    fn dj_load_on_an_empty_deck_opens_the_picker_at_once() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Dj);
        let mut out = Outbox::new();
        let load = model.layout.dj_load_btn(1);
        model.finger_down(1, load.x + 10, load.y + 10, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.dj.picker, Some(1));
    }

    fn picker_model(tracks: usize) -> NativeModel {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Dj);
        model.library.entries = (0..tracks)
            .map(|i| pidi_tracks::BrowseEntry {
                kind: pidi_tracks::BrowseKind::Track,
                path: PathBuf::from(format!("/music/t{i}.mp3")),
                name: format!("t{i}.mp3"),
                meta: None,
            })
            .collect();
        model.library.selected = 0;
        model.open_dj_picker_for_test(1);
        model
    }

    fn dj_loads(out: &mut Outbox) -> Vec<(u8, String)> {
        out.take()
            .into_iter()
            .filter_map(|r| match r {
                Request::DjLoad { deck, path, .. } => Some((deck, path)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn dj_picker_row_tap_selects_then_loads() {
        let mut model = picker_model(3);
        let mut out = Outbox::new();
        let row = model.layout.dj_browser().row(2);
        let mut tap = |model: &mut NativeModel| {
            model.finger_down(1, row.x + 10, row.y + 10, &mut out);
            model.finger_up(1, &mut out);
            dj_loads(&mut out)
        };
        assert!(tap(&mut model).is_empty(), "first tap only selects");
        assert_eq!(model.library.selected, 2);
        assert_eq!(tap(&mut model), vec![(1, "/music/t2.mp3".to_string())]);
        assert!(model.dj.picker.is_none(), "picker closes after a pick");
    }

    #[test]
    fn dj_picker_owns_the_pads_and_k1_until_it_closes() {
        let mut model = picker_model(20);
        let mut out = Outbox::new();
        model.tick(0.0, &mut out);
        assert!(
            out.take().iter().any(|r| matches!(r, Request::KnobMap { mode, .. } if mode == "dj_browse")),
            "open picker hands pads + K1 to the UI"
        );
        let pad = |note: u8| MidiNotice {
            kind: "note_on".into(),
            channel: DRUM_CHANNEL,
            note: Some(note),
            velocity: Some(100),
            control: None,
            value: None,
            controller: None,
        };
        let k1 = |value: u8| MidiNotice {
            kind: "control_change".into(),
            channel: 0,
            note: None,
            velocity: None,
            control: Some(70),
            value: Some(value as u16),
            controller: None,
        };
        let rows = model.layout.dj_browser().rows();
        // Pad 7 (note 42) is DOWN, pad 8 (43) PAGE DOWN, pad 5 (40) PAGE UP.
        model.on_midi_notice(&pad(42), &mut out);
        assert_eq!(model.library.selected, 1);
        model.on_midi_notice(&pad(43), &mut out);
        assert_eq!(model.library.selected, 1 + rows);
        model.on_midi_notice(&pad(40), &mut out);
        assert_eq!(model.library.selected, 1);
        // K1 (absolute on the MPK): the first value anchors, then two CC a row.
        for v in [64, 66, 68, 70] {
            model.on_midi_notice(&k1(v), &mut out);
        }
        assert_eq!(model.library.selected, 4);
        // On-screen pads relabel the same way: cell 4 (pad 1) is LOAD.
        let cell = model.layout.dj_pad_cell(4);
        model.finger_down(1, cell.x + 10, cell.y + 10, &mut out);
        model.finger_up(1, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::DjLoad { deck: 1, path, .. } if path == "/music/t4.mp3"
        )));
        assert!(
            !batch.iter().any(|r| matches!(r, Request::DjPad { .. })),
            "browse pads never reach the decks"
        );
        assert!(model.dj.picker.is_none());
        model.tick(0.0, &mut out);
        assert!(
            out.take().iter().any(|r| matches!(r, Request::KnobMap { mode, .. } if mode == "dj")),
            "closing restores the deck pads"
        );
        // Deck pads work again.
        model.finger_down(1, cell.x + 10, cell.y + 10, &mut out);
        model.finger_up(1, &mut out);
        assert!(out.take().iter().any(|r| matches!(r, Request::DjPad { .. })));
    }

    #[test]
    fn dj_picker_cancel_sort_and_deck_toggle() {
        let mut model = picker_model(5);
        let mut out = Outbox::new();
        let pad = |note: u8| MidiNotice {
            kind: "note_on".into(),
            channel: DRUM_CHANNEL,
            note: Some(note),
            velocity: Some(100),
            control: None,
            value: None,
            controller: None,
        };
        let toggle = model.layout.dj_browser().bar_button();
        model.finger_down(1, toggle.x + 10, toggle.y + 10, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.dj.picker, Some(0), "top-bar button swaps the target deck");
        model.on_midi_notice(&pad(38), &mut out); // pad 3: SORT
        assert!(model.status_line.starts_with("sort"));
        model.on_midi_notice(&pad(39), &mut out); // pad 4: CANCEL
        assert!(model.dj.picker.is_none());
        assert!(dj_loads(&mut out).is_empty());
    }

    #[test]
    fn browser_up_down_step_and_hold_pages() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Songs);
        model.song_files = (0..40)
            .map(|i| PathBuf::from(format!("/nowhere/song-{i:02}.mid")))
            .collect();
        model.song_selected = 0;
        let mut out = Outbox::new();
        let b = model.layout.song_browser();
        let rows = b.rows();
        let down = b.down();
        let up = b.up();
        model.finger_down(1, up.x + 10, up.y + 10, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.song_selected, 0, "clamps at the first song");
        for _ in 0..rows {
            model.finger_down(1, down.x + 10, down.y + 10, &mut out);
            model.finger_up(1, &mut out);
        }
        assert_eq!(model.song_selected, rows, "past the last row: next page, first row");
        model.finger_down(1, up.x + 10, up.y + 10, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.song_selected, rows - 1, "above the first row: previous page, last row");
        // Hold DOWN: one row now, then a page once the delay passes.
        model.finger_down(1, down.x + 10, down.y + 10, &mut out);
        assert_eq!(model.song_selected, rows);
        std::thread::sleep(crate::browser::HoldRepeat::DELAY + Duration::from_millis(20));
        model.tick(0.0, &mut out);
        assert_eq!(model.song_selected, 2 * rows);
        model.finger_up(1, &mut out);
        std::thread::sleep(crate::browser::HoldRepeat::REPEAT + Duration::from_millis(20));
        model.tick(0.0, &mut out);
        assert_eq!(model.song_selected, 2 * rows, "lifting stops the repeat");
        // Tapping a row selects that song.
        let row = b.row(3);
        model.finger_down(1, row.x + 10, row.y + 10, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.song_selected, 2 * rows + 3);
    }

    #[test]
    fn library_k1_steps_the_browser_and_frees_morph() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Library, &mut out);
        assert!(out.take().iter().any(|r| matches!(r, Request::KnobMap { mode, .. } if mode == "browse")));
        model.library.entries = (0..30)
            .map(|i| pidi_tracks::BrowseEntry {
                kind: pidi_tracks::BrowseKind::Track,
                path: PathBuf::from(format!("/music/t{i}.mp3")),
                name: format!("t{i}.mp3"),
                meta: None,
            })
            .collect();
        model.library.selected = 0;
        let k1 = |value: u8| MidiNotice {
            kind: "control_change".into(),
            channel: 0,
            note: None,
            velocity: None,
            control: Some(70),
            value: Some(value as u16),
            controller: None,
        };
        let rows = model.layout.library_browser().rows();
        assert!(rows >= 6, "LIBRARY shows {rows} rows");
        model.on_midi_notice(&k1(10), &mut out);
        model.on_midi_notice(&k1(10 + 2 * rows as u8), &mut out);
        assert_eq!(model.library.selected, rows, "K1 past the page edge flips the page");
        model.on_midi_notice(&k1(0), &mut out);
        assert_eq!(model.library.selected, 0, "clamps at the first track");
    }

    #[test]
    fn dj_slider_drag_follows_the_finger_and_double_tap_resets() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Dj);
        let mut out = Outbox::new();
        let track = model.layout.dj_slider(1); // A LEVEL
        model.finger_down(1, track.x + track.w / 4, track.y + 10, &mut out);
        // Leaving the row vertically keeps the drag.
        model.finger_move(1, track.x + track.w, track.y - 40, &mut out);
        model.finger_up(1, &mut out);
        let values: Vec<f32> = out
            .take()
            .into_iter()
            .filter_map(|r| match r {
                Request::DjParam { param, deck: 0, value } if param == "level" => Some(value),
                _ => None,
            })
            .collect();
        assert_eq!(values.len(), 2);
        assert!((values[0] - 0.25).abs() < 0.02 && values[1] > 0.99);
        let tempo = model.layout.dj_slider(3);
        model.finger_down(2, tempo.x + 4, tempo.y + 10, &mut out);
        model.finger_up(2, &mut out);
        model.finger_down(3, tempo.x + 4, tempo.y + 10, &mut out);
        model.finger_up(3, &mut out);
        assert!(out.take().iter().any(
            |r| matches!(r, Request::DjParam { param, value, .. } if param == "tempo" && *value == 0.5)
        ), "double-tap TEMPO returns to the native tempo");
    }

    #[test]
    fn dj_tempo_slider_moves_relative_to_the_synced_value() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Dj);
        model.status.dj.decks[0].loaded = true;
        model.status.dj.decks[0].synced = true;
        model.status.dj.decks[0].tempo_pct = 12.15;
        let mut out = Outbox::new();
        let track = model.layout.dj_slider(3); // A TEMPO
        // Touch far left of the synced thumb: nothing moves.
        model.finger_down(1, track.x + 10, track.y + 10, &mut out);
        assert!(
            !out.take().iter().any(|r| matches!(
                r,
                Request::DjParam { .. } | Request::DjTempoNudge { .. }
            )),
            "touching TEMPO never jumps it"
        );
        let step = track.w / 10;
        model.finger_move(1, track.x + 10 - step, track.y + 10, &mut out);
        model.finger_up(1, &mut out);
        let nudges: Vec<f32> = out
            .take()
            .into_iter()
            .filter_map(|r| match r {
                Request::DjTempoNudge { deck: 0, delta } => Some(delta),
                _ => None,
            })
            .collect();
        assert_eq!(nudges.len(), 1);
        assert!((nudges[0] + 0.1).abs() < 0.01, "{nudges:?}");
        let shown = model.dj.shown_slider(&model.status.dj, 3);
        let pct = (jambox_core::tempo_ratio_unclamped(shown as f64) - 1.0) * 100.0;
        let want = 12.15 + nudges[0] as f64 * 2.0 * jambox_core::DJ_TEMPO_RANGE as f64 * 100.0;
        assert!((pct - want).abs() < 0.05, "eases down from the synced value: {pct} vs {want}");
    }

    #[test]
    fn entering_fx_sends_punch_knob_map() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Fx, &mut out);
        let batch = out.take();
        assert!(
            batch
                .iter()
                .any(|r| matches!(r, Request::KnobMap { mode, .. } if mode == "punch")),
            "FX page should steal MPK knobs/pads for punch, got {batch:?}"
        );
        assert!(
            batch
                .iter()
                .any(|r| matches!(r, Request::PunchPads { armed: true, .. })),
            "entering FX must re-push pads→FX, got {batch:?}"
        );
    }

    #[test]
    fn fx_punch_ch1_keys_never_arm_even_on_pad_notes() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        model.punch_pads_fx = true;
        let mut out = Outbox::new();
        for note in [40u8, 36, 60] {
            model.on_midi_notice(
                &MidiNotice {
                    kind: "note_on".into(),
                    channel: 0,
                    note: Some(note),
                    velocity: Some(100),
                    control: None,
                    value: None,
                    controller: None,
                },
                &mut out,
            );
            assert!(
                !model.punch_armed.iter().any(|a| *a),
                "ch1 note {note} must not arm FX pads"
            );
            model.on_midi_notice(
                &MidiNotice {
                    kind: "note_off".into(),
                    channel: 0,
                    note: Some(note),
                    velocity: Some(0),
                    control: None,
                    value: None,
                    controller: None,
                },
                &mut out,
            );
        }
    }

    #[test]
    fn factory_ch10_pad_still_arms_fx_on_lab_mpk_profile() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        model.punch_pads_fx = true;
        let mut out = Outbox::new();
        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: 9,
                note: Some(40),
                velocity: Some(100),
                control: None,
                value: None,
                controller: None,
            },
            &mut out,
        );
        assert!(
            model.punch_armed[0],
            "factory ch10 pad hits must arm FX when PAD FX is on"
        );
    }

    #[test]
    fn pad_aftertouch_sets_punch_amount_when_enabled() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        model.punch_aftertouch = true;
        let mut out = Outbox::new();
        model.on_midi_notice(
            &punch_midi("poly_pressure", Some(40), None, None, Some(64)),
            &mut out,
        );
        assert!((model.punch_amount[0] - 64.0 / 127.0).abs() < 1e-5);
        assert!(
            out.take()
                .iter()
                .all(|r| !matches!(r, Request::PunchFx { .. })),
            "aftertouch on a disarmed pad only stores amount"
        );
    }

    #[test]
    fn pad_aftertouch_only_moves_that_pad() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        model.punch_aftertouch = true;
        model.punch_armed = [true; Layout::PUNCH_PAD_COUNT];
        model.punch_amount = [0.25; Layout::PUNCH_PAD_COUNT];
        let mut out = Outbox::new();
        // Pad 0 note 40, pad 1 note 41 (MPK Bank A top row).
        model.on_midi_notice(
            &punch_midi("poly_pressure", Some(41), None, None, Some(100)),
            &mut out,
        );
        assert!((model.punch_amount[1] - 100.0 / 127.0).abs() < 1e-5);
        assert!(
            (model.punch_amount[0] - 0.25).abs() < 1e-5,
            "other pads must keep their level"
        );
        assert!(
            model.punch_amount[2..]
                .iter()
                .all(|a| (*a - 0.25).abs() < 1e-5)
        );
        // Channel AT follows the last poly pad only — not every armed pad.
        model.on_midi_notice(
            &punch_midi("channel_pressure", None, None, None, Some(10)),
            &mut out,
        );
        assert!((model.punch_amount[1] - 10.0 / 127.0).abs() < 1e-5);
        assert!((model.punch_amount[0] - 0.25).abs() < 1e-5);
    }

    #[test]
    fn drums_mode_aftertouch_never_moves_fx_pad_level() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        model.punch_aftertouch = true;
        model.punch_pads_fx = false;
        model.punch_aftertouch_pad = Some(0);
        model.punch_amount[0] = 0.4;
        let mut out = Outbox::new();
        model.on_midi_notice(
            &punch_midi("poly_pressure", Some(40), None, None, Some(100)),
            &mut out,
        );
        model.on_midi_notice(
            &punch_midi("channel_pressure", None, None, None, Some(127)),
            &mut out,
        );
        assert!(
            (model.punch_amount[0] - 0.4).abs() < 1e-5,
            "DRUMS mode must ignore aftertouch for FX pad level"
        );
    }

    #[test]
    fn pad_aftertouch_ignored_by_default_on_fx() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        assert!(!model.punch_aftertouch);
        let mut out = Outbox::new();
        model.on_midi_notice(
            &punch_midi("poly_pressure", Some(40), None, None, Some(64)),
            &mut out,
        );
        assert!(
            model.punch_amount[0].abs() < 1e-5,
            "FX aftertouch opt-in is off by default"
        );
        assert!(
            out.take()
                .iter()
                .all(|r| !matches!(r, Request::PunchFx { .. }))
        );
    }

    #[test]
    fn smk_fader_moves_the_mix_live_slider() {
        let mut model = NativeModel::new();
        model.controller_profile = midi_core::ControllerProfile::smk_37_elite();
        let mut out = Outbox::new();
        model.on_midi_notice(
            &MidiNotice {
                kind: "control_change".into(),
                channel: 0,
                note: None,
                velocity: None,
                control: Some(20),
                value: Some(127),
                controller: Some("smk-37-elite".into()),
            },
            &mut out,
        );
        assert!((model.synth_params[2] - 1.0).abs() < 1e-5);
        assert!(
            out.take()
                .iter()
                .all(|r| !matches!(r, Request::Synth { .. })),
            "engine already applied the fader; UI must not double-send"
        );
    }

    #[test]
    fn punch_amounts_start_at_zero() {
        let model = NativeModel::new();
        assert!(
            model.punch_amount.iter().all(|a| *a == 0.0),
            "fresh punch pads must match parked MPK knobs"
        );
    }

    #[test]
    fn punch_grab_hold_commits_and_tap_unlocks() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        let mut out = Outbox::new();
        let lock = model.layout.punch_lock();
        model.finger_down(1, lock.x + 8, lock.y + 8, &mut out);
        assert!(model.punch_grabbing);
        assert!(!model.punch_locked);
        assert!(
            out.take()
                .iter()
                .any(|r| matches!(r, Request::PunchGrab { active: true, .. })),
            "press must start punch_grab"
        );
        model.finger_up(1, &mut out);
        assert!(!model.punch_grabbing);
        assert!(model.punch_locked);
        assert!(
            out.take()
                .iter()
                .any(|r| matches!(r, Request::PunchGrab { active: false, .. })),
            "release must commit punch_grab"
        );
        // Tap while locked unlocks.
        model.finger_down(2, lock.x + 8, lock.y + 8, &mut out);
        assert!(!model.punch_locked);
        assert!(
            out.take()
                .iter()
                .any(|r| matches!(r, Request::PunchLock { locked: false, .. })),
            "tap GRAB while locked must unlock"
        );
        model.finger_up(2, &mut out);
        assert!(!model.punch_locked);
        assert!(!model.punch_grabbing);
        // Re-grab then CLEAR unlocks.
        model.finger_down(3, lock.x + 8, lock.y + 8, &mut out);
        model.finger_up(3, &mut out);
        assert!(model.punch_locked);
        out.take();
        let clear = model.layout.punch_clear();
        model.finger_down(4, clear.x + 8, clear.y + 8, &mut out);
        model.finger_up(4, &mut out);
        assert!(!model.punch_locked);
        assert!(
            out.take()
                .iter()
                .any(|r| matches!(r, Request::PunchLock { locked: false, .. })),
            "CLEAR must unlock"
        );
    }

    #[test]
    fn punch_prio_picker_opens_selects_and_sends() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        assert_eq!(
            model.punch_buffer_prio,
            jambox_core::PunchBufferPrio::TapeRptDrop
        );
        let mut out = Outbox::new();
        let prio = model.layout.punch_prio();
        model.fx_settings_open = true;
        model.finger_down(1, prio.x + 8, prio.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.settings_picker, Some(SettingsPicker::PunchPrio));
        // ALL index 1 = Engage
        let grid = model
            .layout
            .settings_picker_grid(model.settings_picker_count(SettingsPicker::PunchPrio));
        let cell = grid.cell_rect(1, 0);
        model.finger_down(2, cell.x + 4, cell.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(
            model.punch_buffer_prio,
            jambox_core::PunchBufferPrio::Engage
        );
        assert!(
            out.take()
                .iter()
                .any(|r| matches!(r, Request::PunchBufferPrio { mode: 4 })),
            "PRIO must send punch_buffer_prio"
        );
    }

    #[test]
    fn punch_rpt_grid_source_and_fx_target_cycle() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Fx);
        model.fx_settings_open = true;

        let rpt = model.layout.punch_rpt_mode();
        model.finger_down(1, rpt.x + 8, rpt.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.settings_picker.is_none());
        assert_eq!(model.punch_rpt_mode, jambox_core::PunchRptMode::Hold);
        assert!(out
            .take()
            .iter()
            .any(|r| matches!(r, Request::PunchRptMode { mode: 1 })));

        let grid = model.layout.punch_grid_mode();
        model.finger_down(2, grid.x + 8, grid.y + 8, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(model.punch_grid_mode, jambox_core::PunchGridMode::Smooth);
        assert!(out
            .take()
            .iter()
            .any(|r| matches!(r, Request::PunchGrid { mode: 1 })));

        model.fx_settings_open = false;
        let source = model.layout.punch_source();
        model.finger_down(3, source.x + 8, source.y + 8, &mut out);
        model.finger_up(3, &mut out);
        assert_eq!(model.punch_source, jambox_core::PunchSource::Drums.as_u8());

        model.set_mode(UiMode::Effects);
        let target = model.layout.settings_fx_target;
        model.finger_down(4, target.x + 8, target.y + 8, &mut out);
        model.finger_up(4, &mut out);
        assert_eq!(model.fx_target, FxEditTarget::Voice);
        model.finger_down(5, target.x + 8, target.y + 8, &mut out);
        model.finger_up(5, &mut out);
        assert_eq!(model.fx_target, FxEditTarget::DrumGroup);
    }

    #[test]
    fn pads_channel_and_arp_pickers_select() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Pads);
        model.pads_edit = true;
        model.show_pads_edit_chrome();
        let ch = model.layout.pads_channel;
        model.finger_down(1, ch.x + 4, ch.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.settings_picker, Some(SettingsPicker::PadsChannel));
        model.apply_settings_picker(5, &mut out); // CH5
        assert_eq!(model.phrases[model.pads_selected.min(15)].out_channel, 4);
        model.close_settings_picker();

        model.set_mode(UiMode::Arp);
        let div = model.layout.arp_tool(2);
        model.finger_down(2, div.x + 4, div.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(model.settings_picker, Some(SettingsPicker::ArpDivision));
        model.apply_settings_picker(0, &mut out);
        assert_eq!(model.arp.division, jambox_core::ArpDivision::Quarter);
        model.close_settings_picker();

        let gate = model.layout.arp_tool(6);
        model.finger_down(3, gate.x + 4, gate.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert_eq!(model.settings_picker, Some(SettingsPicker::ArpGate));
        model.apply_settings_picker(0, &mut out);
        assert_eq!(model.arp.gate, 50);
        model.close_settings_picker();

        let arp_out = model.layout.arp_tool(7);
        // Default ARP out is Both → cycle to Local.
        assert_eq!(model.arp.out, OutMode::Both);
        model.finger_down(4, arp_out.x + 4, arp_out.y + 4, &mut out);
        model.finger_up(4, &mut out);
        assert!(model.settings_picker.is_none());
        assert_eq!(model.arp.out, OutMode::Local);
    }

    #[test]
    fn pads_chords_song_out_and_qnt_cycle() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();

        model.set_mode(UiMode::Pads);
        model.hide_pads_edit_chrome();
        let pads_out = model.layout.pads_out;
        assert!(pads_out.w > 0);
        // Default pads out is Both → Local.
        assert_eq!(model.pads_out, OutMode::Both);
        model.finger_down(1, pads_out.x + 4, pads_out.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.settings_picker.is_none());
        assert_eq!(model.pads_out, OutMode::Local);
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::EmitMode { target, mode } if target == "clips" && mode == "local"
        )));

        let qnt = model.layout.pads_qnt;
        // Default Bar → Beat → Off.
        assert_eq!(model.clip_quantize, ClipQuantize::Bar);
        model.finger_down(2, qnt.x + 4, qnt.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(model.clip_quantize, ClipQuantize::Beat);
        model.finger_down(2, qnt.x + 4, qnt.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(model.clip_quantize, ClipQuantize::Off);

        model.set_mode(UiMode::Chords);
        let chords_out = model.layout.chords_tool(0);
        // Default Both → Local → Usb.
        assert_eq!(model.chords_out, OutMode::Both);
        model.finger_down(3, chords_out.x + 4, chords_out.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert_eq!(model.chords_out, OutMode::Local);
        model.finger_down(3, chords_out.x + 4, chords_out.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert_eq!(model.chords_out, OutMode::Usb);

        model.set_mode(UiMode::Songs);
        let song_out = model.layout.song_out;
        assert_eq!(model.song_out, OutMode::Both);
        model.finger_down(4, song_out.x + 4, song_out.y + 4, &mut out);
        model.finger_up(4, &mut out);
        assert_eq!(model.song_out, OutMode::Local);
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::EmitMode { target, mode } if target == "clips" && mode == "local"
        )));

        // KAOSS OUT stays an inline 3-way row in settings (≤3 → not SettingsPicker).
        assert_eq!(model.kaoss_out, OutMode::Local);
        assert_eq!(model.kaoss_out.cycle(), OutMode::Usb);
        assert_eq!(model.kaoss_out.cycle().cycle(), OutMode::Both);
        model.kaoss_out = OutMode::Both;
        out.emit_mode("kaoss", model.kaoss_out.wire());
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::EmitMode { target, mode } if target == "kaoss" && mode == "both"
        )));
    }

    #[test]
    fn fx_settings_aftertouch_toggles() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        model.fx_settings_open = true;
        assert!(!model.punch_aftertouch);
        let mut out = Outbox::new();
        let after = model.layout.punch_aftertouch();
        model.finger_down(1, after.x + 8, after.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.punch_aftertouch);
        model.finger_down(1, after.x + 8, after.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert!(!model.punch_aftertouch);
    }

    #[test]
    fn fx_settings_dry_toggles_and_sends() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        model.fx_settings_open = true;
        assert!(!model.punch_dry);
        let mut out = Outbox::new();
        let dry = model.layout.punch_dry();
        model.finger_down(1, dry.x + 8, dry.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.punch_dry);
        assert!(
            out.take()
                .iter()
                .any(|r| matches!(r, Request::PunchDry { enabled: true })),
            "DRY on must send punch_dry"
        );
        model.finger_down(1, dry.x + 8, dry.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert!(!model.punch_dry);
        assert!(
            out.take()
                .iter()
                .any(|r| matches!(r, Request::PunchDry { enabled: false })),
            "DRY off must send punch_dry"
        );
        assert!(!model.capture_session().punch_dry);
        model.punch_dry = true;
        assert!(model.capture_session().punch_dry);
    }

    #[test]
    fn mpk_knob_sets_punch_amount_while_disarmed() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        let mut out = Outbox::new();
        model.on_midi_notice(
            &punch_midi("control_change", None, None, Some(70), Some(127)),
            &mut out,
        );
        assert!(!model.punch_armed[0]);
        assert!((model.punch_amount[0] - 1.0).abs() < 1e-5);
        assert!(
            out.take()
                .iter()
                .all(|r| !matches!(r, Request::PunchFx { .. })),
            "disarmed knob must only store the amount"
        );
    }

    #[test]
    fn smk_relative_knob_nudges_punch_amount() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        model.controller_profile = midi_core::ControllerProfile::smk_37_elite();
        model.punch_amount[0] = 0.5;
        let mut out = Outbox::new();
        model.on_midi_notice(
            &MidiNotice {
                kind: "control_change".into(),
                channel: 0,
                note: None,
                velocity: None,
                control: Some(48),
                value: Some(1),
                controller: Some("smk-37-elite".into()),
            },
            &mut out,
        );
        assert!(
            (model.punch_amount[0] - (0.5 + 1.0 / 64.0)).abs() < 1e-5,
            "clockwise tick should nudge, not jump; got {}",
            model.punch_amount[0]
        );
        model.on_midi_notice(
            &MidiNotice {
                kind: "control_change".into(),
                channel: 0,
                note: None,
                velocity: None,
                control: Some(48),
                value: Some(127),
                controller: Some("smk-37-elite".into()),
            },
            &mut out,
        );
        assert!(
            (model.punch_amount[0] - 0.5).abs() < 1e-5,
            "counterclockwise tick should return to last; got {}",
            model.punch_amount[0]
        );
        model.punch_amount[0] = 0.0;
        model.on_midi_notice(
            &MidiNotice {
                kind: "control_change".into(),
                channel: 0,
                note: None,
                velocity: None,
                control: Some(48),
                value: Some(127),
                controller: Some("smk-37-elite".into()),
            },
            &mut out,
        );
        assert!(
            model.punch_amount[0].abs() < 1e-5,
            "a −1 tick from zero must stay parked, not jump to 1.0; got {}",
            model.punch_amount[0]
        );
        assert!(
            out.take()
                .iter()
                .all(|r| !matches!(r, Request::PunchFx { .. })),
            "disarmed encoder must only store the amount"
        );
    }

    #[test]
    fn smk_pad_toggles_punch_arm_on_note_36() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        model.controller_profile = midi_core::ControllerProfile::smk_37_elite();
        let mut out = Outbox::new();
        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: midi_core::WIRE_PAD_CHANNEL,
                note: Some(36),
                velocity: Some(100),
                control: None,
                value: None,
                controller: Some("smk-37-elite".into()),
            },
            &mut out,
        );
        assert!(
            model.punch_armed[0],
            "Elite top-left pad is note 36, not the MPK row-swap"
        );
        assert!(
            !model.punch_armed[4],
            "MPK Bank A bottom-left must stay off"
        );
    }

    #[test]
    fn pads_play_ch10_toggles_phrase_ch1_ignored() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Pads);
        model.phrases[0] = pad_with_one_note();
        let mut out = Outbox::new();
        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: 0,
                note: Some(model.controller_profile.note_for_phrase_cell(0)),
                velocity: Some(100),
                control: None,
                value: None,
                controller: None,
            },
            &mut out,
        );
        assert!(
            !model.phrase_playing[0],
            "ch1 must not launch phrase cell A1"
        );
        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: midi_core::WIRE_PAD_CHANNEL,
                note: Some(model.controller_profile.note_for_phrase_cell(0)),
                velocity: Some(100),
                control: None,
                value: None,
                controller: None,
            },
            &mut out,
        );
        assert!(model.phrase_playing[0], "wire ch10 must launch phrase A1");
        assert!(
            out.take()
                .iter()
                .any(|r| matches!(r, Request::ClipLaunch { slot: 0, .. })),
        );
    }

    #[test]
    fn drums_kit_focus_only_follows_ch10() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        model.kit_selected = 0;
        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: 0,
                note: Some(model.controller_profile.note_for_phrase_cell(4)),
                velocity: Some(110),
                control: None,
                value: None,
                controller: None,
            },
            &mut Outbox::new(),
        );
        assert_eq!(model.kit_selected, 0, "ch1 must not move kit selection");
        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: DRUM_CHANNEL,
                note: Some(36),
                velocity: Some(110),
                control: None,
                value: None,
                controller: None,
            },
            &mut Outbox::new(),
        );
        assert_ne!(
            model.kit_selected, 0,
            "wire ch10 kick should focus its kit pad"
        );
    }

    #[test]
    fn mpk_pad_toggles_punch_arm() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        let stored = model.punch_amount[0];
        let mut out = Outbox::new();
        model.on_midi_notice(
            &punch_midi("note_on", Some(40), Some(100), None, None),
            &mut out,
        );
        let on = out.take();
        assert!(model.punch_armed[0]);
        assert!(
            on.iter().any(|r| matches!(
                r,
                Request::PunchFx { slot: 0, amount, .. } if (*amount - stored).abs() < 1e-5
            )),
            "Bank A pad 1 should arm RPT, got {on:?}"
        );
        model.on_midi_notice(
            &punch_midi("note_off", Some(40), Some(0), None, None),
            &mut out,
        );
        assert!(out.take().is_empty());
        assert!(model.punch_armed[0]);
        model.on_midi_notice(
            &punch_midi("note_on", Some(40), Some(90), None, None),
            &mut out,
        );
        assert!(!model.punch_armed[0]);
        assert!(out
            .take()
            .iter()
            .any(|r| matches!(r, Request::PunchFx { slot: 0, amount, .. } if *amount == 0.0)));
    }

    #[test]
    fn leaving_fx_resets_pads_to_fx_and_pushes_engine() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        model.punch_pads_fx = false;
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Synth, &mut out);
        assert!(
            model.punch_pads_fx,
            "pads→kit is FX-only; leaving FX must restore pads→FX"
        );
        assert!(
            out.take()
                .iter()
                .any(|r| matches!(r, Request::PunchPads { armed: true, .. })),
        );
    }

    #[test]
    fn pad_fx_drums_toggle_round_trips_label_and_send_path() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Fx, &mut out);
        out.take();
        assert!(model.punch_pads_fx);

        let pads = model.layout.punch_pads();
        model.finger_down(1, pads.x + 8, pads.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert!(
            !model.punch_pads_fx,
            "first tap must flip the button to DRUMS"
        );
        let batch = out.take();
        assert!(
            batch
                .iter()
                .any(|r| matches!(r, Request::PunchPads { armed: false, .. })),
            "first tap must push pads→kit, got {batch:?}"
        );
        model.on_midi_notice(
            &punch_midi("note_on", Some(40), Some(100), None, None),
            &mut out,
        );
        assert!(
            !model.punch_armed[0],
            "DRUMS mode must not arm punch from pad hits"
        );
        out.take();

        model.finger_down(2, pads.x + 8, pads.y + 8, &mut out);
        model.finger_up(2, &mut out);
        assert!(
            model.punch_pads_fx,
            "second tap must restore the PAD FX label"
        );
        let batch = out.take();
        assert!(
            batch
                .iter()
                .any(|r| matches!(r, Request::KnobMap { mode, .. } if mode == "punch")),
            "re-enable must re-assert MODE_PUNCH, got {batch:?}"
        );
        assert!(
            batch
                .iter()
                .any(|r| matches!(r, Request::PunchPads { armed: true, .. })),
            "second tap must push pads→FX, got {batch:?}"
        );
        model.on_midi_notice(
            &punch_midi("note_on", Some(40), Some(100), None, None),
            &mut out,
        );
        assert!(
            model.punch_armed[0],
            "after toggle back to PAD FX, pad hits must arm punch again"
        );
    }

    #[test]
    fn reconnect_while_on_fx_restores_punch_knob_map_and_pads_flag() {
        let mut model = NativeModel::new();
        model.connected = false;
        model.set_mode(UiMode::Fx);
        model.punch_pads_fx = true;
        let mut out = Outbox::new();
        model.note_engine_link(true, &mut out);
        let batch = out.take();
        assert!(
            batch
                .iter()
                .any(|r| matches!(r, Request::KnobMap { mode, .. } if mode == "punch")),
            "reconnect on FX must re-enter MODE_PUNCH, got {batch:?}"
        );
        assert!(
            batch
                .iter()
                .any(|r| matches!(r, Request::PunchPads { armed: true, .. })),
            "reconnect must re-push pads→FX, got {batch:?}"
        );
    }

    #[test]
    fn punch_midi_ignores_non_pad_channel() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        let mut out = Outbox::new();
        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: 0,
                note: Some(40),
                velocity: Some(100),
                control: None,
                value: None,
                controller: None,
            },
            &mut out,
        );
        assert!(!model.punch_armed[0], "ch1 must not arm punch pad 40");
        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: 2,
                note: Some(40),
                velocity: Some(100),
                control: None,
                value: None,
                controller: None,
            },
            &mut out,
        );
        assert!(!model.punch_armed[0]);
        assert!(
            out.take()
                .iter()
                .all(|r| !matches!(r, Request::PunchFx { .. })),
            "non-pad channel must not toggle punch"
        );
        model.on_midi_notice(
            &MidiNotice {
                kind: "control_change".into(),
                channel: 0,
                note: None,
                velocity: None,
                control: Some(70),
                value: Some(127),
                controller: None,
            },
            &mut out,
        );
        assert!(
            (model.punch_amount[0] - 1.0).abs() < 1e-5,
            "knobs on the keys channel must still set punch depth"
        );
    }

    #[test]
    fn mpk_punch_controls_stay_off_keys_page() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Synth);
        let stored = model.punch_amount[0];
        let mut out = Outbox::new();
        model.on_midi_notice(
            &punch_midi("control_change", None, None, Some(70), Some(127)),
            &mut out,
        );
        model.on_midi_notice(
            &punch_midi("note_on", Some(40), Some(100), None, None),
            &mut out,
        );
        assert!(!model.punch_armed[0]);
        assert!((model.punch_amount[0] - stored).abs() < 1e-5);
        assert!(out
            .take()
            .iter()
            .all(|r| !matches!(r, Request::PunchFx { .. })));
    }

    #[test]
    fn env_sliders_push_global_adsr() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Env);
        let mut out = Outbox::new();
        // Sustain near bottom → low sustain_level.
        let sus = model.layout.env_slider(2);
        model.finger_down(1, sus.x + 8, sus.y + sus.h - 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "sustain_level" && *value < 0.15
            )),
            "expected sustain_level, got {batch:?}"
        );
        assert!(model.env_sustain < 0.15);
        // Decay near top.
        let dec = model.layout.env_slider(1);
        model.finger_down(2, dec.x + 8, dec.y + 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "decay" && *value > 0.85
            )),
            "expected decay, got {batch:?}"
        );
        assert!(model.env_decay > 0.85);
        let saved = model.capture_session();
        assert!((saved.env_decay - model.env_decay).abs() < 1e-5);
        assert!((saved.env_sustain - model.env_sustain).abs() < 1e-5);
        assert!(model.home_tile_order.contains(&UiMode::Env));
    }

    #[test]
    fn mix_live_sends_keys_level() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Mix);
        let mut out = Outbox::new();
        let track = model.layout.mix_bus_slider(Layout::MIX_LIVE);
        model.finger_down(1, track.x + 8, track.y + 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "level" && *value > 0.9
            )),
            "expected LIVE level, got {batch:?}"
        );
        assert!(model.synth_params[2] > 0.9);
    }

    #[test]
    fn mix_kit_sends_drum_level() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Mix);
        let mut out = Outbox::new();
        let track = model.layout.mix_bus_slider(Layout::MIX_KIT);
        model.finger_down(1, track.x + 8, track.y + track.h - 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "drum_level" && *value < 0.1
            )),
            "expected KIT drum_level, got {batch:?}"
        );
        assert!(model.drum_level < 0.1);
    }

    #[test]
    fn mix_mic_sends_input_level() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Mix);
        let mut out = Outbox::new();
        let track = model.layout.mix_bus_slider(Layout::MIX_MIC);
        model.finger_down(1, track.x + 8, track.y + 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "input_level" && *value > 0.9
            )),
            "expected MIX MIC input_level, got {batch:?}"
        );
        assert!(model.input_level > 0.9);
    }

    #[test]
    fn mix_seq_sends_clip_gain_on_seq_slot() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Mix);
        let mut out = Outbox::new();
        let track = model.layout.mix_bus_slider(Layout::MIX_SEQ);
        model.finger_down(1, track.x + 8, track.y + 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::ClipGain { slot, value }
                    if *slot == SEQ_CLIP_SLOT && *value > 1.8
            )),
            "expected SEQ clip_gain, got {batch:?}"
        );
        assert!(model.seq_level > 1.8);
    }

    #[test]
    fn mix_seq_drum_sends_clip_gain_on_drum_slot() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Mix);
        let mut out = Outbox::new();
        let track = model.layout.mix_bus_slider(Layout::MIX_SEQ_DRUM);
        model.finger_down(1, track.x + 8, track.y + 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::ClipGain { slot, value }
                    if *slot == SEQ_DRUM_MIX_SLOT && *value > 1.8
            )),
            "expected SEQ DRM clip_gain, got {batch:?}"
        );
        assert!(model.seq_drum_level > 1.8);
    }

    #[test]
    fn mix_seq_kaoss_sends_clip_gain_on_kaoss_slot() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Mix);
        let mut out = Outbox::new();
        let track = model.layout.mix_bus_slider(Layout::MIX_SEQ_KAOSS);
        model.finger_down(1, track.x + 8, track.y + 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::ClipGain { slot, value }
                    if *slot == SEQ_KAOSS_MIX_SLOT && *value > 1.8
            )),
            "expected SEQ KSS clip_gain, got {batch:?}"
        );
        assert!(model.seq_kaoss_level > 1.8);
    }

    #[test]
    fn mix_pad_sends_clip_gain_without_reloading() {
        let dir = std::env::temp_dir().join(format!("pidi-mix-pad-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::env::set_var("PIDI_PHRASES_DIR", &dir);
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Mix);
        model.phrases[0] = phrases::PhrasePad {
            empty: false,
            length_ticks: 1920,
            events: vec![WireClipEvent {
                tick: 0,
                on: true,
                channel: 0,
                note: 60,
                velocity: 100,
                ..Default::default()
            }],
            gain: 1.0,
            ..phrases::PhrasePad::default()
        };
        model.phrases[0].empty = false;
        let mut out = Outbox::new();
        let cell = model.layout.mix_pad_cell(0);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::ClipGain { slot: 0, value } if *value > 1.5
            )),
            "expected pad clip_gain, got {batch:?}"
        );
        assert!(
            batch.iter().all(|r| !matches!(r, Request::ClipLoad { .. })),
            "MIX must not rewrite clip events: {batch:?}"
        );
        assert!(model.phrases[0].gain > 1.5);
        assert_eq!(model.phrases[0].events[0].velocity, 100);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pads_vol_sends_clip_gain_not_clip_load() {
        let dir = std::env::temp_dir().join(format!("pidi-mix-vol-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::env::set_var("PIDI_PHRASES_DIR", &dir);
        let mut model = NativeModel::new();
        model.pads_edit = true;
        model.pads_selected = 0;
        model.phrases[0] = phrases::PhrasePad {
            empty: false,
            length_ticks: 1920,
            events: vec![WireClipEvent {
                tick: 0,
                on: true,
                channel: 0,
                note: 60,
                velocity: 80,
                ..Default::default()
            }],
            gain: 1.0,
            ..phrases::PhrasePad::default()
        };
        model.phrases[0].empty = false;
        let mut out = Outbox::new();
        model.nudge_pad_gain(phrases::PHRASE_GAIN_STEP, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::ClipGain { slot: 0, value } if (*value - 1.1).abs() < 1e-4
            )),
            "expected clip_gain 1.1, got {batch:?}"
        );
        assert!(
            batch.iter().all(|r| !matches!(r, Request::ClipLoad { .. })),
            "V+/- must not rewrite clip events: {batch:?}"
        );
        assert_eq!(model.phrases[0].events[0].velocity, 80);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_no_longer_hosts_fx_sliders() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Settings);
        let mut out = Outbox::new();
        let track = model.layout.settings_fx_slider(0);
        model.finger_down(1, track.x + 8, track.y + 8, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().all(|r| !matches!(r, Request::Fx { .. })),
            "Settings must not own FX sliders: {batch:?}"
        );
    }

    #[test]
    fn wifi_settings_opens_panel() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Settings);
        // Avoid auto-scan thread in the unit test.
        model.wifi_networks.push(crate::wifi::WifiNetwork {
            ssid: "TestNet".into(),
            signal: 70,
            security: "WPA2".into(),
            in_use: false,
        });
        let mut out = Outbox::new();
        let btn = model.layout.settings_wifi;
        model.finger_down(1, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.wifi_panel_open);
        let row = model.layout.wifi_row(0);
        model.finger_down(2, row.x + 4, row.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!(
            model.wifi_kb_open,
            "secured net should open password keyboard"
        );
        assert_eq!(model.wifi_kb_ssid, "TestNet");
    }

    fn wifi_kb_key_rect(model: &NativeModel, want: &str) -> crate::layout::Rect {
        let rows = if model.wifi_kb_sym {
            crate::wifi::keyboard_sym_rows()
        } else {
            crate::wifi::keyboard_abc_rows(model.wifi_kb_shift)
        };
        for (ri, row) in rows.iter().enumerate() {
            let mut col = 0i32;
            for (_label, action, span) in row {
                if *action == want {
                    return model.layout.wifi_kb_key(ri, col, *span);
                }
                col += i32::from(*span);
            }
        }
        panic!("missing keyboard action {want}");
    }

    fn tap_wifi_key(model: &mut NativeModel, out: &mut Outbox, id: i32, action: &str) {
        let key = wifi_kb_key_rect(model, action);
        model.finger_down(id, key.x + 4, key.y + 4, out);
        model.finger_up(id, out);
    }

    #[test]
    fn wifi_keyboard_plus_inserts_and_del_backspaces() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Settings);
        model.wifi_networks.push(crate::wifi::WifiNetwork {
            ssid: "TestNet".into(),
            signal: 70,
            security: "WPA2".into(),
            in_use: false,
        });
        let mut out = Outbox::new();
        let btn = model.layout.settings_wifi;
        model.finger_down(1, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        let row = model.layout.wifi_row(0);
        model.finger_down(2, row.x + 4, row.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!(model.wifi_kb_open);

        tap_wifi_key(&mut model, &mut out, 3, "a");
        tap_wifi_key(&mut model, &mut out, 4, "b");
        assert_eq!(model.wifi_kb_text, "ab");

        tap_wifi_key(&mut model, &mut out, 5, "back");
        assert_eq!(model.wifi_kb_text, "a", "DEL must delete, not insert '+'");

        tap_wifi_key(&mut model, &mut out, 6, "sym");
        tap_wifi_key(&mut model, &mut out, 7, "+");
        assert_eq!(model.wifi_kb_text, "a+");
        tap_wifi_key(&mut model, &mut out, 8, "back");
        assert_eq!(model.wifi_kb_text, "a");
    }

    #[test]
    fn synth_knobs_move_the_on_screen_sliders() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Synth);
        model.on_midi_notice(
            &MidiNotice {
                kind: "cc".into(),
                channel: 0,
                note: None,
                velocity: None,
                control: Some(70),
                value: Some(127),
                controller: None,
            },
            &mut out,
        );
        assert!((model.synth_params[0] - 1.0).abs() < 0.01);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Synth { param, value, .. } if param == "morph" && *value > 0.99
        )));
        model.on_midi_notice(
            &MidiNotice {
                kind: "cc".into(),
                channel: 0,
                note: None,
                velocity: None,
                control: Some(1),
                value: Some(100),
                controller: None,
            },
            &mut out,
        );
        assert!(
            (model.synth_params[0] - 1.0).abs() < 0.01,
            "CC1 is the joystick"
        );
        model.on_midi_notice(
            &MidiNotice {
                kind: "cc".into(),
                channel: 0,
                note: None,
                velocity: None,
                control: Some(74),
                value: Some(64),
                controller: None,
            },
            &mut out,
        );
        assert!((model.synth_width - 64.0 / 127.0).abs() < 0.02);
    }

    fn knob_cc(model: &mut NativeModel, out: &mut Outbox, control: u8, value: u8) {
        model.on_midi_notice(
            &MidiNotice {
                kind: "cc".into(),
                channel: 0,
                note: None,
                velocity: None,
                control: Some(control),
                value: Some(value as u16),
                controller: None,
            },
            out,
        );
    }

    /// `(index, unit)` of every `space_param` in a batch.
    fn space_params_sent(batch: &[Request]) -> Vec<(usize, f32)> {
        batch
            .iter()
            .filter_map(|r| match r {
                Request::Synth { param, value, .. } if param == "space_param" => {
                    Some(jambox_core::unpack_space_param(*value))
                }
                _ => None,
            })
            .collect()
    }

    fn sends_synth(batch: &[Request], name: &str) -> Option<f32> {
        batch.iter().rev().find_map(|r| match r {
            Request::Synth { param, value, .. } if param == name => Some(*value),
            _ => None,
        })
    }

    #[test]
    fn space_rows_are_spatial_controls_only() {
        assert_eq!(Layout::SPACE_SLIDER_COUNT, 8);
        assert_eq!(
            jambox_core::SPACE_SLIDER_LABELS,
            ["AZIM", "ELEV", "DIST", "RANGE", "ROOM", "SPREAD", "DOPPLER", "LEVEL"]
        );
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Space, &mut out);
        let batch = out.take();
        assert_eq!(sends_synth(&batch, "space_enable"), Some(1.0));
        assert!(batch
            .iter()
            .any(|r| matches!(r, Request::KnobMap { mode, .. } if mode == "space")));
        for timbre in ["morph", "tone", "attack"] {
            assert!(
                sends_synth(&batch, timbre).is_none(),
                "3D SPACE must not send {timbre}"
            );
        }
        let sent = space_params_sent(&batch);
        for index in 0..jambox_core::SPACE_PARAM_COUNT {
            let (_, unit) = sent
                .iter()
                .find(|(i, _)| *i == index)
                .copied()
                .unwrap_or_else(|| panic!("entering 3D SPACE must push param {index}"));
            assert!((unit - model.space.get(index)).abs() < 1e-3);
        }
        assert_eq!(sends_synth(&batch, "level"), Some(model.synth_params[2]));
    }

    #[test]
    fn space_knobs_follow_the_slider_rows() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Space, &mut out);
        out.take();
        for k in 0..Layout::SPACE_SLIDER_COUNT {
            let raw = 20 + 12 * k as u8;
            let want = raw as f32 / 127.0;
            knob_cc(&mut model, &mut out, 70 + k as u8, raw);
            let label = jambox_core::SPACE_SLIDER_LABELS[k];
            assert!(
                (model.space_slider_value(k) - want).abs() < 0.01,
                "K{} must move the {label} row",
                k + 1
            );
            let batch = out.take();
            if k == jambox_core::SPACE_UI_LEVEL {
                let level = sends_synth(&batch, "level").expect("LEVEL sends level");
                assert!((level - want).abs() < 0.01);
                assert!(space_params_sent(&batch).is_empty());
            } else {
                let sent = space_params_sent(&batch);
                assert_eq!(sent.len(), 1, "K{} sends one space_param", k + 1);
                assert_eq!(sent[0].0, k, "K{} must reach engine param {label}", k + 1);
                assert!(
                    (sent[0].1 - want).abs() < 0.01,
                    "{label}: {} vs {want}",
                    sent[0].1
                );
            }
            assert!(
                model.status_line.starts_with(label),
                "{}",
                model.status_line
            );
        }
    }

    #[test]
    fn space_pad_places_the_source_round_the_head() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Space, &mut out);
        out.take();
        let (cx, cy, r) = model.layout.space_pad_circle();
        let cases = [
            (cx + r * 9 / 10, cy, "R 90"),
            (cx - r * 9 / 10, cy, "L 90"),
            (cx, cy - r * 9 / 10, "FRONT"),
            (cx, cy + r * 9 / 10, "BACK"),
        ];
        for (id, (px, py, want)) in cases.into_iter().enumerate() {
            model.finger_down(id as i32 + 1, px, py, &mut out);
            model.finger_up(id as i32 + 1, &mut out);
            assert_eq!(model.space.value_text(jambox_core::SPACE_UI_AZIM), want);
            let sent = space_params_sent(&out.take());
            let azim = model.space.azim;
            assert!(sent
                .iter()
                .any(|(i, u)| *i == jambox_core::SPACE_UI_AZIM && (*u - azim).abs() < 1e-3));
            assert!(sent.iter().any(|(i, _)| *i == jambox_core::SPACE_UI_DIST));
        }
        // The rim is the RANGE edge; the head is the nearest distance.
        model.finger_down(9, cx + r, cy, &mut out);
        model.finger_up(9, &mut out);
        assert!(model.space.dist > 0.99);
        model.finger_down(9, cx + 2, cy, &mut out);
        model.finger_up(9, &mut out);
        assert!(model.space.dist < 0.01);
        assert_eq!(
            model.space.value_text(jambox_core::SPACE_UI_AZIM),
            "R 90",
            "a touch on the head keeps the last direction"
        );
    }

    #[test]
    fn space_double_tap_resets_a_row() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Space, &mut out);
        let row = model.layout.space_slider(jambox_core::SPACE_UI_ROOM);
        let (x, y) = (row.x + row.w - 4, row.y + row.h / 2);
        model.finger_down(1, x, y, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.space.room > 0.95);
        model.finger_down(2, x, y, &mut out);
        model.finger_up(2, &mut out);
        let default = jambox_core::SpaceParams::default().room;
        assert!((model.space.room - default).abs() < 1e-6);
    }

    #[test]
    fn space_layout_rows_and_pad_do_not_overlap() {
        for keys in [true, false] {
            let mut model = NativeModel::new();
            model.layout.show_on_screen_keys = keys;
            let layout = model.layout;
            let pad = layout.space_pad_rect();
            let (cx, cy, r) = layout.space_pad_circle();
            let caption = Layout::SPACE_CAPTION_H;
            assert!(r >= 80, "pad circle radius {r}");
            assert!(cx - r >= pad.x && cx + r <= pad.x + pad.w);
            assert!(cy - r - caption >= pad.y && cy + r + caption <= pad.y + pad.h);
            for oct in [layout.synth_oct_down, layout.synth_oct_up] {
                assert!(pad.intersection(oct).is_none(), "pad under OCT");
            }
            if keys {
                assert!(pad.y + pad.h <= layout.synth_keys.y, "pad over the keys");
            }
            let mut prev_bottom = layout.content.y;
            for index in 0..Layout::SPACE_SLIDER_COUNT {
                let row = layout.space_slider(index);
                assert!(row.h >= 32, "row {index} only {} px tall", row.h);
                assert!(row.y >= prev_bottom, "row {index} overlaps the row above");
                assert!(row.x + row.w < pad.x, "row {index} runs into the pad");
                for oct in [layout.synth_oct_down, layout.synth_oct_up] {
                    assert!(row.intersection(oct).is_none());
                }
                if keys {
                    assert!(
                        row.y + row.h <= layout.synth_keys.y,
                        "row {index} over the keys"
                    );
                }
                assert_eq!(
                    layout.hit(UiMode::Space, row.x + row.w / 2, row.y + row.h / 2),
                    Hit::SpaceSlider(index)
                );
                // Worst-case label + readout at text scale 2 (≤ 14 px per glyph).
                let mut p = jambox_core::SpaceParams::default();
                for unit in [0.0, 0.3, 0.5, 0.77, 1.0] {
                    p.set(index, unit);
                    let chars =
                        jambox_core::SPACE_SLIDER_LABELS[index].len() + p.value_text(index).len();
                    assert!(
                        chars as i32 * 14 + 30 <= row.w,
                        "row {index} text would collide"
                    );
                }
                prev_bottom = row.y + row.h;
            }
            assert_eq!(layout.hit(UiMode::Space, cx, cy), Hit::SpacePad);
        }
    }

    #[test]
    fn fm_knobs_move_the_on_screen_sliders() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Fm, &mut out);
        out.take();
        model.on_midi_notice(
            &MidiNotice {
                kind: "cc".into(),
                channel: 0,
                note: None,
                velocity: None,
                control: Some(70),
                value: Some(127),
                controller: None,
            },
            &mut out,
        );
        assert!((model.fm_params[0] - 1.0).abs() < 0.01);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Synth { param, value, .. } if param == "fm_clang" && *value > 0.99
        )));
        model.on_midi_notice(
            &MidiNotice {
                kind: "cc".into(),
                channel: 0,
                note: None,
                velocity: None,
                control: Some(74),
                value: Some(64),
                controller: None,
            },
            &mut out,
        );
        assert!((model.fm_width - 64.0 / 127.0).abs() < 0.02);
        model.fm_patches_open = true;
        let before = model.fm_params[1];
        model.on_midi_notice(
            &MidiNotice {
                kind: "cc".into(),
                channel: 0,
                note: None,
                velocity: None,
                control: Some(71),
                value: Some(10),
                controller: None,
            },
            &mut out,
        );
        assert!((model.fm_params[1] - before).abs() < 0.001);
    }

    #[test]
    fn fm_mode_enables_engine_and_plays_a_key() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        let tile = model.layout.home_tile(1, 0);
        model.set_mode(UiMode::Home);
        model.finger_down(1, tile.x + 8, tile.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.mode, UiMode::Fm);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Synth { param, value, .. } if param == "fm_enable" && *value > 0.5
        )));
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::KnobMap { mode, .. } if mode == "fm"
        )));

        let open = model.layout.fm_patch_button();
        model.finger_down(2, open.x + 4, open.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!(model.fm_patches_open);
        let grid = model.layout.fm_patch_grid(jambox_core::FM_RECIPE_COUNT);
        let rec = grid.cell_rect(1, 0);
        model.finger_down(3, rec.x + 4, rec.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert_eq!(model.fm_recipe, 1);
        assert_eq!(model.fm_patch_name, "E.PIANO");
        let done = model.layout.fm_patch_done();
        model.finger_down(4, done.x + 4, done.y + 4, &mut out);
        model.finger_up(4, &mut out);
        assert!(!model.fm_patches_open);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Synth { param, value, .. } if param == "fm_recipe" && (*value - 1.0).abs() < 0.1
        )));

        let key = model.layout.synth_keyboard_white_rect(0);
        model.finger_down(3, key.x + 4, key.y + 4, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(r, Request::NoteOn { .. })));
        model.finger_up(3, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(r, Request::NoteOff { .. })));
    }

    #[test]
    fn drawing_one_operator_into_another_sends_a_link() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Fm, &mut out);
        out.take();
        let (ax, ay) = model.layout.fm_op_center(0);
        let (bx, by) = model.layout.fm_op_center(1);
        model.finger_down(1, ax, ay, &mut out);
        model.finger_move(1, bx, by, &mut out);
        model.finger_up(1, &mut out);
        let batch = out.take();
        let packed = jambox_core::pack_fm_link(0, 1, 0.7);
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "fm_connect" && (*value - packed).abs() < 0.05
            )),
            "{batch:?}"
        );
        assert!((model.fm_matrix[0][1] - 0.7).abs() < 0.05);
        assert_eq!(model.fm_selected, 0);

        let clear = model.layout.fm_clear();
        model.finger_down(2, clear.x + 4, clear.y + 4, &mut out);
        model.finger_up(2, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Synth { param, .. } if param == "fm_clear"
        )));
        assert_eq!(model.fm_matrix[0][1], 0.0);
    }

    #[test]
    fn selecting_e_or_f_and_moving_ratio_targets_ops_4_5_and_moves_preview() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Fm, &mut out);
        out.take();
        for op in [4usize, 5] {
            let (cx, cy) = model.layout.fm_op_center(op);
            model.finger_down(1, cx, cy, &mut out);
            model.finger_up(1, &mut out);
            assert_eq!(model.fm_selected, op);
            out.take();

            // Raise OUT so the spare op is a carrier in the WAVE scope.
            model.set_fm_slider_unit(1, 1.0, &mut out);
            let before = {
                let mut cycle = [0.0f32; 256];
                jambox_core::FmSynth::preview_cycle(model.fm_patch(), &mut cycle);
                cycle
            };
            model.set_fm_slider_unit(0, 0.95, &mut out);
            let batch = out.take();
            let mut saw_op = false;
            let mut saw_clang_after_op = false;
            for r in &batch {
                match r {
                    Request::Synth { param, value, .. } if param == "fm_op" => {
                        saw_op = (*value - op as f32).abs() < 0.01;
                    }
                    Request::Synth { param, value, .. }
                        if param == "fm_clang" && saw_op && *value > 0.9 =>
                    {
                        saw_clang_after_op = true;
                    }
                    _ => {}
                }
            }
            assert!(
                saw_op && saw_clang_after_op,
                "op {} ratio must send fm_op then fm_clang, got {batch:?}",
                jambox_core::OP_NAMES[op]
            );
            assert!((model.fm_ops[op].ratio - 0.95).abs() < 0.01);
            let mut after = [0.0f32; 256];
            jambox_core::FmSynth::preview_cycle(model.fm_patch(), &mut after);
            let diff: f32 = before
                .iter()
                .zip(after.iter())
                .map(|(a, b)| (a - b).abs())
                .sum();
            assert!(
                diff > 1.0,
                "op {} ratio must move WAVE preview, diff={diff}",
                jambox_core::OP_NAMES[op]
            );
        }
    }

    #[test]
    fn drawing_the_same_fm_link_again_erases_it_and_undo_puts_it_back() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Fm, &mut out);
        out.take();
        let (ax, ay) = model.layout.fm_op_center(0);
        let (bx, by) = model.layout.fm_op_center(1);
        model.finger_down(1, ax, ay, &mut out);
        model.finger_move(1, bx, by, &mut out);
        model.finger_up(1, &mut out);
        assert!((model.fm_matrix[0][1] - 0.7).abs() < 0.05);
        model.finger_down(1, ax, ay, &mut out);
        model.finger_move(1, bx, by, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(
            model.fm_matrix[0][1], 0.0,
            "drawing an existing link erases it"
        );
        let undo = model.layout.fm_undo();
        model.finger_down(2, undo.x + 4, undo.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!((model.fm_matrix[0][1] - 0.7).abs() < 0.05);
        let save = model.layout.fm_save();
        model.finger_down(3, save.x + 4, save.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert!(model.fm_name_open);
        let key = model.layout.fm_name_key(0);
        model.finger_down(4, key.x + 4, key.y + 4, &mut out);
        model.finger_up(4, &mut out);
        let ok = model.layout.fm_name_ok();
        model.finger_down(5, ok.x + 4, ok.y + 4, &mut out);
        model.finger_up(5, &mut out);
        assert!(model.fm_user_live);
        assert_eq!(model.fm_patches.len(), 1);
        assert!(model.fm_patch_name.starts_with('Q') || model.fm_patch_name.contains('Q'));
        let clear = model.layout.fm_clear();
        model.finger_down(6, clear.x + 4, clear.y + 4, &mut out);
        model.finger_up(6, &mut out);
        assert_eq!(model.fm_matrix[0][1], 0.0);
        let open = model.layout.fm_patch_button();
        model.finger_down(7, open.x + 4, open.y + 4, &mut out);
        model.finger_up(7, &mut out);
        let grid = model.layout.fm_patch_grid(jambox_core::FM_RECIPE_COUNT + 1);
        let user = grid.cell_rect(jambox_core::FM_RECIPE_COUNT, 0);
        model.finger_down(8, user.x + 4, user.y + 4, &mut out);
        model.finger_up(8, &mut out);
        assert!(model.fm_user_live);
        assert!((model.fm_matrix[0][1] - 0.7).abs() < 0.05);
    }

    #[test]
    fn tapping_feedback_ring_inside_op_hit_erases_self_loop() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Fm, &mut out);
        out.take();
        let clear = model.layout.fm_clear();
        model.finger_down(9, clear.x + 4, clear.y + 4, &mut out);
        model.finger_up(9, &mut out);

        let (ax, ay) = model.layout.fm_op_center(0);
        // Drag off-center then release still on A → feedback self-loop.
        model.finger_down(1, ax, ay, &mut out);
        model.finger_move(1, ax + 30, ay, &mut out);
        model.finger_up(1, &mut out);
        assert!(
            model.fm_matrix[0][0] > 0.04,
            "expected A feedback, got {}",
            model.fm_matrix[0][0]
        );

        let ring = model.layout.fm_feedback_ring_radius(model.fm_matrix[0][0]);
        // Sit just inside the op hit pad but on the ring halo (the broken case).
        let reach = (Layout::FM_OP_RADIUS + 12) as f32;
        assert!(
            ring <= reach + 2.0,
            "ring {ring} should sit near op hit reach {reach}"
        );
        let tap_x = ax + (ring as i32) - 4;
        let tap_y = ay;
        assert!(
            model.layout.fm_op_hit(tap_x, tap_y) == Some(0),
            "tap must land in FmOp (the steal that blocked erase)"
        );
        assert!(
            model.layout.fm_on_feedback_ring(tap_x, tap_y, 0, model.fm_matrix[0][0]),
            "tap must count as on the feedback ring"
        );
        model.finger_down(2, tap_x, tap_y, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(
            model.fm_matrix[0][0], 0.0,
            "tap on feedback ring must erase the self-loop"
        );
    }

    #[test]
    fn redrawing_feedback_self_loop_still_erases() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Fm, &mut out);
        out.take();
        let clear = model.layout.fm_clear();
        model.finger_down(9, clear.x + 4, clear.y + 4, &mut out);
        model.finger_up(9, &mut out);
        let (ax, ay) = model.layout.fm_op_center(0);
        model.finger_down(1, ax, ay, &mut out);
        model.finger_move(1, ax + 30, ay, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.fm_matrix[0][0] > 0.04);
        model.finger_down(2, ax, ay, &mut out);
        model.finger_move(2, ax + 30, ay, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(model.fm_matrix[0][0], 0.0);
    }

    #[test]
    fn tapping_an_fm_wire_erases_that_connection() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Fm, &mut out);
        out.take();
        // Start from an empty graph so recipe wires don't steal the tap.
        let clear = model.layout.fm_clear();
        model.finger_down(9, clear.x + 4, clear.y + 4, &mut out);
        model.finger_up(9, &mut out);
        let (ax, ay) = model.layout.fm_op_center(0);
        let (bx, by) = model.layout.fm_op_center(1);
        model.finger_down(1, ax, ay, &mut out);
        model.finger_move(1, bx, by, &mut out);
        model.finger_up(1, &mut out);
        assert!((model.fm_matrix[0][1] - 0.7).abs() < 0.05);

        // Peak of the stroked quadratic sits ~14px off the chord (control at +28).
        let mx = (ax + bx) / 2;
        let my = (ay + by) / 2 + 14;
        assert_eq!(
            model.layout.fm_link_hit(mx, my, &model.fm_matrix),
            Some((0, 1)),
            "test point must land on the A→B wire"
        );
        model.finger_down(2, mx, my, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(model.fm_matrix[0][1], 0.0, "tap on wire must erase the link");
    }

    #[test]
    fn deleting_a_saved_fm_patch_removes_it_from_the_list() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Fm, &mut out);
        out.take();
        let (ax, ay) = model.layout.fm_op_center(0);
        let (bx, by) = model.layout.fm_op_center(1);
        model.finger_down(1, ax, ay, &mut out);
        model.finger_move(1, bx, by, &mut out);
        model.finger_up(1, &mut out);

        model.fm_name_open = true;
        model.fm_name_buf = "TESTPATCH".into();
        model.commit_fm_name();
        assert_eq!(model.fm_patches.len(), 1);
        assert!(model.fm_user_live);

        model.open_fm_patches();
        let del = model.layout.fm_patch_delete();
        model.finger_down(2, del.x + 4, del.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!(model.fm_patches.is_empty(), "DEL must remove the saved patch");
        assert!(!model.fm_user_live);
        assert!(model.status_line.contains("deleted"));
    }

    #[test]
    fn del_on_factory_recipe_does_not_remove_anything() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Fm, &mut out);
        out.take();
        model.open_fm_patches();
        let del = model.layout.fm_patch_delete();
        model.finger_down(1, del.x + 4, del.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.fm_patches.is_empty());
        assert!(model.status_line.contains("select a saved patch"));
    }

    #[test]
    fn first_select_of_user_fm_patch_pushes_saved_sustain_not_prior_recipe() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Fm, &mut out);
        out.take();

        // Carrier/mod sustains no stock recipe uses, so a missed push is obvious.
        const MOD_SUS: f32 = 0.13;
        const CAR_SUS: f32 = 0.29;
        let mut ops = [[0.15_f32, 0.0, 0.0, 0.3, 0.0]; 6];
        ops[0] = [0.52, 0.0, 0.06, 0.10, MOD_SUS];
        ops[3] = [0.12, 1.0, 0.0, 0.50, CAR_SUS];
        let mut matrix = [[0.0; 6]; 6];
        matrix[0][3] = 0.70;
        model.fm_patches.push(session::FmNamedPatch {
            name: "SUSTEST".into(),
            patch: session::FmUserPatch::from_six(ops, matrix),
        });

        // Sit on E.PIANO first so the live engine recipe ≠ the saved sustains.
        let open = model.layout.fm_patch_button();
        model.finger_down(1, open.x + 4, open.y + 4, &mut out);
        model.finger_up(1, &mut out);
        let grid = model.layout.fm_patch_grid(jambox_core::FM_RECIPE_COUNT + 1);
        let epiano = grid.cell_rect(1, 0);
        model.finger_down(2, epiano.x + 4, epiano.y + 4, &mut out);
        model.finger_up(2, &mut out);
        out.take();
        assert_eq!(model.fm_recipe, 1);
        let prior_car = model.fm_ops[3].sustain;
        assert!(
            (prior_car - CAR_SUS).abs() > 0.2,
            "precondition: prior recipe sustain {prior_car} must differ from saved {CAR_SUS}"
        );

        // First select of the user patch — previously kept the prior recipe's sustain.
        let user = grid.cell_rect(jambox_core::FM_RECIPE_COUNT, 0);
        model.finger_down(3, user.x + 4, user.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert!(model.fm_user_live);
        assert!((model.fm_ops[3].sustain - CAR_SUS).abs() < 0.01);
        assert!((model.fm_ops[0].sustain - MOD_SUS).abs() < 0.01);

        let batch = out.take();
        assert!(
            !batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, .. } if param == "fm_recipe"
            )),
            "user patch must not reset via fm_recipe on first select: {batch:?}"
        );
        let mut sustains = Vec::new();
        let mut cur_op: Option<usize> = None;
        for r in &batch {
            match r {
                Request::Synth { param, value, .. } if param == "fm_op" => {
                    cur_op = Some(value.round() as usize);
                }
                Request::Synth { param, value, .. } if param == "fm_sustain" => {
                    if let Some(op) = cur_op {
                        sustains.push((op, *value));
                    }
                }
                _ => {}
            }
        }
        assert!(
            sustains
                .iter()
                .any(|(op, v)| *op == 3 && (*v - CAR_SUS).abs() < 0.01),
            "expected op D sustain {CAR_SUS}, got {sustains:?}"
        );
        assert!(
            sustains
                .iter()
                .any(|(op, v)| *op == 0 && (*v - MOD_SUS).abs() < 0.01),
            "expected op A sustain {MOD_SUS}, got {sustains:?}"
        );
    }

    #[test]
    fn tapping_an_operator_selects_it() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Fm, &mut out);
        out.take();
        let (bx, by) = model.layout.fm_op_center(1);
        model.finger_down(1, bx, by, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.fm_selected, 1);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Synth { param, value, .. } if param == "fm_op" && (*value - 1.0).abs() < 0.1
        )));
    }

    #[test]
    fn back_from_fm_patches_stays_on_the_drawing_board() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Home);
        let tile = model.layout.home_tile(1, 0);
        model.finger_down(1, tile.x + 8, tile.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.mode, UiMode::Fm);

        let open = model.layout.fm_patch_button();
        model.finger_down(2, open.x + 4, open.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!(model.fm_patches_open);

        let back = model.layout.nav_back();
        model.finger_down(3, back.x + 4, back.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert_eq!(model.mode, UiMode::Fm);
        assert!(!model.fm_patches_open);

        let save = model.layout.fm_save();
        model.finger_down(4, save.x + 4, save.y + 4, &mut out);
        model.finger_up(4, &mut out);
        assert!(model.fm_name_open);
        model.finger_down(5, back.x + 4, back.y + 4, &mut out);
        model.finger_up(5, &mut out);
        assert_eq!(model.mode, UiMode::Fm);
        assert!(!model.fm_name_open);

        model.finger_down(6, back.x + 4, back.y + 4, &mut out);
        model.finger_up(6, &mut out);
        assert_eq!(model.mode, UiMode::Home);
    }

    #[test]
    fn leaving_fm_keeps_fm_voice_until_synth_page() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Fm, &mut out);
        out.take();
        model.switch_mode(UiMode::Kaoss, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. } if param == "fm_enable" && *value > 0.5
            )),
            "FM melody must stick after leaving the FM page: {batch:?}"
        );
        model.switch_mode(UiMode::Synth, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Synth { param, value, .. } if param == "fm_enable" && *value < 0.5
        )));
    }

    #[test]
    fn seq_fm_take_uploads_fm_clip_voice() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Fm, &mut out);
        out.take();
        model.seq.bpm = 120.0;
        assert!(matches!(
            model.seq.toggle_record(),
            crate::seq::SeqAction::Stop
        ));
        let key = model.layout.synth_keyboard_white_rect(0);
        model.finger_down(1, key.x + 4, key.y + 4, &mut out);
        model.finger_up(1, &mut out);
        let action = model.seq.toggle_record();
        model.apply_seq_action(action, &mut out);
        let voice = clip_load_voice_for(&out.take(), SEQ_CLIP_SLOT).expect("seq clip");
        assert!(
            voice.fm,
            "FM backbone must bake fm=true on the SEQ clip"
        );
        assert!(model.seq.baked_fm == Some(true));
    }

    #[test]
    fn leaving_drums_keeps_latched_note_repeat() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        model.drum_repeat[jambox_core::DrumModel::Kick.index()] = RepeatDivisionChoice::Eighth;
        model.drum_repeat_lock = true;
        model.repeat_latched[jambox_core::DrumModel::Kick.index()] = true;
        model.repeat_capture_note[jambox_core::DrumModel::Kick.index()] = 36;
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Kaoss, &mut out);
        let batch = out.take();
        assert!(
            !batch.iter().any(|r| matches!(r, Request::Repeat { .. })),
            "leaving KIT must not stop latched repeats: {batch:?}"
        );
        assert!(model.repeat_latched[jambox_core::DrumModel::Kick.index()]);
    }

    #[test]
    fn repeat_lock_two_pads_retap_independently() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        model.drum_repeat[jambox_core::DrumModel::Kick.index()] = RepeatDivisionChoice::Eighth;
        model.drum_repeat[jambox_core::DrumModel::Snare.index()] = RepeatDivisionChoice::Eighth;
        let mut out = Outbox::new();
        let lock = model.layout.kit_repeat_lock;
        model.finger_down(1, lock.x + 4, lock.y + 4, &mut out);
        model.finger_up(1, &mut out);
        out.take();
        let kick = model.layout.kit_pad_cell(4);
        let kick_note = 36u8;
        let snare_note = 45u8;
        let snare = (0..16)
            .map(|i| model.layout.kit_pad_cell(i))
            .find(|cell| {
                matches!(
                    model.layout.hit(UiMode::Drums, cell.x + 4, cell.y + 4),
                    Hit::Drum { note, .. } if note == snare_note
                )
            })
            .expect("snare pad cell");
        for (finger, pad) in [(2, kick), (3, snare)] {
            model.finger_down(finger, pad.x + 4, pad.y + 4, &mut out);
            model.finger_up(finger, &mut out);
        }
        out.take();
        assert!(model.repeat_latched[jambox_core::DrumModel::Kick.index()]);
        assert!(model.repeat_latched[jambox_core::DrumModel::Snare.index()]);
        model.finger_down(4, snare.x + 4, snare.y + 4, &mut out);
        model.finger_up(4, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Repeat {
                phase: RepeatPhase::Up,
                note: snare_note,
                ..
            }
        )));
        assert!(!model.repeat_latched[jambox_core::DrumModel::Snare.index()]);
        assert!(model.repeat_latched[jambox_core::DrumModel::Kick.index()]);
        model.finger_down(5, kick.x + 4, kick.y + 4, &mut out);
        model.finger_up(5, &mut out);
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::Repeat {
                phase: RepeatPhase::Up,
                note: kick_note,
                ..
            }
        )));
        assert!(!model.repeat_latched[jambox_core::DrumModel::Kick.index()]);
    }

    #[test]
    fn home_touch_scroll_reaches_settings() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Home);
        let settings_idx = crate::layout::HOME_TILES.len() - 1;
        let scroll = model.layout.home_max_scroll(crate::layout::HOME_TILES.len());
        model.home_scroll = scroll;
        let settings = model.layout.home_tile(settings_idx, scroll);
        let px = settings.x + settings.w / 2;
        let py = settings.y + settings.h / 2;
        model.finger_down(1, px, py, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.mode, UiMode::Settings);
    }

    #[test]
    fn settings_probe_toggles_and_writes_log() {
        let _g = crate::probe::ENV_LOCK.lock().unwrap();
        let dir = std::env::temp_dir().join(format!(
            "pidi-probe-ui-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let path = dir.join("probe.log");
        let _ = std::fs::create_dir_all(&dir);
        std::env::set_var("PIDI_PROBE_LOG", &path);
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Settings);
        model.status.xruns = 4;
        model.status.callback_frames = 512;
        model.status.callback_micros = 180;
        let mut out = Outbox::new();
        let btn = model.layout.settings_probe;
        model.finger_down(1, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.probe, "SET→PROBE should latch on");
        assert!(model.status_line.contains("PROBE ON"));
        assert!(model.capture_session().probe);
        let body = std::fs::read_to_string(&path).expect("probe.log");
        assert!(body.contains("xrun=4"), "{body}");
        assert!(body.contains("cb=512/180us"), "{body}");
        model.finger_down(2, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!(!model.probe);
        assert!(model.status_line.contains("PROBE OFF"));
        model.note_engine_link(true, &mut out);
        model.note_engine_link(false, &mut out);
        assert_eq!(model.probe_reconnects, 1);
        std::env::remove_var("PIDI_PROBE_LOG");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_power_warn_toggles_and_defaults_off() {
        let mut model = NativeModel::new();
        assert!(!model.power_warn);
        assert!(!model.capture_session().power_warn);
        model.set_mode(UiMode::Settings);
        let mut out = Outbox::new();
        let btn = model.layout.settings_power_warn;
        model.finger_down(1, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.power_warn);
        assert!(model.capture_session().power_warn);
        assert!(model.status_line.contains("on"));
        model.finger_down(2, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!(!model.power_warn);
        assert!(model.status_line.contains("off"));
    }

    #[test]
    fn swapping_to_smk_turns_full_vel_off_unless_the_user_set_it() {
        let mut model = NativeModel::new();
        assert!(model.full_vel);
        let mut out = Outbox::new();
        model.apply_midi_ports_with(
            &MidiPortsReply {
                inputs: vec!["SMK-37 Elite".into()],
                input_connected: "SMK-37 Elite".into(),
                ..MidiPortsReply::default()
            },
            Some(&mut out),
        );
        assert!(!model.full_vel);
        assert!(out
            .take()
            .iter()
            .any(|r| matches!(r, Request::FullVel { on: false })));

        model.full_vel = true;
        model.full_vel_profile_default = false; // user overrode Elite default
        model.apply_midi_ports_with(
            &MidiPortsReply {
                inputs: vec!["MPK mini 3".into()],
                input_connected: "MPK mini 3".into(),
                ..MidiPortsReply::default()
            },
            Some(&mut out),
        );
        assert!(
            model.full_vel,
            "a user FULL VEL on the Elite must survive a swap to MPK"
        );
    }

    #[test]
    fn settings_midi_assigns_aftertouch() {
        let mut model = NativeModel::new();
        assert_eq!(model.midi_aftertouch, midi_core::MidiDest::DrumTone);
        model.set_mode(UiMode::Settings);
        let mut out = Outbox::new();
        let midi = model.layout.settings_midi;
        model.finger_down(1, midi.x + 4, midi.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.midi_panel_open);
        let aftertouch = model.layout.midi_source_row(2);
        model.finger_down(2, aftertouch.x + 4, aftertouch.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(model.midi_assign_pick, 2);
        let vibrato = midi_core::MidiDest::ALL
            .iter()
            .position(|d| *d == midi_core::MidiDest::Vibrato)
            .unwrap();
        let cell = model.layout.midi_dest_cell(vibrato);
        model.finger_down(3, cell.x + 4, cell.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert_eq!(model.midi_aftertouch, midi_core::MidiDest::Vibrato);
        assert_eq!(model.capture_session().midi_aftertouch, midi_core::MidiDest::Vibrato);
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::MidiAssign {
                aftertouch: Some(name),
                ..
            } if name == "vibrato"
        )));
        model.finger_down(4, model.layout.midi_close().x + 4, model.layout.midi_close().y + 4, &mut out);
        model.finger_up(4, &mut out);
        assert!(!model.midi_panel_open);
    }

    fn open_midi_panel_for_test(model: &mut NativeModel, out: &mut Outbox) {
        model.set_mode(UiMode::Settings);
        let midi = model.layout.settings_midi;
        model.finger_down(1, midi.x + 4, midi.y + 4, out);
        model.finger_up(1, out);
        assert!(model.midi_panel_open);
    }

    #[test]
    fn stick_range_toggle_defaults_preserve_current_behavior() {
        let model = NativeModel::new();
        assert_eq!(model.midi_stick_x_range, midi_core::StickRange::Bipolar);
        assert_eq!(model.midi_stick_y_range, midi_core::StickRange::Distance);
        assert_eq!(model.midi_range_for(2), midi_core::StickRange::Distance);
    }

    #[test]
    fn midi_panel_range_button_toggles_each_axis_and_tells_the_engine() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        open_midi_panel_for_test(&mut model, &mut out);
        let _ = out.take();

        let y = model.layout.midi_range_cell(1);
        model.finger_down(2, y.x + 4, y.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(model.midi_stick_y_range, midi_core::StickRange::Bipolar);
        assert_eq!(
            model.midi_stick_x_range,
            midi_core::StickRange::Bipolar,
            "X is untouched"
        );
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::MidiAssign {
                stick_y_range: Some(y),
                stick_x_range: Some(x),
                ..
            } if y == "bipolar" && x == "bipolar"
        )));

        let x = model.layout.midi_range_cell(0);
        model.finger_down(3, x.x + 4, x.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert_eq!(model.midi_stick_x_range, midi_core::StickRange::Distance);
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::MidiAssign { stick_x_range: Some(x), .. } if x == "distance"
        )));
        assert!(model.status_line.contains("distance"));

        model.finger_down(4, y.x + 4, y.y + 4, &mut out);
        model.finger_up(4, &mut out);
        assert_eq!(model.midi_stick_y_range, midi_core::StickRange::Distance);
    }

    #[test]
    fn aftertouch_row_has_no_range_button() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        open_midi_panel_for_test(&mut model, &mut out);
        assert_eq!(model.layout.midi_range_cell(2).w, 0);
        let row = model.layout.midi_source_row(2);
        model.finger_down(2, row.x + row.w - 200 - 100, row.y + 20, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(model.midi_assign_pick, 2);
        assert_eq!(model.midi_stick_x_range, midi_core::StickRange::Bipolar);
        assert_eq!(model.midi_stick_y_range, midi_core::StickRange::Distance);
    }

    #[test]
    fn stick_ranges_persist_through_the_session_and_resync_the_engine() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        open_midi_panel_for_test(&mut model, &mut out);
        let y = model.layout.midi_range_cell(1);
        model.finger_down(2, y.x + 4, y.y + 4, &mut out);
        model.finger_up(2, &mut out);
        let saved = model.capture_session();
        assert_eq!(saved.midi_stick_y_range, midi_core::StickRange::Bipolar);
        let json = serde_json::to_string(&saved).unwrap();
        let back: SessionState = serde_json::from_str(&json).unwrap();

        let mut fresh = NativeModel::new();
        let mut out = Outbox::new();
        fresh.apply_session(&back, &mut out);
        assert_eq!(fresh.midi_stick_y_range, midi_core::StickRange::Bipolar);
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::MidiAssign { stick_y_range: Some(y), .. } if y == "bipolar"
        )));
    }

    #[test]
    fn engine_link_resync_resends_the_stick_ranges() {
        let mut model = NativeModel::new();
        model.midi_stick_y_range = midi_core::StickRange::Bipolar;
        let mut out = Outbox::new();
        model.note_engine_link(false, &mut out);
        let _ = out.take();
        model.note_engine_link(true, &mut out);
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::MidiAssign { stick_y_range: Some(y), .. } if y == "bipolar"
        )));
    }

    #[test]
    fn settings_full_vel_toggles_and_defaults_on() {
        let mut model = NativeModel::new();
        assert!(model.full_vel);
        assert!(model.capture_session().full_velocity);
        model.set_mode(UiMode::Settings);
        let mut out = Outbox::new();
        let btn = model.layout.settings_full_vel;
        model.finger_down(1, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(!model.full_vel);
        assert!(!model.capture_session().full_velocity);
        assert!(
            out.take()
                .iter()
                .any(|r| matches!(r, Request::FullVel { on: false })),
            "turning FULL VEL off should tell the engine"
        );
        model.finger_down(2, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!(model.full_vel);
        assert!(model.status_line.contains("ON"));
    }

    #[test]
    fn full_vel_rewrites_every_note_on_including_drums() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: 0,
                note: Some(60),
                velocity: Some(40),
                control: None,
                value: None,
                controller: None,
            },
            &mut out,
        );
        assert!(
            model.last_midi_activity.contains("v127"),
            "keys should rewrite to 127, got {}",
            model.last_midi_activity
        );
        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: 9,
                note: Some(36),
                velocity: Some(40),
                control: None,
                value: None,
                controller: None,
            },
            &mut out,
        );
        assert!(
            model.last_midi_activity.contains("v127"),
            "drum pads also rewrite to 127, got {}",
            model.last_midi_activity
        );
        model.full_vel = false;
        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: 0,
                note: Some(64),
                velocity: Some(40),
                control: None,
                value: None,
                controller: None,
            },
            &mut out,
        );
        assert!(
            model.last_midi_activity.contains("v40"),
            "off should pass keyboard velocity, got {}",
            model.last_midi_activity
        );
    }

    #[test]
    fn wave_tap_hides_chrome_until_the_next_tap() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Wave);
        let mut out = Outbox::new();
        let area = model.layout.content;
        model.finger_down(1, area.x + area.w / 2, area.y + area.h / 2, &mut out);
        assert!(model.wave_fullscreen, "a tap on the wave should hide the chrome");
        model.finger_up(1, &mut out);
        model.finger_down(2, 8, 8, &mut out);
        assert!(!model.wave_fullscreen, "the next tap should bring the chrome back");
    }

    #[test]
    fn song_play_uses_session_tone_not_wide_open() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("pidi-song-tone-{stamp}"));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("tone.mid");
        let events = vec![
            jambox_protocol::WireClipEvent::midi(0, true, 0, 60, 100),
            jambox_protocol::WireClipEvent::midi(480, false, 0, 60, 0),
        ];
        assert!(crate::songs::write_smf_type0(&path, &events, 960, 120.0));
        let mut model = NativeModel::new();
        model.synth_params[1] = 0.25;
        model.song_files = vec![path];
        model.song_selected = 0;
        let mut out = Outbox::new();
        model.play_selected_song(&mut out);
        let batch = out.take();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::ClipLoad {
                    tone: Some(t),
                    ..
                } if (*t - 0.25).abs() < 1e-6
            )),
            "song play must follow the tone knob, got {batch:?}"
        );
        assert!(
            batch.iter().all(|r| !matches!(
                r,
                Request::ClipLoad {
                    tone: Some(t),
                    ..
                } if (*t - 1.0).abs() < 1e-6
            )),
            "song play must not force filter-open tone=1.0, got {batch:?}"
        );
    }

    #[test]
    fn songs_mode_rescans_library_on_enter() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("pidi-songs-rescan-{stamp}"));
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(dir.join("fresh-drop.mid"), b"MThd").expect("write mid");
        std::env::set_var("PIDI_SONGS_DIR", &dir);
        let mut model = NativeModel::new();
        model.song_files.clear();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Songs, &mut out);
        std::env::remove_var("PIDI_SONGS_DIR");
        let names: Vec<String> = model
            .song_files
            .iter()
            .filter_map(|p| p.file_name()?.to_str().map(|s| s.to_string()))
            .collect();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            names.iter().any(|n| n == "fresh-drop.mid"),
            "entering SONGS should pick up a newly dropped file, got {names:?}"
        );
        assert!(model.status_line.contains("songs"));
    }

    #[test]
    fn back_closes_synth_vib_and_fx_settings() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Synth);
        model.synth_vib_open = true;
        let back = model.layout.nav_back();
        model.finger_down(1, back.x + 8, back.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert!(!model.synth_vib_open, "BACK should leave the VIB menu");
        assert_eq!(model.mode, UiMode::Synth);

        model.set_mode(UiMode::Fx);
        model.fx_settings_open = true;
        model.finger_down(1, back.x + 8, back.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert!(!model.fx_settings_open, "BACK should close FX settings");
        assert_eq!(model.mode, UiMode::Fx);

        model.set_mode(UiMode::Effects);
        model.effects_edit = Some(3);
        model.finger_down(1, back.x + 8, back.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.effects_edit.is_none(), "BACK should close EFFECTS edit");
        assert_eq!(model.mode, UiMode::Effects);
    }

    #[test]
    fn song_viz_opens_from_button_and_closes() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("pidi-song-viz-{stamp}"));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("viz-demo.mid");
        let events = vec![
            jambox_protocol::WireClipEvent::midi(0, true, 0, 60, 100),
            jambox_protocol::WireClipEvent::midi(240, true, 0, 64, 90),
            jambox_protocol::WireClipEvent::midi(480, false, 0, 60, 0),
            jambox_protocol::WireClipEvent::midi(720, false, 0, 64, 0),
        ];
        assert!(crate::songs::write_smf_type0(&path, &events, 960, 120.0));
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Songs);
        model.song_files = vec![path];
        model.song_selected = 0;
        model.clip_quantize = ClipQuantize::Off;
        let viz = model.layout.song_viz;
        model.finger_down(1, viz.x + 8, viz.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert!(
            model.song_viz_open,
            "VIZ should open the piano-roll overlay"
        );
        assert_eq!(model.song_viz_notes().len(), 2);
        assert!(model.can_nav_back());
        model.nav_back(&mut out);
        assert!(!model.song_viz_open, "BACK should close the visualizer");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn song_playhead_advances_while_playing() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("pidi-song-clock-{stamp}"));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("clock.mid");
        let events = vec![
            jambox_protocol::WireClipEvent::midi(0, true, 0, 60, 100),
            jambox_protocol::WireClipEvent::midi(1920, false, 0, 60, 0),
        ];
        assert!(crate::songs::write_smf_type0(&path, &events, 3840, 120.0));
        let mut model = NativeModel::new();
        model.clip_quantize = ClipQuantize::Off;
        model.song_files = vec![path];
        model.song_selected = 0;
        let mut out = Outbox::new();
        model.play_selected_song(&mut out);
        assert!(model.song_playing);
        std::thread::sleep(Duration::from_millis(40));
        model.tick(0.0, &mut out);
        assert!(
            model.song_playhead_tick() > 0,
            "playhead should follow wall-clock time while playing"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn seq_beep_button_toggles_cue_and_uploads() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Seq);
        model.seq.seed_playing_backbone(
            vec![crate::seq::RecEvent {
                t: 0.0,
                on: true,
                channel: 9,
                note: 36,
                velocity: 100,
            }],
            1.0,
        );
        let mut out = Outbox::new();
        let btn = model.layout.seq_cue;
        model.finger_down(1, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.seq.cue_beep, "BEEP should latch on");
        let reqs = out.take();
        assert!(
            reqs.iter().any(|r| matches!(r, Request::SeqCueBeep { enabled: true })),
            "turning BEEP on should sync the engine sine click, got {reqs:?}"
        );
        assert!(
            !reqs.iter().any(|r| matches!(r, Request::ClipLoad { .. })),
            "BEEP must not rewrite the clip, got {reqs:?}"
        );
    }

    #[test]
    fn seq_grid_is_own_page_linked_from_seq() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Seq);
        model.seq.seed_playing_backbone(
            vec![crate::seq::RecEvent {
                t: 0.0,
                on: true,
                channel: 9,
                note: 36,
                velocity: 100,
            }],
            1.0,
        );
        assert!(model.seq.backbone_grid_allowed());
        let mut out = Outbox::new();

        let grid_btn = model.layout.seq_grid_mode;
        model.finger_down(1, grid_btn.x + 4, grid_btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.mode, UiMode::SeqGrid);
        assert!(model.can_nav_back());

        // Beat-4 snare: place a hit without starting SEQ page PLAY.
        let snare_row = 13usize;
        let beat4 = 12usize;
        let cell = model.layout.seq_backbone_grid_cell(beat4, snare_row);
        let seq_play = model.layout.seq_play;
        assert!(
            !seq_play.contains(cell.x + cell.w / 2, cell.y + cell.h / 2)
                || matches!(
                    model.layout.hit(
                        UiMode::SeqGrid,
                        cell.x + cell.w / 2,
                        cell.y + cell.h / 2
                    ),
                    Hit::SeqBackboneGrid { .. }
                )
        );
        model.finger_down(2, cell.x + cell.w / 2, cell.y + cell.h / 2, &mut out);
        model.finger_up(2, &mut out);
        assert!(
            model
                .seq
                .backbone_grid_cell_on(beat4, snare_row, &model.controller_profile),
            "snare on beat 4 should land on the SeqGrid page"
        );
        assert_eq!(model.mode, UiMode::SeqGrid);

        model.nav_back(&mut out);
        assert_eq!(model.mode, UiMode::Seq);
    }

    #[test]
    fn chrome_rec_after_backbone_starts_overdub() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        model.seq.seed_playing_backbone(
            vec![crate::seq::RecEvent {
                t: 0.0,
                on: true,
                channel: 9,
                note: 36,
                velocity: 100,
            }],
            1.0,
        );
        assert_eq!(model.seq.state, crate::seq::SeqState::Playing);
        assert_eq!(model.seq.chrome_rec_label(), ("REC", 0x9d0006));

        let mut out = Outbox::new();
        let rec = model.layout.nav_chrome_rec();
        model.finger_down(1, rec.x + 4, rec.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.seq.state, crate::seq::SeqState::Overdub);
        assert!(model.seq.is_recording());
        assert_eq!(model.seq.chrome_rec_label(), ("STOP", 0xcc241d));

        let kick = model.layout.kit_pad_cell(4);
        model.finger_down(2, kick.x + 4, kick.y + 4, &mut out);
        assert_eq!(model.seq.recorded_on_notes(), vec![36]);
    }

    fn tap_rect(model: &mut NativeModel, out: &mut Outbox, id: i32, r: crate::layout::Rect) {
        model.finger_down(id, r.x + 4, r.y + 4, out);
        model.finger_up(id, out);
    }

    fn pad_with_one_note() -> PhrasePad {
        crate::phrases::from_wire(
            vec![jambox_protocol::WireClipEvent::midi(0, true, 0, 60, 100)],
            960,
            120.0,
            true,
        )
    }

    fn edit_pad_and_tap_voice(model: &mut NativeModel, out: &mut Outbox, index: usize) -> Vec<Request> {
        model.set_mode(UiMode::Pads);
        let r = model.layout.pads_edit;
        tap_rect(model, out, 1, r);
        let r = model.layout.phrase_cell(index);
        tap_rect(model, out, 2, r);
        let _ = out.take();
        let r = model.layout.pads_voice;
        tap_rect(model, out, 3, r);
        out.take()
    }

    fn clip_load_voice_for(reqs: &[Request], slot: u8) -> Option<jambox_protocol::WireClipVoice> {
        reqs.iter().find_map(|r| match r {
            Request::ClipLoad { slot: s, voice, .. } if *s == slot => *voice,
            _ => None,
        })
    }

    #[test]
    fn voice_button_switches_a_locked_pad_to_follow_and_uploads_it() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.phrases[2] = pad_with_one_note();
        model.phrases[2].voice_locked = true;
        model.phrases[2].morph_a = 2;
        let reqs = edit_pad_and_tap_voice(&mut model, &mut out, 2);
        assert!(!model.phrases[2].voice_locked);
        let voice = clip_load_voice_for(&reqs, 2).expect("clip reload");
        assert!(!voice.locked, "engine must be told FOLLOW");
        assert!(model.status_line.contains("FOLLOW"));
    }

    #[test]
    fn voice_button_locks_a_follow_pad_to_the_live_voice_and_fx() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.phrases[5] = pad_with_one_note();
        model.phrases[5].voice_locked = false;
        model.morph_a = 3;
        model.morph_b = 4;
        model.synth_params[0] = 0.7;
        model.fx_voice = [0.2, 0.4, 0.6, 0.8, 0.0, 0.0];
        model.release_drift = 0.9;
        let reqs = edit_pad_and_tap_voice(&mut model, &mut out, 5);
        assert!(model.phrases[5].voice_locked);
        let v = clip_load_voice_for(&reqs, 5).expect("clip reload");
        assert!(v.locked);
        assert_eq!((v.morph_a, v.morph_b), (3, 4));
        assert!((v.morph - 0.7).abs() < 1e-6);
        assert!((v.drive - 0.2).abs() < 1e-6);
        assert!((v.delay_mix - 0.4).abs() < 1e-6);
        assert!((v.reverb_mix - 0.6).abs() < 1e-6);
        assert!((v.flanger_mix - 0.8).abs() < 1e-6);
        assert!(v.release_drift.is_some_and(|d| (d - 0.9).abs() < 1e-6));
    }

    #[test]
    fn switching_voice_mode_keeps_a_playing_pad_playing() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.phrases[1] = pad_with_one_note();
        model.phrase_playing[1] = true;
        let reqs = edit_pad_and_tap_voice(&mut model, &mut out, 1);
        let load = reqs.iter().position(|r| matches!(r, Request::ClipLoad { slot: 1, .. }));
        let launch = reqs.iter().position(|r| matches!(r, Request::ClipLaunch { slot: 1, .. }));
        assert!(
            matches!((load, launch), (Some(l), Some(c)) if l < c),
            "reload stops the engine slot, so relaunch after it: {reqs:?}"
        );
        assert!(model.phrase_playing[1]);
    }

    #[test]
    fn switching_voice_mode_does_not_start_an_idle_pad() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.phrases[1] = pad_with_one_note();
        let reqs = edit_pad_and_tap_voice(&mut model, &mut out, 1);
        assert!(!reqs.iter().any(|r| matches!(r, Request::ClipLaunch { .. })));
    }

    #[test]
    fn voice_lock_flag_survives_save_and_load() {
        for locked in [true, false] {
            let mut pad = pad_with_one_note();
            pad.voice_locked = locked;
            let file = crate::phrases::file_from_pad(&pad, 120.0);
            let back = crate::phrases::pad_from_file(&file, 120.0);
            assert_eq!(back.voice_locked, locked);
        }
    }

    #[test]
    fn fm_pad_record_uploads_fm_clip_voice_not_wavetable() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.melody_fm = true;
        model.set_mode(UiMode::Pads);
        model.pads_edit = true;
        model.show_pads_edit_chrome();
        model.pads_selected = 3;
        model.pads_recording = Some(3);
        model.pad_rec_started = Some(Instant::now());
        model.push_pad_rec_at(true, 0, 36, 100, 0.0);
        model.push_pad_rec_at(false, 0, 36, 0, 0.4);
        model.finish_pad_record(3, &mut out);
        assert!(model.phrases[3].fm, "pad must store FM flag from live voice");
        let voice = clip_load_voice_for(&out.take(), 3).expect("pad clip upload");
        assert!(voice.fm, "engine upload must request FM, not wavetable");
        assert!(voice.locked);
    }

    #[test]
    fn seq_to_pad_keeps_baked_fm_voice() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.melody_fm = false; // live UI may have left FM
        model.seq.bpm = 120.0;
        model.seq.baked_fm = Some(true);
        model.seq.seed_playing_backbone(
            vec![crate::seq::RecEvent {
                t: 0.0,
                on: true,
                channel: 0,
                note: 36,
                velocity: 100,
            }],
            1.0,
        );
        model.finish_seq_to_pad(1, &mut out);
        assert!(model.phrases[1].fm, "SEQ→PAD must prefer baked_fm");
        let voice = clip_load_voice_for(&out.take(), 1).expect("seq→pad upload");
        assert!(voice.fm);
    }

    #[test]
    fn voice_lock_captures_live_fm_flag() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.melody_fm = true;
        model.phrases[4] = pad_with_one_note();
        model.phrases[4].voice_locked = false;
        model.phrases[4].fm = false;
        let reqs = edit_pad_and_tap_voice(&mut model, &mut out, 4);
        assert!(model.phrases[4].voice_locked);
        assert!(model.phrases[4].fm);
        let voice = clip_load_voice_for(&reqs, 4).expect("clip reload");
        assert!(voice.fm);
    }

    #[test]
    fn pad_name_persists_via_name_overlay() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Pads);
        model.pads_edit = true;
        model.show_pads_edit_chrome();
        model.pads_selected = 2;
        model.phrases[2] = pad_with_one_note();
        model.open_pad_name();
        assert!(model.pad_name_open);
        model.pad_name_buf = "FM BASS".into();
        model.commit_pad_name();
        assert!(!model.pad_name_open);
        assert_eq!(model.phrases[2].name, "FM BASS");
        assert_eq!(
            crate::phrases::pad_title(2, &model.phrases[2]),
            "A3 FM BASS"
        );
    }

    fn seq_launch_grids(reqs: &[Request]) -> Vec<String> {
        reqs.iter()
            .filter_map(|r| match r {
                Request::ClipLaunch { slot, quantize } if *slot == SEQ_CLIP_SLOT => {
                    Some(quantize.clone().unwrap_or_default())
                }
                _ => None,
            })
            .collect()
    }

    fn model_with_seeded_drum_backbone(q: ClipQuantize) -> NativeModel {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        model.clip_quantize = q;
        model.seq.bpm = 120.0;
        model.seq.seed_playing_backbone(
            vec![crate::seq::RecEvent {
                t: 0.0,
                on: true,
                channel: 9,
                note: 36,
                velocity: 100,
            }],
            2.0,
        );
        model
    }

    #[test]
    fn overdub_starts_the_loop_immediately_under_every_quantize_setting() {
        for q in [ClipQuantize::Off, ClipQuantize::Beat, ClipQuantize::Bar] {
            let mut model = model_with_seeded_drum_backbone(q);
            let mut out = Outbox::new();
            let rec = model.layout.nav_chrome_rec();
            model.finger_down(1, rec.x + 4, rec.y + 4, &mut out);
            model.finger_up(1, &mut out);
            assert_eq!(model.seq.state, crate::seq::SeqState::Overdub);
            assert_eq!(
                seq_launch_grids(&out.take()),
                vec!["off".to_string()],
                "{}: take clock starts on the REC press, so the loop must too",
                q.label()
            );
        }
    }

    #[test]
    fn pad_edit_clear_then_tap_empties_that_pad_and_the_engine_slot() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Pads);
        model.phrases[3] = pad_with_one_note();
        model.phrases[4] = pad_with_one_note();
        model.phrase_playing[3] = true;
        let r = model.layout.pads_edit;
        tap_rect(&mut model, &mut out, 1, r);
        let r = model.layout.pads_clear;
        tap_rect(&mut model, &mut out, 2, r);
        assert!(model.pads_clear_armed);
        let _ = out.take();
        let r = model.layout.phrase_cell(3);
        tap_rect(&mut model, &mut out, 3, r);
        assert!(model.phrases[3].empty);
        assert!(!model.phrase_playing[3]);
        assert!(!model.phrases[4].empty, "only the tapped pad is cleared");
        assert!(!model.pads_clear_armed, "CLEAR disarms after one pad");
        let reqs = out.take();
        assert!(reqs.iter().any(|r| matches!(r, Request::ClipClear { slot: 3 })));
        assert!(!reqs
            .iter()
            .any(|r| matches!(r, Request::ClipClear { slot } if *slot != 3)));
        assert!(
            !reqs.iter().any(|r| matches!(r, Request::ClipLaunch { .. })),
            "clearing must not launch the pad"
        );
    }

    #[test]
    fn pad_clear_arm_is_ignored_in_play_view_and_taps_launch_instead() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Pads);
        model.phrases[0] = pad_with_one_note();
        model.pads_edit = false;
        let clr = model.layout.pads_clear;
        model.finger_down(1, clr.x + 4, clr.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(!model.pads_clear_armed);
        let r = model.layout.phrase_cell(0);
        tap_rect(&mut model, &mut out, 2, r);
        assert!(!model.phrases[0].empty);
    }

    #[test]
    fn play_and_keep_still_follow_the_quantize_setting() {
        for q in [ClipQuantize::Off, ClipQuantize::Beat, ClipQuantize::Bar] {
            let mut model = model_with_seeded_drum_backbone(q);
            let mut out = Outbox::new();
            model.seq.state = crate::seq::SeqState::Stopped;
            let action = model.seq.toggle_play();
            model.apply_seq_action(action, &mut out);
            assert_eq!(seq_launch_grids(&out.take()), vec![q.wire().to_string()]);
        }
    }

    #[test]
    fn on_screen_drum_hits_under_qnt_bar_record_one_note_on_each() {
        let mut model = model_with_seeded_drum_backbone(ClipQuantize::Bar);
        let mut out = Outbox::new();
        let action = model.seq.toggle_record();
        model.apply_seq_action(action, &mut out);
        let kick = model.layout.kit_pad_cell(4);
        let a6 = model.layout.kit_pad_cell(5);
        for (id, cell) in [(1, kick), (2, a6), (3, kick)] {
            model.finger_down(id, cell.x + 4, cell.y + 4, &mut out);
            model.finger_up(id, &mut out);
        }
        assert_eq!(model.seq.recorded_on_notes(), vec![36, 37, 36]);
    }

    #[test]
    fn kaoss_slide_records_seq_gestures_not_midi_notes() {
        let mut model = model_on_kaoss();
        model.kaoss_out = OutMode::Local;
        assert!(matches!(
            model.seq.toggle_record(),
            crate::seq::SeqAction::Stop
        ));
        let mut out = Outbox::new();
        let a = model.layout.kaoss_cell(1, 3);
        let b = model.layout.kaoss_cell(10, 3);
        model.finger_down(1, a.x + 4, a.y + 4, &mut out);
        model.finger_move(1, b.x + 4, b.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(
            model.seq.recorded_on_notes().is_empty(),
            "Kaoss SEQ takes should not flatten to MIDI notes"
        );
        assert!(
            model.seq.recorded_gesture_count() >= 2,
            "slide should record down + move/up"
        );
        match model.seq.toggle_record() {
            crate::seq::SeqAction::Upload { events, .. } => {
                assert!(events.iter().any(|e| e.touch.as_deref() == Some("down")));
            }
            other => panic!("expected gesture upload, got {other:?}"),
        }
    }

    #[test]
    fn map_default_in_is_all_class_compliant_devices() {
        let model = NativeModel::new();
        assert!(
            model.midi_in_filter.is_empty(),
            "empty IN filter means listen to every hardware USB MIDI port"
        );
    }

    #[test]
    fn map_in_opens_picker_and_row_still_selects() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.midi_inputs = vec![
            "Midi Through:Midi Through Port-0 14:0".into(),
            "U2MIDI PRO:U2MIDI PRO MIDI 1 20:0".into(),
            "MPK mini 3".into(),
        ];
        model.switch_mode(UiMode::Ports, &mut out);
        out.take();
        let inn = model.layout.map_in;
        model.finger_down(1, inn.x + 8, inn.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.settings_picker, Some(SettingsPicker::MapIn));
        // index 0 = ALL, then hardware ports (Through skipped): U2MIDI, MPK
        model.apply_settings_picker(1, &mut out);
        assert!(model.midi_in_filter.contains("U2MIDI"));
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::MidiSelect {
                input: Some(ref s),
                ..
            } if s.contains("U2MIDI")
        )));
        model.close_settings_picker();
        let row = model.layout.map_in_row(2);
        model.finger_down(2, row.x + 8, row.y + 8, &mut out);
        model.finger_up(2, &mut out);
        assert!(model.midi_in_filter.contains("MPK"));
    }

    #[test]
    fn map_test_emits_a_c4() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Ports, &mut out);
        out.take();
        let test = model.layout.map_test;
        model.finger_down(1, test.x + 8, test.y + 8, &mut out);
        model.finger_up(1, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::MidiEmit {
                kind,
                note: Some(60),
                ..
            } if kind == "note_on"
        )));
    }

    #[test]
    fn map_channel_grid_sets_fanout() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Map, &mut out);
        out.take();
        let ch1 = model.layout.map_channel_cell(0);
        model.finger_down(1, ch1.x + 8, ch1.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.map_out_edit, Some(0));
        let ch6 = model.layout.map_channel_cell(5);
        model.finger_down(2, ch6.x + 8, ch6.y + 8, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(model.channel_map_bits[0], 1 << 5);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::ChannelMap { bits } if bits[0] == 1 << 5
        )));
        assert_eq!(
            midi_core::format_fanout_targets(model.channel_map_bits[0], 0).as_deref(),
            Some("6")
        );
        let done = model.layout.map_channel_done();
        model.finger_down(3, done.x + 8, done.y + 8, &mut out);
        model.finger_up(3, &mut out);
        assert_eq!(model.map_out_edit, None);
    }

    #[test]
    fn settings_ports_opens_port_picker() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Settings);
        let ports = model.layout.settings_map;
        model.finger_down(1, ports.x + 8, ports.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.mode, UiMode::Ports);
    }

    #[test]
    fn arp_home_tile_enables_the_engine_and_latches_root_retarget() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        let arp_idx = crate::layout::HOME_TILES
            .iter()
            .position(|(mode, _, _)| *mode == UiMode::Arp)
            .expect("ARP tile");
        let tile = model.layout.home_tile(arp_idx, 0);
        model.finger_down(1, tile.x + 8, tile.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.mode, UiMode::Arp);
        let batch = out.take();
        assert!(
            batch
                .iter()
                .any(|r| matches!(r, Request::SetArp { enabled: true, .. })),
            "entering ARP should arm the engine: {batch:?}"
        );

        let latch = model.layout.arp_tool(0);
        model.finger_down(2, latch.x + 4, latch.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!(model.arp.latch);
        let oct_plus = model.layout.arp_tool(5);
        let before = model.arp.octaves;
        model.finger_down(3, oct_plus.x + 4, oct_plus.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert_eq!(model.arp.octaves, before + 1);
        assert_eq!(
            model.status_line,
            format!(
                "ARP octaves {}",
                crate::arp::ArpUi::octaves_display(model.arp.octaves)
            )
        );
        let empty = model.layout.arp_step(8, 16);
        let len = model.arp.len;
        model.finger_down(4, empty.x + 4, empty.y + 4, &mut out);
        model.finger_up(4, &mut out);
        assert_eq!(
            model.arp.len, len,
            "far empty slots must not grow the pattern"
        );
        let batch = out.take();
        assert!(batch
            .iter()
            .any(|r| matches!(r, Request::SetArp { latch: true, .. })));
    }

    #[test]
    fn leave_arp_mode_keeps_latched_arp_running() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Arp, &mut out);
        model.arp.latch = true;
        assert!(!model.arp.feed_outside, "default OVER: no outside feed");
        model.arp.len = 3;
        model.arp.steps[0] = 0;
        model.arp.steps[1] = 4;
        model.arp.steps[2] = 7;
        out.take();

        model.switch_mode(UiMode::Synth, &mut out);
        let batch = out.take();
        assert!(
            !batch
                .iter()
                .any(|r| matches!(r, Request::SetArp { enabled: false, .. })),
            "latched leave must not disable the engine: {batch:?}"
        );
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::SetArp {
                    enabled: true,
                    latch: true,
                    capture: false,
                    ..
                }
            )),
            "default OVER leave must keep playback and disarm capture: {batch:?}"
        );
        assert!(
            !batch.iter().any(|r| matches!(r, Request::AllNotesOff)),
            "latched leave must not silence: {batch:?}"
        );
        assert!(model.arp.latch);
        assert_eq!(model.mode, UiMode::Synth);

        model.switch_mode(UiMode::Arp, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::SetArp {
                    enabled: true,
                    latch: true,
                    capture: true,
                    ..
                }
            )),
            "re-enter should reaffirm enabled+latch+capture: {batch:?}"
        );
        assert!(model.arp.latch);
        assert!(model.status_line.contains("LATCH"));
        assert_eq!(model.arp.len, 3);
        assert_eq!(&model.arp.steps[..3], &[0, 4, 7]);
    }

    #[test]
    fn leave_arp_with_feed_keeps_capture_armed() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Arp, &mut out);
        model.arp.latch = true;
        model.arp.feed_outside = true;
        out.take();

        model.switch_mode(UiMode::Chords, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::SetArp {
                    enabled: true,
                    latch: true,
                    capture: true,
                    ..
                }
            )),
            "FEED leave must keep capture armed: {batch:?}"
        );
    }

    #[test]
    fn arp_feed_outside_toggle_on_tool_row() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Arp);
        assert!(!model.arp.feed_outside);
        let feed = model.layout.arp_tool(1);
        assert_eq!(
            model.layout.hit(UiMode::Arp, feed.x + 4, feed.y + 4),
            Hit::ArpFeedOutside
        );
        model.finger_down(1, feed.x + 4, feed.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.arp.feed_outside);
        assert!(model.status_line.contains("FEED"));
        model.finger_down(2, feed.x + 4, feed.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!(!model.arp.feed_outside);
        assert!(model.status_line.contains("OVER"));
    }

    #[test]
    fn leave_arp_mode_stops_unlatched_arp() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Arp, &mut out);
        assert!(!model.arp.latch);
        out.take();

        model.switch_mode(UiMode::Home, &mut out);
        let batch = out.take();
        assert!(
            batch
                .iter()
                .any(|r| matches!(r, Request::SetArp { enabled: false, .. })),
            "unlatched leave must disable the engine: {batch:?}"
        );
        assert!(
            batch.iter().any(|r| matches!(r, Request::AllNotesOff)),
            "unlatched leave must silence: {batch:?}"
        );
    }

    #[test]
    fn panic_disables_latched_arp() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.arp.latch = true;
        model.panic_ui_state(&mut out);
        let batch = out.take();
        assert!(!model.arp.latch);
        assert!(
            batch
                .iter()
                .any(|r| matches!(r, Request::SetArp { enabled: false, .. })),
            "panic must disarm the arp engine: {batch:?}"
        );
    }

    fn rects_disjoint(a: Rect, b: Rect) -> bool {
        a.w <= 0
            || b.w <= 0
            || a.h <= 0
            || b.h <= 0
            || a.x + a.w <= b.x
            || b.x + b.w <= a.x
            || a.y + a.h <= b.y
            || b.y + b.h <= a.y
    }

    fn tap(model: &mut NativeModel, id: i32, rect: Rect, out: &mut Outbox) {
        model.finger_down(id, rect.x + rect.w / 2, rect.y + rect.h / 2, out);
        model.finger_up(id, out);
    }

    #[test]
    fn kaoss_footer_hold_labels_and_bpm_sheet() {
        let layout = Layout::new();
        assert!(
            layout.kaoss_hold.w >= 9 * 6 * 2 + 4,
            "HOLD NOTE needs scale-2 width, got {}",
            layout.kaoss_hold.w
        );
        assert!(
            layout.kaoss_fx_hold.w >= 7 * 6 * 2 + 4,
            "HOLD FX needs scale-2 width, got {}",
            layout.kaoss_fx_hold.w
        );
        assert!(layout.kaoss_hold.h >= 44 && layout.kaoss_fx_hold.h >= 44);
        assert!(layout.kaoss_bpm.h >= 44);
        assert!(rects_disjoint(layout.kaoss_hold, layout.kaoss_fx_hold));
        assert!(rects_disjoint(layout.kaoss_hold, layout.kaoss_oct_up));
        assert!(rects_disjoint(layout.kaoss_bpm, layout.kaoss_gate));
        assert!(rects_disjoint(layout.kaoss_bpm, layout.kaoss_full));
        assert!(rects_disjoint(layout.kaoss_full, layout.kaoss_settings_btn));
        for (name, rect) in [
            ("hold", layout.kaoss_hold),
            ("fx", layout.kaoss_fx_hold),
            ("bpm", layout.kaoss_bpm),
        ] {
            assert!(rect.x >= 0 && rect.y >= 0, "{name}");
            assert!(rect.x + rect.w <= 800 && rect.y + rect.h <= 480, "{name}");
        }
        assert_eq!(
            layout.hit(
                UiMode::Kaoss,
                layout.kaoss_hold.x + 4,
                layout.kaoss_hold.y + 4
            ),
            Hit::KaossHold
        );
        assert_eq!(
            layout.hit(
                UiMode::Kaoss,
                layout.kaoss_fx_hold.x + layout.kaoss_fx_hold.w - 4,
                layout.kaoss_fx_hold.y + 4
            ),
            Hit::KaossFxHold
        );
        assert_eq!(
            layout.hit(
                UiMode::Kaoss,
                layout.kaoss_bpm.x + layout.kaoss_bpm.w / 2,
                layout.kaoss_bpm.y + layout.kaoss_bpm.h / 2
            ),
            Hit::KaossBpm
        );
        let pad = layout.kaoss;
        assert!(matches!(
            layout.hit(UiMode::Kaoss, pad.x + pad.w / 2, pad.y + pad.h / 2),
            Hit::Kaoss { .. }
        ));
        // Former ±1/±5 cluster lived on this footer row. Those hits must be gone.
        let footer_y = layout.kaoss_bpm.y + layout.kaoss_bpm.h / 2;
        for x in (0..800).step_by(4) {
            assert!(
                !matches!(
                    layout.hit(UiMode::Kaoss, x, footer_y),
                    Hit::KaossBpmUp
                        | Hit::KaossBpmDown
                        | Hit::KaossBpmUp5
                        | Hit::KaossBpmDown5
                        | Hit::KaossBpmUp10
                        | Hit::KaossBpmDown10
                ),
                "old BPM nudge still hits the footer at x={x}"
            );
        }
        for (negative, step) in [
            (true, 10),
            (false, 10),
            (true, 5),
            (false, 5),
            (true, 1),
            (false, 1),
        ] {
            let btn = layout.kaoss_bpm_nudge_btn(negative, step);
            assert!(btn.h >= 44 && btn.y + btn.h <= 480);
            assert!(layout.content.contains(btn.x + 2, btn.y + 2));
        }
        let value = layout.kaoss_bpm_value_btn();
        let done = layout.kaoss_bpm_done_btn();
        assert!(rects_disjoint(value, layout.kaoss_bpm_nudge_btn(false, 10)));
        assert!(rects_disjoint(done, layout.kaoss_bpm_nudge_btn(false, 1)));
        assert!(done.y + done.h <= 480);

        let mut model = model_on_kaoss();
        let mut out = Outbox::new();
        let bpm_btn = model.layout.kaoss_bpm;
        tap(&mut model, 1, bpm_btn, &mut out);
        assert!(model.kaoss_bpm_open);
        assert!(!model.kaoss_bpm_numpad);
        let mid_x = model.layout.kaoss.x + model.layout.kaoss.w / 2;
        let mid_y = model.layout.kaoss.y + model.layout.kaoss.h / 2;
        let sheet_hit = model.layout.hit_kaoss_bpm(mid_x, mid_y, false);
        assert!(
            !matches!(
                sheet_hit,
                Hit::KaossBpmUp | Hit::KaossBpmDown | Hit::KaossBpmUp5 | Hit::KaossBpmDown5
            ),
            "pad center must not keep the old BPM cluster, got {sheet_hit:?}"
        );
        model.finger_down(2, mid_x, mid_y, &mut out);
        model.finger_up(2, &mut out);
        assert!(!model.kaoss_touching, "BPM sheet covers the pad");
        assert_eq!(model.bpm, 120.0);

        let nudge_up10 = model.layout.kaoss_bpm_nudge_btn(false, 10);
        tap(&mut model, 3, nudge_up10, &mut out);
        assert_eq!(model.bpm, 130.0);
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::Tempo { bpm } if (*bpm - 130.0).abs() < 0.01
        )));
        model.bpm = KAOSS_BPM_MIN;
        let nudge_down1 = model.layout.kaoss_bpm_nudge_btn(true, 1);
        tap(&mut model, 4, nudge_down1, &mut out);
        assert_eq!(model.bpm, KAOSS_BPM_MIN);
        model.bpm = KAOSS_BPM_MAX;
        tap(&mut model, 5, nudge_up10, &mut out);
        assert_eq!(model.bpm, KAOSS_BPM_MAX);
        out.take();

        let value_btn = model.layout.kaoss_bpm_value_btn();
        tap(&mut model, 6, value_btn, &mut out);
        assert!(model.kaoss_bpm_numpad);
        for (i, digit) in [9u8, 9, 9].into_iter().enumerate() {
            let key = model.layout.kaoss_bpm_numpad_key((digit as usize) - 1);
            tap(&mut model, 7 + i as i32, key, &mut out);
        }
        let ok_key = model.layout.kaoss_bpm_numpad_key(11);
        tap(&mut model, 10, ok_key, &mut out);
        assert_eq!(model.bpm, KAOSS_BPM_MAX, "999 must not apply");
        assert!(model.kaoss_bpm_numpad);
        assert!(
            model.status_line.contains("40"),
            "status should name the range, got {}",
            model.status_line
        );
        assert!(out
            .take()
            .iter()
            .all(|r| !matches!(r, Request::Tempo { .. })));

        let cancel_key = model.layout.kaoss_bpm_numpad_key(12);
        tap(&mut model, 11, cancel_key, &mut out);
        assert!(!model.kaoss_bpm_numpad);
        assert!(model.kaoss_bpm_open);
        assert_eq!(model.bpm, KAOSS_BPM_MAX);

        tap(&mut model, 12, value_btn, &mut out);
        tap(&mut model, 13, ok_key, &mut out);
        assert_eq!(model.bpm, KAOSS_BPM_MAX, "empty OK must not apply");
        assert!(model.kaoss_bpm_numpad);
        assert!(model.status_line.contains("40"));

        for (n, index) in [0usize, 10, 10].into_iter().enumerate() {
            let key = model.layout.kaoss_bpm_numpad_key(index);
            tap(&mut model, 20 + n as i32, key, &mut out);
        }
        let del_key = model.layout.kaoss_bpm_numpad_key(9);
        let five_key = model.layout.kaoss_bpm_numpad_key(4);
        tap(&mut model, 23, del_key, &mut out);
        tap(&mut model, 24, five_key, &mut out);
        tap(&mut model, 25, ok_key, &mut out);
        assert_eq!(model.bpm, 105.0, "100 then DEL then 5 is 105");
        assert!(!model.kaoss_bpm_numpad);
        assert!(model.kaoss_bpm_open);
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::Tempo { bpm } if (*bpm - 105.0).abs() < 0.01
        )));

        let done_btn = model.layout.kaoss_bpm_done_btn();
        tap(&mut model, 26, done_btn, &mut out);
        assert!(!model.kaoss_bpm_open);

        tap(&mut model, 27, bpm_btn, &mut out);
        tap(&mut model, 28, value_btn, &mut out);
        assert!(model.kaoss_bpm_numpad);
        let back = model.layout.nav_back();
        model.finger_down(29, back.x + 4, back.y + 4, &mut out);
        model.finger_up(29, &mut out);
        assert!(!model.kaoss_bpm_numpad, "back leaves the tempo sheet");
        assert!(model.kaoss_bpm_open);
        model.finger_down(30, back.x + 4, back.y + 4, &mut out);
        model.finger_up(30, &mut out);
        assert!(!model.kaoss_bpm_open, "back closes the tempo sheet");

        tap(&mut model, 31, bpm_btn, &mut out);
        let power = model.layout.nav_power();
        model.finger_down(30, power.x + 4, power.y + 4, &mut out);
        model.finger_up(30, &mut out);
        assert!(model.power_menu_open, "power still wins over the sheet");
        assert!(!model.kaoss_bpm_open);
    }

    #[test]
    fn home_edit_button_toggles_layout_editor() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Home);
        assert!(!model.home_edit);
        assert_eq!(
            model.home_tile_order,
            crate::layout::default_home_tile_order()
        );
        let edit = model.layout.home_edit_btn(model.home_scroll);
        model.finger_down(1, edit.x + 4, edit.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.home_edit);
        model.finger_down(2, edit.x + 4, edit.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!(!model.home_edit);
    }

    #[test]
    fn home_edit_drag_scrolls_chrome_with_tiles_instead_of_tapping() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Home);
        let edit = model.layout.home_edit_btn(0);
        let start_y = edit.y + 4;
        model.finger_down(1, edit.x + 4, start_y, &mut out);
        model.finger_move(1, edit.x + 4, start_y - 40, &mut out);
        model.finger_up(1, &mut out);
        assert!(!model.home_edit, "drag on EDIT must scroll, not toggle");
        assert!(
            model.home_scroll >= 30,
            "home chrome scroll should track the drag, got {}",
            model.home_scroll
        );
        let edit_now = model.layout.home_edit_btn(model.home_scroll);
        assert!(
            edit_now.y < edit.y,
            "EDIT button must move with the tiles"
        );
    }

    #[test]
    fn kaoss_settings_drag_on_button_scrolls_without_activating() {
        let mut model = model_on_kaoss();
        let mut out = Outbox::new();
        model.open_kaoss_settings();
        assert!(model.kaoss_settings_open);
        let before_show_all = model.kaoss_show_all;
        let btn = model
            .layout
            .kaoss_settings_row(Layout::KAOSS_SET_SHOW_ALL_Y, 0, 48);
        let start_y = btn.y + 8;
        model.finger_down(1, btn.x + 8, start_y, &mut out);
        model.finger_move(1, btn.x + 8, start_y - 50, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(
            model.kaoss_show_all, before_show_all,
            "drag starting on a settings button must not toggle it"
        );
        assert!(
            model.kaoss_settings_scroll >= 40,
            "expected scroll from button drag, got {}",
            model.kaoss_settings_scroll
        );
    }

    #[test]
    fn kaoss_settings_tap_on_button_still_activates() {
        let mut model = model_on_kaoss();
        let mut out = Outbox::new();
        model.open_kaoss_settings();
        let before = model.kaoss_show_all;
        let btn = model
            .layout
            .kaoss_settings_row(Layout::KAOSS_SET_SHOW_ALL_Y, 0, 48);
        model.finger_down(1, btn.x + 8, btn.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert_ne!(model.kaoss_show_all, before);
        assert_eq!(model.kaoss_settings_scroll, 0);
    }

    #[test]
    fn home_tile_drag_reorders_and_session_roundtrips() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Home);
        let edit = model.layout.home_edit_btn(model.home_scroll);
        model.finger_down(1, edit.x + 4, edit.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.home_edit);

        let from = model.home_tile_order.iter().position(|m| *m == UiMode::Kaoss)
            .expect("kaoss");
        let to = 0usize;
        assert_ne!(from, to);
        let src = model.layout.home_grid_for(model.home_tile_order.len())
            .cell_rect(from, 0);
        let dst = model.layout.home_grid_for(model.home_tile_order.len())
            .cell_rect(to, 0);
        model.finger_down(2, src.x + 8, src.y + 8, &mut out);
        // Move past scroll thresh so the gesture becomes a drag.
        model.finger_move(2, src.x + 8, src.y + 8 - 20, &mut out);
        model.finger_move(2, dst.x + 8, dst.y + 8, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(model.home_tile_order[0], UiMode::Kaoss);

        // DONE persists.
        model.finger_down(3, edit.x + 4, edit.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert!(!model.home_edit);

        let saved = model.capture_session();
        assert_eq!(saved.home_tiles.first().map(String::as_str), Some("kaoss"));
        let mut fresh = NativeModel::new();
        fresh.apply_session(&saved, &mut out);
        assert_eq!(fresh.home_tile_order[0], UiMode::Kaoss);
        assert_eq!(fresh.home_tile_order.len(), crate::layout::HOME_TILES.len());
        // Tapping slot 0 now opens Kaoss.
        fresh.set_mode(UiMode::Home);
        let tile = fresh
            .layout
            .home_grid_for(fresh.home_tile_order.len())
            .cell_rect(0, 0);
        fresh.finger_down(4, tile.x + 8, tile.y + 8, &mut out);
        fresh.finger_up(4, &mut out);
        assert_eq!(fresh.mode, UiMode::Kaoss);
    }

    #[test]
    fn home_tile_order_merges_new_shipping_tiles_on_load() {
        let mut out = Outbox::new();
        let mut s = NativeModel::new().capture_session();
        // Pretend an older build only knew a few tiles.
        s.home_tiles = vec!["kaoss".into(), "synth".into()];
        let mut model = NativeModel::new();
        model.apply_session(&s, &mut out);
        assert_eq!(model.home_tile_order[0], UiMode::Kaoss);
        assert_eq!(model.home_tile_order[1], UiMode::Synth);
        assert_eq!(model.home_tile_order.len(), crate::layout::HOME_TILES.len());
        assert!(model.home_tile_order.contains(&UiMode::Wave));
        assert!(model.home_tile_order.contains(&UiMode::Settings));
    }

    #[test]
    fn kaoss_destroy_scream_drives_isolator_and_drive() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Kaoss);
        let scream = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "scream")
            .expect("scream program");
        model.set_kaoss_program(scream, &mut out);
        let prog = kaoss_ui::program(model.kaoss_program);
        assert!(prog.uses_punch_destroy());
        let pad = model.layout.kaoss;
        // Left side + top → LPF isolator + drive scream.
        model.finger_down(1, pad.x + pad.w / 8, pad.y + 8, &mut out);
        assert!(
            model.punch_amount[jambox_core::PUNCH_LPF as usize] > 0.2,
            "left X should engage LPF"
        );
        assert!(model.fx_voice[0] > 0.5, "top Y should raise drive");
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::PunchFx {
                    slot: s,
                    ..
                } if *s == jambox_core::PUNCH_LPF
            )),
            "expected punch LPF: {batch:?}"
        );
        model.finger_up(1, &mut out);
        assert!(
            model.punch_amount[jambox_core::PUNCH_LPF as usize] < 0.05
                || !model.punch_armed[jambox_core::PUNCH_LPF as usize],
            "lift should spring Punch isolator"
        );
    }

    #[test]
    fn kaoss_destroy_vinyl_drives_tape_and_crush() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Kaoss);
        let vinyl = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "vinyl")
            .expect("vinyl program");
        model.set_kaoss_program(vinyl, &mut out);
        let pad = model.layout.kaoss;
        // Right-ish + top → tape slowdown + crush.
        model.finger_down(1, pad.x + (pad.w * 3) / 4, pad.y + 8, &mut out);
        assert!(
            model.punch_amount[jambox_core::PUNCH_TAPE as usize] > 0.4,
            "right X should raise TAPE"
        );
        assert!(
            model.punch_amount[jambox_core::PUNCH_CRUSH as usize] > 0.5,
            "top Y should raise CRUSH"
        );
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::PunchFx {
                    slot: s,
                    ..
                } if *s == jambox_core::PUNCH_TAPE
            )),
            "expected punch TAPE: {batch:?}"
        );
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::PunchFx {
                    slot: s,
                    ..
                } if *s == jambox_core::PUNCH_CRUSH
            )),
            "expected punch CRUSH: {batch:?}"
        );
        model.finger_up(1, &mut out);
        assert!(
            model.punch_amount[jambox_core::PUNCH_TAPE as usize] < 0.05
                || !model.punch_armed[jambox_core::PUNCH_TAPE as usize],
            "lift should spring Punch tape"
        );
    }

    #[test]
    fn kaoss_destroy_drop_drives_drop_and_isolator() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Kaoss);
        let drop = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "drop")
            .expect("drop program");
        model.set_kaoss_program(drop, &mut out);
        let pad = model.layout.kaoss;
        // Far right + bottom-ish Y → drop amount + HPF isolator (Y above center).
        model.finger_down(1, pad.x + (pad.w * 7) / 8, pad.y + pad.h / 8, &mut out);
        assert!(
            model.punch_amount[jambox_core::PUNCH_DROP as usize] > 0.5,
            "right X should raise DROP"
        );
        assert!(
            model.punch_amount[jambox_core::PUNCH_HPF as usize] > 0.2
                || model.punch_amount[jambox_core::PUNCH_LPF as usize] > 0.2,
            "Y off-center should engage isolator"
        );
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::PunchFx {
                    slot: s,
                    ..
                } if *s == jambox_core::PUNCH_DROP
            )),
            "expected punch DROP: {batch:?}"
        );
        model.finger_up(1, &mut out);
    }

    #[test]
    fn kaoss_destroy_scream_index_stable_after_slice_retirement() {
        // SCREAM was appended before SLICE; VINYL takes the old SLICE index so
        // saved kaoss_program / favs for SCREAM keep working.
        let scream = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "scream")
            .expect("scream");
        let vinyl = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "vinyl")
            .expect("vinyl");
        assert_eq!(vinyl, scream + 1, "VINYL replaces retired SLICE slot");
        assert!(!kaoss_ui::KAOSS_PROGRAMS.iter().any(|p| p.id == "slice"));
    }

    #[test]
    fn kaoss_prog_favs_assign_recall_clear_and_persist() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Kaoss);
        // Fav chips only hit while program select is open.
        model.toggle_kaoss_picker(KaossPicker::Program);
        // Clear F1 so assign path is exercised.
        model.kaoss_prog_favs[0] = kaoss_ui::KAOSS_FAV_EMPTY;
        let lead = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "lead")
            .unwrap();
        model.set_kaoss_program(lead, &mut out);
        let f1 = model.layout.kaoss_fav_cell(0);
        tap(&mut model, 1, f1, &mut out);
        assert_eq!(model.kaoss_prog_favs[0] as usize, lead);

        let filter = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "filter")
            .unwrap();
        model.set_kaoss_program(filter, &mut out);
        tap(&mut model, 2, f1, &mut out);
        assert_eq!(model.kaoss_program, lead, "F1 should recall LEAD");

        tap(&mut model, 3, f1, &mut out);
        assert_eq!(
            model.kaoss_prog_favs[0],
            kaoss_ui::KAOSS_FAV_EMPTY,
            "tap active fav clears"
        );

        model.kaoss_prog_favs[0] = filter as u16;
        let saved = model.capture_session();
        assert_eq!(saved.kaoss_prog_favs[0] as usize, filter);
        let mut fresh = NativeModel::new();
        fresh.apply_session(&saved, &mut out);
        assert_eq!(fresh.kaoss_prog_favs[0] as usize, filter);
    }

    #[test]
    fn kaoss_pan_status_lines_name_their_category() {
        use kaoss_ui::KaossProgramFilter;
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Kaoss);
        let abs = |id: &str| {
            kaoss_ui::KAOSS_PROGRAMS
                .iter()
                .position(|p| p.id == id)
                .unwrap()
        };
        let (fx_pan, midi_pan) = (abs("sweep"), abs("pan"));

        for (filter, target, want) in [
            (KaossProgramFilter::Fx, fx_pan, "program FX PAN"),
            (KaossProgramFilter::Midi, midi_pan, "program MIDI PAN"),
        ] {
            model.kaoss_prog_filter = filter;
            model.toggle_kaoss_picker(KaossPicker::Program);
            let row = kaoss_ui::program_picker_index(model.kaoss_show_all, filter, target)
                .expect("PAN listed under its own filter");
            model.apply_kaoss_picker(row, &mut out);
            assert_eq!(model.kaoss_program, target);
            assert_eq!(model.status_line, want);
        }

        model.toggle_kaoss_picker(KaossPicker::Program);
        model.kaoss_prog_favs[0] = kaoss_ui::KAOSS_FAV_EMPTY;
        model.kaoss_prog_favs[1] = kaoss_ui::KAOSS_FAV_EMPTY;
        let (f1, f2) = (model.layout.kaoss_fav_cell(0), model.layout.kaoss_fav_cell(1));
        tap(&mut model, 1, f1, &mut out);
        assert_eq!(model.status_line, "F1 ← MIDI PAN");
        model.set_kaoss_program(fx_pan, &mut out);
        tap(&mut model, 2, f2, &mut out);
        assert_eq!(model.status_line, "F2 ← FX PAN");
        tap(&mut model, 3, f1, &mut out);
        assert_eq!(model.kaoss_program, midi_pan);
        assert_eq!(model.status_line, "F1 → MIDI PAN");
    }

    fn user_kaoss_scroll_to_bottom(model: &mut NativeModel) {
        model.set_scroll_offset(ScrollKind::KaossProgEditor, 9999);
    }

    fn user_kaoss_tap_row(model: &mut NativeModel, row: kaoss_ui::KaossEdRow, out: &mut Outbox) {
        let rect = model
            .layout
            .kaoss_prog_ed_row(row.index(), model.kaoss_prog_editor_scroll);
        assert!(
            model.layout.content.contains(rect.x + 4, rect.y + rect.h / 2),
            "{row:?} row must be on screen at scroll {}",
            model.kaoss_prog_editor_scroll
        );
        tap(model, 1, rect, out);
    }

    #[test]
    fn user_kaoss_new_then_save_creates_active_program() {
        let mut model = model_on_kaoss();
        let mut out = Outbox::new();
        model.toggle_kaoss_picker(KaossPicker::Program);
        let new_btn = model.layout.kaoss_prog_new_btn();
        tap(&mut model, 1, new_btn, &mut out);
        assert!(model.kaoss_prog_editor_open);
        assert_eq!(model.kaoss_prog_editor_edit_index, None);
        assert!(model.kaoss_picker.is_none());

        user_kaoss_scroll_to_bottom(&mut model);
        user_kaoss_tap_row(&mut model, kaoss_ui::KaossEdRow::Save, &mut out);
        assert!(!model.kaoss_prog_editor_open);
        assert_eq!(model.user_kaoss_programs.len(), 1);
        assert_eq!(model.kaoss_user_active, Some(0));
        assert_eq!(model.active_kaoss_ref(), kaoss_ui::ActiveKaossRef::User(0));
        assert!(model.kaoss_prog().note);
        let s = model.capture_session();
        assert_eq!(s.user_kaoss_programs.len(), 1);
        assert_eq!(s.kaoss_user_active, Some(0));
    }

    #[test]
    fn user_kaoss_editor_rows_are_fat_and_cancel_discards() {
        let mut model = model_on_kaoss();
        let mut out = Outbox::new();
        model.open_kaoss_prog_editor(None);
        for row in kaoss_ui::KaossEdRow::ALL {
            assert_eq!(model.layout.kaoss_prog_ed_row(row.index(), 0).h, 48);
        }
        user_kaoss_scroll_to_bottom(&mut model);
        user_kaoss_tap_row(&mut model, kaoss_ui::KaossEdRow::Cancel, &mut out);
        assert!(!model.kaoss_prog_editor_open);
        assert!(model.user_kaoss_programs.is_empty());
        assert_eq!(model.kaoss_user_active, None);
    }

    #[test]
    fn user_kaoss_picker_selects_user_and_builtin_clears_it() {
        let mut model = model_on_kaoss();
        let mut out = Outbox::new();
        model.user_kaoss_programs.push(kaoss_ui::UserKaossProgram::default_new("user_1"));
        model.kaoss_prog_filter = KaossProgramFilter::All;
        let builtins = kaoss_ui::program_count(model.kaoss_show_all, KaossProgramFilter::All);
        assert_eq!(model.kaoss_picker_count(KaossPicker::Program), builtins + 1);

        model.toggle_kaoss_picker(KaossPicker::Program);
        model.apply_kaoss_picker(builtins, &mut out);
        assert_eq!(model.kaoss_user_active, Some(0));
        assert_eq!(model.kaoss_prog_label(), "USER");

        model.toggle_kaoss_picker(KaossPicker::Program);
        model.apply_kaoss_picker(0, &mut out);
        assert_eq!(model.kaoss_user_active, None);
        assert_eq!(model.active_kaoss_ref(), kaoss_ui::ActiveKaossRef::Builtin(0));
    }

    #[test]
    fn user_kaoss_favs_recall_builtin_and_user() {
        let mut model = model_on_kaoss();
        let mut out = Outbox::new();
        model.user_kaoss_programs.push(kaoss_ui::UserKaossProgram::default_new("user_1"));
        model.kaoss_prog_favs = [kaoss_ui::KAOSS_FAV_EMPTY; kaoss_ui::KAOSS_FAV_SLOTS];
        model.set_kaoss_active(kaoss_ui::ActiveKaossRef::User(0), &mut out);
        model.tap_kaoss_fav(0, &mut out);
        let encoded = kaoss_ui::fav_from_active(kaoss_ui::ActiveKaossRef::User(0));
        assert_eq!(model.kaoss_prog_favs[0], encoded);
        model.kaoss_prog_favs[1] = 3;
        model.tap_kaoss_fav(1, &mut out);
        assert_eq!(model.kaoss_user_active, None);
        assert_eq!(model.kaoss_program, 3);
        model.tap_kaoss_fav(0, &mut out);
        assert_eq!(model.kaoss_user_active, Some(0));
    }

    #[test]
    fn user_kaoss_midi_cc_axis_emits_on_apply_and_rests_on_lift() {
        let mut model = model_on_kaoss();
        model.kaoss_out = OutMode::Usb;
        let mut user = kaoss_ui::UserKaossProgram::default_new("user_1");
        user.note = false;
        user.y = kaoss_ui::KaossAxisSource::MidiCc {
            cc: 1,
            rest: kaoss_ui::KaossCcRest::Zero,
        };
        model.user_kaoss_programs.push(user);
        let mut out = Outbox::new();
        model.set_kaoss_active(kaoss_ui::ActiveKaossRef::User(0), &mut out);
        out.take();
        assert_eq!(
            model.kaoss_prog_category(),
            kaoss_ui::KaossProgramCategory::Midi
        );
        let k = model.layout.kaoss;
        model.finger_down(1, k.x + k.w / 2, k.y + 6, &mut out);
        let down = out.take();
        assert!(
            midi_ccs(&down, 1).iter().any(|v| *v > 100),
            "Y drives CC1: {down:?}"
        );
        assert!(
            !down.iter().any(|r| matches!(r, Request::Touch { .. })),
            "non-note user program must not start a note"
        );
        model.finger_up(1, &mut out);
        let lift = out.take();
        assert!(midi_ccs(&lift, 1).contains(&0), "rest value on lift: {lift:?}");
    }

    #[test]
    fn user_kaoss_note_program_plays_and_emits_cc() {
        let mut model = model_on_kaoss();
        model.kaoss_out = OutMode::Both;
        let mut user = kaoss_ui::UserKaossProgram::default_new("user_1");
        user.y = kaoss_ui::KaossAxisSource::MidiCc {
            cc: 11,
            rest: kaoss_ui::KaossCcRest::Full,
        };
        model.user_kaoss_programs.push(user);
        let mut out = Outbox::new();
        model.set_kaoss_active(kaoss_ui::ActiveKaossRef::User(0), &mut out);
        out.take();
        let k = model.layout.kaoss;
        model.finger_down(1, k.x + k.w / 2, k.y + 6, &mut out);
        let down = out.take();
        assert!(down.iter().any(|r| matches!(r, Request::Touch { .. })));
        assert!(midi_ccs(&down, 11).iter().any(|v| *v > 100));
    }

    #[test]
    fn user_kaoss_param_axis_drives_named_param() {
        let mut model = model_on_kaoss();
        let mut user = kaoss_ui::UserKaossProgram::default_new("user_1");
        user.note = false;
        user.x = kaoss_ui::KaossAxisSource::Param {
            id: kaoss_ui::KaossParamId::Drive,
        };
        user.y = kaoss_ui::KaossAxisSource::Param {
            id: kaoss_ui::KaossParamId::Tone,
        };
        model.user_kaoss_programs.push(user);
        let mut out = Outbox::new();
        model.set_kaoss_active(kaoss_ui::ActiveKaossRef::User(0), &mut out);
        out.take();
        let k = model.layout.kaoss;
        model.finger_down(1, k.x + k.w - 6, k.y + 6, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Synth { param, .. } if param == "tone"
        )));
    }

    #[test]
    fn user_kaoss_axis_picker_and_name_keyboard_edit_the_draft() {
        let mut model = model_on_kaoss();
        let mut out = Outbox::new();
        model.open_kaoss_prog_editor(None);
        user_kaoss_tap_row(&mut model, kaoss_ui::KaossEdRow::YSource, &mut out);
        assert!(model.kaoss_axis_picker_open);
        let cc_row = kaoss_ui::axis_catalog_index(&kaoss_ui::KaossAxisSource::MidiCc {
            cc: 1,
            rest: kaoss_ui::KaossCcRest::Zero,
        });
        let scroll = (cc_row as i32 * crate::layout::Layout::KAOSS_ED_PITCH).saturating_sub(40);
        model.set_scroll_offset(ScrollKind::KaossProgEditor, scroll);
        let rect = model
            .layout
            .kaoss_prog_ed_row(cc_row, model.kaoss_prog_editor_scroll);
        tap(&mut model, 1, rect, &mut out);
        assert!(!model.kaoss_axis_picker_open);
        assert!(model.kaoss_prog_editor_draft.y.midi_cc().is_some());

        user_kaoss_tap_row(&mut model, kaoss_ui::KaossEdRow::YName, &mut out);
        assert!(model.kaoss_prog_name_open);
        model.kaoss_prog_name_buf.clear();
        model.type_kaoss_prog_name(0);
        model.type_kaoss_prog_name(1);
        let ok = model.layout.fm_name_ok();
        tap(&mut model, 1, ok, &mut out);
        assert!(!model.kaoss_prog_name_open);
        assert_eq!(model.kaoss_prog_editor_draft.y_axis_name, "QW");
        assert!(model.kaoss_prog_editor_draft.y_chrome().starts_with("Y QW"));
    }

    #[test]
    fn user_kaoss_session_roundtrip_and_stale_active_index() {
        let mut model = model_on_kaoss();
        let mut out = Outbox::new();
        model.user_kaoss_programs.push(kaoss_ui::UserKaossProgram::default_new("user_1"));
        model.kaoss_user_active = Some(0);
        let snap = model.capture_session();
        let mut other = NativeModel::new();
        other.apply_session(&snap, &mut out);
        assert_eq!(other.user_kaoss_programs.len(), 1);
        assert_eq!(other.kaoss_user_active, Some(0));
        let mut stale = snap.clone();
        stale.user_kaoss_programs.clear();
        other.apply_session(&stale, &mut out);
        assert_eq!(other.kaoss_user_active, None);
    }

    #[test]
    fn user_kaoss_edit_and_delete_saved_program() {
        let mut model = model_on_kaoss();
        let mut out = Outbox::new();
        model.user_kaoss_programs.push(kaoss_ui::UserKaossProgram::default_new("user_1"));
        model.set_kaoss_active(kaoss_ui::ActiveKaossRef::User(0), &mut out);
        model.toggle_kaoss_picker(KaossPicker::Program);
        let edit = model.layout.kaoss_prog_edit_btn();
        tap(&mut model, 1, edit, &mut out);
        assert_eq!(model.kaoss_prog_editor_edit_index, Some(0));
        user_kaoss_scroll_to_bottom(&mut model);
        user_kaoss_tap_row(&mut model, kaoss_ui::KaossEdRow::Delete, &mut out);
        assert!(model.user_kaoss_programs.is_empty());
        assert_eq!(model.kaoss_user_active, None);
        assert!(!model.kaoss_prog_editor_open);
    }
}
