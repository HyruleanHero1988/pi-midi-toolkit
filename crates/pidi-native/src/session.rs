//! Session autosave (`settings.json`) — synth + kaoss + tempo snapshot.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::font::FontStyle;
use midi_core::{MidiDest, StickRange};

/// Stored MIDI/audio routing preference (engine may still always play local).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum OutMode {
    Local,
    Usb,
    #[default]
    Both,
}

impl OutMode {
    pub const ALL: [Self; 3] = [Self::Local, Self::Usb, Self::Both];

    pub fn cycle(self) -> Self {
        match self {
            Self::Local => Self::Usb,
            Self::Usb => Self::Both,
            Self::Both => Self::Local,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Local => "OUT: LOCAL",
            Self::Usb => "OUT: USB",
            Self::Both => "OUT: BOTH",
        }
    }

    /// Compact label for narrow chrome / pad buttons.
    pub fn short_label(self) -> &'static str {
        match self {
            Self::Local => "LOCAL",
            Self::Usb => "USB",
            Self::Both => "BOTH",
        }
    }

    pub fn wire(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Usb => "usb",
            Self::Both => "both",
        }
    }

    pub fn includes_local(self) -> bool {
        matches!(self, Self::Local | Self::Both)
    }

    pub fn includes_usb(self) -> bool {
        matches!(self, Self::Usb | Self::Both)
    }

    pub fn color(self) -> u32 {
        match self {
            Self::Local => 0x3c3836,
            Self::Usb => 0x458588,
            Self::Both => 0x689d6a,
        }
    }
}

/// Launch/stop grid for Pads / SEQ / Songs. Maps onto `jambox_core::Quantize`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ClipQuantize {
    Off,
    Beat,
    #[default]
    Bar,
}

impl ClipQuantize {
    pub const ALL: [Self; 3] = [Self::Bar, Self::Beat, Self::Off];

    pub fn cycle(self) -> Self {
        match self {
            Self::Bar => Self::Beat,
            Self::Beat => Self::Off,
            Self::Off => Self::Bar,
        }
    }

    pub fn wire(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Beat => "beat",
            Self::Bar => "bar",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "QNT OFF",
            Self::Beat => "QNT BEAT",
            Self::Bar => "QNT BAR",
        }
    }

    pub fn color(self) -> u32 {
        match self {
            Self::Off => 0x3c3836,
            Self::Beat => 0x458588,
            Self::Bar => 0x689d6a,
        }
    }
}

/// Where KAOSS pad FX (echo / reverb / drive / flange) lands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum KaossFxTarget {
    #[default]
    Voice,
    Drums,
    Both,
}

impl KaossFxTarget {
    pub fn label(self) -> &'static str {
        match self {
            Self::Voice => "VOICE",
            Self::Drums => "DRUMS",
            Self::Both => "BOTH",
        }
    }

    pub fn set_label(self) -> &'static str {
        match self {
            Self::Voice => "SET VOX",
            Self::Drums => "SET DRM",
            Self::Both => "SET BOTH",
        }
    }

    pub fn color(self) -> u32 {
        match self {
            Self::Voice => 0xb16286,
            Self::Drums => 0xd79921,
            Self::Both => 0x689d6a,
        }
    }

    pub fn includes_voice(self) -> bool {
        matches!(self, Self::Voice | Self::Both)
    }

    pub fn includes_drums(self) -> bool {
        matches!(self, Self::Drums | Self::Both)
    }

    pub const ALL: [KaossFxTarget; 3] = [Self::Voice, Self::Drums, Self::Both];
}

/// When FX→VOICE is selected, whether insert edits hit live keys, the SEQ clip bus, or both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum VoiceFxScope {
    #[default]
    Live,
    Seq,
    Both,
}

impl VoiceFxScope {
    pub const ALL: [Self; 3] = [Self::Live, Self::Seq, Self::Both];

    pub fn label(self) -> &'static str {
        match self {
            Self::Live => "LIVE",
            Self::Seq => "SEQ",
            Self::Both => "BOTH",
        }
    }

    pub fn includes_live(self) -> bool {
        matches!(self, Self::Live | Self::Both)
    }

    pub fn includes_seq(self) -> bool {
        matches!(self, Self::Seq | Self::Both)
    }

    pub fn color(self) -> u32 {
        match self {
            Self::Live => 0xb16286,
            Self::Seq => 0x689d6a,
            Self::Both => 0xd79921,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionState {
    pub version: u32,
    pub bpm: f32,
    pub morph: f32,
    pub tone: f32,
    pub level: f32,
    /// Kit bus trim. Missing in old sessions → unity (1.0).
    #[serde(default = "default_drum_level")]
    pub drum_level: f32,
    /// USB mic / line trim (0..1). Missing in old sessions → muted.
    #[serde(default)]
    pub input_level: f32,
    /// SEQ / songs key trim (0..2, unity 1.0). Missing in old sessions → 1.0.
    #[serde(default = "default_seq_level")]
    pub seq_level: f32,
    #[serde(default = "default_seq_level")]
    pub seq_drum_level: f32,
    #[serde(default = "default_seq_level")]
    pub seq_kaoss_level: f32,
    pub attack: f32,
    /// Global ADSR decay (0..1). Missing in old sessions → moderate decay.
    #[serde(default = "default_env_decay")]
    pub env_decay: f32,
    /// Global ADSR sustain level (0..1). Missing → 1.0 (legacy AR hold).
    #[serde(default = "default_env_sustain")]
    pub env_sustain: f32,
    pub release: f32,
    /// SYNTH DRIFT. 0.5 = no pitch glide on release. Missing → center.
    #[serde(default = "default_release_drift")]
    pub release_drift: f32,
    /// Wavetable stereo width. Missing in old sessions → 0.6 (audible A/B image).
    #[serde(default = "default_synth_width")]
    pub synth_width: f32,
    pub morph_a: u16,
    pub morph_b: u16,
    /// On-screen synth keyboard octave relative to C4 (−3..+3).
    #[serde(default)]
    pub synth_octave: i8,
    pub kaoss_scale_index: u8,
    pub kaoss_key: u8,
    /// Left-edge MIDI note of the Kaoss pad (C1..C8).
    #[serde(default = "default_kaoss_root_midi")]
    pub kaoss_root_midi: u8,
    pub kaoss_octaves: u8,
    pub kaoss_program: usize,
    /// Instant PROG recall slots (`u16::MAX` = empty). Missing → factory defaults.
    #[serde(default = "default_kaoss_prog_favs")]
    pub kaoss_prog_favs: [u16; 6],
    pub kaoss_gate: usize,
    pub kaoss_hold: bool,
    /// When true, Kaoss FX stays at the lift position. When false, it springs back.
    #[serde(default)]
    pub kaoss_fx_hold: bool,
    pub fx_bus: [f32; 3],
    /// Per-voice flanger wet (SYNTH FLANGE / FX→VOICE).
    #[serde(default)]
    pub fx_flanger: f32,
    /// Per-voice flanger LFO rate. Missing in old sessions → engine default.
    #[serde(default = "default_fx_flanger_rate")]
    pub fx_flanger_rate: f32,
    /// Global bus flanger wet (FX→BUS FLANGE).
    #[serde(default)]
    pub fx_bus_flanger: f32,
    /// Per-voice chorus wet (FX→VOICE CHORUS).
    #[serde(default)]
    pub fx_chorus: f32,
    /// Per-voice phaser wet (FX→VOICE PHASER).
    #[serde(default)]
    pub fx_phaser: f32,
    /// Global bus chorus wet (FX→BUS CHORUS).
    #[serde(default)]
    pub fx_bus_chorus: f32,
    /// Global bus phaser wet (FX→BUS PHASER).
    #[serde(default)]
    pub fx_bus_phaser: f32,
    /// KAOSS pad FX destination: voice insert, kit-group insert, or both.
    #[serde(default)]
    pub kaoss_fx_target: KaossFxTarget,
    /// FX page VOICE insert scope: live keys vs SEQ clip insert.
    #[serde(default)]
    pub fx_voice_scope: VoiceFxScope,
    /// Buffer FX precedence for TAPE / RPT / DROP. Missing → T>R>D.
    #[serde(default)]
    pub punch_buffer_prio: u8,
    /// RPT refresh vs hold. Missing → refresh (morphs into new audio).
    #[serde(default)]
    pub punch_rpt_mode: u8,
    /// 0 = beat grid, 1 = smooth capture span.
    #[serde(default)]
    pub punch_grid_mode: u8,
    /// Bank A pads arm punch FX. Missing → on (previous FX-page behavior).
    #[serde(default = "default_full_velocity")]
    pub punch_pads_fx: bool,
    /// Pad aftertouch sets punch pad amount on FX. Missing → off.
    #[serde(default)]
    pub punch_aftertouch: bool,
    /// Mix pre-punch (dry) alongside wet FX. Missing → off (wet replaces).
    #[serde(default)]
    pub punch_dry: bool,
    /// Idle punch-history rings. Missing → on, so GRAB still has a pre-roll.
    #[serde(default = "default_punch_history")]
    pub punch_history: bool,
    /// KAOSS↔Punch link: Punch rack slot index sculpted from the pad strip.
    /// Missing / None = off. Pad stays the instrument; Punch stays the rack.
    #[serde(default)]
    pub kaoss_punch_link: Option<u8>,
    /// Dry capture passthrough. Missing → off, so punch-in stays the mix path.
    #[serde(default)]
    pub input_bypass: bool,
    #[serde(default)]
    pub kaoss_show_all: bool,
    /// PROG picker filter chip: "note" | "fx" | "midi" | "all". Missing → note.
    #[serde(default = "default_kaoss_prog_filter")]
    pub kaoss_prog_filter: String,
    #[serde(default)]
    pub kaoss_channel: u8,
    #[serde(default)]
    pub vibrato_always: f32,
    #[serde(default = "default_vibrato_depth")]
    pub vibrato_depth: f32,
    #[serde(default = "default_vibrato_rate")]
    pub vibrato_rate: f32,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub pads_out: OutMode,
    #[serde(default)]
    pub song_out: OutMode,
    #[serde(default = "default_kaoss_out")]
    pub kaoss_out: OutMode,
    #[serde(default)]
    pub chords_out: OutMode,
    #[serde(default)]
    pub arp_out: OutMode,
    #[serde(default)]
    pub arp_latch: bool,
    /// When true, leave ARP with latch keeps key/chord feed armed. Default false (OVER).
    #[serde(default)]
    pub arp_feed_outside: bool,
    #[serde(default)]
    pub arp_order: String,
    #[serde(default)]
    pub arp_division: String,
    #[serde(default = "default_arp_octaves")]
    pub arp_octaves: u8,
    #[serde(default = "default_arp_gate")]
    pub arp_gate: u8,
    #[serde(default)]
    pub arp_steps: Vec<i8>,
    #[serde(default)]
    pub chords_hold: bool,
    #[serde(default)]
    pub chords_key: u8,
    /// Block + strum octave relative to factory C3 (−2..+2).
    #[serde(default)]
    pub chords_octave: i8,
    #[serde(default)]
    pub font_style: FontStyle,
    #[serde(default = "default_screensaver_sec")]
    pub screensaver_sec: f32,
    /// Pad visualizer: "cells" | "glow" (also accepts legacy "rainbow" | "mono").
    #[serde(default = "default_kaoss_viz_style")]
    pub kaoss_viz_style: String,
    /// Index into pad color palette (0 = RAINBOW, then solids). Legacy mono
    /// sessions used 0 = PINK — migrated on load when style was `"mono"`.
    #[serde(default)]
    pub kaoss_mono_color: usize,
    /// SEQ loop-start clave click (playback only).
    #[serde(default)]
    pub seq_cue_beep: bool,
    /// SEQ REC capture filter: drums / voice / both. Missing → both.
    #[serde(default)]
    pub seq_record_source: crate::seq::SeqRecordSource,
    /// USB MIDI input name substring. Empty = first hardware port.
    #[serde(default)]
    pub midi_in: String,
    /// USB MIDI output name substring. Empty = first hardware port.
    #[serde(default)]
    pub midi_out: String,
    /// ALSA/cpal output name substring (e.g. `hifiberry`, `headphone`, USB card).
    /// Empty = AUTO ranked pick.
    #[serde(default)]
    pub audio_out: String,
    /// ALSA/cpal capture name substring (e.g. `hifiberry`, `usb`, mic card).
    /// Empty = AUTO (USB mic if present, else HiFiBerry line-in).
    #[serde(default)]
    pub audio_in: String,
    /// Per-input MIDI channel fan-out. `0` = identity for that input (0–15).
    #[serde(default)]
    pub channel_map: [u16; 16],
    /// Clip launch/stop grid. Missing in old sessions → bar (current default).
    #[serde(default)]
    pub clip_quantize: ClipQuantize,
    /// Lightweight probe log of engine/audio health. Missing in old sessions → off.
    #[serde(default)]
    pub probe: bool,
    /// Show the LOW PWR / THROTTLE status badge. Missing in old sessions → off.
    #[serde(default)]
    pub power_warn: bool,
    /// Keep the USB Wi-Fi dongle powered for SSH after leaving WIFI/UPDATE.
    #[serde(default)]
    pub wifi_usb_hold: bool,
    /// Force keyboard note-ons to velocity 127. Missing in old sessions → on.
    #[serde(default = "default_full_velocity")]
    pub full_velocity: bool,
    /// Scale mode: `KAOSS_SCALES` index the keybed snaps to (0 = OFF). Root is
    /// the Chords song key. Missing in old sessions → off.
    #[serde(default)]
    pub scale_lock: u8,
    /// Kaoss Y range: ± bend semitones (1..12). Missing → 12 (old behaviour).
    #[serde(default = "default_kaoss_y_bend")]
    pub kaoss_y_bend: u8,
    /// Kaoss Y velocity span bottom→top. Missing → 72..127 (old behaviour).
    #[serde(default = "default_kaoss_y_vel_min")]
    pub kaoss_y_vel_min: u8,
    #[serde(default = "default_kaoss_y_vel_max")]
    pub kaoss_y_vel_max: u8,
    /// Joystick X destination. Missing → pitch.
    #[serde(default = "default_midi_stick_x")]
    pub midi_stick_x: MidiDest,
    /// Joystick Y / CC1 destination. Missing → vibrato.
    #[serde(default = "default_midi_stick_y")]
    pub midi_stick_y: MidiDest,
    /// Joystick X travel mapping. Missing → bipolar (full range, rest = neutral).
    #[serde(default = "default_stick_x_range")]
    pub midi_stick_x_range: StickRange,
    /// Joystick Y travel mapping. Missing → distance (rest = 0), the old behavior.
    #[serde(default = "default_stick_y_range")]
    pub midi_stick_y_range: StickRange,
    /// Pad aftertouch destination. Missing → drum tone.
    #[serde(default = "default_midi_aftertouch")]
    pub midi_aftertouch: MidiDest,
    /// Note-repeat latch: tap instead of hold. Missing in old sessions → hold.
    #[serde(default)]
    pub drum_repeat_lock: bool,
    /// Per kit-voice note-repeat division slots (0 = off, see
    /// `RepeatDivisionChoice::as_slot`). Missing in old sessions → all off.
    #[serde(default)]
    pub drum_repeat: Vec<u8>,
    /// Touch-drawn FM graph the user saved. Missing in old sessions → none.
    /// Kept so an older file still loads; new saves live in `fm_patches`.
    #[serde(default)]
    pub fm_user: Option<FmUserPatch>,
    /// Named FM patches. Missing in old sessions → empty (then `fm_user` is imported).
    #[serde(default)]
    pub fm_patches: Vec<FmNamedPatch>,
    /// FM stereo width 0..1. Missing in old sessions → 0 (dual mono, old sound).
    #[serde(default)]
    pub fm_width: f32,
    /// FM mono (last-note-wins legato). Missing → polyphonic.
    #[serde(default)]
    pub fm_mono: bool,
    /// FM mono glide 0..1. Missing → 0 (instant).
    #[serde(default)]
    pub fm_glide: f32,
    /// Clipper ACID mono (FM pattern). Missing → true (Clipper default mono).
    #[serde(default = "default_true")]
    pub acid_mono: bool,
    /// Left, right, and sub wave layout. Missing → the first test layout.
    #[serde(default = "crate::wave_viz::default_signals")]
    pub wave_signals: [crate::wave_viz::WaveSignal; 3],
    /// Sub low-pass cutoff in Hz. Missing → 80.
    #[serde(default = "crate::wave_viz::default_sub_hz")]
    pub wave_sub_hz: f32,
    /// Home launcher tile order (wire names). Empty / missing → shipping order.
    /// Unknown names are dropped; new shipping tiles are appended on load.
    #[serde(default)]
    pub home_tiles: Vec<String>,
}

/// A named draw-mode patch. The operator data is the same shape as `FmUserPatch`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FmNamedPatch {
    pub name: String,
    #[serde(flatten)]
    pub patch: FmUserPatch,
}

/// Saved draw-mode FM graph. Plain arrays so old sessions still load.
///
/// **Fold/shape split:** older files only have `fold`, which was the combined
/// waveshaper. On load, missing `shape` means those `fold` values become
/// **shape** and true fold is 0 (same sound). New saves write both fields:
/// `fold` = true wavefolder, `shape` = sine→square.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FmUserPatch {
    pub ratio: [f32; 4],
    pub audio: [f32; 4],
    /// True wavefolder when [`Self::shape`] is present; otherwise the legacy
    /// combined amount (migrated to shape on [`Self::to_six`]).
    pub fold: [f32; 4],
    /// Sine→square shaper. Absent in pre-split sessions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<[f32; 4]>,
    pub env: [f32; 4],
    pub sustain: [f32; 4],
    pub matrix: [[f32; 4]; 4],
    /// Six-op extension (ops E/F and the full 6×6 matrix). Missing in sessions
    /// saved before 6-op; older apps ignore it and still read the A–D fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ext: Option<FmUserPatchExt>,
}

/// Ops E and F plus the 6×6 matrix.
///
/// `ops[i]` is `(ratio, audio, fold_or_legacy, env, sustain)`. When
/// [`Self::shape`] is absent, `ops[i][2]` is the legacy combined amount
/// (→ shape, fold=0). When present, `ops[i][2]` is true fold.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FmUserPatchExt {
    pub ops: [[f32; 5]; 2],
    pub matrix: [[f32; 6]; 6],
    /// E/F shape amounts. Absent → migrate `ops[*][2]` to shape.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<[f32; 2]>,
}

impl FmUserPatch {
    /// Build from six-op arrays. Always writes the legacy A–D view too.
    ///
    /// Each op row is `(ratio, audio, fold, shape, env, sustain)`.
    pub fn from_six(ops: [[f32; 6]; 6], matrix: [[f32; 6]; 6]) -> Self {
        let mut m4 = [[0.0; 4]; 4];
        for (s, row) in m4.iter_mut().enumerate() {
            row.copy_from_slice(&matrix[s][..4]);
        }
        let col = |k: usize| [ops[0][k], ops[1][k], ops[2][k], ops[3][k]];
        Self {
            ratio: col(0),
            audio: col(1),
            fold: col(2),
            shape: Some(col(3)),
            env: col(4),
            sustain: col(5),
            matrix: m4,
            ext: Some(FmUserPatchExt {
                ops: [
                    [ops[4][0], ops[4][1], ops[4][2], ops[4][4], ops[4][5]],
                    [ops[5][0], ops[5][1], ops[5][2], ops[5][4], ops[5][5]],
                ],
                matrix,
                shape: Some([ops[4][3], ops[5][3]]),
            }),
        }
    }

    /// Resolve A–D true fold + shape, migrating legacy `fold`-only files.
    pub fn resolved_fold_shape(&self) -> ([f32; 4], [f32; 4]) {
        match self.shape {
            Some(shape) => (self.fold, shape),
            None => ([0.0; 4], self.fold),
        }
    }

    /// Six-op view: `(ratio, audio, fold, shape, env, sustain)` per op and the
    /// 6×6 matrix. Legacy patches get silent, unlinked E/F (same sound as
    /// before); old `fold` loads as shape with fold=0.
    pub fn to_six(&self) -> ([[f32; 6]; 6], [[f32; 6]; 6]) {
        // Spare E/F hold (sustain 1) so first OUT / drawn link is hearable.
        let quiet = [0.15, 0.0, 0.0, 0.0, 0.3, 1.0];
        let mut ops = [quiet; 6];
        let (fold, shape) = self.resolved_fold_shape();
        for (i, op) in ops.iter_mut().take(4).enumerate() {
            *op = [
                self.ratio[i],
                self.audio[i],
                fold[i],
                shape[i],
                self.env[i],
                self.sustain[i],
            ];
        }
        let mut matrix = [[0.0; 6]; 6];
        match &self.ext {
            Some(ext) => {
                let (ef_fold, ef_shape) = match ext.shape {
                    Some(shape) => ([ext.ops[0][2], ext.ops[1][2]], shape),
                    None => ([0.0, 0.0], [ext.ops[0][2], ext.ops[1][2]]),
                };
                for (slot, src) in [(4usize, 0usize), (5, 1)] {
                    ops[slot] = [
                        ext.ops[src][0],
                        ext.ops[src][1],
                        ef_fold[src],
                        ef_shape[src],
                        ext.ops[src][3],
                        ext.ops[src][4],
                    ];
                }
                matrix = ext.matrix;
            }
            None => {
                for s in 0..4 {
                    matrix[s][..4].copy_from_slice(&self.matrix[s]);
                }
            }
        }
        (ops, matrix)
    }
}

fn default_drum_level() -> f32 {
    1.0
}

fn default_seq_level() -> f32 {
    1.0
}

fn default_kaoss_root_midi() -> u8 {
    jambox_core::DEFAULT_ROOT_MIDI
}

fn default_kaoss_prog_favs() -> [u16; 6] {
    crate::kaoss_ui::default_prog_favs()
}

fn default_screensaver_sec() -> f32 {
    crate::screensaver::DEFAULT_TIMEOUT_SEC
}

fn default_kaoss_out() -> OutMode {
    OutMode::Local
}

fn default_kaoss_prog_filter() -> String {
    "note".into()
}

fn default_arp_octaves() -> u8 {
    1
}

fn default_arp_gate() -> u8 {
    90
}

fn default_kaoss_viz_style() -> String {
    "cells".into()
}

fn default_env_decay() -> f32 {
    0.35
}

fn default_env_sustain() -> f32 {
    1.0
}

fn default_release_drift() -> f32 {
    0.5
}

fn default_synth_width() -> f32 {
    0.6
}

fn default_vibrato_depth() -> f32 {
    0.5
}

fn default_vibrato_rate() -> f32 {
    5.0
}

fn default_fx_flanger_rate() -> f32 {
    0.35
}

fn default_kaoss_y_bend() -> u8 {
    jambox_core::DEFAULT_Y_BEND_SEMIS
}

fn default_kaoss_y_vel_min() -> u8 {
    jambox_core::DEFAULT_Y_VEL_MIN
}

fn default_kaoss_y_vel_max() -> u8 {
    jambox_core::DEFAULT_Y_VEL_MAX
}

fn default_full_velocity() -> bool {
    true
}

fn default_true() -> bool {
    true
}

fn default_midi_stick_x() -> MidiDest {
    MidiDest::default_for(midi_core::MidiSource::StickX)
}

fn default_midi_stick_y() -> MidiDest {
    MidiDest::default_for(midi_core::MidiSource::StickY)
}

fn default_stick_x_range() -> StickRange {
    StickRange::default_for(midi_core::MidiSource::StickX)
}

fn default_stick_y_range() -> StickRange {
    StickRange::default_for(midi_core::MidiSource::StickY)
}

fn default_midi_aftertouch() -> MidiDest {
    MidiDest::default_for(midi_core::MidiSource::Aftertouch)
}

fn default_punch_history() -> bool {
    true
}

impl Default for SessionState {
    fn default() -> Self {
        Self {
            version: 3,
            bpm: 120.0,
            morph: 0.5,
            tone: 0.5,
            level: 0.8,
            drum_level: default_drum_level(),
            input_level: 0.0,
            seq_level: default_seq_level(),
            seq_drum_level: default_seq_level(),
            seq_kaoss_level: default_seq_level(),
            attack: 0.05,
            env_decay: default_env_decay(),
            env_sustain: default_env_sustain(),
            release: 0.3,
            release_drift: default_release_drift(),
            synth_width: default_synth_width(),
            morph_a: 0,
            morph_b: 1,
            synth_octave: 0,
            kaoss_scale_index: jambox_core::DEFAULT_KAOSS_SCALE_INDEX,
            kaoss_key: 0,
            kaoss_root_midi: default_kaoss_root_midi(),
            kaoss_octaves: 2,
            kaoss_program: 0,
            kaoss_prog_favs: default_kaoss_prog_favs(),
            kaoss_gate: 0,
            kaoss_hold: false,
            kaoss_fx_hold: false,
            fx_bus: [0.0, 0.0, 0.0],
            fx_flanger: 0.0,
            fx_flanger_rate: default_fx_flanger_rate(),
            fx_bus_flanger: 0.0,
            fx_chorus: 0.0,
            fx_phaser: 0.0,
            fx_bus_chorus: 0.0,
            fx_bus_phaser: 0.0,
            kaoss_fx_target: KaossFxTarget::Voice,
            fx_voice_scope: VoiceFxScope::Live,
            punch_buffer_prio: 0,
            punch_rpt_mode: 0,
            punch_grid_mode: 0,
            punch_pads_fx: true,
            punch_aftertouch: false,
            punch_dry: false,
            punch_history: default_punch_history(),
            kaoss_punch_link: None,
            input_bypass: false,
            kaoss_show_all: false,
            kaoss_prog_filter: default_kaoss_prog_filter(),
            kaoss_channel: 0,
            vibrato_always: 0.0,
            vibrato_depth: default_vibrato_depth(),
            vibrato_rate: default_vibrato_rate(),
            mode: "home".into(),
            pads_out: OutMode::Both,
            song_out: OutMode::Both,
            kaoss_out: OutMode::Local,
            chords_out: OutMode::Both,
            arp_out: OutMode::Both,
            arp_latch: false,
            arp_feed_outside: false,
            arp_order: String::new(),
            arp_division: String::new(),
            arp_octaves: default_arp_octaves(),
            arp_gate: default_arp_gate(),
            arp_steps: vec![0, 4, 7],
            chords_hold: true,
            chords_key: 0,
            chords_octave: 0,
            font_style: FontStyle::Retro,
            screensaver_sec: crate::screensaver::DEFAULT_TIMEOUT_SEC,
            kaoss_viz_style: default_kaoss_viz_style(),
            kaoss_mono_color: 0,
            seq_cue_beep: false,
            seq_record_source: crate::seq::SeqRecordSource::Both,
            midi_in: String::new(),
            midi_out: String::new(),
            audio_out: String::new(),
            audio_in: String::new(),
            channel_map: [0; 16],
            clip_quantize: ClipQuantize::Bar,
            probe: false,
            power_warn: false,
            wifi_usb_hold: false,
            full_velocity: default_full_velocity(),
            scale_lock: 0,
            kaoss_y_bend: default_kaoss_y_bend(),
            kaoss_y_vel_min: default_kaoss_y_vel_min(),
            kaoss_y_vel_max: default_kaoss_y_vel_max(),
            midi_stick_x: default_midi_stick_x(),
            midi_stick_y: default_midi_stick_y(),
            midi_stick_x_range: default_stick_x_range(),
            midi_stick_y_range: default_stick_y_range(),
            midi_aftertouch: default_midi_aftertouch(),
            drum_repeat_lock: false,
            drum_repeat: Vec::new(),
            fm_user: None,
            fm_patches: Vec::new(),
            fm_width: 0.0,
            fm_mono: false,
            fm_glide: 0.0,
            acid_mono: true,
            wave_signals: crate::wave_viz::default_signals(),
            wave_sub_hz: crate::wave_viz::default_sub_hz(),
            home_tiles: Vec::new(),
        }
    }
}

pub fn session_path_from_env() -> PathBuf {
    crate::paths::settings_path()
}

pub fn load(path: &Path) -> Option<SessionState> {
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn save(path: &Path, state: &SessionState) -> bool {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
    match serde_json::to_string_pretty(state) {
        Ok(body) => fs::write(path, body + "\n").is_ok(),
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_four_op_fm_patch_loads_with_silent_e_f() {
        let json = r#"{"ratio":[0.1,0.2,0.3,0.4],"audio":[1,0,0,0.5],"fold":[0,0,0,0],
            "env":[0.3,0.3,0.3,0.3],"sustain":[1,1,1,1],
            "matrix":[[0,0.5,0,0],[0,0,0,0],[0,0,0,0],[0,0,0.25,0]]}"#;
        let p: FmUserPatch = serde_json::from_str(json).unwrap();
        assert!(p.ext.is_none());
        assert!(p.shape.is_none());
        let (ops, m) = p.to_six();
        assert_eq!(ops[3][0], 0.4);
        assert_eq!(ops[4][1], 0.0);
        assert_eq!(ops[5][1], 0.0);
        // Row: ratio, audio, fold, shape, env, sustain
        assert_eq!(ops[4][5], 1.0, "spare E holds so OUT is hearable");
        assert_eq!(ops[5][5], 1.0, "spare F holds so OUT is hearable");
        assert_eq!(m[0][1], 0.5);
        assert_eq!(m[3][2], 0.25);
        assert!(m[4].iter().chain(m[5].iter()).all(|&v| v == 0.0));
    }

    #[test]
    fn legacy_fold_field_loads_as_shape_with_fold_zero() {
        let json = r#"{"ratio":[0.1,0.2,0.3,0.4],"audio":[1,0,0,0.5],"fold":[0.58,0.22,0,0.06],
            "env":[0.3,0.3,0.3,0.3],"sustain":[1,1,1,1],
            "matrix":[[0,0,0,0],[0,0,0,0],[0,0,0,0],[0,0,0,0]]}"#;
        let p: FmUserPatch = serde_json::from_str(json).unwrap();
        assert!(p.shape.is_none(), "pre-split files have no shape key");
        let (fold, shape) = p.resolved_fold_shape();
        assert_eq!(fold, [0.0; 4]);
        assert_eq!(shape, [0.58, 0.22, 0.0, 0.06]);
        let (ops, _) = p.to_six();
        assert_eq!(ops[0][2], 0.0, "true fold");
        assert_eq!(ops[0][3], 0.58, "legacy fold → shape");
        assert_eq!(ops[1][3], 0.22);
        assert_eq!(ops[3][3], 0.06);
    }

    #[test]
    fn six_op_fm_patch_round_trips_and_keeps_legacy_view() {
        let mut ops = [[0.2, 0.0, 0.0, 0.15, 0.3, 0.5]; 6];
        ops[5] = [0.9, 0.7, 0.05, 0.1, 0.2, 0.4];
        let mut m = [[0.0; 6]; 6];
        m[5][3] = 0.6;
        m[1][0] = 0.3;
        let p = FmUserPatch::from_six(ops, m);
        assert_eq!(p.matrix[1][0], 0.3, "old apps still see the A–D wiring");
        assert_eq!(p.shape, Some([0.15, 0.15, 0.15, 0.15]));
        assert_eq!(p.fold, [0.0, 0.0, 0.0, 0.0]);
        let json = serde_json::to_string(&p).unwrap();
        assert!(json.contains("\"shape\""), "new saves must write shape");
        let back: FmUserPatch = serde_json::from_str(&json).unwrap();
        assert_eq!(back.to_six(), (ops, m));
    }

    #[test]
    fn ext_legacy_fold_slot_migrates_to_shape_for_e_f() {
        let json = r#"{
            "ratio":[0,0,0,0],"audio":[0,0,0,0],"fold":[0,0,0,0],
            "env":[0.3,0.3,0.3,0.3],"sustain":[1,1,1,1],
            "matrix":[[0,0,0,0],[0,0,0,0],[0,0,0,0],[0,0,0,0]],
            "ext":{"ops":[[0.4,0.2,0.55,0.3,0.8],[0.5,0.1,0.33,0.2,0.7]],
                   "matrix":[[0,0,0,0,0,0],[0,0,0,0,0,0],[0,0,0,0,0,0],
                             [0,0,0,0,0,0],[0,0,0,0,0,0],[0,0,0,0,0,0]]}
        }"#;
        let p: FmUserPatch = serde_json::from_str(json).unwrap();
        assert!(p.ext.as_ref().unwrap().shape.is_none());
        let (ops, _) = p.to_six();
        assert_eq!(ops[4][2], 0.0);
        assert_eq!(ops[4][3], 0.55);
        assert_eq!(ops[5][2], 0.0);
        assert_eq!(ops[5][3], 0.33);
    }

    #[test]
    fn out_mode_cycles() {
        assert_eq!(OutMode::Local.cycle(), OutMode::Usb);
        assert_eq!(OutMode::Usb.cycle(), OutMode::Both);
        assert_eq!(OutMode::Both.cycle(), OutMode::Local);
        assert_eq!(ClipQuantize::Bar.cycle(), ClipQuantize::Beat);
        assert_eq!(ClipQuantize::Beat.cycle(), ClipQuantize::Off);
        assert_eq!(ClipQuantize::Off.cycle(), ClipQuantize::Bar);
        assert_eq!(ClipQuantize::Bar.wire(), "bar");
    }

    #[test]
    fn session_roundtrip_includes_home_tiles() {
        let mut s = SessionState::default();
        s.home_tiles = vec!["kaoss".into(), "synth".into(), "drums".into()];
        let json = serde_json::to_string(&s).unwrap();
        let back: SessionState = serde_json::from_str(&json).unwrap();
        assert_eq!(back.home_tiles, s.home_tiles);
        assert!(SessionState::default().home_tiles.is_empty());
    }

    #[test]
    fn old_session_json_defaults_home_tiles_empty() {
        let json = r#"{"version":1,"bpm":120.0,"morph":0.5,"tone":0.5,"level":0.8,"attack":0.05,"release":0.3,"morph_a":0,"morph_b":1,"kaoss_scale_index":1,"kaoss_key":0,"kaoss_octaves":2,"kaoss_program":0,"kaoss_gate":0,"kaoss_hold":false,"fx_bus":[0.0,0.0,0.0]}"#;
        let s: SessionState = serde_json::from_str(json).unwrap();
        assert!(s.home_tiles.is_empty());
    }

    #[test]
    fn session_roundtrip_includes_out_modes() {
        let mut s = SessionState::default();
        s.pads_out = OutMode::Usb;
        s.song_out = OutMode::Local;
        s.kaoss_out = OutMode::Both;
        let json = serde_json::to_string(&s).unwrap();
        let back: SessionState = serde_json::from_str(&json).unwrap();
        assert_eq!(back.pads_out, OutMode::Usb);
        assert_eq!(back.song_out, OutMode::Local);
        assert_eq!(back.kaoss_out, OutMode::Both);
    }

    #[test]
    fn old_session_json_defaults_out_modes() {
        let json = r#"{"version":1,"bpm":120.0,"morph":0.5,"tone":0.5,"level":0.8,"attack":0.05,"release":0.3,"morph_a":0,"morph_b":1,"kaoss_scale_index":1,"kaoss_key":0,"kaoss_octaves":2,"kaoss_program":0,"kaoss_gate":0,"kaoss_hold":false,"fx_bus":[0.0,0.0,0.0]}"#;
        let s: SessionState = serde_json::from_str(json).unwrap();
        assert_eq!(s.pads_out, OutMode::Both);
        assert_eq!(s.song_out, OutMode::Both);
        assert_eq!(s.kaoss_out, OutMode::Local);
        assert_eq!(s.font_style, FontStyle::Retro);
        assert!(!s.seq_cue_beep);
        assert!((s.drum_level - 1.0).abs() < 1e-6);
        assert!((s.seq_level - 1.0).abs() < 1e-6);
        assert_eq!(s.kaoss_fx_target, KaossFxTarget::Voice);
        assert_eq!(s.clip_quantize, ClipQuantize::Bar);
        assert!(!s.probe);
        assert!(!s.power_warn);
        assert!(!s.wifi_usb_hold);
        assert!(s.full_velocity);
        assert!((s.fx_flanger_rate - 0.35).abs() < 1e-6);
        assert!((s.synth_width - 0.6).abs() < 1e-6);
    }

    #[test]
    fn session_roundtrip_includes_synth_width() {
        let mut s = SessionState::default();
        s.synth_width = 0.2;
        let json = serde_json::to_string(&s).unwrap();
        let back: SessionState = serde_json::from_str(&json).unwrap();
        assert!((back.synth_width - 0.2).abs() < 1e-6);
        assert!((SessionState::default().synth_width - 0.6).abs() < 1e-6);
    }

    #[test]
    fn session_roundtrip_includes_flanger_rate() {
        let mut s = SessionState::default();
        s.fx_flanger_rate = 0.8;
        let json = serde_json::to_string(&s).unwrap();
        let back: SessionState = serde_json::from_str(&json).unwrap();
        assert!((back.fx_flanger_rate - 0.8).abs() < 1e-6);
    }

    #[test]
    fn session_roundtrip_includes_probe() {
        let mut s = SessionState::default();
        s.probe = true;
        let json = serde_json::to_string(&s).unwrap();
        let back: SessionState = serde_json::from_str(&json).unwrap();
        assert!(back.probe);
    }

    #[test]
    fn session_roundtrip_includes_power_warn() {
        let mut s = SessionState::default();
        s.power_warn = true;
        let json = serde_json::to_string(&s).unwrap();
        let back: SessionState = serde_json::from_str(&json).unwrap();
        assert!(back.power_warn);
        assert!(!SessionState::default().power_warn);
    }

    #[test]
    fn session_roundtrip_includes_seq_cue_beep() {
        let mut s = SessionState::default();
        s.seq_cue_beep = true;
        let json = serde_json::to_string(&s).unwrap();
        let back: SessionState = serde_json::from_str(&json).unwrap();
        assert!(back.seq_cue_beep);
    }

    #[test]
    fn session_roundtrip_includes_seq_record_source() {
        let mut s = SessionState::default();
        s.seq_record_source = crate::seq::SeqRecordSource::Voice;
        let json = serde_json::to_string(&s).unwrap();
        let back: SessionState = serde_json::from_str(&json).unwrap();
        assert_eq!(back.seq_record_source, crate::seq::SeqRecordSource::Voice);
        assert_eq!(
            SessionState::default().seq_record_source,
            crate::seq::SeqRecordSource::Both
        );
    }

    #[test]
    fn session_roundtrip_includes_kaoss_fx_target() {
        let mut s = SessionState::default();
        s.kaoss_fx_target = KaossFxTarget::Both;
        let json = serde_json::to_string(&s).unwrap();
        let back: SessionState = serde_json::from_str(&json).unwrap();
        assert_eq!(back.kaoss_fx_target, KaossFxTarget::Both);
    }

    #[test]
    fn session_roundtrip_includes_midi_ports() {
        let mut s = SessionState::default();
        s.midi_in = "U2MIDI".into();
        s.midi_out = "U2MIDI".into();
        let json = serde_json::to_string(&s).unwrap();
        let back: SessionState = serde_json::from_str(&json).unwrap();
        assert_eq!(back.midi_in, "U2MIDI");
        assert_eq!(back.midi_out, "U2MIDI");
    }

    #[test]
    fn session_roundtrip_includes_channel_map() {
        let mut s = SessionState::default();
        s.channel_map[0] = 1 << 5;
        let json = serde_json::to_string(&s).unwrap();
        let back: SessionState = serde_json::from_str(&json).unwrap();
        assert_eq!(back.channel_map[0], 1 << 5);
    }

    #[test]
    fn session_roundtrip_includes_full_velocity() {
        let mut s = SessionState::default();
        assert!(s.full_velocity);
        s.full_velocity = false;
        let json = serde_json::to_string(&s).unwrap();
        let back: SessionState = serde_json::from_str(&json).unwrap();
        assert!(!back.full_velocity);
    }

    #[test]
    fn session_roundtrip_includes_midi_assigns() {
        let mut s = SessionState::default();
        assert_eq!(s.midi_aftertouch, MidiDest::DrumTone);
        s.midi_stick_y = MidiDest::Tone;
        s.midi_aftertouch = MidiDest::Vibrato;
        let json = serde_json::to_string(&s).unwrap();
        let back: SessionState = serde_json::from_str(&json).unwrap();
        assert_eq!(back.midi_stick_y, MidiDest::Tone);
        assert_eq!(back.midi_aftertouch, MidiDest::Vibrato);
    }

    #[test]
    fn session_roundtrip_keeps_the_stick_range_toggles() {
        let mut s = SessionState::default();
        assert_eq!(s.midi_stick_x_range, StickRange::Bipolar);
        assert_eq!(s.midi_stick_y_range, StickRange::Distance);
        s.midi_stick_x_range = StickRange::Distance;
        s.midi_stick_y_range = StickRange::Bipolar;
        let json = serde_json::to_string(&s).unwrap();
        let back: SessionState = serde_json::from_str(&json).unwrap();
        assert_eq!(back.midi_stick_x_range, StickRange::Distance);
        assert_eq!(back.midi_stick_y_range, StickRange::Bipolar);
    }

    #[test]
    fn old_sessions_keep_the_old_stick_ranges() {
        let json = r#"{"version":1,"bpm":120.0,"morph":0.5,"tone":0.5,"level":0.8,"attack":0.05,"release":0.3,"morph_a":0,"morph_b":1,"kaoss_scale_index":1,"kaoss_key":0,"kaoss_octaves":2,"kaoss_program":0,"kaoss_gate":0,"kaoss_hold":false,"fx_bus":[0.0,0.0,0.0]}"#;
        let s: SessionState = serde_json::from_str(json).unwrap();
        assert_eq!(s.midi_stick_x_range, StickRange::Bipolar);
        assert_eq!(s.midi_stick_y_range, StickRange::Distance);
    }

    #[test]
    fn session_roundtrip_includes_punch_aftertouch() {
        let mut s = SessionState::default();
        assert!(!s.punch_aftertouch);
        s.punch_aftertouch = true;
        let json = serde_json::to_string(&s).unwrap();
        let back: SessionState = serde_json::from_str(&json).unwrap();
        assert!(back.punch_aftertouch);
        let old: SessionState = serde_json::from_str(
            r#"{"version":1,"bpm":120.0,"morph":0.5,"tone":0.5,"level":0.8,"attack":0.05,"release":0.3,"morph_a":0,"morph_b":1,"kaoss_scale_index":1,"kaoss_key":0,"kaoss_octaves":2,"kaoss_program":0,"kaoss_gate":0,"kaoss_hold":false,"fx_bus":[0.0,0.0,0.0]}"#,
        )
        .unwrap();
        assert!(!old.punch_aftertouch);
    }

    #[test]
    fn session_roundtrip_includes_punch_dry() {
        let mut s = SessionState::default();
        assert!(!s.punch_dry);
        s.punch_dry = true;
        let json = serde_json::to_string(&s).unwrap();
        let back: SessionState = serde_json::from_str(&json).unwrap();
        assert!(back.punch_dry);
        let old: SessionState = serde_json::from_str(
            r#"{"version":1,"bpm":120.0,"morph":0.5,"tone":0.5,"level":0.8,"attack":0.05,"release":0.3,"morph_a":0,"morph_b":1,"kaoss_scale_index":1,"kaoss_key":0,"kaoss_octaves":2,"kaoss_program":0,"kaoss_gate":0,"kaoss_hold":false,"fx_bus":[0.0,0.0,0.0]}"#,
        )
        .unwrap();
        assert!(!old.punch_dry);
    }

    #[test]
    fn old_session_json_defaults_midi_ports() {
        let json = r#"{"version":1,"bpm":120.0,"morph":0.5,"tone":0.5,"level":0.8,"attack":0.05,"release":0.3,"morph_a":0,"morph_b":1,"kaoss_scale_index":1,"kaoss_key":0,"kaoss_octaves":2,"kaoss_program":0,"kaoss_gate":0,"kaoss_hold":false,"fx_bus":[0.0,0.0,0.0]}"#;
        let s: SessionState = serde_json::from_str(json).unwrap();
        assert!(s.midi_in.is_empty());
        assert!(s.midi_out.is_empty());
    }
}
