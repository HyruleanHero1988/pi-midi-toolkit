//! Procedural drum voices (Synsonics / TR-ish), one FX insert per model.
//!
//! Most voices are envelopes + one oscillator + noise so a 16-pad kit stays
//! inside the Pi 2 budget. Cowbell is the exception: two square partials (the
//! analog 540/800 Hz clang). Envelopes advance by a per-block multiplier rather
//! than calling `exp` per sample.

use crate::clip::MAX_CLIPS;
use crate::mix::MixSource;

/// Number of distinct drum models in the kit.
pub const DRUM_MODEL_COUNT: usize = 16;
/// Simultaneous drum hits (full MPK Bank A+B).
pub const MAX_DRUM_HITS: usize = 16;
/// SEQ / song / pad drum hits sit under this so a full arrangement does not
/// slam the 1.55 kit bus + master tanh the way a single live pad hit can.
const DRUM_CLIP_HEADROOM: f32 = 0.55;

/// Kit voices, in MPK factory pad order (notes 36–51).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrumModel {
    Kick,
    Snare,
    Clap,
    HatClosed,
    HatOpen,
    TomLo,
    TomMid,
    Rim,
    KickTight,
    Rimshot,
    Shaker,
    HatPedal,
    TomHi,
    Cowbell,
    Clave,
    Ride,
}

impl DrumModel {
    pub fn index(self) -> usize {
        self as usize
    }

    pub fn from_index(index: usize) -> Self {
        use DrumModel::*;
        const ALL: [DrumModel; DRUM_MODEL_COUNT] = [
            Kick, Snare, Clap, HatClosed, HatOpen, TomLo, TomMid, Rim, KickTight, Rimshot, Shaker,
            HatPedal, TomHi, Cowbell, Clave, Ride,
        ];
        ALL[index % DRUM_MODEL_COUNT]
    }

    pub fn name(self) -> &'static str {
        use DrumModel::*;
        match self {
            Kick => "kick",
            Snare => "snare",
            Clap => "clap",
            HatClosed => "hat_closed",
            HatOpen => "hat_open",
            TomLo => "tom_lo",
            TomMid => "tom_mid",
            Rim => "rim",
            KickTight => "kick_tight",
            Rimshot => "rimshot",
            Shaker => "shaker",
            HatPedal => "hat_pedal",
            TomHi => "tom_hi",
            Cowbell => "cowbell",
            Clave => "clave",
            Ride => "ride",
        }
    }
}

/// MPK factory MPC program: notes 36–51 map to the 16 kit voices.
///
/// A6 (note 37) and B6 (note 45) swap noises only — pad positions/labels stay
/// put. Factory note 37 still leaves the MPK as A6; it just triggers rimshot.
/// Note 45 (B6) triggers snare. Same mapping for screen taps and hardware pads.
pub fn drum_model_for_note(note: u8) -> DrumModel {
    match note {
        37 => DrumModel::Rimshot,
        45 => DrumModel::Snare,
        n => {
            let idx = n.wrapping_sub(36) as usize;
            DrumModel::from_index(idx % DRUM_MODEL_COUNT)
        }
    }
}

/// Hue degrees (0..360) for a kit voice — shared by on-screen pads and RGB LEDs.
pub fn drum_pad_hue_deg(model: DrumModel) -> f32 {
    use DrumModel::*;
    match model {
        Kick | KickTight => 0.0,     // red
        Snare | Rimshot => 45.0,     // amber
        Clap => 30.0,                // orange
        HatClosed | HatPedal => 180.0, // cyan
        HatOpen => 165.0,            // teal
        TomLo => 120.0,              // green
        TomMid => 100.0,             // chartreuse
        TomHi => 85.0,               // yellow-green
        Rim | Clave => 300.0,        // magenta
        Shaker => 210.0,             // azure
        Cowbell => 55.0,             // yellow
        Ride => 240.0,               // blue
    }
}

/// Pack RGB for the drums screen (selected state uses a brighter wash).
pub fn drum_pad_rgb(model: DrumModel) -> u32 {
    let (r, g, b) = hsv_to_rgb(drum_pad_hue_deg(model) / 360.0, 0.72, 0.55);
    (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)
}

/// Brighter fill when the pad is selected on screen.
pub fn drum_pad_rgb_selected(model: DrumModel) -> u32 {
    let (r, g, b) = hsv_to_rgb(drum_pad_hue_deg(model) / 360.0, 0.85, 0.78);
    (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)
}

/// Note-on velocity for RGB pad LEDs that treat velocity as hue (1..=127).
///
/// Default for SMK-style feedback: velocity walks a hue wheel. Units that need
/// SysEx instead can disable `feedback_velocity_color` on the controller profile.
pub fn drum_pad_led_velocity(model: DrumModel) -> u8 {
    let hue = drum_pad_hue_deg(model) / 360.0;
    (1.0 + hue * 126.0).round().clamp(1.0, 127.0) as u8
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (u8, u8, u8) {
    let h = h.fract().rem_euclid(1.0);
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let i = (h * 6.0).floor();
    let f = h * 6.0 - i;
    let p = v * (1.0 - s);
    let q = v * (1.0 - f * s);
    let t = v * (1.0 - (1.0 - f) * s);
    let (r, g, b) = match i as i32 % 6 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    (
        (r * 255.0).round() as u8,
        (g * 255.0).round() as u8,
        (b * 255.0).round() as u8,
    )
}

/// Live kit macros, all 0..1.
#[derive(Debug, Clone, Copy)]
pub struct DrumMacros {
    pub pitch: f32,
    pub decay: f32,
    pub noise: f32,
    pub tone: f32,
    /// 0.5 keeps the voice at its designed loudness. 1.0 is about 4×, so a
    /// quiet clap can sit next to the kick.
    pub level: f32,
}

impl Default for DrumMacros {
    fn default() -> Self {
        Self {
            pitch: 0.45,
            decay: 0.40,
            noise: 0.55,
            tone: 0.60,
            level: 0.5,
        }
    }
}

/// Designed loudness at 0.5. The top of the LEVEL bar is 4× that.
pub fn drum_level_gain(level: f32) -> f32 {
    let t = level.clamp(0.0, 1.0) * 2.0;
    t * t
}

impl DrumMacros {
    fn clamped(self) -> Self {
        Self {
            pitch: self.pitch.clamp(0.0, 1.0),
            decay: self.decay.clamp(0.0, 1.0),
            noise: self.noise.clamp(0.0, 1.0),
            tone: self.tone.clamp(0.0, 1.0),
            level: self.level.clamp(0.0, 1.0),
        }
    }
}

/// Pad aftertouch opens the filter from the stored slider toward full bright.
pub fn live_tone(slider: f32, pressure: f32) -> f32 {
    let slider = slider.clamp(0.0, 1.0);
    let pressure = pressure.clamp(0.0, 1.0);
    slider + (1.0 - slider) * pressure
}

/// Sample rate / window for the KIT CRT one-shot (UI thread, not the audio callback).
pub const DRUM_PREVIEW_SR: f32 = 8_000.0;
/// ~280 ms so decay/stretch reads as how much of the scope stays alive.
pub const DRUM_PREVIEW_SEC: f32 = 0.28;
pub const DRUM_PREVIEW_SAMPLES: usize = 2_240;

#[derive(Debug, Clone, Copy)]
struct Hit {
    active: bool,
    model: DrumModel,
    velocity: f32,
    phase: f64,
    /// Second oscillator (cowbell clang).
    phase2: f64,
    /// Body / tonal envelope level.
    body_env: f32,
    /// Noise envelope level.
    noise_env: f32,
    /// Transient click envelope.
    click_env: f32,
    body_tau: f32,
    noise_tau: f32,
    /// Frequency sweep state for pitched drums.
    freq: f32,
    freq_end: f32,
    freq_tau: f32,
    /// Independent second partial (cowbell 800 Hz, unused elsewhere).
    freq2: f32,
    noise_lp: f32,
    /// Cowbell presence filter — must not share `noise_lp` with the noise tone LP.
    color_lp: f32,
    elapsed: f32,
    body_amp: f32,
    /// Per-voice loudness from [`DrumMacros::level`], captured at trigger.
    level_gain: f32,
    age: u64,
    mix: MixSource,
}

impl Hit {
    const fn silent() -> Self {
        Self {
            active: false,
            model: DrumModel::Kick,
            velocity: 0.0,
            phase: 0.0,
            phase2: 0.0,
            body_env: 0.0,
            noise_env: 0.0,
            click_env: 0.0,
            body_tau: 0.1,
            noise_tau: 0.1,
            freq: 50.0,
            freq_end: 40.0,
            freq_tau: 0.02,
            freq2: 0.0,
            noise_lp: 0.0,
            color_lp: 0.0,
            elapsed: 0.0,
            body_amp: 0.38,
            level_gain: 1.0,
            age: 0,
            mix: MixSource::Live,
        }
    }
}

/// Drum voice allocator + renderer. One instance owns all 16 models.
pub struct DrumKit {
    hits: [Hit; MAX_DRUM_HITS],
    macros: [DrumMacros; DRUM_MODEL_COUNT],
    /// Polyphonic aftertouch overlay per model. 0 leaves the TONE slider alone.
    aftertouch: [f32; DRUM_MODEL_COUNT],
    rng: u32,
    serial: u64,
    sample_rate: f32,
    mix_live: f32,
    mix_clips: [f32; MAX_CLIPS],
}

impl DrumKit {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            hits: [Hit::silent(); MAX_DRUM_HITS],
            macros: [DrumMacros::default(); DRUM_MODEL_COUNT],
            aftertouch: [0.0; DRUM_MODEL_COUNT],
            rng: 0x1234_5678,
            serial: 0,
            sample_rate: sample_rate.max(8000.0),
            mix_live: 1.0,
            mix_clips: [1.0; MAX_CLIPS],
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8000.0);
    }

    pub fn set_mix_gains(&mut self, live: f32, clips: [f32; MAX_CLIPS]) {
        self.mix_live = live.clamp(0.0, 2.0);
        self.mix_clips = clips;
    }

    /// Macros for model 0. MIDI knobs / ALL DRUMS still treat the kit as one bus.
    pub fn macros(&self) -> DrumMacros {
        self.macros[0]
    }

    pub fn macros_for(&self, model: DrumModel) -> DrumMacros {
        self.macros[model.index()]
    }

    /// Write the same macros onto every model (ALL DRUMS / hardware knobs).
    pub fn set_macros(&mut self, macros: DrumMacros) {
        let macros = macros.clamped();
        self.macros = [macros; DRUM_MODEL_COUNT];
    }

    /// Patch one macro field on every model. Leaves the other four alone so a
    /// kit-wide TONE/LEVEL nudge cannot stamp kick's stored LEVEL onto snare.
    pub fn map_macros_all(&mut self, mut f: impl FnMut(&mut DrumMacros)) {
        for macros in self.macros.iter_mut() {
            f(macros);
            *macros = macros.clamped();
        }
    }

    /// Write macros for one kit voice. Other models keep their own settings.
    pub fn set_model_macros(&mut self, model: DrumModel, macros: DrumMacros) {
        self.macros[model.index()] = macros.clamped();
    }

    /// Squeeze overlay for one pad. 0 restores the stored TONE slider.
    pub fn set_aftertouch(&mut self, model: DrumModel, amount: f32) {
        self.aftertouch[model.index()] = amount.clamp(0.0, 1.0);
    }

    pub fn aftertouch(&self, model: DrumModel) -> f32 {
        self.aftertouch[model.index()]
    }

    /// Offline one-shot for the KIT scope. Seeded noise so redraws stay stable.
    pub fn preview(
        model: DrumModel,
        macros: DrumMacros,
        sample_rate: f32,
        seed: u32,
        out: &mut [f32],
    ) {
        let mut kit = Self::new(sample_rate);
        kit.rng = seed.max(1);
        kit.set_model_macros(model, macros);
        kit.trigger(model, 121);
        kit.render_model(model, out);
    }

    pub fn active_count(&self) -> usize {
        self.hits.iter().filter(|h| h.active).count()
    }

    pub fn silence(&mut self) {
        self.hits = [Hit::silent(); MAX_DRUM_HITS];
        self.aftertouch = [0.0; DRUM_MODEL_COUNT];
    }

    /// Trigger a pad. Voice-steals the oldest hit when the kit is full.
    pub fn trigger(&mut self, model: DrumModel, velocity: u8) {
        self.trigger_mix(model, velocity, MixSource::Live);
    }

    pub fn trigger_mix(&mut self, model: DrumModel, velocity: u8, mix: MixSource) {
        self.serial = self.serial.wrapping_add(1);
        // Pitched sine bodies beat/buzz if two hits overlap. Retrigger the
        // same model (808-style) so a four-on-the-floor is one kick, not a chord.
        let slot = self
            .hits
            .iter()
            .position(|h| h.active && h.model == model && model_retriggers(model))
            .or_else(|| self.hits.iter().position(|h| !h.active))
            .unwrap_or_else(|| self.oldest_slot());

        let m = self.macros[model.index()];
        let vel = (velocity as f32 / 127.0).clamp(0.05, 1.0);
        let mut hit = Hit {
            active: true,
            model,
            velocity: vel,
            phase: 0.0,
            body_env: 1.0,
            noise_env: 1.0,
            click_env: 1.0,
            age: self.serial,
            mix,
            level_gain: drum_level_gain(m.level),
            ..Hit::silent()
        };

        use DrumModel::*;
        match model {
            Kick | KickTight | TomLo | TomMid | TomHi => {
                let (base, end_lo, end_span, drop, body) = match model {
                    // Fast drop into a low floor. A long 65 Hz sine reads as a
                    // buzz, especially when a second kick starts on top of it.
                    Kick => (
                        148.0,
                        42.0,
                        16.0,
                        0.014 + 0.032 * (1.0 - m.decay),
                        0.055 + 0.22 * m.decay,
                    ),
                    KickTight => (
                        85.0,
                        48.0,
                        22.0,
                        0.014 + 0.04 * (1.0 - m.decay),
                        0.055 + 0.26 * m.decay,
                    ),
                    TomLo => (
                        85.0,
                        55.0,
                        25.0,
                        0.025 + 0.07 * (1.0 - m.decay),
                        0.08 + 0.38 * m.decay,
                    ),
                    TomMid => (
                        120.0,
                        75.0,
                        30.0,
                        0.022 + 0.06 * (1.0 - m.decay),
                        0.06 + 0.30 * m.decay,
                    ),
                    _ => (
                        170.0,
                        100.0,
                        40.0,
                        0.018 + 0.05 * (1.0 - m.decay),
                        0.045 + 0.22 * m.decay,
                    ),
                };
                hit.freq = base
                    * 2f32.powf((m.pitch - 0.5) * if matches!(model, KickTight) { 1.6 } else { 1.8 });
                hit.freq_end = end_lo + end_span * m.pitch;
                hit.freq_tau = drop;
                hit.body_tau = body;
                hit.noise_tau = body;
                hit.body_amp = match model {
                    Kick => 0.92,
                    KickTight => 0.62,
                    TomLo => 0.32,
                    TomMid => 0.30,
                    _ => 0.28,
                };
            }
            Snare | Rimshot => {
                let f0 = if model == Rimshot { 200.0 } else { 175.0 };
                hit.freq = f0 * 2f32.powf((m.pitch - 0.5) * 1.4);
                hit.freq_end = hit.freq;
                hit.freq_tau = 1.0;
                hit.body_tau = if model == Rimshot {
                    0.018 + 0.10 * m.decay
                } else {
                    0.03 + 0.18 * m.decay
                };
                hit.noise_tau = if model == Rimshot {
                    0.025 + 0.14 * m.decay
                } else {
                    0.04 + 0.28 * m.decay
                };
            }
            Clap => {
                // Pre-808 port: three Gaussian noise bursts + a longer wash.
                // Snappier and louder than the bandpass slap version.
                hit.body_tau = 0.01;
                hit.noise_tau = 0.03 + 0.22 * m.decay;
            }
            HatClosed | HatOpen | HatPedal | Ride | Shaker => {
                hit.body_tau = 0.01;
                hit.noise_tau = match model {
                    HatOpen => 0.05 + 0.40 * m.decay,
                    HatPedal => 0.008 + 0.04 * m.decay,
                    Ride => 0.12 + 0.55 * m.decay,
                    Shaker => 0.02 + 0.10 * m.decay,
                    _ => 0.015 + 0.08 * m.decay,
                };
                hit.freq = 40.0 + 80.0 * m.pitch; // shaker grain rate
            }
            Rim => {
                hit.freq = 520.0 * 2f32.powf((m.pitch - 0.5) * 1.2);
                hit.freq_end = hit.freq;
                hit.freq_tau = 1.0;
                hit.body_tau = 0.012 + 0.05 * m.decay;
                hit.noise_tau = 0.004;
                hit.body_amp = 0.22;
            }
            Clave => {
                // Woody tick: high, short, with a stick click. Not a tiny cowbell.
                hit.freq = 2450.0 * 2f32.powf((m.pitch - 0.5) * 0.55);
                hit.freq_end = hit.freq;
                hit.freq_tau = 1.0;
                hit.body_tau = 0.006 + 0.016 * m.decay;
                hit.noise_tau = 0.003;
                hit.body_amp = 0.22;
            }
            Cowbell => {
                // TR-808: two inharmonic square partials (~540 Hz + ~800 Hz).
                hit.freq = 540.0 * 2f32.powf((m.pitch - 0.5) * 1.0);
                hit.freq2 = 800.0 * 2f32.powf((m.pitch - 0.5) * 1.0);
                hit.freq_end = hit.freq;
                hit.freq_tau = 1.0;
                hit.body_tau = 0.08 + 0.32 * m.decay;
                hit.noise_tau = 0.012;
                hit.body_amp = 0.13;
            }
        }
        self.hits[slot] = hit;
    }

    fn oldest_slot(&self) -> usize {
        let mut best = 0;
        let mut best_age = u64::MAX;
        for (i, h) in self.hits.iter().enumerate() {
            if h.age < best_age {
                best_age = h.age;
                best = i;
            }
        }
        best
    }

    /// Distinct models currently sounding. Returns the count written to `out`.
    pub fn active_models(&self, out: &mut [usize; MAX_DRUM_HITS]) -> usize {
        let mut n = 0;
        for h in self.hits.iter().filter(|h| h.active) {
            let idx = h.model.index();
            if !out[..n].contains(&idx) {
                out[n] = idx;
                n += 1;
            }
        }
        n
    }

    /// Sum every active hit of `model` into `out` (additive). Allocation-free.
    pub fn render_model(&mut self, model: DrumModel, out: &mut [f32]) {
        let sr = self.sample_rate;
        let m = self.macros[model.index()];
        let tone = live_tone(m.tone, self.aftertouch[model.index()]);
        let noise_amt = m.noise;
        // Noise low-pass coefficient: darker as tone drops.
        let lp_coef = (0.05 + 0.95 * tone).clamp(0.02, 1.0);

        for idx in 0..MAX_DRUM_HITS {
            if !self.hits[idx].active || self.hits[idx].model != model {
                continue;
            }
            let mut hit = self.hits[idx];
            let body_coef = decay_coef(hit.body_tau, sr);
            let noise_coef = decay_coef(hit.noise_tau, sr);
            let click_coef = decay_coef(0.0035, sr);
            let freq_coef = decay_coef(hit.freq_tau, sr);
            let vel = hit.velocity;
            let mix_g = match hit.mix {
                MixSource::Live => hit.mix.gain(self.mix_live, &self.mix_clips),
                MixSource::Clip(_) => {
                    hit.mix.gain(self.mix_live, &self.mix_clips) * DRUM_CLIP_HEADROOM
                }
            };

            for sample in out.iter_mut() {
                let white = self.next_noise();
                hit.noise_lp += (white - hit.noise_lp) * lp_coef;
                let noise = hit.noise_lp;

                let value = match hit.model {
                    DrumModel::Kick
                    | DrumModel::KickTight
                    | DrumModel::TomLo
                    | DrumModel::TomMid
                    | DrumModel::TomHi => {
                        // Exponential approach: f_end + (f - f_end) * exp(-dt/tau).
                        hit.freq = hit.freq_end + (hit.freq - hit.freq_end) * freq_coef;
                        hit.phase += (hit.freq as f64 / sr as f64) * std::f64::consts::TAU;
                        let raw = (hit.phase.sin() as f32) * hit.body_env * hit.body_amp * vel;
                        // Light fold only. Heavy tanh on a mid sine sounds like
                        // a square buzz instead of a kick thump.
                        let drive = if matches!(
                            hit.model,
                            DrumModel::Kick | DrumModel::KickTight
                        ) {
                            1.06
                        } else {
                            1.28
                        };
                        let body = (raw * drive).tanh();
                        let (click_amt, noise_scale) = match hit.model {
                            DrumModel::Kick => (0.055, 0.010),
                            DrumModel::KickTight => (0.050, 0.012),
                            _ => (0.14, 0.035),
                        };
                        let click = hit.click_env * click_amt * vel * white;
                        body + click + noise * noise_scale * noise_amt * vel * hit.body_env
                    }
                    DrumModel::Snare | DrumModel::Rimshot => {
                        hit.phase += (hit.freq as f64 / sr as f64) * std::f64::consts::TAU;
                        let body_amp = if hit.model == DrumModel::Rimshot {
                            0.10
                        } else {
                            0.16
                        };
                        let noise_amp = if hit.model == DrumModel::Rimshot {
                            0.28 + 0.45 * noise_amt
                        } else {
                            0.18 + 0.40 * noise_amt
                        };
                        let click_amp = if hit.model == DrumModel::Rimshot {
                            0.25
                        } else {
                            0.12
                        };
                        let body = (hit.phase.sin() as f32) * hit.body_env * body_amp * vel;
                        body + noise * hit.noise_env * noise_amp * vel
                            + hit.click_env * click_amp * vel * white
                    }
                    DrumModel::Clap => {
                        let t = hit.elapsed;
                        let bursts = (-(t * t) / 0.0000008).exp()
                            + (-((t - 0.012) * (t - 0.012)) / 0.0000010).exp()
                            + (-((t - 0.024) * (t - 0.024)) / 0.0000012).exp();
                        noise
                            * (bursts * 0.45 + hit.noise_env * 0.28)
                            * (0.28 + 0.4 * noise_amt)
                            * vel
                    }
                    DrumModel::HatClosed
                    | DrumModel::HatOpen
                    | DrumModel::HatPedal
                    | DrumModel::Ride
                    | DrumModel::Shaker => {
                        let bright = white - noise * 0.85;
                        let amp = match hit.model {
                            DrumModel::HatOpen => 0.14 + 0.30 * noise_amt,
                            DrumModel::HatPedal => 0.12 + 0.22 * noise_amt,
                            DrumModel::Ride => 0.10 + 0.22 * noise_amt,
                            DrumModel::Shaker => 0.12 + 0.28 * noise_amt,
                            _ => 0.14 + 0.30 * noise_amt,
                        };
                        let grain = if hit.model == DrumModel::Shaker {
                            hit.phase += (hit.freq as f64 / sr as f64) * std::f64::consts::TAU;
                            0.55 + 0.45 * hit.phase.sin() as f32
                        } else {
                            1.0
                        };
                        bright * hit.noise_env * grain * amp * vel * (0.35 + 0.65 * tone)
                            + noise * hit.noise_env * 0.10 * (1.0 - tone) * vel
                    }
                    DrumModel::Rim => {
                        hit.phase += (hit.freq as f64 / sr as f64) * std::f64::consts::TAU;
                        (hit.phase.sin() as f32) * hit.body_env * hit.body_amp * vel
                            + hit.click_env * 0.18 * vel * white
                    }
                    DrumModel::Clave => {
                        hit.phase += (hit.freq as f64 / sr as f64) * std::f64::consts::TAU;
                        (hit.phase.sin() as f32) * hit.body_env * hit.body_amp * vel
                            + hit.click_env * 0.22 * vel * white
                    }
                    DrumModel::Cowbell => {
                        hit.phase += (hit.freq as f64 / sr as f64) * std::f64::consts::TAU;
                        hit.phase2 += (hit.freq2 as f64 / sr as f64) * std::f64::consts::TAU;
                        let mix = cheap_square(hit.phase) + 0.72 * cheap_square(hit.phase2);
                        // Cheap presence: take out a bit of the fundamental thump.
                        hit.color_lp += (mix - hit.color_lp) * 0.16;
                        let colored = mix - 0.55 * hit.color_lp;
                        colored * hit.body_env * hit.body_amp * vel
                            + noise * hit.body_env * 0.03 * noise_amt * vel
                    }
                };

                *sample += value * mix_g * hit.level_gain;

                hit.body_env *= body_coef;
                hit.noise_env *= noise_coef;
                hit.click_env *= click_coef;
                hit.elapsed += 1.0 / sr;
            }

            if hit.phase.abs() > 1e9 {
                hit.phase %= std::f64::consts::TAU;
            }
            if hit.phase2.abs() > 1e9 {
                hit.phase2 %= std::f64::consts::TAU;
            }
            if hit.body_env < 1e-4 && hit.noise_env < 1e-4 {
                hit.active = false;
            }
            self.hits[idx] = hit;
        }
    }

    /// Deterministic white noise in −1..1 (xorshift; no allocation, no syscall).
    #[inline]
    fn next_noise(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        ((x >> 8) as f32 / 8_388_608.0) - 1.0
    }
}

/// Offline one-shot preview for UI scopes (not used on the audio thread).
pub fn preview_drum(
    model: DrumModel,
    macros: DrumMacros,
    sample_rate: f32,
    seconds: f32,
) -> Vec<f32> {
    let sr = sample_rate.max(8000.0);
    let n = ((seconds.clamp(0.05, 2.0) * sr) as usize).max(64);
    let mut kit = DrumKit::new(sr);
    kit.set_model_macros(model, macros);
    kit.trigger(model, 120);
    let mut out = vec![0.0f32; n];
    let mut pos = 0;
    while pos < n && kit.active_count() > 0 {
        let end = (pos + 256).min(n);
        let slice = &mut out[pos..end];
        for s in slice.iter_mut() {
            *s = 0.0;
        }
        kit.render_model(model, slice);
        pos = end;
    }
    out
}

#[inline]
fn cheap_square(phase: f64) -> f32 {
    let t = phase.rem_euclid(std::f64::consts::TAU);
    if t < std::f64::consts::PI {
        1.0
    } else {
        -1.0
    }
}

#[inline]
fn model_retriggers(model: DrumModel) -> bool {
    matches!(
        model,
        DrumModel::Kick
            | DrumModel::KickTight
            | DrumModel::TomLo
            | DrumModel::TomMid
            | DrumModel::TomHi
    )
}

fn decay_coef(tau_sec: f32, sample_rate: f32) -> f32 {
    let n = (tau_sec.max(0.0005) * sample_rate).max(1.0);
    (-1.0 / n).exp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn factory_pad_notes_map_in_order() {
        assert_eq!(drum_model_for_note(36), DrumModel::Kick);
        assert_eq!(drum_model_for_note(37), DrumModel::Rimshot);
        assert_eq!(drum_model_for_note(45), DrumModel::Snare);
        assert_eq!(drum_model_for_note(51), DrumModel::Ride);
    }

    #[test]
    fn clip_hits_are_quieter_than_live_at_unity() {
        fn peak(mix: MixSource) -> f32 {
            let mut kit = DrumKit::new(48_000.0);
            kit.set_mix_gains(1.0, [1.0; MAX_CLIPS]);
            kit.trigger_mix(DrumModel::Kick, 120, mix);
            let mut buf = vec![0.0f32; 2048];
            kit.render_model(DrumModel::Kick, &mut buf);
            buf.iter().fold(0.0f32, |m, v| m.max(v.abs()))
        }
        let live = peak(MixSource::Live);
        let clip = peak(MixSource::clip(16));
        assert!(live > 0.02, "live kick should speak, peak={live}");
        assert!(
            clip < live * 0.7,
            "clip/song drums need headroom vs live pads (clip={clip} live={live})"
        );
    }

    #[test]
    fn trigger_makes_sound_then_frees_the_slot() {
        let mut kit = DrumKit::new(48_000.0);
        kit.trigger(DrumModel::Kick, 120);
        assert_eq!(kit.active_count(), 1);

        let mut buf = vec![0.0f32; 512];
        kit.render_model(DrumModel::Kick, &mut buf);
        let peak = buf.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.01, "kick should be audible, peak={peak}");

        for _ in 0..400 {
            buf.iter_mut().for_each(|v| *v = 0.0);
            kit.render_model(DrumModel::Kick, &mut buf);
        }
        assert_eq!(kit.active_count(), 0, "hit should decay and free its slot");
    }

    #[test]
    fn models_render_independently() {
        let mut kit = DrumKit::new(48_000.0);
        kit.trigger(DrumModel::Snare, 120);
        let mut buf = vec![0.0f32; 256];
        kit.render_model(DrumModel::Kick, &mut buf);
        assert!(buf.iter().all(|v| *v == 0.0), "kick bus must stay dry");
        kit.render_model(DrumModel::Snare, &mut buf);
        assert!(buf.iter().any(|v| *v != 0.0));
    }

    #[test]
    fn active_models_lists_each_model_once() {
        let mut kit = DrumKit::new(48_000.0);
        kit.trigger(DrumModel::Kick, 100);
        kit.trigger(DrumModel::Kick, 100);
        kit.trigger(DrumModel::HatClosed, 100);
        let mut out = [0usize; MAX_DRUM_HITS];
        let n = kit.active_models(&mut out);
        assert_eq!(n, 2);
    }

    #[test]
    fn kit_is_voice_capped() {
        let mut kit = DrumKit::new(48_000.0);
        for _ in 0..(MAX_DRUM_HITS + 8) {
            kit.trigger(DrumModel::Clap, 100);
        }
        assert_eq!(kit.active_count(), MAX_DRUM_HITS);
    }

    #[test]
    fn every_model_produces_signal() {
        for i in 0..DRUM_MODEL_COUNT {
            let model = DrumModel::from_index(i);
            let mut kit = DrumKit::new(48_000.0);
            kit.trigger(model, 127);
            let mut buf = vec![0.0f32; 2048];
            kit.render_model(model, &mut buf);
            let peak = buf.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(peak > 0.005, "{} was silent (peak {peak})", model.name());
        }
    }

    #[test]
    fn kick_retrigger_does_not_stack_sines() {
        let mut kit = DrumKit::new(48_000.0);
        kit.trigger(DrumModel::Kick, 120);
        kit.trigger(DrumModel::Kick, 120);
        kit.trigger(DrumModel::HatClosed, 100);
        assert_eq!(
            kit.hits.iter().filter(|h| h.active && h.model == DrumModel::Kick).count(),
            1,
            "a second kick must replace the first, not beat against it"
        );
        assert_eq!(
            kit.hits
                .iter()
                .filter(|h| h.active && h.model == DrumModel::HatClosed)
                .count(),
            1
        );
    }

    #[test]
    fn kick_body_dominates_click_noise() {
        let mut kit = DrumKit::new(48_000.0);
        kit.set_macros(DrumMacros {
            pitch: 0.5,
            decay: 0.55,
            noise: 0.2,
            tone: 0.55,
            level: 0.5,
        });
        kit.trigger(DrumModel::Kick, 127);
        let mut buf = vec![0.0f32; 2048];
        kit.render_model(DrumModel::Kick, &mut buf);
        let peak = buf.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.25, "kick body should be strong, peak={peak}");
        // Later samples (after click dies) should still carry body energy.
        let late = buf[800..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(late > 0.05, "sustained body after click, late={late}");
    }

    #[test]
    fn kick_pitch_sweep_starts_above_end_and_falls() {
        let mut kit = DrumKit::new(48_000.0);
        kit.trigger(DrumModel::Kick, 127);
        let start = kit.hits.iter().find(|h| h.active).unwrap().freq;
        let end = kit.hits.iter().find(|h| h.active).unwrap().freq_end;
        assert!(
            start > end + 20.0,
            "kick should start well above its floor (start={start}, end={end})"
        );
        assert!(
            start > 80.0,
            "kick start should sit in the audible thump band, got {start}"
        );

        // ~5 ms — should still be closer to start than to end.
        let mut buf = vec![0.0f32; 256];
        kit.render_model(DrumModel::Kick, &mut buf);
        let mid = kit.hits.iter().find(|h| h.active).unwrap().freq;
        assert!(
            mid > end + 10.0,
            "pitch sweep jumped to the floor too fast (mid={mid}, end={end})"
        );
        assert!(mid < start, "pitch should fall over time (mid={mid}, start={start})");
    }

    #[test]
    fn per_model_macros_do_not_leak_to_other_voices() {
        let mut kit = DrumKit::new(48_000.0);
        let mut kick = DrumMacros::default();
        kick.pitch = 1.0;
        kit.set_model_macros(DrumModel::Kick, kick);
        assert!((kit.macros_for(DrumModel::Kick).pitch - 1.0).abs() < 1e-6);
        assert!((kit.macros_for(DrumModel::Snare).pitch - DrumMacros::default().pitch).abs() < 1e-6);

        kit.set_macros(DrumMacros {
            pitch: 0.2,
            ..DrumMacros::default()
        });
        assert!((kit.macros_for(DrumModel::Kick).pitch - 0.2).abs() < 1e-6);
        assert!((kit.macros_for(DrumModel::Snare).pitch - 0.2).abs() < 1e-6);
    }

    #[test]
    fn map_macros_all_keeps_other_fields_per_model() {
        let mut kit = DrumKit::new(48_000.0);
        let mut snare = DrumMacros::default();
        snare.level = 0.9;
        kit.set_model_macros(DrumModel::Snare, snare);
        kit.map_macros_all(|m| m.pitch = 0.15);
        assert!((kit.macros_for(DrumModel::Snare).level - 0.9).abs() < 1e-6);
        assert!((kit.macros_for(DrumModel::Snare).pitch - 0.15).abs() < 1e-6);
        assert!((kit.macros_for(DrumModel::Kick).pitch - 0.15).abs() < 1e-6);
        assert!((kit.macros_for(DrumModel::Kick).level - DrumMacros::default().level).abs() < 1e-6);
    }

    #[test]
    fn aftertouch_opens_tone_without_rewriting_the_slider() {
        assert!((live_tone(0.25, 0.0) - 0.25).abs() < 1e-6);
        assert!((live_tone(0.25, 1.0) - 1.0).abs() < 1e-6);
        assert!((live_tone(0.25, 0.5) - 0.625).abs() < 1e-6);

        let mut dark = DrumMacros::default();
        dark.tone = 0.0;
        dark.decay = 0.7;
        let mut kit = DrumKit::new(48_000.0);
        kit.rng = 7;
        kit.set_model_macros(DrumModel::Snare, dark);
        kit.trigger(DrumModel::Snare, 127);
        let mut closed = [0.0f32; 2048];
        kit.render_model(DrumModel::Snare, &mut closed);

        let mut kit = DrumKit::new(48_000.0);
        kit.rng = 7;
        kit.set_model_macros(DrumModel::Snare, dark);
        kit.set_aftertouch(DrumModel::Snare, 1.0);
        kit.trigger(DrumModel::Snare, 127);
        let mut open = [0.0f32; 2048];
        kit.render_model(DrumModel::Snare, &mut open);

        assert!((kit.macros_for(DrumModel::Snare).tone - 0.0).abs() < 1e-6);
        assert!((kit.aftertouch(DrumModel::Kick) - 0.0).abs() < 1e-6);

        let dark_hf = closed.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f32>();
        let bright_hf = open.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f32>();
        assert!(
            bright_hf > dark_hf * 1.15,
            "aftertouch should open snare tone (bright {bright_hf} vs dark {dark_hf})"
        );

        kit.silence();
        assert_eq!(kit.aftertouch(DrumModel::Snare), 0.0);
    }

    #[test]
    fn level_bar_can_bring_the_clap_up() {
        let quiet = peak_of(DrumModel::Clap, 0.5);
        let loud = peak_of(DrumModel::Clap, 1.0);
        assert!(quiet > 0.01, "designed clap should be audible, peak={quiet}");
        assert!(
            loud > quiet * 3.0,
            "full LEVEL should be about 4x, quiet={quiet} loud={loud}"
        );
    }

    fn peak_of(model: DrumModel, level: f32) -> f32 {
        let mut buf = [0.0f32; 4_000];
        let mut macros = DrumMacros::default();
        macros.level = level;
        DrumKit::preview(model, macros, 48_000.0, 7, &mut buf);
        buf.iter().fold(0.0f32, |a, s| a.max(s.abs()))
    }

    #[test]
    fn preview_is_stable_and_audible() {
        let mut a = [0.0f32; DRUM_PREVIEW_SAMPLES];
        let mut b = [0.0f32; DRUM_PREVIEW_SAMPLES];
        DrumKit::preview(
            DrumModel::Kick,
            DrumMacros::default(),
            DRUM_PREVIEW_SR,
            7,
            &mut a,
        );
        DrumKit::preview(
            DrumModel::Kick,
            DrumMacros::default(),
            DRUM_PREVIEW_SR,
            7,
            &mut b,
        );
        assert_eq!(a, b);
        let peak = a.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.01, "preview kick should be visible, peak={peak}");
    }

    fn rms(buf: &[f32], start: usize, end: usize) -> f32 {
        let n = (end.saturating_sub(start)).max(1) as f32;
        (buf[start..end].iter().map(|s| s * s).sum::<f32>() / n).sqrt()
    }

    fn render_note(model: DrumModel, n: usize) -> Vec<f32> {
        let mut kit = DrumKit::new(44_100.0);
        kit.trigger(model, 110);
        let mut buf = vec![0.0f32; n];
        kit.render_model(model, &mut buf);
        buf
    }

    #[test]
    fn cowbell_rings_longer_and_harder_than_clave() {
        // 808 cowbell is two mid squares that hang; clave is a short woody tick.
        let cow = render_note(DrumModel::Cowbell, 12_000);
        let clav = render_note(DrumModel::Clave, 12_000);
        let cow_early = rms(&cow, 0, 256);
        let clav_early = rms(&clav, 0, 256);
        let cow_late = rms(&cow, 4000, 5000); // ~90–113 ms
        let clav_late = rms(&clav, 4000, 5000);
        assert!(
            cow_early > 0.02,
            "cowbell should speak immediately, got {cow_early}"
        );
        assert!(
            clav_early > 0.02,
            "clave should speak immediately, got {clav_early}"
        );
        assert!(
            cow_late > clav_late * 4.0,
            "cowbell should still ring after clave dies (cow {cow_late} vs clav {clav_late})"
        );
        assert!(
            clav_late < 0.002,
            "clave should be gone by 100ms, got {clav_late}"
        );
    }

    #[test]
    fn cowbell_is_not_a_sine_blip() {
        // Two independent squares (540 + 800 Hz) produce more zero crossings than
        // a single mid sine, and enough bite to read as metallic rather than a beep.
        let cow = render_note(DrumModel::Cowbell, 2048);
        let mut crossings = 0usize;
        for w in cow.windows(2) {
            if w[0].signum() != w[1].signum() && w[0] != 0.0 {
                crossings += 1;
            }
        }
        // 540+800 Hz over 2048/44100 ≈ 46ms should cross dozens of times.
        assert!(
            crossings > 40,
            "cowbell should be metallic/square, got {crossings} crossings"
        );
        let peak = cow.iter().copied().map(f32::abs).fold(0.0, f32::max);
        assert!(peak > 0.08, "cowbell should have some bite, peak {peak}");
    }

    fn goertzel_power(buf: &[f32], sr: f32, freq: f32) -> f32 {
        let w = std::f32::consts::TAU * freq / sr;
        let coeff = 2.0 * w.cos();
        let mut s1 = 0.0f32;
        let mut s2 = 0.0f32;
        for &x in buf {
            let s0 = x + coeff * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        s1 * s1 + s2 * s2 - coeff * s1 * s2
    }

    #[test]
    fn clap_stutters_and_has_no_snare_body() {
        let clap = render_note(DrumModel::Clap, 8_000);
        let snare = render_note(DrumModel::Snare, 8_000);
        let sr = 44_100.0f32;
        // Distinct bursts: energy dips between the first two ~12 ms hits.
        let first = rms(&clap, 0, 90);
        let dip = rms(&clap, 200, 320); // ~4.5–7.3 ms
        let second = rms(&clap, 500, 580); // ~11.3–13.2 ms (second Gaussian)
        assert!(first > 0.02, "clap should speak, first-burst rms {first}");
        assert!(
            dip < first * 0.55,
            "clap should stutter, dip {dip} vs first {first}"
        );
        assert!(
            second > dip * 1.6,
            "second burst should come back (second {second} vs dip {dip})"
        );

        let clap_body = goertzel_power(&clap[..3500], sr, 175.0);
        let snare_body = goertzel_power(&snare[..3500], sr, 175.0);
        assert!(
            snare_body > clap_body * 4.0,
            "snare keeps a 175 Hz body; clap must not (snare {snare_body} vs clap {clap_body})"
        );
    }

    #[test]
    fn drum_pad_led_velocities_span_the_hue_wheel() {
        let kick = drum_pad_led_velocity(DrumModel::Kick);
        let hat = drum_pad_led_velocity(DrumModel::HatClosed);
        let ride = drum_pad_led_velocity(DrumModel::Ride);
        assert_eq!(kick, 1, "red kick sits at the start of the hue wheel");
        assert!(hat > 50 && hat < 80, "cyan hats mid-wheel, got {hat}");
        assert!(ride > 80, "blue ride toward the end, got {ride}");
        assert_ne!(drum_pad_rgb(DrumModel::Kick), drum_pad_rgb(DrumModel::Snare));
    }
}
