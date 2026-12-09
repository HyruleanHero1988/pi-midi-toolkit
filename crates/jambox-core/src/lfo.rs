//! Global LFO bank + mod matrix (control-rate). Offsets stack on user base values.
//!
//! No heap allocation; safe to run from the audio thread once per block.

use serde::{Deserialize, Serialize};

use crate::command::FxParam;
use crate::fx::FxParams;

pub const LFO_COUNT: usize = 4;
pub const MAX_ROUTES_PER_LFO: usize = 8;
pub const MOD_DEST_COUNT: usize = ModDest::COUNT;

/// Waveforms matching Clipper-class LFOs (shape math only — no Clipper code).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[repr(u8)]
pub enum LfoShape {
    #[default]
    Sine = 0,
    Triangle = 1,
    SawUp = 2,
    SawDown = 3,
    Square = 4,
    SampleHold = 5,
    SmoothRandom = 6,
}

impl LfoShape {
    pub const ALL: [Self; 7] = [
        Self::Sine,
        Self::Triangle,
        Self::SawUp,
        Self::SawDown,
        Self::Square,
        Self::SampleHold,
        Self::SmoothRandom,
    ];

    pub fn from_u8(v: u8) -> Self {
        Self::ALL
            .get(v as usize)
            .copied()
            .unwrap_or(Self::Sine)
    }

    pub fn wire(self) -> &'static str {
        match self {
            Self::Sine => "sine",
            Self::Triangle => "triangle",
            Self::SawUp => "saw_up",
            Self::SawDown => "saw_down",
            Self::Square => "square",
            Self::SampleHold => "sample_hold",
            Self::SmoothRandom => "smooth_random",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[repr(u8)]
pub enum LfoRateMode {
    #[default]
    Free = 0,
    Sync = 1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[repr(u8)]
pub enum LfoRetrigger {
    #[default]
    Free = 0,
    Note = 1,
}

/// Beat length of one LFO cycle when tempo-synced (quarter-note beats).
pub const LFO_SYNC_BEATS: [f32; 12] = [
    0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0, 128.0, 256.0, 512.0,
];

pub const LFO_SYNC_LABELS: [&str; 12] = [
    "1/16", "1/8", "1/4", "1/2", "1", "2", "4", "8", "16", "32", "64", "128b",
];

pub const LFO_HZ_MIN: f32 = 0.02;
pub const LFO_HZ_MAX: f32 = 20.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u16)]
pub enum ModDest {
    Tone = 0,
    Morph = 1,
    Level = 2,
    Sweep = 3,
    Width = 4,
    DrumTone = 5,
    DrumGroupDrive = 6,
    DrumGroupDelayMix = 7,
    DrumGroupDelayTime = 8,
    DrumGroupDelayFb = 9,
    DrumGroupReverbMix = 10,
    DrumGroupReverbSize = 11,
    DrumGroupFlangerMix = 12,
    DrumGroupFlangerRate = 13,
    VoiceDrive = 14,
    VoiceDelayMix = 15,
    VoiceDelayTime = 16,
    VoiceDelayFb = 17,
    VoiceReverbMix = 18,
    VoiceReverbSize = 19,
    VoiceFlangerMix = 20,
    VoiceFlangerRate = 21,
    ClipperK1 = 22,
    ClipperK2 = 23,
    ClipperK3 = 24,
    ClipperK4 = 25,
    ClipperK5 = 26,
    ClipperK6 = 27,
    ClipperK7 = 28,
    ClipperK8 = 29,
}

impl ModDest {
    pub const COUNT: usize = 30;

    pub const KAOSS_LFO_DESTS: [Self; 5] = [
        Self::Tone,
        Self::Sweep,
        Self::Width,
        Self::VoiceDrive,
        Self::DrumGroupDrive,
    ];

    pub fn from_u16(v: u16) -> Option<Self> {
        Self::ALL.iter().copied().find(|d| *d as u16 == v)
    }

    pub const ALL: [Self; 30] = [
        Self::Tone,
        Self::Morph,
        Self::Level,
        Self::Sweep,
        Self::Width,
        Self::DrumTone,
        Self::DrumGroupDrive,
        Self::DrumGroupDelayMix,
        Self::DrumGroupDelayTime,
        Self::DrumGroupDelayFb,
        Self::DrumGroupReverbMix,
        Self::DrumGroupReverbSize,
        Self::DrumGroupFlangerMix,
        Self::DrumGroupFlangerRate,
        Self::VoiceDrive,
        Self::VoiceDelayMix,
        Self::VoiceDelayTime,
        Self::VoiceDelayFb,
        Self::VoiceReverbMix,
        Self::VoiceReverbSize,
        Self::VoiceFlangerMix,
        Self::VoiceFlangerRate,
        Self::ClipperK1,
        Self::ClipperK2,
        Self::ClipperK3,
        Self::ClipperK4,
        Self::ClipperK5,
        Self::ClipperK6,
        Self::ClipperK7,
        Self::ClipperK8,
    ];

    /// Stable wire id for protocol + session.
    pub fn wire(self) -> &'static str {
        match self {
            Self::Tone => "tone",
            Self::Morph => "morph",
            Self::Level => "level",
            Self::Sweep => "sweep",
            Self::Width => "width",
            Self::DrumTone => "drum_tone",
            Self::DrumGroupDrive => "drum_drive",
            Self::DrumGroupDelayMix => "drum_delay_mix",
            Self::DrumGroupDelayTime => "drum_delay_time",
            Self::DrumGroupDelayFb => "drum_delay_fb",
            Self::DrumGroupReverbMix => "drum_reverb_mix",
            Self::DrumGroupReverbSize => "drum_reverb_size",
            Self::DrumGroupFlangerMix => "drum_flanger_mix",
            Self::DrumGroupFlangerRate => "drum_flanger_rate",
            Self::VoiceDrive => "voice_drive",
            Self::VoiceDelayMix => "voice_delay_mix",
            Self::VoiceDelayTime => "voice_delay_time",
            Self::VoiceDelayFb => "voice_delay_fb",
            Self::VoiceReverbMix => "voice_reverb_mix",
            Self::VoiceReverbSize => "voice_reverb_size",
            Self::VoiceFlangerMix => "voice_flanger_mix",
            Self::VoiceFlangerRate => "voice_flanger_rate",
            Self::ClipperK1 => "clipper_k1",
            Self::ClipperK2 => "clipper_k2",
            Self::ClipperK3 => "clipper_k3",
            Self::ClipperK4 => "clipper_k4",
            Self::ClipperK5 => "clipper_k5",
            Self::ClipperK6 => "clipper_k6",
            Self::ClipperK7 => "clipper_k7",
            Self::ClipperK8 => "clipper_k8",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Tone => "TONE",
            Self::Morph => "MORPH",
            Self::Level => "LEVEL",
            Self::Sweep => "PAN",
            Self::Width => "WIDTH",
            Self::DrumTone => "DRM TONE",
            Self::DrumGroupDrive => "DRM DRIVE",
            Self::DrumGroupDelayMix => "DRM DLY MX",
            Self::DrumGroupDelayTime => "DRM DLY TM",
            Self::DrumGroupDelayFb => "DRM RESO",
            Self::DrumGroupReverbMix => "DRM REV MX",
            Self::DrumGroupReverbSize => "DRM REV SZ",
            Self::DrumGroupFlangerMix => "DRM FLG MX",
            Self::DrumGroupFlangerRate => "DRM FLG RT",
            Self::VoiceDrive => "VOX DRIVE",
            Self::VoiceDelayMix => "VOX DLY MX",
            Self::VoiceDelayTime => "VOX DLY TM",
            Self::VoiceDelayFb => "VOX RESO",
            Self::VoiceReverbMix => "VOX REV MX",
            Self::VoiceReverbSize => "VOX REV SZ",
            Self::VoiceFlangerMix => "VOX FLG MX",
            Self::VoiceFlangerRate => "VOX FLG RT",
            Self::ClipperK1 => "K1",
            Self::ClipperK2 => "K2",
            Self::ClipperK3 => "K3",
            Self::ClipperK4 => "K4",
            Self::ClipperK5 => "K5",
            Self::ClipperK6 => "K6",
            Self::ClipperK7 => "K7",
            Self::ClipperK8 => "K8",
        }
    }

    pub fn from_wire(s: &str) -> Option<Self> {
        let key = s.trim().to_ascii_lowercase();
        match key.as_str() {
            "tone" | "bright" => Some(Self::Tone),
            "morph" => Some(Self::Morph),
            "level" => Some(Self::Level),
            "sweep" | "pan" => Some(Self::Sweep),
            "width" => Some(Self::Width),
            "drum_tone" => Some(Self::DrumTone),
            "drum_drive" | "drive" => Some(Self::DrumGroupDrive),
            "drum_delay_mix" => Some(Self::DrumGroupDelayMix),
            "drum_delay_time" => Some(Self::DrumGroupDelayTime),
            "drum_delay_fb" | "reso" => Some(Self::DrumGroupDelayFb),
            "drum_reverb_mix" => Some(Self::DrumGroupReverbMix),
            "drum_reverb_size" => Some(Self::DrumGroupReverbSize),
            "drum_flanger_mix" => Some(Self::DrumGroupFlangerMix),
            "drum_flanger_rate" => Some(Self::DrumGroupFlangerRate),
            "voice_drive" => Some(Self::VoiceDrive),
            "voice_delay_mix" => Some(Self::VoiceDelayMix),
            "voice_delay_time" => Some(Self::VoiceDelayTime),
            "voice_delay_fb" => Some(Self::VoiceDelayFb),
            "voice_reverb_mix" => Some(Self::VoiceReverbMix),
            "voice_reverb_size" => Some(Self::VoiceReverbSize),
            "voice_flanger_mix" => Some(Self::VoiceFlangerMix),
            "voice_flanger_rate" => Some(Self::VoiceFlangerRate),
            "clipper_k1" | "k1" => Some(Self::ClipperK1),
            "clipper_k2" | "k2" => Some(Self::ClipperK2),
            "clipper_k3" | "k3" => Some(Self::ClipperK3),
            "clipper_k4" | "k4" => Some(Self::ClipperK4),
            "clipper_k5" | "k5" => Some(Self::ClipperK5),
            "clipper_k6" | "k6" => Some(Self::ClipperK6),
            "clipper_k7" | "k7" => Some(Self::ClipperK7),
            "clipper_k8" | "k8" => Some(Self::ClipperK8),
            _ => None,
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }
}

/// User-authored base values (knobs / Kaoss). Modulation adds on top.
#[derive(Debug, Clone, Copy, Default)]
pub struct ModBases {
    pub tone: f32,
    pub morph: f32,
    pub level: f32,
    pub sweep: f32,
    pub width: f32,
    pub drum_tone: f32,
    pub drum_group_fx: FxParams,
    pub voice_fx: FxParams,
    pub clipper_k: [f32; 8],
}

impl ModBases {
    pub fn get(self, dest: ModDest) -> f32 {
        match dest {
            ModDest::Tone => self.tone,
            ModDest::Morph => self.morph,
            ModDest::Level => self.level,
            ModDest::Sweep => self.sweep,
            ModDest::Width => self.width,
            ModDest::DrumTone => self.drum_tone,
            ModDest::DrumGroupDrive => self.drum_group_fx.drive,
            ModDest::DrumGroupDelayMix => self.drum_group_fx.delay_mix,
            ModDest::DrumGroupDelayTime => self.drum_group_fx.delay_time,
            ModDest::DrumGroupDelayFb => self.drum_group_fx.delay_fb,
            ModDest::DrumGroupReverbMix => self.drum_group_fx.reverb_mix,
            ModDest::DrumGroupReverbSize => self.drum_group_fx.reverb_size,
            ModDest::DrumGroupFlangerMix => self.drum_group_fx.flanger_mix,
            ModDest::DrumGroupFlangerRate => self.drum_group_fx.flanger_rate,
            ModDest::VoiceDrive => self.voice_fx.drive,
            ModDest::VoiceDelayMix => self.voice_fx.delay_mix,
            ModDest::VoiceDelayTime => self.voice_fx.delay_time,
            ModDest::VoiceDelayFb => self.voice_fx.delay_fb,
            ModDest::VoiceReverbMix => self.voice_fx.reverb_mix,
            ModDest::VoiceReverbSize => self.voice_fx.reverb_size,
            ModDest::VoiceFlangerMix => self.voice_fx.flanger_mix,
            ModDest::VoiceFlangerRate => self.voice_fx.flanger_rate,
            ModDest::ClipperK1 => self.clipper_k[0],
            ModDest::ClipperK2 => self.clipper_k[1],
            ModDest::ClipperK3 => self.clipper_k[2],
            ModDest::ClipperK4 => self.clipper_k[3],
            ModDest::ClipperK5 => self.clipper_k[4],
            ModDest::ClipperK6 => self.clipper_k[5],
            ModDest::ClipperK7 => self.clipper_k[6],
            ModDest::ClipperK8 => self.clipper_k[7],
        }
    }

    pub fn set(&mut self, dest: ModDest, value: f32) {
        let v = value.clamp(0.0, 1.0);
        match dest {
            ModDest::Tone => self.tone = v,
            ModDest::Morph => self.morph = v,
            ModDest::Level => self.level = v,
            ModDest::Sweep => self.sweep = v,
            ModDest::Width => self.width = v,
            ModDest::DrumTone => self.drum_tone = v,
            ModDest::DrumGroupDrive => self.drum_group_fx.drive = v,
            ModDest::DrumGroupDelayMix => self.drum_group_fx.delay_mix = v,
            ModDest::DrumGroupDelayTime => self.drum_group_fx.delay_time = v,
            ModDest::DrumGroupDelayFb => self.drum_group_fx.delay_fb = v,
            ModDest::DrumGroupReverbMix => self.drum_group_fx.reverb_mix = v,
            ModDest::DrumGroupReverbSize => self.drum_group_fx.reverb_size = v,
            ModDest::DrumGroupFlangerMix => self.drum_group_fx.flanger_mix = v,
            ModDest::DrumGroupFlangerRate => self.drum_group_fx.flanger_rate = v,
            ModDest::VoiceDrive => self.voice_fx.drive = v,
            ModDest::VoiceDelayMix => self.voice_fx.delay_mix = v,
            ModDest::VoiceDelayTime => self.voice_fx.delay_time = v,
            ModDest::VoiceDelayFb => self.voice_fx.delay_fb = v,
            ModDest::VoiceReverbMix => self.voice_fx.reverb_mix = v,
            ModDest::VoiceReverbSize => self.voice_fx.reverb_size = v,
            ModDest::VoiceFlangerMix => self.voice_fx.flanger_mix = v,
            ModDest::VoiceFlangerRate => self.voice_fx.flanger_rate = v,
            ModDest::ClipperK1 => self.clipper_k[0] = v,
            ModDest::ClipperK2 => self.clipper_k[1] = v,
            ModDest::ClipperK3 => self.clipper_k[2] = v,
            ModDest::ClipperK4 => self.clipper_k[3] = v,
            ModDest::ClipperK5 => self.clipper_k[4] = v,
            ModDest::ClipperK6 => self.clipper_k[5] = v,
            ModDest::ClipperK7 => self.clipper_k[6] = v,
            ModDest::ClipperK8 => self.clipper_k[7] = v,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct LfoRoute {
    pub dest: u16,
    /// Bipolar depth −1..1 (can invert).
    pub amount: f32,
}

impl Default for LfoRoute {
    fn default() -> Self {
        Self {
            dest: u16::MAX,
            amount: 0.0,
        }
    }
}

impl LfoRoute {
    pub fn is_active(self) -> bool {
        self.dest != u16::MAX && ModDest::from_u16(self.dest).is_some() && self.amount.abs() > 1e-5
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct LfoSpec {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub shape: LfoShape,
    #[serde(default)]
    pub rate_mode: LfoRateMode,
    /// Free: 0..1 → Hz exp; sync: 0..1 → division index.
    #[serde(default = "default_rate")]
    pub rate: f32,
    #[serde(default = "default_depth")]
    pub depth: f32,
    #[serde(default)]
    pub phase: f32,
    #[serde(default = "default_true")]
    pub bipolar: bool,
    #[serde(default)]
    pub retrigger: LfoRetrigger,
    #[serde(default)]
    pub routes: [LfoRoute; MAX_ROUTES_PER_LFO],
}

fn default_true() -> bool {
    true
}

fn default_rate() -> f32 {
    0.35
}

fn default_depth() -> f32 {
    0.5
}

impl Default for LfoSpec {
    fn default() -> Self {
        Self {
            enabled: true,
            shape: LfoShape::Sine,
            rate_mode: LfoRateMode::Sync,
            rate: default_rate(),
            depth: default_depth(),
            phase: 0.0,
            bipolar: true,
            retrigger: LfoRetrigger::Free,
            routes: [LfoRoute::default(); MAX_ROUTES_PER_LFO],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LfoSession {
    #[serde(default)]
    pub lfos: [LfoSpec; LFO_COUNT],
    #[serde(default)]
    pub selected: u8,
}

#[derive(Debug, Clone, Copy)]
struct LfoRuntime {
    phase: f64,
    sh_value: f32,
    sh_target: f32,
    sh_smooth: f32,
    last_out: f32,
    last_step: i64,
}

impl Default for LfoRuntime {
    fn default() -> Self {
        Self {
            phase: 0.0,
            sh_value: 0.0,
            sh_target: 0.5,
            sh_smooth: 0.5,
            last_out: 0.0,
            last_step: -1,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct LfoBank {
    pub specs: [LfoSpec; LFO_COUNT],
    rt: [LfoRuntime; LFO_COUNT],
    pub bases: ModBases,
    /// Last raw LFO output −1..1 (bipolar) or 0..1 (unipolar), per LFO.
    pub display: [f32; LFO_COUNT],
    mods: [f32; MOD_DEST_COUNT],
}

impl LfoBank {
    pub fn new() -> Self {
        Self {
            specs: std::array::from_fn(|_| LfoSpec::default()),
            ..Default::default()
        }
    }

    pub fn from_session(session: &LfoSession) -> Self {
        let mut bank = Self::new();
        bank.specs = session.lfos;
        bank
    }

    pub fn session(&self) -> LfoSession {
        LfoSession {
            lfos: self.specs,
            selected: 0,
        }
    }

    pub fn route_count(&self, lfo: usize) -> usize {
        self.specs
            .get(lfo)
            .map(|s| s.routes.iter().filter(|r| r.is_active()).count())
            .unwrap_or(0)
    }

    pub fn set_spec(&mut self, index: usize, spec: LfoSpec) {
        if let Some(slot) = self.specs.get_mut(index) {
            *slot = spec;
        }
    }

    pub fn set_route(&mut self, lfo: usize, route_slot: usize, dest: ModDest, amount: f32) {
        if let Some(spec) = self.specs.get_mut(lfo) {
            if let Some(r) = spec.routes.get_mut(route_slot) {
                *r = LfoRoute {
                    dest: dest as u16,
                    amount: amount.clamp(-1.0, 1.0),
                };
            }
        }
    }

    pub fn clear_route(&mut self, lfo: usize, route_slot: usize) {
        if let Some(spec) = self.specs.get_mut(lfo) {
            if let Some(r) = spec.routes.get_mut(route_slot) {
                *r = LfoRoute::default();
            }
        }
    }

    pub fn retrigger_keys(&mut self) {
        for (i, spec) in self.specs.iter().enumerate() {
            if spec.enabled && spec.retrigger == LfoRetrigger::Note {
                if let Some(rt) = self.rt.get_mut(i) {
                    rt.phase = (spec.phase.clamp(0.0, 1.0) as f64) * std::f64::consts::TAU;
                    rt.sh_value = 0.0;
                    rt.sh_target = 0.5;
                    rt.sh_smooth = 0.5;
                }
            }
        }
    }

    pub fn tick(&mut self, dt_sec: f32, bpm: f32) {
        self.mods.fill(0.0);
        for i in 0..LFO_COUNT {
            let spec = self.specs[i];
            if !spec.enabled {
                self.display[i] = if spec.bipolar { 0.0 } else { 0.5 };
                continue;
            }
            let hz = self.rate_hz(spec, bpm);
            let rt = &mut self.rt[i];
            rt.phase += f64::from(hz.max(0.0)) * f64::from(dt_sec.max(0.0)) * std::f64::consts::TAU;
            if rt.phase >= std::f64::consts::TAU {
                rt.phase %= std::f64::consts::TAU;
            }
            let raw = shape_sample(spec.shape, rt.phase, rt);
            let shaped = if spec.bipolar {
                raw * spec.depth.clamp(0.0, 1.0)
            } else {
                (0.5 + 0.5 * raw) * spec.depth.clamp(0.0, 1.0)
            };
            rt.last_out = shaped;
            self.display[i] = if spec.bipolar {
                shaped
            } else {
                (0.5 + 0.5 * raw).clamp(0.0, 1.0)
            };
            for route in spec.routes.iter().filter(|r| r.is_active()) {
                let Some(dest) = ModDest::from_u16(route.dest) else {
                    continue;
                };
                let idx = dest.index();
                self.mods[idx] += shaped * route.amount;
            }
        }
    }

    fn rate_hz(&self, spec: LfoSpec, bpm: f32) -> f32 {
        match spec.rate_mode {
            LfoRateMode::Free => {
                let t = spec.rate.clamp(0.0, 1.0);
                LFO_HZ_MIN * (LFO_HZ_MAX / LFO_HZ_MIN).powf(t)
            }
            LfoRateMode::Sync => {
                let idx = sync_index(spec.rate);
                let beats = LFO_SYNC_BEATS[idx];
                bpm.max(1.0) / (60.0 * beats.max(1e-6))
            }
        }
    }

    /// Effective 0..1 value for a destination after modulation.
    pub fn effective(&self, dest: ModDest) -> f32 {
        (self.bases.get(dest) + self.mods[dest.index()]).clamp(0.0, 1.0)
    }

    pub fn mod_offset(&self, dest: ModDest) -> f32 {
        self.mods[dest.index()]
    }
}

pub fn sync_index(rate_unit: f32) -> usize {
    let t = rate_unit.clamp(0.0, 1.0);
    let n = LFO_SYNC_BEATS.len();
    if n <= 1 {
        return 0;
    }
    let f = t * (n - 1) as f32;
    (f.round() as usize).min(n - 1)
}

pub fn sync_label(rate_unit: f32) -> &'static str {
    LFO_SYNC_LABELS[sync_index(rate_unit)]
}

pub fn free_hz_from_unit(unit: f32) -> f32 {
    let t = unit.clamp(0.0, 1.0);
    LFO_HZ_MIN * (LFO_HZ_MAX / LFO_HZ_MIN).powf(t)
}

/// Raw waveform −1..1 at `phase` radians.
pub fn shape_sample(shape: LfoShape, phase: f64, rt: &mut LfoRuntime) -> f32 {
    let p = phase;
    match shape {
        LfoShape::Sine => (p.sin() as f32),
        LfoShape::Triangle => {
            let x = (p / std::f64::consts::TAU) as f32;
            let tri = 4.0 * (x - (x + 0.25).floor()) - 1.0;
            tri.clamp(-1.0, 1.0)
        }
        LfoShape::SawUp => {
            let x = (p / std::f64::consts::TAU) as f32;
            2.0 * (x - x.floor()) - 1.0
        }
        LfoShape::SawDown => {
            let x = (p / std::f64::consts::TAU) as f32;
            1.0 - 2.0 * (x - x.floor())
        }
        LfoShape::Square => {
            if p.sin() >= 0.0 {
                1.0
            } else {
                -1.0
            }
        }
        LfoShape::SampleHold => {
            let step = (p / std::f64::consts::TAU).floor() as i64;
            if step != rt.last_step {
                rt.last_step = step;
                let seed = (step as u32).wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                rt.sh_target = (seed as f32 / u32::MAX as f32) * 2.0 - 1.0;
            }
            rt.sh_value = rt.sh_target;
            rt.sh_value
        }
        LfoShape::SmoothRandom => {
            let step = (p / std::f64::consts::TAU).floor() as i64;
            if step != rt.last_step {
                rt.last_step = step;
                let seed = (step as u32).wrapping_mul(2_246_822_325).wrapping_add(3_265_489);
                rt.sh_target = (seed as f32 / u32::MAX as f32) * 2.0 - 1.0;
            }
            let frac = (p / std::f64::consts::TAU) as f32 - step as f32;
            let smooth = frac * frac * (3.0 - 2.0 * frac);
            rt.sh_smooth += (rt.sh_target - rt.sh_smooth) * smooth.min(1.0);
            rt.sh_smooth.clamp(-1.0, 1.0)
        }
    }
}

/// Sum route contributions with clamping (unit test helper).
pub fn sum_routes(
    lfo_out: f32,
    routes: &[LfoRoute],
    bases: &ModBases,
) -> ([f32; MOD_DEST_COUNT], [f32; MOD_DEST_COUNT]) {
    let mut mods = [0.0f32; MOD_DEST_COUNT];
    for route in routes.iter().filter(|r| r.is_active()) {
        let Some(dest) = ModDest::from_u16(route.dest) else {
            continue;
        };
        mods[dest.index()] += lfo_out * route.amount;
    }
    let mut effective = [0.0f32; MOD_DEST_COUNT];
    for dest in ModDest::ALL {
        effective[dest.index()] = (bases.get(dest) + mods[dest.index()]).clamp(0.0, 1.0);
    }
    (mods, effective)
}

pub fn fx_param_for_dest(dest: ModDest) -> Option<FxParam> {
    match dest {
        ModDest::DrumGroupDrive | ModDest::VoiceDrive => Some(FxParam::Drive),
        ModDest::DrumGroupDelayMix | ModDest::VoiceDelayMix => Some(FxParam::DelayMix),
        ModDest::DrumGroupDelayTime | ModDest::VoiceDelayTime => Some(FxParam::DelayTime),
        ModDest::DrumGroupDelayFb | ModDest::VoiceDelayFb => Some(FxParam::DelayFb),
        ModDest::DrumGroupReverbMix | ModDest::VoiceReverbMix => Some(FxParam::ReverbMix),
        ModDest::DrumGroupReverbSize | ModDest::VoiceReverbSize => Some(FxParam::ReverbSize),
        ModDest::DrumGroupFlangerMix | ModDest::VoiceFlangerMix => Some(FxParam::FlangerMix),
        ModDest::DrumGroupFlangerRate | ModDest::VoiceFlangerRate => Some(FxParam::FlangerRate),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waveform_shapes_cover_range() {
        let mut rt = LfoRuntime::default();
        for &shape in LfoShape::ALL.iter() {
            let a = shape_sample(shape, 0.0, &mut rt);
            let b = shape_sample(shape, std::f64::consts::FRAC_PI_2, &mut rt);
            assert!(a.is_finite() && b.is_finite());
            assert!(a >= -1.01 && a <= 1.01);
        }
    }

    #[test]
    fn sync_math_slow_sweep_at_low_bpm() {
        let bank = LfoBank::new();
        let mut spec = LfoSpec::default();
        spec.rate_mode = LfoRateMode::Sync;
        spec.rate = 1.0; // longest division
        let hz = bank.rate_hz(spec, 90.0);
        let beats = LFO_SYNC_BEATS[sync_index(1.0)];
        assert!((hz - 90.0 / (60.0 * beats)).abs() < 0.01);
    }

    #[test]
    fn route_summing_clamps() {
        let mut bases = ModBases::default();
        bases.tone = 0.9;
        let routes = [
            LfoRoute {
                dest: ModDest::Tone as u16,
                amount: 0.5,
            },
            LfoRoute {
                dest: ModDest::Tone as u16,
                amount: 0.5,
            },
        ];
        let (_, eff) = sum_routes(1.0, &routes, &bases);
        assert!((eff[ModDest::Tone.index()] - 1.0).abs() < 1e-5);
    }

    #[test]
    fn session_roundtrip_defaults() {
        let session = LfoSession::default();
        let json = serde_json::to_string(&session).unwrap();
        let back: LfoSession = serde_json::from_str(&json).unwrap();
        assert_eq!(back.lfos.len(), LFO_COUNT);
        assert!(back.lfos[0].enabled);
    }

    #[test]
    fn dest_wire_roundtrip() {
        for dest in ModDest::ALL {
            assert_eq!(ModDest::from_wire(dest.wire()), Some(dest));
        }
    }
}