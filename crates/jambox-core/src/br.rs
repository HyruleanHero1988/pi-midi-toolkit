//! Blade Runner–styled polyphonic voice: CS-80 heritage oscillators, brass
//! swell envelopes, and a dedicated loud FX chain (drive → chorus → glue → dark verb).

#![forbid(unsafe_code)]

use crate::mix::{width_gains, MixSource};

/// Polyphonic note slots. Six notes × four unison copies stays within Pi 4 budget.
pub const MAX_BR_VOICES: usize = 6;
/// Detuned copies per note (1..=MAX).
pub const BR_UNISON_MAX: usize = 4;
pub const BR_PRESET_COUNT: usize = 3;

/// Bipolar slider centres (CC 64) — filter, attack pitch, release pitch.
pub const BR_FILTER_CENTER_UNIT: f32 = 0.5;
pub const BR_PITCH_CENTER_UNIT: f32 = 0.5;

const BR_FILTER_DEADZONE: f32 = 0.06;

/// Build a bipolar FILTER value from legacy separate LP/HP preset fields.
pub fn br_filter_from_legacy(lp: f32, hp: f32) -> f32 {
    let lp = lp.clamp(0.0, 1.0);
    let hp = hp.clamp(0.0, 1.0);
    if lp > hp + 0.02 {
        (BR_FILTER_CENTER_UNIT - lp * 0.5).clamp(0.0, 1.0)
    } else if hp > lp + 0.02 {
        (BR_FILTER_CENTER_UNIT + hp * 0.5).clamp(0.0, 1.0)
    } else if lp > 0.02 {
        (BR_FILTER_CENTER_UNIT - lp * 0.45).clamp(0.0, 1.0)
    } else if hp > 0.02 {
        (BR_FILTER_CENTER_UNIT + hp * 0.45).clamp(0.0, 1.0)
    } else {
        BR_FILTER_CENTER_UNIT
    }
}

/// Split bipolar FILTER into FX-style LP amount (0=open, 1=dark) and HP (0=bypass, 1=thin).
pub fn br_filter_lp_hp_amounts(unit: f32) -> (f32, f32) {
    let u = unit.clamp(0.0, 1.0);
    let signed = (u - BR_FILTER_CENTER_UNIT) * 2.0;
    if signed.abs() < BR_FILTER_DEADZONE {
        return (0.0, 0.0);
    }
    let sign = signed.signum();
    let mag = ((signed.abs() - BR_FILTER_DEADZONE) / (1.0 - BR_FILTER_DEADZONE)).clamp(0.0, 1.0);
    let amt = mag.powf(0.82);
    if sign < 0.0 {
        (amt, 0.0)
    } else {
        (0.0, amt)
    }
}

/// Signed readout: `0`, `-85%` (LP), `+72%` (HP).
pub fn br_filter_display(unit: f32) -> String {
    let u = unit.clamp(0.0, 1.0);
    let signed = (u - BR_FILTER_CENTER_UNIT) * 2.0;
    if signed.abs() < BR_FILTER_DEADZONE {
        return "0".into();
    }
    let mag = ((signed.abs() - BR_FILTER_DEADZONE) / (1.0 - BR_FILTER_DEADZONE))
        .clamp(0.0, 1.0)
        .powf(0.82);
    if signed < 0.0 {
        format!("-{:.0}%", mag * 100.0)
    } else {
        format!("+{:.0}%", mag * 100.0)
    }
}

/// Factory starting points (not extra sliders — selected on the BR UI).
#[derive(Debug, Clone, Copy)]
pub struct BrPreset {
    pub label: &'static str,
    pub hint: &'static str,
    pub patch: BrPatch,
}

pub static BR_PRESETS: [BrPreset; BR_PRESET_COUNT] = [
    BrPreset {
        label: "SWELL",
        hint: "Slow brass — hold chords, ride filter",
        patch: BrPatch {
            detune: 0.28,
            pwm: 0.38,
            unison: 0.72,
            spread: 0.38,
            width: 0.82,
            sub: 0.22,
            stack: 0.35,
            level: 0.78,
            filter: 0.325,
            lp_res: 0.48,
            release_pitch: BR_PITCH_CENTER_UNIT,
            filter_env: 0.72,
            filter_atk: 0.68,
            amp_atk: 0.62,
            amp_rel: 0.88,
            pitch_env: 0.725, // legacy + swoop (was 0.45 unipolar)
            brilliance: 0.18,
            drive: 0.52,
            chorus: 0.48,
            comp: 0.55,
            reverb: 0.58,
            reverb_damp: 0.72,
        },
    },
    BrPreset {
        label: "ROAR",
        hint: "Low oppressive drone — few notes, long release",
        patch: BrPatch {
            detune: 0.22,
            pwm: 0.55,
            unison: 0.88,
            spread: 0.48,
            width: 0.65,
            sub: 0.72,
            stack: 0.55,
            level: 0.85,
            filter: 0.36,
            lp_res: 0.62,
            release_pitch: BR_PITCH_CENTER_UNIT,
            filter_env: 0.55,
            filter_atk: 0.35,
            amp_atk: 0.22,
            amp_rel: 0.95,
            pitch_env: 0.61,
            brilliance: 0.32,
            drive: 0.78,
            chorus: 0.38,
            comp: 0.32,
            reverb: 0.72,
            reverb_damp: 0.82,
        },
    },
    BrPreset {
        label: "ENGINE",
        hint: "Distant motorway pad — wide, filtered, saturated",
        patch: BrPatch {
            detune: 0.35,
            pwm: 0.42,
            unison: 0.62,
            spread: 0.52,
            width: 0.92,
            sub: 0.45,
            stack: 0.25,
            level: 0.72,
            filter: 0.61,
            lp_res: 0.35,
            release_pitch: 0.56,
            filter_env: 0.48,
            filter_atk: 0.55,
            amp_atk: 0.48,
            amp_rel: 0.75,
            pitch_env: 0.775,
            brilliance: 0.12,
            drive: 0.65,
            chorus: 0.72,
            comp: 0.52,
            reverb: 0.82,
            reverb_damp: 0.65,
        },
    },
];

/// All BR knobs are 0..1. Mapped to physical units inside the voice.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BrPatch {
    pub detune: f32,
    pub pwm: f32,
    pub unison: f32,
    pub spread: f32,
    pub width: f32,
    pub sub: f32,
    pub stack: f32,
    pub level: f32,
    /// Bipolar DJ filter (0.5 = open); param 8.
    pub filter: f32,
    pub lp_res: f32,
    /// Bipolar release pitch (0.5 = none); param 10.
    pub release_pitch: f32,
    pub filter_env: f32,
    pub filter_atk: f32,
    pub amp_atk: f32,
    pub amp_rel: f32,
    pub pitch_env: f32,
    pub brilliance: f32,
    pub drive: f32,
    pub chorus: f32,
    pub comp: f32,
    pub reverb: f32,
    pub reverb_damp: f32,
}

impl Default for BrPatch {
    fn default() -> Self {
        BR_PRESETS[0].patch
    }
}

impl BrPatch {
    pub fn from_preset(index: usize) -> Self {
        BR_PRESETS[index % BR_PRESET_COUNT].patch
    }

    pub fn set_param(&mut self, index: usize, unit: f32) {
        let unit = unit.clamp(0.0, 1.0);
        match index {
            0 => self.detune = unit,
            1 => self.pwm = unit,
            2 => self.unison = unit,
            3 => self.spread = unit,
            4 => self.width = unit,
            5 => self.sub = unit,
            6 => self.stack = unit,
            7 => self.level = unit,
            8 => self.filter = unit,
            9 => self.lp_res = unit,
            10 => self.release_pitch = unit,
            11 => self.filter_env = unit,
            12 => self.filter_atk = unit,
            13 => self.amp_atk = unit,
            14 => self.amp_rel = unit,
            15 => self.pitch_env = unit,
            16 => self.brilliance = unit,
            17 => self.drive = unit,
            18 => self.chorus = unit,
            19 => self.comp = unit,
            20 => self.reverb = unit,
            21 => self.reverb_damp = unit,
            _ => {}
        }
    }

    pub fn param(&self, index: usize) -> f32 {
        match index {
            0 => self.detune,
            1 => self.pwm,
            2 => self.unison,
            3 => self.spread,
            4 => self.width,
            5 => self.sub,
            6 => self.stack,
            7 => self.level,
            8 => self.filter,
            9 => self.lp_res,
            10 => self.release_pitch,
            11 => self.filter_env,
            12 => self.filter_atk,
            13 => self.amp_atk,
            14 => self.amp_rel,
            15 => self.pitch_env,
            16 => self.brilliance,
            17 => self.drive,
            18 => self.chorus,
            19 => self.comp,
            20 => self.reverb,
            21 => self.reverb_damp,
            _ => 0.0,
        }
    }
}

pub const BR_PARAM_COUNT: usize = 22;

/// Engine param index for a BR UI page row. FX page order ≠ linear param IDs.
pub fn br_ui_param_index(page: usize, slider: usize) -> Option<usize> {
    let page = page % 3;
    let slider = slider % BR_SLIDERS_PER_PAGE;
    let label = BR_SLIDER_LABELS[page].get(slider).copied().unwrap_or("");
    if label.is_empty() {
        return None;
    }
    if page == 0 {
        return Some(slider);
    }
    if page == 1 {
        return Some(match slider {
            0 => 8,  // FILTER
            1 => 9,  // RES
            2 => 11, // FIL ENV
            3 => 12, // FIL A
            4 => 13, // AMP A
            5 => 14, // AMP R
            6 => 15, // ATK PITCH
            7 => 10, // REL PITCH
            _ => return None,
        });
    }
    // FX page: labels are DRIVE..BRILL but wire IDs 17..21 then 16.
    Some(match slider {
        0 => 17, // DRIVE
        1 => 18, // CHORUS
        2 => 19, // GLUE
        3 => 20, // VERB
        4 => 21, // DAMP
        5 => 16, // BRILL
        _ => return None,
    })
}

/// Legacy linear mapping — tests only; UI must use [`br_ui_param_index`].
pub fn br_slider_index(page: usize, col: usize) -> usize {
    let base = (page % 3) * BR_SLIDERS_PER_PAGE;
    base + (col % BR_SLIDERS_PER_PAGE)
}

/// Max cents between the outermost unison copies (symmetric about the played note).
pub const BR_UNISON_SPREAD_MAX_CENTS: f32 = 58.0;

/// Slight fixed ratios so stacked copies do not share one beat frequency.
const BR_UNISON_VOICE_RATIO: [f32; BR_UNISON_MAX] = [0.997, 1.002, 0.994, 1.006];

/// Outer span (cents) between symmetric unison copies — for docs/tests.
pub fn br_unison_outer_span_cents(unison: f32, spread: f32, detune: f32) -> f32 {
    let mut lo = 0.0f32;
    let mut hi = 0.0f32;
    for vi in 0..BR_UNISON_MAX {
        let c = br_unison_voice_cents(vi, unison, spread, detune);
        lo = lo.min(c);
        hi = hi.max(c);
    }
    hi - lo
}

/// Half-width of the symmetric unison spread in cents. **DETUNE** is the main
/// width control (fine resolution near zero, CS-80 smear at the top); SPREAD adds
/// a little extra; UNISON must be up for the choir to read.
pub fn br_unison_spread_half_cents(unison: f32, spread: f32, detune: f32) -> f32 {
    let u = unison.clamp(0.0, 1.0);
    let s = spread.clamp(0.0, 1.0);
    let d = detune.clamp(0.0, 1.0);
    let choir = u.powf(1.55);
    let det = d.powf(1.85);
    let spr = s.powf(1.35);
    let width = (det * 0.58 + spr * 0.42).min(1.0);
    let gate = (choir * 1.22).min(1.0);
    (BR_UNISON_SPREAD_MAX_CENTS * 0.5) * width * gate
}

/// Detune for one unison copy; mean pitch stays on the key (slots −1.5…+1.5).
pub fn br_unison_voice_cents(voice_index: usize, unison: f32, spread: f32, detune: f32) -> f32 {
    if voice_index >= BR_UNISON_MAX {
        return 0.0;
    }
    let half = br_unison_spread_half_cents(unison, spread, detune);
    if half < 1e-6 {
        return 0.0;
    }
    let slot = voice_index as f32 - (BR_UNISON_MAX as f32 - 1.0) * 0.5;
    let scale = half / ((BR_UNISON_MAX as f32 - 1.0) * 0.5);
    slot * scale * BR_UNISON_VOICE_RATIO[voice_index]
}

/// Continuous unison: voice `u` mix gain from the UNISON slider (1..4 cap).
pub fn unison_voice_mix(voice_index: usize, unison: f32) -> f32 {
    if voice_index >= BR_UNISON_MAX {
        return 0.0;
    }
    let unison = unison.clamp(0.0, 1.0);
    let target = 1.0 + unison.powf(0.82) * (BR_UNISON_MAX as f32 - 1.0);
    let t = target - voice_index as f32;
    if t <= 0.0 {
        0.0
    } else if t >= 1.0 {
        1.0
    } else {
        t * t * (3.0 - 2.0 * t)
    }
}

#[inline]
fn cents_to_ratio(cents: f32) -> f64 {
    2f64.powf(cents as f64 / 1200.0)
}

/// Output fade-in after an unavoidable voice steal (~8 ms at 48 kHz).
pub const BR_STEAL_FADE_SEC: f32 = 0.008;

/// Chorus delay line (matches insert FX ensemble sizing).
const BR_CHORUS_BUF_SEC: f32 = 0.050;
const BR_CHORUS_BASE_SEC: f32 = 0.022;
const BR_CHORUS_VOICE_OFFSET_SEC: f32 = 0.004;
/// LFO delay travel at full CHORUS (audible ensemble width without flange hash).
const BR_CHORUS_DEPTH_SEC: f32 = 0.0028;
const BR_CHORUS_VOICES: usize = 3;
const BR_CHORUS_ENSEMBLE_GAIN: f32 = 0.92;
/// Max pitch swoop (semitones at PITCH extremes, curved on magnitude).
const BR_PITCH_SWOOP_MAX_SEMIS: f32 = 11.0;
/// Dead zone half-width on the signed bipolar axis (0..1).
const BR_PITCH_DEADZONE: f32 = 0.06;

/// Bipolar PITCH unit → signed swoop semitones (+ = start sharp, glide down).
pub fn br_pitch_swoop_semis(unit: f32) -> f32 {
    let u = unit.clamp(0.0, 1.0);
    let signed = (u - BR_PITCH_CENTER_UNIT) * 2.0;
    if signed.abs() < BR_PITCH_DEADZONE {
        return 0.0;
    }
    let sign = signed.signum();
    let mag = ((signed.abs() - BR_PITCH_DEADZONE) / (1.0 - BR_PITCH_DEADZONE)).clamp(0.0, 1.0);
    sign * mag.powf(1.2) * BR_PITCH_SWOOP_MAX_SEMIS
}

/// UI / status readout: `0`, `+7 st`, `-5 st`.
pub fn br_pitch_display(unit: f32) -> String {
    let st = br_pitch_swoop_semis(unit);
    if st.abs() < 0.05 {
        "0".into()
    } else if st > 0.0 {
        format!("+{:.0} st", st.round())
    } else {
        format!("-{:.0} st", (-st).round())
    }
}

/// Map legacy unipolar 0..1 PITCH to the positive half of the bipolar slider.
pub fn br_pitch_unit_from_legacy_positive(legacy: f32) -> f32 {
    (BR_PITCH_CENTER_UNIT + legacy.clamp(0.0, 1.0) * 0.5).clamp(0.0, 1.0)
}
/// Brilliance ring-mod depth at BRILL = 1 (`tanh` soft ceiling).
const BR_BRILLIANCE_GAIN: f32 = 2.45;
const BR_CHORUS_RATE_HZ_MIN: f32 = 0.12;
const BR_CHORUS_RATE_HZ_SPAN: f32 = 0.38;

/// Octave stack layer gain: `oct` 1 = +12 st, 2 = +24 st; no sub-0.33 dead zone.
pub fn stack_octave_gain(stack: f32, octave: usize) -> f32 {
    let stack = stack.clamp(0.0, 1.0);
    if octave == 0 || octave > 2 {
        return 0.0;
    }
    let (lo, hi) = if octave == 1 { (0.0, 0.5) } else { (0.5, 1.0) };
    if stack <= lo {
        return 0.0;
    }
    if stack >= hi {
        return 1.0;
    }
    let t = (stack - lo) / (hi - lo);
    t * t * (3.0 - 2.0 * t)
}

/// Pack knob index + unit for the wire (`BrParam`).
pub fn pack_br_param(index: usize, unit: f32) -> f32 {
    let index = index % BR_PARAM_COUNT;
    index as f32 + unit.clamp(0.0, 1.0) * 0.01
}

pub fn unpack_br_param(packed: f32) -> (usize, f32) {
    let index = (packed.floor() as usize).min(BR_PARAM_COUNT - 1);
    let unit = ((packed - index as f32) / 0.01).clamp(0.0, 1.0);
    (index, unit)
}

/// UI pages: 8 knobs each (pages 2–3 use 6 + spare).
pub const BR_SLIDERS_PER_PAGE: usize = 8;

pub const BR_PAGE_LABELS: [&str; 3] = ["OSC", "TONE", "FX"];

pub const BR_SLIDER_LABELS: [[&str; BR_SLIDERS_PER_PAGE]; 3] = [
    ["DETUNE", "PWM", "UNISON", "SPREAD", "WIDTH", "SUB", "STACK", "LEVEL"],
    [
        "FILTER",
        "RES",
        "FIL ENV",
        "FIL A",
        "AMP A",
        "AMP R",
        "ATK PITCH",
        "REL PITCH",
    ],
    ["DRIVE", "CHORUS", "GLUE", "VERB", "DAMP", "BRILL", "", ""],
];

#[derive(Debug, Clone, Copy)]
struct BrVoice {
    active: bool,
    channel: u8,
    note: u8,
    mix: MixSource,
    releasing: bool,
    age: f32,
    release_age: f32,
    amp: f32,
    amp_target: f32,
    filter_env: f32,
    pitch_env: f32,
    rel_pitch_env: f32,
    bend_semis: f32,
    vel: f32,
    phase: [f64; BR_UNISON_MAX],
    phase_sub: f64,
    phase_stack: f64,
    phase_ring: f64,
    lp: f32,
    hp: f32,
    lp_state: [f32; 2],
    hp_svf: [f32; 2],
    pedal: bool,
    /// Ramps 0→1 after steal to avoid a click when pitch/envelope restart.
    steal_fade: f32,
    /// Slow analog-style pitch wobble (radians).
    drift_phase: f32,
    drift_rate: f32,
}

/// Max slow drift applied on top of unison detune (cents peak).
const BR_ANALOG_DRIFT_CENTS: f32 = 2.2;

impl BrVoice {
    const fn silent() -> Self {
        Self {
            active: false,
            channel: 0,
            note: 0,
            mix: MixSource::Live,
            releasing: false,
            age: 0.0,
            release_age: 0.0,
            amp: 0.0,
            amp_target: 0.0,
            filter_env: 0.0,
            pitch_env: 0.0,
            rel_pitch_env: 0.0,
            bend_semis: 0.0,
            vel: 0.0,
            phase: [0.0; BR_UNISON_MAX],
            phase_sub: 0.0,
            phase_stack: 0.0,
            phase_ring: 0.0,
            lp: 0.0,
            hp: 0.0,
            lp_state: [0.0, 0.0],
            hp_svf: [0.0; 2],
            pedal: false,
            steal_fade: 1.0,
            drift_phase: 0.0,
            drift_rate: 0.35,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BrVoicePick {
    Free,
    StealReleasing,
    StealHeld,
}

/// Choose a voice slot: inactive first, else oldest release tail, else oldest held note.
fn br_pick_voice_slot(voices: &[BrVoice]) -> (usize, BrVoicePick) {
    if let Some(i) = voices.iter().position(|v| !v.active) {
        return (i, BrVoicePick::Free);
    }
    let mut rel: Option<(usize, f32)> = None;
    for (i, v) in voices.iter().enumerate() {
        if !v.releasing {
            continue;
        }
        if rel.map_or(true, |(_, age)| v.release_age >= age) {
            rel = Some((i, v.release_age));
        }
    }
    if let Some((i, _)) = rel {
        return (i, BrVoicePick::StealReleasing);
    }
    let mut held: Option<(usize, f32)> = None;
    for (i, v) in voices.iter().enumerate() {
        if held.map_or(true, |(_, age)| v.age >= age) {
            held = Some((i, v.age));
        }
    }
    (held.map(|(i, _)| i).unwrap_or(0), BrVoicePick::StealHeld)
}

struct BrDriveCoeffs {
    drive: f32,
    pre_drive: f32,
    /// Saturator input at the auto-level target, and its output.
    hot_ref: f32,
    sat_ref: f32,
    poly_target: f32,
    poly_a: f32,
    env_atk: f32,
    env_rel: f32,
}

impl BrDriveCoeffs {
    fn new(sr: f32, drive: f32, poly_target: f32) -> Self {
        // Was ×18 — chords into that knee produced scratchy IMD even with a
        // limiter after. Keep grit, leave headroom for poly sums.
        let pre_drive = 1.0 + drive.powf(1.1) * 10.0;
        let hot_ref = 0.22 * pre_drive;
        Self {
            drive,
            pre_drive,
            hot_ref,
            sat_ref: soft_saturate(hot_ref, drive),
            poly_target,
            // Smoothed so note-ons don't duck audibly.
            poly_a: 1.0 - (-1.0 / (0.012 * sr)).exp(),
            env_atk: 1.0 - (-1.0 / (0.008 * sr)).exp(),
            env_rel: 1.0 - (-1.0 / (0.12 * sr)).exp(),
        }
    }
}

struct BrMasterFx {
    sample_rate: f32,
    chorus_buf: Vec<f32>,
    chorus_pos: usize,
    chorus_phase: f32,
    reverb_buf: Vec<f32>,
    reverb_pos: usize,
    reverb_lp: f32,
    comp_env: f32,
    drive_env: f32,
    #[allow(dead_code)]
    drive_dc: f32,
    limit_env: f32,
    /// Smoothed 1/sqrt-style voice-sum scale applied at the saturator input so
    /// chords do not slam drive into harsh intermodulation.
    poly_env: f32,
    pre_limit_peak: f32,
    out_peak: f32,
}

impl BrMasterFx {
    fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8_000.0);
        let clen = (sr * BR_CHORUS_BUF_SEC) as usize + 64;
        let rlen = (sr * 1.8) as usize + 128;
        Self {
            sample_rate: sr,
            chorus_buf: vec![0.0; clen],
            chorus_pos: 0,
            chorus_phase: 0.0,
            reverb_buf: vec![0.0; rlen],
            reverb_pos: 0,
            reverb_lp: 0.0,
            comp_env: 0.0,
            drive_env: 0.01,
            drive_dc: 0.0,
            // Start open so the first note is not ducked by a cold limiter.
            limit_env: 1.0,
            poly_env: 1.0,
            pre_limit_peak: 0.0,
            out_peak: 0.0,
        }
    }

    fn meter_peaks(&self) -> (f32, f32) {
        (self.pre_limit_peak, self.out_peak)
    }

    /// Stereo-linked drive so WIDTH survives. The auto-level envelope follows
    /// the sum *before* poly headroom; following it after would renormalize
    /// chords back up to single-note drive and cancel the headroom.
    #[inline]
    fn drive_sample(&mut self, l: f32, r: f32, c: &BrDriveCoeffs) -> (f32, f32) {
        self.poly_env += c.poly_a * (c.poly_target - self.poly_env);
        let link = l.abs().max(r.abs());
        let env_coeff = if link > self.drive_env { c.env_atk } else { c.env_rel };
        self.drive_env += env_coeff * (link - self.drive_env);
        let poly = self.poly_env;
        let norm = (0.22 / self.drive_env.max(0.01)).clamp(0.2, 8.0);
        // A less-driven chord is also less compressed; scale back to the level a
        // fully normalized chord would leave so the limiter does not take over.
        let makeup = poly * c.sat_ref / soft_saturate(poly * c.hot_ref, c.drive).max(1e-6);
        let restore = makeup / norm.max(0.5);
        let in_gain = poly * norm * c.pre_drive;
        (
            soft_saturate(l * in_gain, c.drive) * restore,
            soft_saturate(r * in_gain, c.drive) * restore,
        )
    }

    /// `poly_target` is the voice-sum headroom from [`br_poly_gain`]; it is
    /// smoothed and applied here so drive auto-levels on the pre-headroom sum
    /// and the headroom actually lowers how hard chords hit the saturator.
    fn process_stereo(
        &mut self,
        l: &mut [f32],
        r: &mut [f32],
        patch: &BrPatch,
        poly_target: f32,
    ) {
        let sr = self.sample_rate;
        let dt = 1.0 / sr;
        let drive = patch.drive;
        let chorus_amt = patch.chorus;
        let rev_mix = patch.reverb;
        let damp = patch.reverb_damp;

        self.pre_limit_peak = 0.0;
        self.out_peak = 0.0;
        let (comp_thr, comp_ratio, comp_makeup) = br_glue_curve(patch.comp);
        let rev_size = 0.25 + rev_mix * 0.7;
        let damp_open = (1.0 - damp).powf(1.05);
        let damp_fc = 95.0 + damp_open * 12_400.0;
        let damp_a = one_pole_alpha(damp_fc, sr);

        let clen = self.chorus_buf.len();
        let rlen = self.reverb_buf.len();
        let coeffs = BrDriveCoeffs::new(sr, drive, poly_target);

        for i in 0..l.len() {
            let (dry_l, dry_r) = self.drive_sample(l[i], r[i], &coeffs);

            // Chorus: BBD ensemble (no feedback comb), stereo via staggered taps.
            let mut wet_l = dry_l;
            let mut wet_r = dry_r;
            if chorus_amt > 0.001 {
                let mix = br_chorus_wet_mix(chorus_amt);
                let dry = 1.0 - mix;
                let rate_hz =
                    BR_CHORUS_RATE_HZ_MIN + chorus_amt * BR_CHORUS_RATE_HZ_SPAN;
                self.chorus_phase += rate_hz * dt;
                if self.chorus_phase >= 1.0 {
                    self.chorus_phase -= 1.0;
                }
                let center0 = BR_CHORUS_BASE_SEC * sr;
                let voice_step = BR_CHORUS_VOICE_OFFSET_SEC * sr;
                let travel = BR_CHORUS_DEPTH_SEC * sr * chorus_amt;
                let two_pi = std::f32::consts::TAU;
                let mut ens_l = 0.0f32;
                let mut ens_r = 0.0f32;
                for v in 0..BR_CHORUS_VOICES {
                    let phase_off = v as f32 * two_pi / BR_CHORUS_VOICES as f32;
                    let lfo = (self.chorus_phase * two_pi + phase_off).sin();
                    let base = center0 + v as f32 * voice_step;
                    let delay_samp =
                        (base + travel * lfo).clamp(1.0, (clen.saturating_sub(2)) as f32);
                    let tap = read_delay(&self.chorus_buf, self.chorus_pos, delay_samp);
                    let pan = match v {
                        1 => -0.55,
                        2 => 0.55,
                        _ => 0.0,
                    };
                    ens_l += tap * (1.0 - pan * 0.5);
                    ens_r += tap * (1.0 + pan * 0.5);
                }
                ens_l /= BR_CHORUS_VOICES as f32;
                ens_r /= BR_CHORUS_VOICES as f32;
                self.chorus_buf[self.chorus_pos] = ((dry_l + dry_r) * 0.5).clamp(-1.5, 1.5);
                self.chorus_pos = (self.chorus_pos + 1) % clen;
                let thick_l = dry_l + ens_l * BR_CHORUS_ENSEMBLE_GAIN;
                let thick_r = dry_r + ens_r * BR_CHORUS_ENSEMBLE_GAIN;
                wet_l = dry_l * dry + thick_l * mix;
                wet_r = dry_r * dry + thick_r * mix;
            }

            // Glue compressor
            let mag = (wet_l.abs() + wet_r.abs()) * 0.5;
            let c_coeff = if mag > self.comp_env {
                1.0 - (-1.0 / (0.004 * sr)).exp()
            } else {
                1.0 - (-1.0 / (0.065 * sr)).exp()
            };
            self.comp_env += c_coeff * (mag - self.comp_env);
            let gain_red = br_glue_gain(self.comp_env, comp_thr, comp_ratio) * comp_makeup;
            wet_l *= gain_red;
            wet_r *= gain_red;

            // Dark reverb
            if rev_mix > 0.01 {
                let fb = 0.55 + rev_size * 0.35;
                let tap = read_delay(&self.reverb_buf, self.reverb_pos, rev_size * sr * 0.92);
                let tone = damp.clamp(0.0, 1.0).powf(0.72);
                self.reverb_lp += damp_a * (tap - self.reverb_lp);
                let bright = tap;
                let dark = self.reverb_lp;
                let wet = bright * (1.0 - tone).powf(0.85) + dark * tone * 1.12;
                let fb_scale = fb * (1.0 - tone * 0.22);
                self.reverb_buf[self.reverb_pos] =
                    (wet_l + wet_r) * 0.5 * 0.65 + wet * fb_scale;
                self.reverb_pos = (self.reverb_pos + 1) % rlen;
                let verb_gain = rev_mix * 0.95 * (1.12 - tone * 0.72);
                let dry_wet = 1.0 - rev_mix * 0.52;
                wet_l = wet_l * dry_wet + wet * verb_gain;
                wet_r = wet_r * dry_wet + wet * verb_gain;
            }

            self.pre_limit_peak = self
                .pre_limit_peak
                .max(wet_l.abs().max(wet_r.abs()));

            // Safety limiter — fast grab, slower release so chords don't pump.
            let peak = wet_l.abs().max(wet_r.abs());
            let lim_target = if peak > 0.88 { 0.88 / peak } else { 1.0 };
            let lim_tau = if lim_target < self.limit_env {
                0.0012
            } else {
                0.080
            };
            let lim_a = 1.0 - (-1.0 / (lim_tau * sr)).exp();
            self.limit_env += lim_a * (lim_target - self.limit_env);
            wet_l = (wet_l * self.limit_env).tanh() * 0.94;
            wet_r = (wet_r * self.limit_env).tanh() * 0.94;

            self.out_peak = self
                .out_peak
                .max(wet_l.abs().max(wet_r.abs()));

            l[i] = wet_l;
            r[i] = wet_r;
        }
    }
}

pub struct BrSynth {
    voices: [BrVoice; MAX_BR_VOICES],
    serial: u64,
    patch: BrPatch,
    preset: usize,
    sustain: bool,
    fx: BrMasterFx,
}

impl Default for BrSynth {
    fn default() -> Self {
        Self::new(48_000.0)
    }
}

impl BrSynth {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            voices: [BrVoice::silent(); MAX_BR_VOICES],
            serial: 0,
            patch: BrPatch::default(),
            preset: 0,
            sustain: false,
            fx: BrMasterFx::new(sample_rate),
        }
    }

    pub fn active_count(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    /// Block peaks from the last `render_split_stereo` (pre- and post-limiter).
    pub fn meter_peaks(&self) -> (f32, f32) {
        self.fx.meter_peaks()
    }

    pub fn patch(&self) -> BrPatch {
        self.patch
    }

    pub fn preset(&self) -> usize {
        self.preset
    }

    pub fn set_param(&mut self, index: usize, unit: f32) {
        self.patch.set_param(index, unit);
        // PITCH is an attack swoop amount — re-arm so the slider is audible on held notes.
        if index == 15 {
            for v in self.voices.iter_mut() {
                if v.active && !v.releasing {
                    v.pitch_env = 1.0;
                }
            }
        }
    }

    pub fn set_preset(&mut self, index: usize) {
        let index = index % BR_PRESET_COUNT;
        self.preset = index;
        self.patch = BrPatch::from_preset(index);
    }

    pub fn set_sustain(&mut self, on: bool) {
        self.sustain = on;
        if !on {
            for v in self.voices.iter_mut() {
                if v.active && v.pedal && !v.releasing {
                    v.pedal = false;
                    v.releasing = true;
                    v.amp_target = 0.0;
                }
            }
        }
    }

    pub fn all_notes_off(&mut self) {
        for v in self.voices.iter_mut() {
            v.active = false;
        }
    }

    pub fn note_on(&mut self, channel: u8, note: u8, velocity: u8) {
        self.start_note(channel, note, velocity, MixSource::Live);
    }

    pub fn note_off_latched(&mut self, channel: u8, note: u8, bend_semis: f32) {
        self.release_note(channel, note, bend_semis);
    }

    fn start_note(&mut self, channel: u8, note: u8, velocity: u8, mix: MixSource) {
        if velocity == 0 {
            self.release_note(channel, note, 0.0);
            return;
        }
        let vel = (velocity as f32 / 127.0).clamp(0.05, 1.0);
        self.serial = self.serial.wrapping_add(1);

        let (slot, pick) = br_pick_voice_slot(&self.voices);
        let fresh = pick == BrVoicePick::Free;
        let v = &mut self.voices[slot];
        let keep_amp = if fresh { 0.0 } else { v.amp };
        let keep_filter = if fresh { 0.0 } else { v.filter_env };
        let keep_pitch_env = if fresh { 1.0 } else { v.pitch_env };
        let keep_lp = if fresh { [0.0; 2] } else { v.lp_state };
        let keep_hp_svf = if fresh { [0.0; 2] } else { v.hp_svf };

        v.active = true;
        v.channel = channel;
        v.note = note;
        v.mix = mix;
        v.releasing = false;
        v.age = 0.0;
        v.release_age = 0.0;
        v.amp = keep_amp;
        v.amp_target = vel;
        v.filter_env = keep_filter;
        v.pitch_env = keep_pitch_env;
        v.rel_pitch_env = 0.0;
        v.bend_semis = 0.0;
        v.vel = vel;
        v.phase_stack = 0.0;
        if fresh {
            for u in 0..BR_UNISON_MAX {
                v.phase[u] = ((note as f64 * 0.113 + u as f64 * 0.271 + self.serial as f64 * 0.017)
                    % 1.0)
                    .max(0.0);
            }
            v.phase_sub = (note as f64 * 0.053) % 1.0;
            v.drift_phase = (note as f32 * 0.31 + self.serial as f32 * 0.019).fract()
                * std::f32::consts::TAU;
            v.drift_rate = 0.22 + (note as f32 * 0.013).fract() * 0.28;
        } else {
            v.phase = [0.0; BR_UNISON_MAX];
            v.phase_sub = 0.0;
        }
        v.phase_ring = 0.0;
        v.lp = 0.0;
        v.hp = 0.0;
        v.lp_state = keep_lp;
        v.hp_svf = keep_hp_svf;
        v.pedal = false;
        v.steal_fade = if fresh { 1.0 } else { 0.0 };
    }

    fn release_note(&mut self, channel: u8, note: u8, bend_semis: f32) {
        for v in self.voices.iter_mut() {
            if v.active && v.channel == channel && v.note == note {
                if self.sustain {
                    v.pedal = true;
                } else {
                    v.releasing = true;
                    v.amp_target = 0.0;
                    v.bend_semis = bend_semis;
                    v.release_age = 0.0;
                    v.rel_pitch_env = 0.0;
                }
            }
        }
    }

    pub fn render_split_stereo(&mut self, live: &mut [f32], live_r: &mut [f32], ctx: crate::voice::VoiceContext) {
        let sr = ctx.sample_rate.max(8_000.0);
        let dt = 1.0 / sr;
        let n = live.len();
        let patch = self.patch;
        let level = 0.35 + patch.level * 0.55;

        let amp_atk = exp_time(patch.amp_atk, 0.008, 4.5);
        let amp_rel = exp_time(patch.amp_rel, 0.05, 12.0);
        let filter_atk = exp_time(patch.filter_atk, 0.02, 8.0);
        let pitch_drift = br_pitch_swoop_semis(patch.pitch_env);
        let release_drift = br_pitch_swoop_semis(patch.release_pitch);
        let pitch_atk = 0.03 + pitch_drift.abs().powf(0.82) * 0.32;

        let (lp_amt, hp_amt) = br_filter_lp_hp_amounts(patch.filter);
        let lp_tone = crate::punch::punch_lpf_tone(lp_amt);
        let base_cut =
            crate::punch::punch_lpf_cutoff_hz(lp_tone, sr).clamp(40.0, sr * 0.49);
        let res = patch.lp_res * 3.8;
        let fil_depth = patch.filter_env;
        let brilliance = patch.brilliance;

        let unison_unit = patch.unison;
        let pwm = 0.04 + patch.pwm * 0.92;
        let sub_gain = patch.sub * 0.55;
        let stack = patch.stack;
        let mut unison_norm = 0.0f32;
        for u in 0..BR_UNISON_MAX {
            unison_norm += unison_voice_mix(u, unison_unit);
        }
        let unison_scale = 1.0 / unison_norm.max(1.0).sqrt();
        let uni_cents: [f32; BR_UNISON_MAX] = std::array::from_fn(|u| {
            br_unison_voice_cents(u, unison_unit, patch.spread, patch.detune)
        });

        let width = patch.width;

        live[..n].fill(0.0);
        live_r[..n].fill(0.0);

        // Effective held level across slots (amp×vel). Used after the voice
        // loop for 1/sqrt poly compensation into the FX chain.
        let mut amp_weight = 0.0f32;

        for v in self.voices.iter_mut() {
            if !v.active {
                continue;
            }
            amp_weight += (v.amp * v.vel).max(0.0);
            let (gl, gr) = width_gains(v.note, width);
            let note_hz = midi_to_hz(v.note as f32);

            let amp_step_atk = dt / amp_atk.max(1e-4);
            let amp_step_rel = dt / amp_rel.max(1e-4);
            let fil_step_atk = dt / filter_atk.max(1e-4);
            let fil_step_rel = dt / amp_rel.max(1e-4);

            for i in 0..n {
                v.age += dt;
                if v.releasing {
                    v.release_age += dt;
                }
                // Amp envelope
                let amp_tgt = v.amp_target;
                let amp_step = if v.releasing { amp_step_rel } else { amp_step_atk };
                if v.amp < amp_tgt {
                    v.amp = (v.amp + amp_step).min(amp_tgt);
                } else {
                    v.amp = (v.amp - amp_step).max(amp_tgt);
                }
                // Filter envelope
                let fil_tgt = if v.releasing { 0.0 } else { 1.0 };
                let fil_step = if v.releasing { fil_step_rel } else { fil_step_atk };
                if v.filter_env < fil_tgt {
                    v.filter_env = (v.filter_env + fil_step).min(fil_tgt);
                } else {
                    v.filter_env = (v.filter_env - fil_step).max(fil_tgt);
                }
                // Pitch swoop (+ = from above, − = from below)
                let pitch_tgt = if v.releasing { 1.0 } else { 0.0 };
                let p_step = dt / pitch_atk.max(1e-4);
                if v.pitch_env > pitch_tgt {
                    v.pitch_env = (v.pitch_env - p_step).max(pitch_tgt);
                }
                if v.releasing {
                    if v.rel_pitch_env < 1.0 {
                        v.rel_pitch_env = (v.rel_pitch_env + amp_step_rel).min(1.0);
                    }
                } else {
                    v.rel_pitch_env = 0.0;
                }

                if v.releasing && v.amp < 1e-5 {
                    v.active = false;
                    break;
                }

                let pitch_mul = ctx.pitch_mul
                    * crate::voice::semis_to_ratio(
                        pitch_drift * v.pitch_env + release_drift * v.rel_pitch_env + v.bend_semis,
                    );
                let fil_hz = (base_cut * (1.0 + fil_depth * v.filter_env * 3.2)).clamp(40.0, sr * 0.49);
                let lp_a = one_pole_alpha(fil_hz, sr);
                let fb = res * 0.48;

                let mut voice_l = 0.0f32;
                let mut voice_r = 0.0f32;

                for u in 0..BR_UNISON_MAX {
                    let uni_mix = unison_voice_mix(u, unison_unit);
                    if uni_mix < 1e-5 {
                        continue;
                    }
                    v.drift_phase += dt * v.drift_rate;
                    let drift_cents = v.drift_phase.sin() * BR_ANALOG_DRIFT_CENTS;
                    let uni_mul = cents_to_ratio(uni_cents[u] + drift_cents);
                    let inc = note_hz as f64 * uni_mul * pitch_mul as f64 / sr as f64;
                    v.phase[u] += inc;
                    if v.phase[u] >= 1.0 {
                        v.phase[u] -= 1.0;
                    }
                    let frac = v.phase[u] as f32;
                    let inc_f = inc as f32;
                    let osc = crate::osc::br_saw_pulse_mix(frac, inc_f, pwm)
                        * uni_mix
                        * unison_scale;

                    let pan = (u as f32 / (BR_UNISON_MAX as f32 - 1.0).max(1.0) - 0.5) * 0.35;
                    voice_l += osc * (1.0 - pan);
                    voice_r += osc * (1.0 + pan);
                }

                // Sub
                if sub_gain > 0.01 {
                    let inc_sub = note_hz as f64 * 0.5 * pitch_mul as f64 / sr as f64;
                    v.phase_sub += inc_sub;
                    if v.phase_sub >= 1.0 {
                        v.phase_sub -= 1.0;
                    }
                    let psub = v.phase_sub as f32;
                    let inc_sub_f = inc_sub as f32;
                    let sub = crate::osc::pulse_polyblep(psub, inc_sub_f, 0.5);
                    voice_l += sub * sub_gain * 0.5;
                    voice_r += sub * sub_gain * 0.5;
                }

                // Octave stack (+12 / +24), continuous from low STACK values.
                // Own phase at the played pitch: unison copies are detuned.
                let inc_note = note_hz as f64 * pitch_mul as f64 / sr as f64;
                v.phase_stack += inc_note;
                if v.phase_stack >= 1.0 {
                    v.phase_stack -= 1.0;
                }
                let stack_gain = 0.42;
                for oct in 1..=2 {
                    let layer = stack_octave_gain(stack, oct);
                    if layer < 1e-5 {
                        continue;
                    }
                    let mul = 2f64.powi(oct as i32);
                    let ph = v.phase_stack * mul;
                    let frac = (ph - ph.floor()) as f32;
                    let inc_stack = (inc_note * mul) as f32;
                    let saw = crate::osc::saw_polyblep(frac, inc_stack)
                        * stack_gain
                        * layer
                        / 2.0;
                    voice_l += saw;
                    voice_r += saw;
                }

                // Brilliance / light ring-mod
                if brilliance > 0.02 {
                    let inc_ring = note_hz as f64 * 2.02 * pitch_mul as f64 / sr as f64;
                    v.phase_ring += inc_ring;
                    if v.phase_ring >= 1.0 {
                        v.phase_ring -= 1.0;
                    }
                    let ring = (((v.phase_ring * std::f64::consts::TAU).sin() as f32)
                        * brilliance.powf(0.68)
                        * BR_BRILLIANCE_GAIN)
                    .tanh();
                    voice_l += voice_l * ring;
                    voice_r += voice_r * ring;
                }

                // FX-matched SVF HPF, then resonant 2-pole LP (RES feedback).
                let in_s = (voice_l + voice_r) * 0.5 * v.amp * v.vel * level;
                let (hp_l, hp_b) = {
                    let (lo, hi) = v.hp_svf.split_at_mut(1);
                    (&mut lo[0], &mut hi[0])
                };
                let hp_out = crate::punch::punch_svf_highpass_sample(in_s, hp_amt, hp_l, hp_b, sr);
                let lp_in = hp_out + fb * (v.lp_state[0] - v.lp).tanh();
                if lp_tone >= 0.985 && res < 0.02 {
                    v.lp = lp_in;
                    v.lp_state = [lp_in, lp_in];
                } else {
                    v.lp_state[0] += lp_a * (lp_in - v.lp_state[0]);
                    v.lp_state[1] += lp_a * (v.lp_state[0] - v.lp_state[1]);
                    v.lp = v.lp_state[1];
                }
                v.hp = hp_out;

                if v.steal_fade < 1.0 {
                    v.steal_fade = (v.steal_fade + dt / BR_STEAL_FADE_SEC).min(1.0);
                }
                let steal_mul = v.steal_fade * v.steal_fade * (3.0 - 2.0 * v.steal_fade);
                let side_gate = lp_tone.powf(0.85);
                let uni_side = (voice_l - voice_r) * 0.5 * width * 1.05 * side_gate;
                let out = v.lp * gl + uni_side * steal_mul;
                let out_r = v.lp * gr - uni_side * steal_mul;
                live[i] += out;
                live_r[i] += out_r;
            }
        }

        // Poly headroom: N voices into drive used to explode into scratchy IMD.
        self.fx.process_stereo(
            &mut live[..n],
            &mut live_r[..n],
            &patch,
            br_poly_gain(amp_weight),
        );
    }
}

/// Map summed amp×vel weight → pre-FX scale. One full voice ≈ 1.0.
#[inline]
pub fn br_poly_gain(amp_weight: f32) -> f32 {
    let w = amp_weight.max(1.0);
    // Milder than pure 1/sqrt so a single note stays loud; 4 equal voices ≈ 0.58.
    (1.0 / w.sqrt()).clamp(0.35, 1.0)
}

/// Envelope level the glue makeup restores to unity, near a typical driven
/// note, so raising GLUE tightens dynamics instead of acting as a volume cut.
const BR_GLUE_MAKEUP_REF: f32 = 0.4;

/// GLUE knob → (threshold, ratio, makeup). GLUE 0 is 1:1 (bypass), GLUE 1 is
/// 6:1 with a lower threshold.
#[inline]
fn br_glue_curve(glue: f32) -> (f32, f32, f32) {
    let glue = glue.clamp(0.0, 1.0);
    let thr = 0.12 + (1.0 - glue) * 0.54;
    let ratio = 1.0 + glue * 5.5;
    let makeup = br_glue_gain(BR_GLUE_MAKEUP_REF, thr, ratio).recip();
    (thr, ratio, makeup)
}

/// Glue gain for a `ratio`:1 compressor: above `thr`, output level is
/// `thr · (env/thr)^(1/ratio)`, so ratio 1 is transparent and larger ratios squash.
#[inline]
fn br_glue_gain(env: f32, thr: f32, ratio: f32) -> f32 {
    let over = env / thr.max(1e-6);
    if over > 1.0 {
        over.powf(ratio.max(1.0).recip() - 1.0)
    } else {
        1.0
    }
}

#[inline]
fn one_pole_alpha(freq_hz: f32, sample_rate: f32) -> f32 {
    let sr = sample_rate.max(8_000.0);
    1.0 - (-std::f32::consts::TAU * freq_hz / sr).exp()
}

#[inline]
fn midi_to_hz(note: f32) -> f32 {
    440.0 * 2f32.powf((note - 69.0) / 12.0)
}

#[inline]
fn exp_time(unit: f32, min_sec: f32, max_sec: f32) -> f32 {
    min_sec * (max_sec / min_sec).powf(unit.clamp(0.0, 1.0))
}

#[inline]
fn soft_saturate(x: f32, drive: f32) -> f32 {
    let knee = 0.35 + drive * 0.45;
    if x.abs() <= knee {
        x
    } else {
        x.signum() * (knee + (x.abs() - knee) / (1.0 + (x.abs() - knee) * (2.0 + drive * 6.0)))
    }
    .tanh()
}

#[inline]
fn br_chorus_wet_mix(unit: f32) -> f32 {
    let unit = unit.clamp(0.0, 1.0);
    1.0 - (1.0 - unit).powf(1.25)
}

#[inline]
fn read_delay(buf: &[f32], write_pos: usize, delay_samp: f32) -> f32 {
    let len = buf.len();
    let delay_i = delay_samp.floor() as usize;
    let frac = delay_samp - delay_i as f32;
    let i0 = (write_pos + len - delay_i.min(len.saturating_sub(1))) % len;
    let i1 = (i0 + len - 1) % len;
    buf[i0] * (1.0 - frac) + buf[i1] * frac
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice::VoiceContext;

    fn test_ctx(sr: f32) -> VoiceContext {
        VoiceContext {
            sample_rate: sr,
            pitch_mul: 1.0,
            wheel_mul: 1.0,
            release_drift_semis: 0.0,
            attack_drift_semis: 0.0,
            decay_drift_semis: 0.0,
            sustain_drift_semis: 0.0,
            bend_slew_dt: 0.0,
            attack_sec: 0.01,
            decay_sec: 0.2,
            sustain_level: 1.0,
            release_sec: 0.5,
            live_gain: 1.0,
            clip_gains: [1.0; crate::clip::MAX_CLIPS],
            live_tone: 1.0,
            tone_lfo_amount: 0.0,
            tone_lfo_rate_hz: 1.0,
            tone_lfo_phase: 0.0,
            stereo_width: 0.0,
            morph: 0.5,
        }
    }

    fn goertzel_peak(buf: &[f32], sr: f32, hz: f32, band_hz: f32) -> f32 {
        let mut best = 0.0f32;
        let mut f = (hz - band_hz).max(20.0);
        let hi = hz + band_hz;
        while f <= hi {
            let w = std::f32::consts::TAU * f / sr;
            let c = 2.0 * w.cos();
            let (mut s1, mut s2) = (0.0f32, 0.0f32);
            for &v in buf {
                let s0 = v + c * s1 - s2;
                s2 = s1;
                s1 = s0;
            }
            let p = (s1 * s1 + s2 * s2 - c * s1 * s2).max(0.0);
            best = best.max(p);
            f += band_hz / 8.0;
        }
        best.sqrt()
    }

    fn br_render_hold(sr: f32, patch_fn: impl Fn(&mut BrSynth)) -> Vec<f32> {
        let ctx = test_ctx(sr);
        let mut br = BrSynth::new(sr);
        br.set_param(13, 0.0); // instant amp A
        br.set_param(14, 0.0); // instant amp R (hold steady)
        br.set_param(12, 0.0); // instant filter A
        br.set_param(11, 0.0); // no filter env bloom
        br.set_param(8, 0.35); // mid LP so resonance is audible
        patch_fn(&mut br);
        br.note_on(0, 60, 110);
        let mut l = vec![0.0f32; (sr * 0.25) as usize];
        let mut r = vec![0.0f32; l.len()];
        br.render_split_stereo(&mut l, &mut r, ctx);
        l
    }

    #[test]
    fn br_presets_apply() {
        let mut br = BrSynth::new(48_000.0);
        br.set_preset(1);
        assert!((br.patch().drive - BR_PRESETS[1].patch.drive).abs() < 1e-6);
        br.set_preset(99);
        assert_eq!(br.preset(), 99 % BR_PRESET_COUNT);
    }

    #[test]
    fn br_note_produces_non_silent_output() {
        let mut br = BrSynth::new(48_000.0);
        br.set_preset(0);
        br.note_on(0, 60, 100);
        let mut l = vec![0.0f32; 4096];
        let mut r = vec![0.0f32; 4096];
        br.render_split_stereo(&mut l, &mut r, test_ctx(48_000.0));
        let peak = l
            .iter()
            .chain(r.iter())
            .fold(0.0f32, |a, &v| a.max(v.abs()));
        assert!(peak > 0.02, "BR voice should be audible, peak={peak}");
        assert!(peak < 1.05, "limiter should cap hot signal, peak={peak}");
    }

    #[test]
    fn br_drive_increases_harmonic_energy() {
        let mut quiet = BrSynth::new(48_000.0);
        quiet.set_preset(0);
        quiet.set_param(17, 0.1);
        quiet.note_on(0, 48, 110);

        let mut loud = BrSynth::new(48_000.0);
        loud.set_preset(0);
        loud.set_param(17, 0.95);
        loud.note_on(0, 48, 110);

        let mut buf_q = vec![0.0f32; 8192];
        let mut buf_q_r = vec![0.0f32; 8192];
        let mut buf_l = vec![0.0f32; 8192];
        let mut buf_l_r = vec![0.0f32; 8192];
        let ctx = test_ctx(48_000.0);
        quiet.render_split_stereo(&mut buf_q, &mut buf_q_r, ctx);
        loud.render_split_stereo(&mut buf_l, &mut buf_l_r, ctx);

        fn roughness(buf: &[f32]) -> f32 {
            let mut acc = 0.0f32;
            for w in buf.windows(2) {
                acc += (w[1] - w[0]).abs();
            }
            acc / buf.len() as f32
        }
        assert!(
            roughness(&buf_l) > roughness(&buf_q) * 1.08,
            "heavy drive should add edge"
        );
    }

    #[test]
    fn br_param_round_trip() {
        let mut p = BrPatch::default();
        p.set_param(8, 0.77);
        assert!((p.param(8) - 0.77).abs() < 1e-6);
        p.set_param(99, 0.5);
        assert!((p.param(99) - 0.0).abs() < 1e-6);
    }

    #[test]
    fn fx_page_slider_param_mapping_matches_labels() {
        assert_eq!(br_ui_param_index(2, 0), Some(17)); // DRIVE
        assert_eq!(br_ui_param_index(2, 1), Some(18)); // CHORUS
        assert_eq!(br_ui_param_index(2, 2), Some(19)); // GLUE
        assert_eq!(br_ui_param_index(2, 3), Some(20)); // VERB
        assert_eq!(br_ui_param_index(2, 4), Some(21)); // DAMP
        assert_eq!(br_ui_param_index(2, 5), Some(16)); // BRILL
        assert_eq!(br_ui_param_index(2, 6), None);
        assert_eq!(br_ui_param_index(0, 3), Some(3)); // OSC linear
        assert_eq!(br_ui_param_index(1, 0), Some(8)); // FILTER
        assert_eq!(br_ui_param_index(1, 6), Some(15)); // ATK PITCH
        assert_eq!(br_ui_param_index(1, 7), Some(10)); // REL PITCH
    }

    #[test]
    fn unison_spread_half_cents_curve() {
        let at_01 = br_unison_spread_half_cents(0.1, 0.5, 0.5);
        let at_025 = br_unison_spread_half_cents(0.25, 0.5, 0.5);
        let at_05 = br_unison_spread_half_cents(0.5, 1.0, 0.5);
        let at_10 = br_unison_spread_half_cents(1.0, 1.0, 1.0);
        assert!(at_01 < 1.0, "low UNISON should stay under ~1c half-width, got {at_01}");
        assert!(at_025 < at_05 && at_05 < at_10);
        assert!(at_10 <= BR_UNISON_SPREAD_MAX_CENTS * 0.5 + 1e-3);
        assert!(at_10 >= 18.0, "full spread should approach max half-width, got {at_10}");
    }

    #[test]
    fn br_detune_knob_widens_outer_span() {
        let tight = br_unison_outer_span_cents(1.0, 0.0, 0.0);
        let wide = br_unison_outer_span_cents(1.0, 0.0, 1.0);
        assert!(tight < 4.0, "DETUNE 0 should stay nearly unison (span={tight})");
        assert!(
            wide > 32.0 && wide <= BR_UNISON_SPREAD_MAX_CENTS + 1e-3,
            "DETUNE 1 should reach lush span (got {wide})"
        );
        let mid = br_unison_outer_span_cents(1.0, 0.0, 0.35);
        assert!(
            mid > tight * 1.4 && mid < wide * 0.55,
            "DETUNE curve should spread gradually (mid={mid})"
        );
    }

    #[test]
    fn br_detune_knob_widens_rendered_spectral_spread() {
        let sr = 48_000.0;
        let ctx = test_ctx(sr);
        let render_body = |detune: f32| -> Vec<f32> {
            let mut br = BrSynth::new(sr);
            br.set_param(2, 1.0);
            br.set_param(3, 0.0);
            br.set_param(0, detune);
            br.set_param(4, 0.0);
            br.set_param(8, BR_FILTER_CENTER_UNIT);
            br.set_param(17, 0.0);
            br.set_param(18, 0.0);
            br.set_param(20, 0.0);
            br.note_on(0, 60, 110);
            let mut l = vec![0.0f32; 24_000];
            let mut r = vec![0.0f32; 24_000];
            br.render_split_stereo(&mut l, &mut r, ctx);
            l[4_000..20_000].to_vec()
        };
        let tight = render_body(0.02);
        let wide = render_body(1.0);
        let diff: f32 = tight
            .iter()
            .zip(&wide)
            .map(|(a, b)| (a - b).abs())
            .sum();
        assert!(
            diff > 2.0,
            "DETUNE should change rendered spectrum (L1 diff={diff})"
        );
        assert!(
            br_unison_outer_span_cents(1.0, 0.0, 1.0)
                > br_unison_outer_span_cents(1.0, 0.0, 0.02) + 8.0,
            "map and audio should both widen"
        );
    }

    #[test]
    fn unison_voice_cents_centered_and_bounded() {
        for &(u, s, d) in &[(0.1, 0.5, 0.5), (0.72, 0.38, 0.28), (1.0, 1.0, 1.0)] {
            let half = br_unison_spread_half_cents(u, s, d);
            let outer = br_unison_voice_cents(BR_UNISON_MAX - 1, u, s, d).abs();
            assert!(outer <= half * 1.01 + 1e-3);
            let mut weighted = 0.0f32;
            let mut mass = 0.0f32;
            for vi in 0..BR_UNISON_MAX {
                let mix = unison_voice_mix(vi, u);
                let c = br_unison_voice_cents(vi, u, s, d);
                weighted += c * mix;
                mass += mix;
            }
            if mass > 0.01 {
                assert!(
                    (weighted / mass).abs() < 1.5,
                    "pitch centroid should stay near 0, got {}",
                    weighted / mass
                );
            }
        }
    }

    #[test]
    fn unison_spread_not_legacy_37_cent_ghost() {
        // Old law: spread 0.55 → voice 3 at +0.55*45*1.5 ≈ +37.1 cents.
        let legacy = 0.55 * 45.0 * 1.5;
        assert!((legacy - 37.125_f32).abs() < 0.01);
        let modern = br_unison_outer_span_cents(0.72, 0.55, 0.42);
        assert!(
            modern < 32.0,
            "preset-class spread should not recreate +37c ghost, got {modern}"
        );
    }

    #[test]
    fn unison_thickens_from_low_slider_values() {
        assert!(unison_voice_mix(1, 0.0) < 1e-4);
        let low = unison_voice_mix(1, 0.05);
        assert!(low > 0.02, "unison should thicken early, got {low}");
        assert!(unison_voice_mix(1, 0.18) > unison_voice_mix(1, 0.05));
        assert!(unison_voice_mix(3, 1.0) > 0.99);
        assert!(unison_voice_mix(0, 0.02) > 0.99);
    }

    #[test]
    fn stack_engine_preset_octave_not_dead_zone() {
        let g = stack_octave_gain(0.25, 1);
        assert!(
            g > 0.35,
            "ENGINE stack 0.25 should add +12 layer, got {g}"
        );
        assert!(stack_octave_gain(0.25, 2) < 1e-4);
        assert!(stack_octave_gain(0.75, 2) > 0.15);
        assert!(stack_octave_gain(0.55, 2) > 0.02);
        assert!(stack_octave_gain(0.10, 1) > 0.0);
    }

    #[test]
    fn preset_defaults_differ_for_reset() {
        let swell = BrPatch::from_preset(0);
        let roar = BrPatch::from_preset(1);
        let engine = BrPatch::from_preset(2);
        assert!((swell.drive - roar.drive).abs() > 0.1);
        assert!((engine.stack - swell.stack).abs() > 0.05);
        assert!((engine.stack - 0.25).abs() < 1e-6);
    }

    #[test]
    fn br_pick_prefers_free_slot_over_releasing_tail() {
        let mut voices = [BrVoice::silent(); MAX_BR_VOICES];
        voices[0].active = true;
        voices[0].releasing = true;
        voices[0].note = 60;
        for v in voices.iter_mut().skip(1) {
            v.active = true;
            v.releasing = false;
        }
        voices[2].active = false;
        let (slot, pick) = br_pick_voice_slot(&voices);
        assert_eq!(pick, BrVoicePick::Free);
        assert_eq!(slot, 2);
    }

    #[test]
    fn br_release_tail_survives_new_note_when_voice_free() {
        let mut br = BrSynth::new(48_000.0);
        br.note_on(0, 60, 100);
        br.note_off_latched(0, 60, 0.0);
        assert!(
            br.voices[0].releasing,
            "first voice should ring after note off"
        );
        let amp_mid_release = br.voices[0].amp;

        br.note_on(0, 62, 100);
        assert_eq!(
            br.voices[1].note, 62,
            "new note should use a second slot"
        );
        assert!(
            br.voices[0].releasing && br.voices[0].note == 60,
            "release tail must not be stolen"
        );
        assert!(br.voices[1].steal_fade > 0.99);

        let mut l = vec![0.0f32; 512];
        let mut r = vec![0.0f32; 512];
        let ctx = test_ctx(48_000.0);
        br.render_split_stereo(&mut l, &mut r, ctx);
        assert!(
            br.voices[0].amp <= amp_mid_release + 0.05,
            "releasing voice should keep decaying, amp={}",
            br.voices[0].amp
        );
        let tail_energy: f32 = l.iter().chain(r.iter()).map(|s| s * s).sum();
        assert!(
            tail_energy > 1e-8,
            "releasing voice should still be audible alongside the new note"
        );
    }

    #[test]
    fn br_steal_applies_fade_not_hard_amp_zero() {
        let mut br = BrSynth::new(48_000.0);
        for note in 48u8..54 {
            br.note_on(0, note, 100);
        }
        assert_eq!(br.active_count(), MAX_BR_VOICES);
        let mut l = vec![0.0f32; 2048];
        let mut r = vec![0.0f32; 2048];
        let ctx = test_ctx(48_000.0);
        br.render_split_stereo(&mut l, &mut r, ctx);
        let (_, pick) = br_pick_voice_slot(&br.voices);
        assert_eq!(pick, BrVoicePick::StealHeld);

        br.note_on(0, 72, 110);
        let slot = br
            .voices
            .iter()
            .position(|v| v.note == 72)
            .expect("seventh note should allocate");
        assert!(
            br.voices[slot].steal_fade < 1.0,
            "stolen slot should start steal_fade ramp"
        );
        assert!(
            br.voices[slot].amp > 0.02,
            "steal should preserve amp until fade/attack, got {}",
            br.voices[slot].amp
        );
    }

    #[test]
    fn br_chorus_wet_mix_is_monotonic() {
        let a = br_chorus_wet_mix(0.08);
        let b = br_chorus_wet_mix(0.09);
        assert!(a > 0.0 && b > a);
        assert!(br_chorus_wet_mix(1.0) <= 1.0);
    }

    #[test]
    fn br_chorus_output_stays_bounded_at_high_mix() {
        let mut br = BrSynth::new(48_000.0);
        br.set_preset(0);
        br.set_param(18, 1.0);
        br.note_on(0, 50, 100);
        let mut l = vec![0.0f32; 8192];
        let mut r = vec![0.0f32; 8192];
        br.render_split_stereo(&mut l, &mut r, test_ctx(48_000.0));
        let peak = l
            .iter()
            .chain(r.iter())
            .fold(0.0f32, |m, &v| m.max(v.abs()));
        assert!(
            peak < 1.05,
            "chorus + limiter should cap output, peak={peak}"
        );
        let (_, out_meter) = br.meter_peaks();
        assert!(out_meter <= 1.05);
    }

    #[test]
    fn br_chorus_low_slider_not_harsher_than_silence_baseline() {
        let mut dry = BrSynth::new(48_000.0);
        dry.set_param(18, 0.0);
        dry.note_on(0, 55, 100);
        let mut wet = BrSynth::new(48_000.0);
        wet.set_param(18, 0.08);
        wet.note_on(0, 55, 100);
        let mut buf_d = vec![0.0f32; 4096];
        let mut buf_dr = vec![0.0f32; 4096];
        let mut buf_w = vec![0.0f32; 4096];
        let mut buf_wr = vec![0.0f32; 4096];
        let ctx = test_ctx(48_000.0);
        dry.render_split_stereo(&mut buf_d, &mut buf_dr, ctx);
        wet.render_split_stereo(&mut buf_w, &mut buf_wr, ctx);
        fn roughness(buf: &[f32]) -> f32 {
            let mut acc = 0.0f32;
            for w in buf.windows(2) {
                acc += (w[1] - w[0]).abs();
            }
            acc / buf.len() as f32
        }
        let r_d = roughness(&buf_d);
        let r_w = roughness(&buf_w);
        assert!(
            r_w < r_d * 4.0 + 0.02,
            "low chorus should not explode zipper energy (dry={r_d}, wet={r_w})"
        );
    }

    #[test]
    fn br_delay_read_is_continuous_under_fractional_delay() {
        let buf = [0.0f32, 1.0, 0.0, -1.0, 0.0, 0.5];
        let a = read_delay(&buf, 5, 1.25);
        let b = read_delay(&buf, 5, 1.35);
        assert!((a - b).abs() < 0.2, "fractional reads should move smoothly");
    }

    #[test]
    fn br_full_poly_steals_oldest_releasing_before_held() {
        let mut voices = [BrVoice::silent(); MAX_BR_VOICES];
        for (i, v) in voices.iter_mut().enumerate() {
            v.active = true;
            v.releasing = i < 3;
            v.release_age = if i < 3 { 1.0 + i as f32 } else { 0.0 };
            v.age = 5.0 + i as f32;
        }
        let (slot, pick) = br_pick_voice_slot(&voices);
        assert_eq!(pick, BrVoicePick::StealReleasing);
        assert_eq!(slot, 2, "oldest release tail (highest release_age)");

        for v in voices.iter_mut() {
            v.active = true;
            v.releasing = true;
            v.release_age = 1.0;
        }
        voices[4].release_age = 3.5;
        let (slot, pick) = br_pick_voice_slot(&voices);
        assert_eq!(pick, BrVoicePick::StealReleasing);
        assert_eq!(slot, 4);
    }

    #[test]
    fn br_poly_gain_curves_down_for_chords() {
        assert!((br_poly_gain(1.0) - 1.0).abs() < 1e-6);
        assert!(br_poly_gain(4.0) < 0.65);
        assert!(br_poly_gain(4.0) > 0.45);
        assert!(br_poly_gain(6.0) < br_poly_gain(4.0));
    }

    #[test]
    fn unison_copies_stay_near_note_at_max_knobs() {
        let half = br_unison_spread_half_cents(1.0, 1.0, 1.0);
        let span = br_unison_outer_span_cents(1.0, 1.0, 1.0);
        assert!(
            span <= BR_UNISON_SPREAD_MAX_CENTS * 1.01,
            "outer span should respect cap (got {span})"
        );
        let bound = half * 1.007 + BR_ANALOG_DRIFT_CENTS + 1e-3;
        for u in 0..BR_UNISON_MAX {
            let cents = br_unison_voice_cents(u, 1.0, 1.0, 1.0);
            for drift in [-BR_ANALOG_DRIFT_CENTS, BR_ANALOG_DRIFT_CENTS] {
                let real_cents = (1200.0 * cents_to_ratio(cents + drift).log2()) as f32;
                assert!(
                    real_cents.abs() <= bound,
                    "unison copy {u} sits {real_cents:.1} cents off — outside symmetric spread"
                );
            }
        }
        assert!((cents_to_ratio(1200.0) - 2.0).abs() < 1e-9);
    }

    #[test]
    fn br_swell_note_energy_sits_on_played_pitch() {
        fn goertzel(x: &[f32], hz: f32, sr: f32) -> f32 {
            let w = std::f32::consts::TAU * hz / sr;
            let c = 2.0 * w.cos();
            let (mut s1, mut s2) = (0.0f32, 0.0f32);
            for &v in x {
                let s0 = v + c * s1 - s2;
                s2 = s1;
                s1 = s0;
            }
            (s1 * s1 + s2 * s2 - c * s1 * s2).max(0.0)
        }
        let sr = 48_000.0;
        let ctx = test_ctx(sr);
        let mut br = BrSynth::new(sr);
        br.set_preset(0);
        br.note_on(0, 48, 100);
        let mut warm_l = vec![0.0f32; 48_000];
        let mut warm_r = vec![0.0f32; 48_000];
        br.render_split_stereo(&mut warm_l, &mut warm_r, ctx);
        // 4 s Hann window: ~0.5 Hz main lobe resolves copies a few Hz off C3.
        let n = 192_000;
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        br.render_split_stereo(&mut l, &mut r, ctx);
        for (i, s) in l.iter_mut().enumerate() {
            let w = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos();
            *s *= w;
        }
        let band = |hz: f32, lo_cents: f32, hi_cents: f32| -> f32 {
            let lo = hz * 2f32.powf(lo_cents / 1200.0);
            let hi = hz * 2f32.powf(hi_cents / 1200.0);
            let mut f = lo;
            let mut e = 0.0;
            while f <= hi {
                e += goertzel(&l, f, sr);
                f += 0.1;
            }
            e
        };
        let f0 = midi_to_hz(48.0);
        let mut on_pitch = 0.0;
        let mut off_pitch = 0.0;
        for h in [f0, 2.0 * f0] {
            on_pitch += band(h, -12.0, 12.0);
            off_pitch += band(h, -150.0, -30.0) + band(h, 30.0, 150.0);
        }
        // With cents/100 the unison copies smeared up to ~±70 cents off the key.
        assert!(
            on_pitch > off_pitch * 18.0,
            "SWELL C3 energy should sit on C3, on={on_pitch} off={off_pitch}"
        );
    }

    #[test]
    fn br_rendered_osc_low_alias_energy() {
        let ctx = test_ctx(48_000.0);
        let mut br = BrSynth::new(48_000.0);
        br.set_preset(1);
        br.patch.unison = 1.0;
        br.patch.spread = 0.45;
        br.patch.detune = 0.4;
        br.note_on(0, 67, 110);
        let mut l = vec![0.0f32; 12_288];
        let mut r = vec![0.0f32; 12_288];
        for chunk in l.chunks_mut(512) {
            let n = chunk.len();
            br.render_split_stereo(chunk, &mut r[..n], ctx);
        }
        let sr = 48_000.0;
        let fund = crate::osc::goertzel_mag(&l, sr, 440.0).max(1e-8);
        let alias_hi = crate::osc::goertzel_mag(&l, sr, 9_500.0);
        assert!(
            alias_hi / fund < 1.45,
            "BR unison render alias/fund {}",
            alias_hi / fund
        );
    }

    fn side_to_mid(l: &[f32], r: &[f32]) -> f32 {
        let (mut mid, mut side) = (0.0f64, 0.0f64);
        for (&a, &b) in l.iter().zip(r) {
            mid += (((a + b) * 0.5) as f64).powi(2);
            side += (((a - b) * 0.5) as f64).powi(2);
        }
        (side / mid.max(1e-12)).sqrt() as f32
    }

    #[test]
    fn br_drive_keeps_width_stereo() {
        let ctx = test_ctx(48_000.0);
        for preset in 0..BR_PRESET_COUNT {
            let mut br = BrSynth::new(48_000.0);
            br.set_preset(preset);
            br.set_param(4, 1.0); // WIDTH
            br.set_param(18, 0.0); // CHORUS
            br.set_param(20, 0.0); // VERB
            for n in [36u8, 48, 67, 84] {
                br.note_on(0, n, 110);
            }
            let mut l = vec![0.0f32; 24_000];
            let mut r = vec![0.0f32; 24_000];
            for _ in 0..2 {
                br.render_split_stereo(&mut l, &mut r, ctx);
            }
            let sm = side_to_mid(&l, &r);
            assert!(
                sm > 0.15,
                "preset {preset}: WIDTH should survive drive with chorus/verb off, side/mid={sm}"
            );
        }
    }

    /// Two-tone IMD at the saturator: 2·f1−f2 relative to f1.
    fn drive_imd(amp: f32, poly: f32) -> f32 {
        let sr = 48_000.0;
        let mut fx = BrMasterFx::new(sr);
        fx.poly_env = poly;
        let c = BrDriveCoeffs::new(sr, 0.78, poly);
        let (f1, f2) = (440.0f32, 554.37f32);
        let n = 24_000;
        let mut out = vec![0.0f32; n];
        for i in 0..2 * n {
            let t = i as f32 / sr;
            let x = amp
                * ((std::f32::consts::TAU * f1 * t).sin() + (std::f32::consts::TAU * f2 * t).sin());
            let (y, _) = fx.drive_sample(x, x, &c);
            if i >= n {
                out[i - n] = y;
            }
        }
        let fund = crate::osc::goertzel_mag(&out, sr, f1).max(1e-9);
        crate::osc::goertzel_mag(&out, sr, 2.0 * f1 - f2) / fund
    }

    #[test]
    fn br_poly_headroom_reaches_saturator() {
        let full = drive_imd(0.2, 1.0);
        // Old path: headroom applied before the auto-level envelope, which
        // renormalized it straight back to the same drive depth.
        let pre_scaled = drive_imd(0.2 * 0.5, 1.0);
        let headroom = drive_imd(0.2, 0.5);
        assert!(
            (pre_scaled / full - 1.0).abs() < 0.15,
            "auto-level should make pre-scaled input drive identically ({pre_scaled} vs {full})"
        );
        assert!(
            headroom < full * 0.6,
            "poly headroom should cut chord IMD in the saturator ({headroom} vs {full})"
        );
    }

    /// Static input→output slope above threshold, i.e. 1/ratio.
    fn glue_slope(glue: f32) -> f32 {
        let (thr, ratio, _) = br_glue_curve(glue);
        let out = |env: f32| env * br_glue_gain(env, thr, ratio);
        let (a, b) = (thr * 2.0, thr * 8.0);
        (out(b) / out(a)).ln() / (b / a).ln()
    }

    #[test]
    fn br_glue_ratio_rises_with_knob() {
        let s0 = glue_slope(0.0);
        let s1 = glue_slope(1.0);
        assert!((s0 - 1.0).abs() < 1e-3, "GLUE 0 should be 1:1, slope={s0}");
        assert!((1.0 / s1 - 6.5).abs() < 0.6, "GLUE 1 should be ~6.5:1, got {}:1", 1.0 / s1);
        let mut prev = s0;
        for step in 1..=10 {
            let s = glue_slope(step as f32 / 10.0);
            assert!(s < prev, "slope must fall as GLUE rises: {s} !< {prev} at step {step}");
            prev = s;
        }
    }

    #[test]
    fn br_glue_zero_is_transparent_and_makeup_holds_reference() {
        let (thr, ratio, makeup) = br_glue_curve(0.0);
        assert!((makeup - 1.0).abs() < 1e-6);
        for env in [0.05f32, 0.3, 0.9, 2.0] {
            assert!((br_glue_gain(env, thr, ratio) - 1.0).abs() < 1e-6);
        }
        for glue in [0.25f32, 0.5, 1.0] {
            let (thr, ratio, makeup) = br_glue_curve(glue);
            let g = br_glue_gain(BR_GLUE_MAKEUP_REF, thr, ratio) * makeup;
            assert!((g - 1.0).abs() < 1e-5, "GLUE {glue}: unity at makeup ref, got {g}");
        }
    }

    #[test]
    fn br_glue_knob_is_not_a_volume_cut() {
        fn rms(x: &[f32]) -> f32 {
            (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
        }
        let ctx = test_ctx(48_000.0);
        for preset in 0..BR_PRESET_COUNT {
            let render = |glue: f32| {
                let mut br = BrSynth::new(48_000.0);
                br.set_preset(preset);
                br.set_param(19, glue);
                for n in [48u8, 52, 55, 60] {
                    br.note_on(0, n, 110);
                }
                let mut l = vec![0.0f32; 24_000];
                let mut r = vec![0.0f32; 24_000];
                for _ in 0..3 {
                    br.render_split_stereo(&mut l, &mut r, ctx);
                }
                (rms(&l), br.meter_peaks().0)
            };
            let (rms0, pre0) = render(0.0);
            let (rms_half, _) = render(0.5);
            let (rms1, pre1) = render(1.0);
            assert!(pre1 < pre0, "preset {preset}: full GLUE should shave peaks ({pre1} vs {pre0})");
            let db = 20.0 * (rms1 / rms_half).log10();
            assert!(db.abs() < 1.5, "preset {preset}: GLUE 0.5→1 level shift {db:.2} dB");
            assert!(rms1 > rms0 * 0.52, "preset {preset}: GLUE 1 rms {rms1} collapsed vs bypass {rms0}");
        }
    }

    #[test]
    fn br_four_note_chord_stays_sane_vs_mono() {
        fn peak(l: &[f32], r: &[f32]) -> f32 {
            l.iter()
                .chain(r.iter())
                .fold(0.0f32, |a, &v| a.max(v.abs()))
        }
        fn rough(l: &[f32]) -> f32 {
            l.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f32>() / l.len() as f32
        }
        let ctx = test_ctx(48_000.0);
        for preset in 0..BR_PRESET_COUNT {
            let mut one = BrSynth::new(48_000.0);
            one.set_preset(preset);
            one.note_on(0, 48, 110);
            let mut l1 = vec![0.0f32; 24_000];
            let mut r1 = vec![0.0f32; 24_000];
            for _ in 0..4 {
                one.render_split_stereo(&mut l1, &mut r1, ctx);
            }
            let (pre1, _) = one.meter_peaks();
            let ro1 = rough(&l1);

            let mut four = BrSynth::new(48_000.0);
            four.set_preset(preset);
            for n in [48u8, 52, 55, 60] {
                four.note_on(0, n, 110);
            }
            let mut l4 = vec![0.0f32; 24_000];
            let mut r4 = vec![0.0f32; 24_000];
            for _ in 0..4 {
                four.render_split_stereo(&mut l4, &mut r4, ctx);
            }
            let (pre4, out4) = four.meter_peaks();
            let p4 = peak(&l4, &r4);
            let ro4 = rough(&l4);

            assert!(
                p4 < 1.0,
                "preset {preset} chord output peak {p4} should stay under full scale"
            );
            assert!(
                out4 < 0.98,
                "preset {preset} limited peak {out4} should leave headroom"
            );
            // Pre-limit energy may grow with notes, but not explode 4×+.
            assert!(
                pre4 < pre1 * 2.6 + 0.15,
                "preset {preset} pre-limit {pre4} vs mono {pre1} — poly gain should hold chords down"
            );
            // Roughness (proxy for scratchy IMD) must not explode with polyphony.
            assert!(
                ro4 < ro1 * 2.8 + 0.01,
                "preset {preset} chord roughness {ro4} vs mono {ro1}"
            );
        }
    }

    #[test]
    fn br_res_knob_changes_filter_peak() {
        let sr = 48_000.0;
        let cutoff = crate::punch::punch_lpf_cutoff_hz(crate::punch::punch_lpf_tone(0.35), sr);
        let l0 = br_render_hold(sr, |br| br.set_param(9, 0.0));
        let l1 = br_render_hold(sr, |br| br.set_param(9, 1.0));
        let e0 = goertzel_peak(&l0[4_800..], sr, cutoff, 120.0);
        let e1 = goertzel_peak(&l1[4_800..], sr, cutoff, 120.0);
        assert!(
            e1 > e0 * 1.4 + 1e-6,
            "RES=1.0 should raise energy near LP cutoff vs RES=0 (e0={e0}, e1={e1})"
        );
    }

    #[test]
    fn br_filter_center_is_open() {
        let (lp, hp) = br_filter_lp_hp_amounts(BR_FILTER_CENTER_UNIT);
        assert!(lp < 1e-4 && hp < 1e-4);
        assert_eq!(br_filter_display(BR_FILTER_CENTER_UNIT), "0");
        let (lp_d, _) = br_filter_lp_hp_amounts(0.0);
        let (_, hp_u) = br_filter_lp_hp_amounts(1.0);
        assert!(lp_d > 0.9);
        assert!(hp_u > 0.9);
    }

    #[test]
    fn br_release_pitch_glides_on_note_off() {
        let sr = 48_000.0;
        let ctx = test_ctx(sr);
        let fund = crate::voice::midi_to_hz(60) as f32;
        let tail_hi = |rel: f32| -> f32 {
            let mut br = BrSynth::new(sr);
            br.set_param(10, rel);
            br.set_param(14, 0.55);
            br.set_param(15, BR_PITCH_CENTER_UNIT);
            br.note_on(0, 60, 110);
            let n = 24_000usize;
            let mut l = vec![0.0f32; n];
            let mut r = vec![0.0f32; n];
            br.render_split_stereo(&mut l[..n / 3], &mut r[..n / 3], ctx);
            br.note_off_latched(0, 60, 0.0);
            br.render_split_stereo(&mut l[n / 3..], &mut r[n / 3..], ctx);
            let tail = &l[(n * 2 / 3)..];
            goertzel_peak(tail, sr, fund * 2f32.powf(5.0 / 12.0), 60.0)
                / goertzel_peak(tail, sr, fund, 40.0).max(1e-9)
        };
        let up = tail_hi(1.0);
        let ctr = tail_hi(BR_PITCH_CENTER_UNIT);
        assert!(
            up > ctr * 1.08 + 0.02,
            "REL PITCH up should brighten release tail (up={up}, ctr={ctr})"
        );
    }

    #[test]
    fn br_pitch_center_is_neutral() {
        assert!(br_pitch_swoop_semis(BR_PITCH_CENTER_UNIT).abs() < 1e-4);
        assert!(br_pitch_swoop_semis(0.52).abs() < 1e-4);
        assert!(br_pitch_swoop_semis(64.0 / 127.0).abs() < 1e-4);
        assert_eq!(br_pitch_display(BR_PITCH_CENTER_UNIT), "0");
        assert_eq!(br_pitch_display(1.0), "+11 st");
        assert_eq!(br_pitch_display(0.0), "-11 st");
    }

    #[test]
    fn br_pitch_magnitude_symmetric() {
        let pos = br_pitch_swoop_semis(1.0);
        let neg = br_pitch_swoop_semis(0.0);
        assert!(pos > 10.0 && neg < -10.0);
        assert!((pos + neg).abs() < 0.05, "pos={pos}, neg={neg}");
        let a = br_pitch_swoop_semis(0.72);
        let b = br_pitch_swoop_semis(0.28);
        assert!((a + b).abs() < 0.02, "a={a}, b={b}");
    }

    #[test]
    fn br_pitch_legacy_maps_to_positive_half() {
        assert!((br_pitch_unit_from_legacy_positive(0.45) - 0.725).abs() < 1e-4);
        assert!(br_pitch_swoop_semis(br_pitch_unit_from_legacy_positive(0.45)) > 3.0);
    }

    #[test]
    fn br_pitch_knob_changes_attack_cents() {
        let sr = 48_000.0;
        let ctx = test_ctx(sr);
        let render_attack = |pitch: f32| -> Vec<f32> {
            let mut br = BrSynth::new(sr);
            br.set_param(8, BR_FILTER_CENTER_UNIT);
            br.set_param(13, 0.0);
            br.set_param(14, 0.9);
            br.set_param(11, 0.0);
            br.set_param(12, 0.0);
            br.set_param(15, pitch);
            br.note_on(0, 60, 110);
            let mut l = vec![0.0f32; 8_192];
            let mut r = vec![0.0f32; 8_192];
            br.render_split_stereo(&mut l, &mut r, ctx);
            l[..2_048].to_vec()
        };
        let center = render_attack(BR_PITCH_CENTER_UNIT);
        let pos = render_attack(1.0);
        let neg = render_attack(0.0);
        let diff = |a: &[f32], b: &[f32]| -> f32 {
            a.iter().zip(b).map(|(x, y)| (x - y).abs()).sum()
        };
        let d_pos = diff(&pos, &center);
        let d_neg = diff(&neg, &center);
        assert!(
            d_pos > 0.35 && d_neg > 0.35,
            "±ATK PITCH should change onset vs centre (d_pos={d_pos}, d_neg={d_neg})"
        );
    }

    #[test]
    fn br_pitch_slider_rearms_on_held_note() {
        let sr = 48_000.0;
        let ctx = test_ctx(sr);
        let mut br = BrSynth::new(sr);
        br.set_param(13, 0.2);
        br.set_param(15, BR_PITCH_CENTER_UNIT);
        br.note_on(0, 60, 110);
        let mut l = vec![0.0f32; 12_000];
        let mut r = vec![0.0f32; 12_000];
        for _ in 0..4 {
            br.render_split_stereo(&mut l, &mut r, ctx);
        }
        br.set_param(15, 1.0);
        let mut l2 = vec![0.0f32; 2048];
        let mut r2 = vec![0.0f32; 2048];
        br.render_split_stereo(&mut l2, &mut r2, ctx);
        let note_hz = crate::voice::midi_to_hz(60) as f32;
        let fund = goertzel_peak(&l2[..512], sr, note_hz, 40.0);
        let sharp = goertzel_peak(&l2[..512], sr, note_hz * 2f32.powf(0.9 / 12.0), 50.0);
        assert!(
            sharp > fund * 0.25,
            "re-armed PITCH swoop should brighten the attack (sharp={sharp}, fund={fund})"
        );
    }

    #[test]
    fn br_chorus_knob_widens_stereo() {
        let sr = 48_000.0;
        let ctx = test_ctx(sr);
        let side = |chorus: f32| -> f32 {
            let mut br = BrSynth::new(sr);
            br.set_param(4, 0.0);
            br.set_param(17, 0.15);
            br.set_param(18, chorus);
            br.set_param(20, 0.0);
            br.note_on(0, 60, 110);
            let mut l = vec![0.0f32; 24_000];
            let mut r = vec![0.0f32; 24_000];
            br.render_split_stereo(&mut l, &mut r, ctx);
            side_to_mid(&l[8_000..], &r[8_000..])
        };
        assert!(
            side(1.0) > side(0.0) * 1.35 + 1e-6,
            "CHORUS=1 should widen stereo vs CHORUS=0"
        );
    }

    #[test]
    fn br_glue_knob_squashes_transient_crest() {
        let ctx = test_ctx(48_000.0);
        let pre = |glue: f32| -> f32 {
            let mut br = BrSynth::new(48_000.0);
            br.set_preset(1);
            br.set_param(19, glue);
            br.set_param(17, 0.75);
            for n in [48u8, 55, 60] {
                br.note_on(0, n, 120);
            }
            let mut l = vec![0.0f32; 48_000];
            let mut r = vec![0.0f32; 48_000];
            for _ in 0..2 {
                br.render_split_stereo(&mut l, &mut r, ctx);
            }
            br.meter_peaks().0
        };
        assert!(
            pre(1.0) < pre(0.0) * 0.88,
            "GLUE=1 should shave pre-limit peaks vs GLUE=0"
        );
    }

    #[test]
    fn br_reverb_mix_changes_rendered_output() {
        let sr = 48_000.0;
        let ctx = test_ctx(sr);
        let render = |rev: f32| -> f32 {
            let mut br = BrSynth::new(sr);
            br.set_param(20, rev);
            br.note_on(0, 60, 100);
            let mut l = vec![0.0f32; 12_000];
            let mut r = vec![0.0f32; 12_000];
            br.render_split_stereo(&mut l, &mut r, ctx);
            l.iter().map(|v| v.abs()).sum()
        };
        let e0 = render(0.0);
        let e1 = render(0.9);
        assert!(
            (e1 - e0).abs() > 50.0,
            "VERB should change output energy (e0={e0}, e1={e1})"
        );
    }

    #[test]
    fn br_damp_param_changes_rendered_output() {
        let sr = 48_000.0;
        let ctx = test_ctx(sr);
        let mut br = BrSynth::new(sr);
        br.set_param(17, 0.15);
        br.set_param(20, 0.92);
        br.set_param(21, 0.0);
        br.note_on(0, 48, 110);
        let n = 12_000usize;
        let mut l0 = vec![0.0f32; n];
        let mut r0 = vec![0.0f32; n];
        br.render_split_stereo(&mut l0, &mut r0, ctx);
        br.set_param(21, 1.0);
        let mut l1 = vec![0.0f32; n];
        let mut r1 = vec![0.0f32; n];
        br.render_split_stereo(&mut l1, &mut r1, ctx);
        let diff: f32 = l0.iter().zip(&l1).map(|(a, b)| (a - b).abs()).sum();
        assert!(diff > 0.05, "DAMP should change live output (diff={diff})");
    }

    #[test]
    fn br_damp_knob_darkens_reverb_tail() {
        let sr = 48_000.0;
        let ctx = test_ctx(sr);
        let measure_tilt = |tail: &[f32]| {
            let e_lo = goertzel_peak(tail, sr, 700.0, 180.0);
            let e_hi = goertzel_peak(tail, sr, 3800.0, 900.0);
            e_hi / e_lo.max(1e-9)
        };
        let n = (sr * 1.05) as usize;
        let render_tilt = |damp: f32| -> f32 {
            let mut br = BrSynth::new(sr);
            br.set_param(17, 0.08);
            br.set_param(20, 0.95);
            br.set_param(14, 0.15);
            br.set_param(21, damp);
            br.note_on(0, 48, 110);
            let mut l = vec![0.0f32; n];
            let mut r = vec![0.0f32; n];
            let hold = n / 5;
            br.render_split_stereo(&mut l[..hold], &mut r[..hold], ctx);
            br.note_off_latched(0, 48, 0.0);
            br.render_split_stereo(&mut l[hold..], &mut r[hold..], ctx);
            measure_tilt(&l[(n * 2 / 3)..])
        };
        let t0 = render_tilt(0.0);
        let t1 = render_tilt(1.0);
        assert!(
            t0 > t1 * 1.12,
            "DAMP=0 should sound brighter than DAMP=1 after live tweak (t0={t0}, t1={t1})"
        );
    }

    #[test]
    fn br_brill_knob_adds_upper_harmonic_energy() {
        let sr = 48_000.0;
        let ctx = test_ctx(sr);
        let hi = |brill: f32| -> f32 {
            let mut br = BrSynth::new(sr);
            br.set_param(8, 0.55);
            br.set_param(9, 0.35);
            br.set_param(16, brill);
            br.set_param(17, 0.2);
            br.note_on(0, 60, 100);
            let mut l = vec![0.0f32; 12_000];
            let mut r = vec![0.0f32; 12_000];
            br.render_split_stereo(&mut l, &mut r, ctx);
            let fund = crate::voice::midi_to_hz(60) as f32;
            goertzel_peak(&l[2_000..10_000], sr, fund * 2.02, 90.0)
                + goertzel_peak(&l[2_000..10_000], sr, fund * 3.0, 120.0)
        };
        let dry = hi(0.0);
        let wet = hi(1.0);
        assert!(
            wet > dry * 1.45 + 0.05,
            "BRILL=1 should add shimmer-band energy vs BRILL=0 (dry={dry}, wet={wet})"
        );
    }

    #[test]
    fn br_each_param_index_reaches_engine_patch() {
        for index in 0..BR_PARAM_COUNT {
            let mut p = BrPatch::default();
            let probe = 0.37 + (index as f32 * 0.019);
            p.set_param(index, probe);
            assert!(
                (p.param(index) - probe).abs() < 1e-6,
                "param {index} should round-trip through BrPatch"
            );
        }
        for page in 0..3 {
            for slider in 0..BR_SLIDERS_PER_PAGE {
                let ui = br_ui_param_index(page, slider);
                if let Some(engine_idx) = ui {
                    assert!(engine_idx < BR_PARAM_COUNT, "ui {page}:{slider}");
                }
            }
        }
    }

    fn flat_voice_render(sr: f32, patch_fn: impl Fn(&mut BrSynth)) -> Vec<f32> {
        let mut br = BrSynth::new(sr);
        br.set_param(13, 0.0);
        br.set_param(14, 0.0);
        br.set_param(12, 0.0);
        br.set_param(11, 0.0);
        br.set_param(9, 0.0);
        br.set_param(16, 0.0);
        br.set_param(17, 0.0);
        br.set_param(18, 0.0);
        br.set_param(19, 0.0);
        br.set_param(20, 0.0);
        patch_fn(&mut br);
        br.note_on(0, 76, 110);
        let mut l = vec![0.0f32; (sr * 0.2) as usize];
        let mut r = vec![0.0f32; l.len()];
        br.render_split_stereo(&mut l, &mut r, test_ctx(sr));
        l
    }

    fn hf_lf_ratio(buf: &[f32], sr: f32) -> (f32, f32) {
        let hi = goertzel_peak(buf, sr, 5_500.0, 700.0);
        let lo = goertzel_peak(buf, sr, 220.0, 90.0);
        (hi, lo)
    }

    fn fx_lpf_hf_lf_ratio(amount: f32, sr: f32) -> f32 {
        let mut buf = vec![0.0f32; 4096];
        for (i, s) in buf.iter_mut().enumerate() {
            *s = if i % 2 == 0 { 0.75 } else { -0.75 };
        }
        let tone = crate::punch::punch_lpf_tone(amount);
        let mut lp = 0.0;
        let mut bp = 0.0;
        for s in buf.iter_mut() {
            *s = crate::punch::punch_svf_lowpass_sample(*s, tone, &mut lp, &mut bp, sr);
        }
        let (hi, lo) = hf_lf_ratio(&buf[512..], sr);
        hi / lo.max(1e-9)
    }

    #[test]
    fn br_lp_open_and_hp_down_are_transparent() {
        let sr = 48_000.0;
        let open = flat_voice_render(sr, |br| {
            br.set_param(8, BR_FILTER_CENTER_UNIT);
            br.set_param(10, BR_PITCH_CENTER_UNIT);
        });
        let body = &open[(sr * 0.05) as usize..];
        let (hi, lo) = hf_lf_ratio(body, sr);
        assert!(hi > lo * 0.08, "open LP should pass highs (hi={hi}, lo={lo})");
    }

    #[test]
    fn br_lp_dark_matches_fx_lpf_attenuation() {
        let sr = 48_000.0;
        let fx_ratio = fx_lpf_hf_lf_ratio(1.0, sr);
        let br = flat_voice_render(sr, |br| {
            br.set_param(8, 0.0);
        });
        let body = &br[(sr * 0.05) as usize..];
        let (hi, lo) = hf_lf_ratio(body, sr);
        let br_ratio = hi / lo.max(1e-9);
        assert!(
            br_ratio <= fx_ratio * 1.4 + 0.05,
            "BR FILTER full LP should darken like FX LPF (br={br_ratio}, fx={fx_ratio})"
        );
        let open_br = flat_voice_render(sr, |br| {
            br.set_param(8, BR_FILTER_CENTER_UNIT);
        });
        let (hi_o, lo_o) = hf_lf_ratio(&open_br[(sr * 0.05) as usize..], sr);
        assert!(
            hi_o / lo_o.max(1e-9) > br_ratio * 2.5,
            "FILTER centre should be much brighter than full LP"
        );
    }

    #[test]
    fn br_hp_matches_fx_hpf_attenuation() {
        let sr = 48_000.0;
        let amt = 0.85;
        let fx_lo_cut = |amount: f32| -> f32 {
            let mut buf = vec![0.0f32; 4096];
            for (i, s) in buf.iter_mut().enumerate() {
                *s = if i % 2 == 0 { 0.75 } else { -0.75 };
            }
            let mut lp = 0.0;
            let mut bp = 0.0;
            for s in buf.iter_mut() {
                *s = crate::punch::punch_svf_highpass_sample(*s, amount, &mut lp, &mut bp, sr);
            }
            goertzel_peak(&buf[512..], sr, 120.0, 80.0)
        };
        let fx_open = fx_lo_cut(0.0);
        let fx_hi = fx_lo_cut(amt);
        let fx_frac = fx_hi / fx_open.max(1e-9);

        let br_body = |hp: f32| {
            let filter = (BR_FILTER_CENTER_UNIT + hp * 0.5).clamp(0.0, 1.0);
            let br = flat_voice_render(sr, |br| {
                br.set_param(8, filter);
            });
            goertzel_peak(&br[(sr * 0.05) as usize..], sr, 120.0, 80.0)
        };
        let br_open = br_body(0.0);
        let br_hi = br_body(amt);
        let br_frac = br_hi / br_open.max(1e-9);
        assert!(
            br_frac <= fx_frac * 1.35 + 0.05,
            "BR HP should cut bass like FX HPF (br_frac={br_frac}, fx_frac={fx_frac})"
        );
        assert!(
            br_hi < br_open * 0.65,
            "HP=0.85 should attenuate lows vs HP=0 (br_hi={br_hi}, open={br_open})"
        );
    }
}
