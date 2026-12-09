//! Voice pool + enum-dispatched Clipper engines (no `dyn` in `render`).

use crate::mix::MixSource;
use crate::voice::VoiceContext;
use crate::clip::MAX_CLIPS;

use super::acid::{acid_note_on, acid_render_block};
use super::analog::{analog_note_on, analog_render_block_model, analog_spread};
use super::q15::{fm_model_clamp, FM_SVF};
use super::lofi::{lofi_note_on, lofi_render_block, lofi_spread, lofi_step_amp_scale};
use super::noise::{noise_note_on, noise_render_block, noise_spread};
use super::strings::{
    strings_block, strings_note_on, strings_render_block, strings_spread, StringsLfoState,
};
use crate::engines::catalog::{
    CLIPPER_ACID_PARAM_LABELS, CLIPPER_ANALOG_PARAM_LABELS, CLIPPER_LOFI_PARAM_LABELS,
    CLIPPER_NOISE_PARAM_LABELS, CLIPPER_STRINGS_PARAM_LABELS,
};
use crate::engines::BenchReport;

pub const CLIPPER_PARAM_COUNT: usize = 8;
pub const MAX_CLIPPER_VOICES: usize = 8;
/// Matches [`crate::MAX_RENDER_BLOCK`].
const MAX_CLIPPER_BLOCK: usize = 8192;

/// Mirrors Clipper `ENGINES[]` indices for metadata; ported engines render via enum dispatch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ClipperEngineId {
    Analog = 0,
    Digital = 1,
    Phase = 2,
    Lofi = 3,
    Sample = 4,
    Formant = 5,
    Trio = 6,
    Drawbar = 7,
    Grain = 8,
    Fm6 = 9,
    Phys = 10,
    Noise = 11,
    Hybrid = 12,
    Wave = 13,
    Acid = 14,
    Strings = 15,
    Macro = 16,
    Vps = 17,
    Terrain = 18,
    Fmx = 19,
    Wseq = 20,
    Juno = 21,
    Vector = 22,
}

impl ClipperEngineId {
    pub const COUNT: usize = 23;

    pub fn from_index(i: usize) -> Self {
        match i {
            0 => Self::Analog,
            1 => Self::Digital,
            2 => Self::Phase,
            3 => Self::Lofi,
            4 => Self::Sample,
            5 => Self::Formant,
            6 => Self::Trio,
            7 => Self::Drawbar,
            8 => Self::Grain,
            9 => Self::Fm6,
            10 => Self::Phys,
            11 => Self::Noise,
            12 => Self::Hybrid,
            13 => Self::Wave,
            14 => Self::Acid,
            15 => Self::Strings,
            16 => Self::Macro,
            17 => Self::Vps,
            18 => Self::Terrain,
            19 => Self::Fmx,
            20 => Self::Wseq,
            21 => Self::Juno,
            22 => Self::Vector,
            _ => Self::Lofi,
        }
    }

    pub fn name(self) -> &'static str {
        crate::engines::clipper_engine_meta(self).name
    }

    pub fn param_labels(self) -> [&'static str; CLIPPER_PARAM_COUNT] {
        match self {
            Self::Lofi => CLIPPER_LOFI_PARAM_LABELS,
            Self::Noise => CLIPPER_NOISE_PARAM_LABELS,
            Self::Acid => CLIPPER_ACID_PARAM_LABELS,
            Self::Analog => CLIPPER_ANALOG_PARAM_LABELS,
            Self::Strings => CLIPPER_STRINGS_PARAM_LABELS,
            _ => ["", "", "", "", "", "", "", ""],
        }
    }

    pub fn default_params(self) -> [u8; CLIPPER_PARAM_COUNT] {
        match self {
            // GAME LEAD / 8BIT ARP flavour
            Self::Lofi => [2, 0, 64, 0, 0, 0, 0, 127],
            // WIND-style: ANLG, pink, resonant, tracked, with drift
            Self::Noise => [0, 64, 70, 100, 127, 0, 70, 0],
            // ACID LINE flavour
            Self::Acid => [0, 30, 100, 70, 60, 90, 20, 60],
            // SAW + mild detune / mix, open filter (edit defaults)
            Self::Analog => [0, 10, 64, 0, 90, 30, 0, 64],
            // SOLINA flavour
            Self::Strings => [40, 127, 70, 100, 92, 50, 0, 10],
            _ => [64; CLIPPER_PARAM_COUNT],
        }
    }

    pub fn is_ported(self) -> bool {
        matches!(
            self,
            Self::Lofi | Self::Noise | Self::Acid | Self::Analog | Self::Strings
        )
    }
}

pub fn pack_clipper_param(index: usize, unit: f32) -> f32 {
    let index = (index % CLIPPER_PARAM_COUNT) as f32;
    index + unit.clamp(0.0, 1.0) * 0.0099
}

pub fn unpack_clipper_param(value: f32) -> (usize, f32) {
    let v = value.max(0.0);
    let index = v.floor() as usize;
    let unit = ((v - index as f32) / 0.0099).clamp(0.0, 1.0);
    (index.min(CLIPPER_PARAM_COUNT - 1), unit)
}

#[derive(Clone, Copy)]
pub struct LofiVoiceState {
    pub ph0: u32,
    pub ph1: u32,
    pub held: i32,
    pub hold_cnt: i32,
    pub lfsr: u32,
    pub sweep: i32,
    pub lp: i32,
    pub arp_cnt: u32,
    pub step_env: u32,
    /// Q16 240 Hz frame clock (`v->s[7]` in eng_lofi.c).
    pub step_frame: i32,
}

impl Default for LofiVoiceState {
    fn default() -> Self {
        Self {
            ph0: 0,
            ph1: 0,
            held: 0,
            hold_cnt: 0,
            lfsr: 0x7FFF,
            sweep: 0,
            lp: 0,
            arp_cnt: 0,
            step_env: 15,
            step_frame: 0,
        }
    }
}

#[derive(Clone, Copy)]
pub struct NoiseVoiceState {
    /// Trapezoidal SVF states (Clipper `v->s[0..1]`).
    pub ic1: i32,
    pub ic2: i32,
    /// xorshift seed (Clipper `v->s[2]`).
    pub rng: i32,
    /// Drift target<<16 | countdown (Clipper `v->s[3]`).
    pub drift_pack: i32,
    /// Pink poles (Clipper `v->s[4..6]`).
    pub b0: i32,
    pub b1: i32,
    pub b2: i32,
    /// Brown pole (Clipper `v->s[7]`).
    pub br: i32,
    /// Clock phase / CRSH hold count (Clipper `v->ph[0]`).
    pub ph: u32,
    /// LFSR / held sample / META DC blocker (Clipper `v->ph[1]`).
    pub reg: u32,
    /// Drift follower Q19 (Clipper `v->ph[2]` as i32).
    pub drift: i32,
}

impl Default for NoiseVoiceState {
    fn default() -> Self {
        Self {
            ic1: 0,
            ic2: 0,
            rng: 1,
            drift_pack: 0,
            b0: 0,
            b1: 0,
            b2: 0,
            br: 0,
            ph: 0,
            reg: 0,
            drift: 0,
        }
    }
}

#[derive(Clone, Copy)]
pub struct AcidVoiceState {
    pub ph: u32,
    pub ladder: [i32; 4],
    pub hp: i32,
    pub fenv: i32,
    pub aenv: i32,
    pub sweep: i32,
    /// Latched at `acid_note_on` for aenv start; render uses live `velocity >= 120`.
    pub accent: bool,
    pub velocity: u8,
    /// Clipper `pitch_cur` in 1/16 semitone (glide source).
    pub pitch_cur: i32,
    /// Clipper `pitch_frac` (1/256 of a 1/16-semitone step).
    pub pitch_frac: u8,
    /// Clipper `gstep` (TIME glide); 0 → RATE path.
    pub gstep: i32,
    /// Clipper `gate`: key held on the mono lead.
    pub gate: bool,
}

impl Default for AcidVoiceState {
    fn default() -> Self {
        Self {
            ph: 0,
            ladder: [0; 4],
            hp: 0,
            fenv: 32767,
            aenv: 0,
            sweep: 0,
            accent: false,
            velocity: 0,
            pitch_cur: 0,
            pitch_frac: 0,
            gstep: 0,
            gate: false,
        }
    }
}

/// Clipper voice mode for ACID (engine `poly=1`; factory presets map mono→`V_LEGATO`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AcidVoiceMode {
    /// Overlapping notes: pitch change, no `acid_note_on` (Clipper default).
    Legato,
    /// Overlapping notes: always retrigger filter envs (`V_MONO`).
    Mono,
}

#[derive(Clone, Copy)]
pub struct AnalogVoiceState {
    /// Q32 phase accumulators (`v->ph[0]`, `v->ph[1]`).
    pub ph0: u32,
    pub ph1: u32,
    /// Trapezoidal SVF states (`v->s[0]`, `v->s[1]`).
    pub ic1: i32,
    pub ic2: i32,
    /// Noise LFSR (`v->s[2]`).
    pub rng: i32,
    /// Moog ladder stages Q12 (`v->s[3..6]`).
    pub ladder: [i32; 4],
}

impl Default for AnalogVoiceState {
    fn default() -> Self {
        Self {
            ph0: 0,
            ph1: 0x4000_0000,
            ic1: 0,
            ic2: 0,
            rng: 0x0123_4567,
            ladder: [0; 4],
        }
    }
}

#[derive(Clone, Copy)]
pub struct StringsVoiceState {
    /// Q32 phase accumulators for the three ensemble taps (16' pitch).
    pub ph: [u32; 3],
    /// Trapezoidal SVF states (Clipper `v->s[0..1]`).
    pub ic1: i32,
    pub ic2: i32,
}

impl Default for StringsVoiceState {
    fn default() -> Self {
        Self {
            ph: [0; 3],
            ic1: 0,
            ic2: 0,
        }
    }
}

#[derive(Clone, Copy)]
struct ClipperVoice {
    active: bool,
    channel: u8,
    note: u8,
    recorded: bool,
    releasing: bool,
    pedal: bool,
    amp: f32,
    target: f32,
    env_peaked: bool,
    lofi: LofiVoiceState,
    noise: NoiseVoiceState,
    acid: AcidVoiceState,
    analog: AnalogVoiceState,
    strings: StringsVoiceState,
}

impl ClipperVoice {
    const fn silent() -> Self {
        Self {
            active: false,
            channel: 0,
            note: 0,
            recorded: false,
            releasing: false,
            pedal: false,
            amp: 0.0,
            target: 0.0,
            env_peaked: false,
            lofi: LofiVoiceState {
                ph0: 0,
                ph1: 0,
                held: 0,
                hold_cnt: 0,
                lfsr: 0x7FFF,
                sweep: 0,
                lp: 0,
                arp_cnt: 0,
                step_env: 15,
                step_frame: 0,
            },
            noise: NoiseVoiceState {
                ic1: 0,
                ic2: 0,
                rng: 1,
                drift_pack: 0,
                b0: 0,
                b1: 0,
                b2: 0,
                br: 0,
                ph: 0,
                reg: 0,
                drift: 0,
            },
            acid: AcidVoiceState {
                ph: 0,
                ladder: [0; 4],
                hp: 0,
                fenv: 32767,
                aenv: 0,
                sweep: 0,
                accent: false,
                velocity: 0,
                pitch_cur: 0,
                pitch_frac: 0,
                gstep: 0,
                gate: false,
            },
            analog: AnalogVoiceState {
                ph0: 0,
                ph1: 0x4000_0000,
                ic1: 0,
                ic2: 0,
                rng: 0x0123_4567,
                ladder: [0; 4],
            },
            strings: StringsVoiceState {
                ph: [0; 3],
                ic1: 0,
                ic2: 0,
            },
        }
    }
}

pub struct ClipperSynth {
    engine: ClipperEngineId,
    params: [u8; CLIPPER_PARAM_COUNT],
    voices: [ClipperVoice; MAX_CLIPPER_VOICES],
    scratch: [f32; MAX_CLIPPER_BLOCK],
    strings_lfo: StringsLfoState,
    /// Clipper `V_UNISON` voice count (1 = poly / mono single; 2..=8 stacks).
    unison_n: u8,
    /// LCG seed for `unison_spread` (Clipper `voice.c`).
    unison_seed: u32,
    /// ACID: Clipper mono stack (`voice.c` `mono_stack` / `nmono` / `mono_note`).
    acid_mono_stack: [u8; 8],
    acid_nmono: u8,
    acid_mono_note: u8,
    acid_voice_mode: AcidVoiceMode,
    /// Like FM `mono`: true = last-note-wins Clipper mono (default); false = poly voices.
    acid_mono: bool,
    /// Clipper `P_GLIDE` (0 = slides only via `slide_glide` / SLIDE_T). Mono-only (FM rule).
    acid_glide: u8,
    /// Clipper `P_GLMODE`: true = TIME (factory ACID default).
    acid_glmode_time: bool,
    /// Sequencer slide flag (`slide_glide`).
    acid_slide_glide: bool,
    /// Clipper track `P_FMODEL` (FX > FILTER > MODL) for ANALOG / WAVE / VECTOR.
    filter_model: i32,
    sustain: bool,
    level: f32,
    serial: u64,
    attack_sec: f32,
    decay_sec: f32,
    sustain_level: f32,
    release_sec: f32,
}

impl Default for ClipperSynth {
    fn default() -> Self {
        Self::new(ClipperEngineId::Lofi)
    }
}

impl ClipperSynth {
    pub fn new(engine: ClipperEngineId) -> Self {
        let params = engine.default_params();
        Self {
            engine,
            params,
            voices: [ClipperVoice::silent(); MAX_CLIPPER_VOICES],
            scratch: [0.0; MAX_CLIPPER_BLOCK],
            strings_lfo: StringsLfoState::default(),
            unison_n: 1,
            unison_seed: 0x0123_4567,
            acid_mono_stack: [0; 8],
            acid_nmono: 0,
            acid_mono_note: 0,
            acid_voice_mode: AcidVoiceMode::Legato,
            acid_mono: true,
            acid_glide: 0,
            acid_glmode_time: true,
            acid_slide_glide: false,
            filter_model: FM_SVF,
            sustain: false,
            level: 0.85,
            serial: 0,
            attack_sec: 0.01,
            decay_sec: 0.2,
            sustain_level: 0.75,
            release_sec: 0.15,
        }
    }

    pub fn engine(&self) -> ClipperEngineId {
        self.engine
    }

    pub fn params(&self) -> [u8; CLIPPER_PARAM_COUNT] {
        self.params
    }

    pub fn param_labels(&self) -> [&'static str; CLIPPER_PARAM_COUNT] {
        self.engine.param_labels()
    }

    pub fn set_engine(&mut self, id: ClipperEngineId) {
        if self.engine != id {
            self.prepare_switch(id);
        }
    }

    pub fn prepare_switch(&mut self, id: ClipperEngineId) {
        self.all_notes_off();
        self.engine = id;
        self.params = id.default_params();
        self.acid_nmono = 0;
        self.acid_mono_note = 0;
        self.acid_slide_glide = false;
        self.filter_model = FM_SVF;
        // Factory ACID: mono→V_LEGATO, GLMODE TIME, GLIDE 0 (slides use SLIDE_T).
        if id == ClipperEngineId::Acid {
            self.acid_voice_mode = AcidVoiceMode::Legato;
            self.acid_mono = true;
            self.acid_glmode_time = true;
            self.acid_glide = 0;
        }
    }

    /// ACID: Clipper `V_LEGATO` (default) vs `V_MONO` retrigger. Applies in mono mode only.
    pub fn set_acid_voice_mode(&mut self, mode: AcidVoiceMode) {
        self.acid_voice_mode = mode;
    }

    /// Like FM [`crate::FmSynth::mono`]: true = Clipper mono lead (default).
    pub fn acid_mono(&self) -> bool {
        self.acid_mono
    }

    /// Like FM [`crate::FmSynth::set_mono`]. Glide/legato stack only while mono.
    pub fn set_acid_mono(&mut self, on: bool) {
        if self.acid_mono == on {
            return;
        }
        self.acid_mono = on;
        self.acid_nmono = 0;
        self.acid_mono_note = 0;
        self.acid_slide_glide = false;
        if on {
            // Drop to a single live voice so mono doesn't stack leftovers (FM pattern).
            let mut kept = false;
            for v in self.voices.iter_mut() {
                if !v.active || v.recorded {
                    continue;
                }
                if !kept && !v.releasing {
                    kept = true;
                    self.acid_mono_note = v.note;
                    self.acid_mono_stack[0] = v.note;
                    self.acid_nmono = 1;
                    continue;
                }
                v.releasing = true;
                v.target = 0.0;
                v.acid.gate = false;
            }
        }
    }

    /// ACID: Clipper `P_GLIDE` 0..=127. Mono-only (ignored while poly, matching FM).
    pub fn set_acid_glide(&mut self, glide: u8) {
        self.acid_glide = glide.min(127);
    }

    /// ACID: Clipper sequencer `slide_glide` (acid-style TIME slide when GLIDE=0).
    pub fn set_acid_slide_glide(&mut self, on: bool) {
        self.acid_slide_glide = on;
    }

    /// Clipper `P_FMODEL` (`FM_SVF`..=`FM_HP`) for engines that call `fmod_*`.
    pub fn set_filter_model(&mut self, model: i32) {
        self.filter_model = fm_model_clamp(model);
    }

    pub fn filter_model(&self) -> i32 {
        self.filter_model
    }

    pub fn set_param(&mut self, index: usize, unit: f32) {
        if index >= CLIPPER_PARAM_COUNT {
            return;
        }
        self.params[index] = (unit.clamp(0.0, 1.0) * 127.0).round() as u8;
    }

    pub fn set_level(&mut self, unit: f32) {
        self.level = unit.clamp(0.0, 1.0);
    }

    pub fn set_envelope(&mut self, attack: f32, decay: f32, sustain: f32, release: f32) {
        self.attack_sec = attack;
        self.decay_sec = decay;
        self.sustain_level = sustain;
        self.release_sec = release;
    }

    /// Clipper track voice mode `V_UNISON`: stack 1..=8 voices on each note-on.
    pub fn set_unison(&mut self, n: u8) {
        self.unison_n = n.clamp(1, MAX_CLIPPER_VOICES as u8);
    }

    pub fn set_sustain(&mut self, on: bool) {
        self.sustain = on;
    }

    pub fn active_count(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    pub fn note_on(&mut self, channel: u8, note: u8, velocity: u8) {
        self.start_note(channel, note, velocity, false, MixSource::Live);
    }

    pub fn note_off_latched(&mut self, channel: u8, note: u8, _bend: f32) {
        self.release_note(channel, note, false);
    }

    pub fn all_notes_off(&mut self) {
        for v in self.voices.iter_mut() {
            if v.active {
                v.releasing = true;
                v.target = 0.0;
                v.acid.gate = false;
            }
        }
        self.acid_nmono = 0;
        self.acid_mono_note = 0;
        self.acid_slide_glide = false;
    }

    pub fn all_notes_off_live(&mut self) {
        for v in self.voices.iter_mut() {
            if v.active && !v.recorded {
                v.releasing = true;
                v.target = 0.0;
            }
        }
    }

    fn start_note(&mut self, channel: u8, note: u8, velocity: u8, recorded: bool, _mix: MixSource) {
        if velocity == 0 {
            self.release_note(channel, note, recorded);
            return;
        }
        if !self.engine.is_ported() {
            return;
        }
        if self.engine == ClipperEngineId::Acid {
            if self.acid_mono {
                self.acid_start_note(channel, note, velocity, recorded);
            } else {
                self.acid_poly_start_note(channel, note, velocity, recorded);
            }
            return;
        }
        self.serial = self.serial.wrapping_add(1);
        let target = (velocity as f32 / 127.0).clamp(0.05, 1.0);
        if let Some(i) = self.find_voice(channel, note, recorded) {
            let v = &mut self.voices[i];
            v.target = target;
            v.releasing = false;
            v.pedal = false;
            return;
        }
        let nv = if matches!(
            self.engine,
            ClipperEngineId::Strings
                | ClipperEngineId::Lofi
                | ClipperEngineId::Noise
                | ClipperEngineId::Analog
        ) {
            self.unison_n.max(1)
        } else {
            1
        };
        // Clipper UNISON: level about the same sum for 8 or 4 voices at random phases.
        let voice_target = if nv >= MAX_CLIPPER_VOICES as u8 {
            target * 0.36
        } else if nv > 1 {
            target * 0.5
        } else {
            target
        };
        for ui in 0..nv {
            let slot = self.alloc_voice();
            let v = &mut self.voices[slot];
            *v = ClipperVoice::silent();
            v.active = true;
            v.channel = channel;
            v.note = note;
            v.recorded = recorded;
            v.target = voice_target;
            v.amp = 0.0;
            match self.engine {
                ClipperEngineId::Lofi => {
                    lofi_note_on(&mut v.lofi, self.params[3]);
                    if ui > 0 {
                        self.unison_seed = self
                            .unison_seed
                            .wrapping_mul(1_664_525)
                            .wrapping_add(1_013_904_223);
                        let seed = self.unison_seed;
                        lofi_spread(&mut v.lofi, seed);
                    }
                }
                ClipperEngineId::Noise => {
                    noise_note_on(&mut v.noise, note);
                    if ui > 0 {
                        self.unison_seed = self
                            .unison_seed
                            .wrapping_mul(1_664_525)
                            .wrapping_add(1_013_904_223);
                        let seed = self.unison_seed;
                        noise_spread(&mut v.noise, seed);
                    }
                }
                ClipperEngineId::Analog => {
                    let from_silence = v.amp < 1e-4;
                    analog_note_on(&mut v.analog, from_silence);
                    if ui > 0 {
                        self.unison_seed = self
                            .unison_seed
                            .wrapping_mul(1_664_525)
                            .wrapping_add(1_013_904_223);
                        let seed = self.unison_seed;
                        let pitch16 = (note as i32) * 16;
                        let det = self.params[1] as i32;
                        analog_spread(&mut v.analog, seed, pitch16, det);
                    }
                }
                ClipperEngineId::Strings => {
                    let from_silence = true;
                    strings_note_on(&mut v.strings, from_silence);
                    // Clipper voice.c: extra UNISON voices get random start phases.
                    if ui > 0 {
                        self.unison_seed = self
                            .unison_seed
                            .wrapping_mul(1_664_525)
                            .wrapping_add(1_013_904_223);
                        let seed = self.unison_seed;
                        strings_spread(&mut v.strings, seed);
                    }
                }
                _ => {}
            }
            if nv == 1 {
                break;
            }
        }
    }

    fn release_note(&mut self, channel: u8, note: u8, recorded: bool) {
        if self.engine == ClipperEngineId::Acid {
            if self.acid_mono {
                self.acid_release_note(channel, note, recorded);
            } else {
                self.acid_poly_release_note(channel, note, recorded);
            }
            return;
        }
        for v in self.voices.iter_mut() {
            if v.active && v.channel == channel && v.note == note && v.recorded == recorded {
                if self.sustain && !recorded {
                    v.pedal = true;
                } else {
                    v.releasing = true;
                    v.target = 0.0;
                }
            }
        }
    }

    /// Clipper `SLIDE_T` TIME_MS index (~50 ms) when GLIDE=0 but slide_glide.
    const ACID_SLIDE_T: u8 = 54;

    fn acid_mono_remove(&mut self, note: u8) {
        let mut w = 0u8;
        for i in 0..self.acid_nmono {
            let n = self.acid_mono_stack[i as usize];
            if n != note {
                self.acid_mono_stack[w as usize] = n;
                w += 1;
            }
        }
        self.acid_nmono = w;
    }

    fn acid_mono_pick(&self) -> u8 {
        if self.acid_nmono == 0 {
            return 0;
        }
        // PRIO LAST (Clipper default 0): top of stack.
        self.acid_mono_stack[self.acid_nmono as usize - 1]
    }

    fn acid_glide_ticks(g: u8) -> i32 {
        let k = super::tables::ENV_LIN[(g & 127) as usize];
        if k == 0 {
            1
        } else {
            ((1u32 << 24) / k).max(1) as i32
        }
    }

    fn acid_apply_glide(
        acid: &mut AcidVoiceState,
        target16: i32,
        do_glide: bool,
        glide_param: u8,
        glmode_time: bool,
    ) {
        if !do_glide || acid.pitch_cur == 0 {
            acid.pitch_cur = target16;
            acid.pitch_frac = 0;
            acid.gstep = 0;
            return;
        }
        if glmode_time || glide_param == 0 {
            let mut d = (target16 << 8) - ((acid.pitch_cur << 8) + acid.pitch_frac as i32);
            if d < 0 {
                d = -d;
            }
            let g = if glide_param != 0 {
                glide_param
            } else {
                Self::ACID_SLIDE_T
            };
            let ticks = Self::acid_glide_ticks(g);
            let step = d / ticks;
            acid.gstep = if step > 0 { step } else { 1 };
        } else {
            acid.gstep = 0;
        }
    }

    fn acid_tick_glide(acid: &mut AcidVoiceState, target16: i32, glide_param: u8) {
        if acid.pitch_cur == target16 && acid.pitch_frac == 0 {
            return;
        }
        let mut q = (acid.pitch_cur << 8) + acid.pitch_frac as i32;
        let d = (target16 << 8) - q;
        let mut st = if acid.gstep != 0 {
            acid.gstep
        } else {
            ((super::tables::ENV_LIN[(glide_param & 127) as usize] as i64 * 3) >> 10) as i32
        };
        if st < 1 {
            st = 1;
        }
        if d > 0 {
            q += if d < st { d } else { st };
        } else {
            q += if -d < st { d } else { -st };
        }
        acid.pitch_cur = q >> 8;
        acid.pitch_frac = (q & 255) as u8;
    }

    fn acid_start_note(&mut self, channel: u8, note: u8, velocity: u8, recorded: bool) {
        self.serial = self.serial.wrapping_add(1);
        let target = (velocity as f32 / 127.0).clamp(0.05, 1.0);

        // Push onto mono stack (Clipper trk_note_on1 mono path).
        self.acid_mono_remove(note);
        if self.acid_nmono >= 8 {
            let drop = self.acid_mono_stack[0];
            self.acid_mono_remove(drop);
        }
        self.acid_mono_stack[self.acid_nmono as usize] = note;
        self.acid_nmono += 1;

        let lead = &self.voices[0];
        let sounding = self.acid_mono_note != 0 && lead.active && lead.acid.gate && !lead.releasing;
        let want = self.acid_mono_pick();
        if sounding && want == self.acid_mono_note {
            return;
        }

        let glide = self.acid_glide != 0 || self.acid_slide_glide;
        let (retrig, do_glide) = match self.acid_voice_mode {
            AcidVoiceMode::Mono => (true, glide),
            AcidVoiceMode::Legato => (!sounding, sounding && glide),
        };
        self.acid_mono_play(channel, want, velocity, target, recorded, retrig, do_glide);
        self.acid_slide_glide = false;
    }

    fn acid_mono_play(
        &mut self,
        channel: u8,
        note: u8,
        velocity: u8,
        target: f32,
        recorded: bool,
        retrig: bool,
        do_glide: bool,
    ) {
        let target16 = note as i32 * 16;
        let glmode_time = self.acid_glmode_time;
        let glide_param = self.acid_glide;
        let v = &mut self.voices[0];
        let idle = !v.active || !v.acid.gate || v.releasing;
        if retrig || idle {
            let from_silence = !v.active || v.amp < 1e-4 || (!v.acid.gate && v.amp < 1e-4);
            let mut st = v.acid;
            if from_silence {
                st = AcidVoiceState::default();
            }
            v.active = true;
            v.channel = channel;
            v.note = note;
            v.recorded = recorded;
            v.releasing = false;
            v.pedal = false;
            v.target = target;
            if from_silence {
                v.amp = 0.0;
                v.env_peaked = false;
            }
            v.acid = st;
            acid_note_on(&mut v.acid, velocity, from_silence);
            v.acid.velocity = velocity;
            v.acid.gate = true;
            Self::acid_apply_glide(&mut v.acid, target16, do_glide, glide_param, glmode_time);
            if !do_glide || v.acid.pitch_cur == 0 {
                v.acid.pitch_cur = target16;
                v.acid.pitch_frac = 0;
                v.acid.gstep = 0;
            }
        } else {
            // Legato: new pitch, same envelope (no acid_note_on).
            v.note = note;
            v.channel = channel;
            v.recorded = recorded;
            v.releasing = false;
            v.pedal = false;
            v.target = target.max(v.target);
            if velocity > v.acid.velocity {
                v.acid.velocity = velocity;
            }
            v.acid.gate = true;
            Self::acid_apply_glide(&mut v.acid, target16, do_glide, glide_param, glmode_time);
        }
        self.acid_mono_note = note;
    }

    fn acid_release_note(&mut self, channel: u8, note: u8, recorded: bool) {
        self.acid_mono_remove(note);
        let want = self.acid_mono_pick();
        if want != 0 {
            // Fall back to held note: legato (no retrig), glide if GLIDE set.
            let vel = self.voices[0].acid.velocity.max(1);
            let target = self.voices[0].target.max(0.05);
            let glide = self.acid_glide != 0 || self.acid_slide_glide;
            self.acid_mono_play(channel, want, vel, target, recorded, false, glide);
            return;
        }
        let v = &mut self.voices[0];
        if v.active && v.channel == channel && v.recorded == recorded {
            v.acid.gate = false;
            if self.sustain && !recorded {
                v.pedal = true;
            } else {
                v.releasing = true;
                v.target = 0.0;
            }
        }
        self.acid_mono_note = 0;
    }

    /// Poly ACID: one Clipper-style voice per key (own ladder/env/accent); no glide.
    fn acid_poly_start_note(&mut self, channel: u8, note: u8, velocity: u8, recorded: bool) {
        self.serial = self.serial.wrapping_add(1);
        let target = (velocity as f32 / 127.0).clamp(0.05, 1.0);
        if let Some(i) = self.find_voice(channel, note, recorded) {
            let v = &mut self.voices[i];
            let from_silence = !v.active || v.amp < 1e-4;
            acid_note_on(&mut v.acid, velocity, from_silence);
            v.acid.velocity = velocity;
            v.acid.gate = true;
            v.acid.pitch_cur = note as i32 * 16;
            v.acid.pitch_frac = 0;
            v.acid.gstep = 0;
            v.target = target;
            v.releasing = false;
            v.pedal = false;
            return;
        }
        let slot = self.alloc_voice();
        let v = &mut self.voices[slot];
        *v = ClipperVoice::silent();
        v.active = true;
        v.channel = channel;
        v.note = note;
        v.recorded = recorded;
        v.target = target;
        v.amp = 0.0;
        acid_note_on(&mut v.acid, velocity, true);
        v.acid.velocity = velocity;
        v.acid.gate = true;
        v.acid.pitch_cur = note as i32 * 16;
        v.acid.pitch_frac = 0;
        v.acid.gstep = 0;
    }

    fn acid_poly_release_note(&mut self, channel: u8, note: u8, recorded: bool) {
        for v in self.voices.iter_mut() {
            if v.active && v.channel == channel && v.note == note && v.recorded == recorded {
                v.acid.gate = false;
                if self.sustain && !recorded {
                    v.pedal = true;
                } else {
                    v.releasing = true;
                    v.target = 0.0;
                }
            }
        }
    }

    fn find_voice(&self, channel: u8, note: u8, recorded: bool) -> Option<usize> {
        self.voices.iter().position(|v| {
            v.active && v.channel == channel && v.note == note && v.recorded == recorded
        })
    }

    fn alloc_voice(&mut self) -> usize {
        if let Some(i) = self.voices.iter().position(|v| !v.active) {
            return i;
        }
        let mut oldest = 0usize;
        let mut age = u64::MAX;
        for (i, v) in self.voices.iter().enumerate() {
            if v.active && v.releasing && age > self.serial.saturating_sub(i as u64) {
                oldest = i;
                age = self.serial.saturating_sub(i as u64);
            }
        }
        oldest
    }

    fn env_step(rate_sec: f32, sr: f32) -> f32 {
        if rate_sec <= 1e-5 {
            1.0
        } else {
            1.0 - (-1.0 / (rate_sec * sr)).exp()
        }
    }

    pub fn render_stereo(&mut self, left: &mut [f32], right: &mut [f32], ctx: VoiceContext) {
        if !self.engine.is_ported() {
            return;
        }
        let sr = ctx.sample_rate.max(8000.0);
        let n = left.len().min(right.len());
        let atk = Self::env_step(self.attack_sec.max(ctx.attack_sec), sr);
        let dec = Self::env_step(self.decay_sec.max(0.01), sr);
        let rel = Self::env_step(self.release_sec.max(ctx.release_sec), sr);
        let sus = self.sustain_level.clamp(0.0, 1.0);
        let gain = self.level * ctx.live_gain;

        if self.engine == ClipperEngineId::Strings {
            strings_block(&mut self.strings_lfo, self.params[5], sr, n);
        }

        for v in self.voices.iter_mut() {
            if !v.active {
                continue;
            }
            let note = if self.engine == ClipperEngineId::Acid {
                if self.acid_mono {
                    let target16 = v.note as i32 * 16;
                    Self::acid_tick_glide(&mut v.acid, target16, self.acid_glide);
                    // CTL-rate glide step once per block (Clipper advances per CTL inside voice render).
                    let blocks = (n / super::q15::CLIPPER_CTL as usize).max(1);
                    for _ in 1..blocks {
                        Self::acid_tick_glide(&mut v.acid, target16, self.acid_glide);
                    }
                    (v.acid.pitch_cur as f32 / 16.0) + 12.0 * (ctx.pitch_mul.log2())
                } else {
                    // Poly: fixed pitch_cur per voice; no glide (FM poly has no portamento).
                    v.note as f32 + 12.0 * (ctx.pitch_mul.log2())
                }
            } else {
                v.note as f32 + 12.0 * (ctx.pitch_mul.log2())
            };

            if v.releasing {
                v.amp += (0.0 - v.amp) * rel;
                if v.amp < 1e-5 && !v.pedal {
                    v.active = false;
                }
            } else if !v.env_peaked {
                v.amp += (v.target - v.amp) * atk;
                if (v.amp - v.target).abs() < 0.02 {
                    v.env_peaked = true;
                }
            } else {
                let peak = v.target;
                let floor = peak * sus;
                v.amp += (floor - v.amp) * dec;
            }

            let mut adsr = v.amp * gain;
            if self.engine == ClipperEngineId::Lofi {
                let step_amp = lofi_step_amp_scale(
                    &mut v.lofi,
                    self.params[0],
                    self.params[3],
                    adsr,
                    v.releasing,
                    n,
                );
                if self.params[0] == 4 {
                    adsr = step_amp * gain;
                }
            }

            if n > MAX_CLIPPER_BLOCK {
                continue;
            }
            self.scratch[..n].fill(0.0);
            match self.engine {
                ClipperEngineId::Lofi => lofi_render_block(
                    &mut v.lofi,
                    &self.params,
                    note,
                    ctx.pitch_mul,
                    sr,
                    adsr,
                    &mut self.scratch[..n],
                ),
                ClipperEngineId::Noise => noise_render_block(
                    &mut v.noise,
                    &self.params,
                    note,
                    sr,
                    adsr,
                    &mut self.scratch[..n],
                ),
                ClipperEngineId::Acid => acid_render_block(
                    &mut v.acid,
                    &self.params,
                    note,
                    sr,
                    adsr,
                    &mut self.scratch[..n],
                ),
                ClipperEngineId::Analog => analog_render_block_model(
                    &mut v.analog,
                    &self.params,
                    note,
                    sr,
                    adsr,
                    self.filter_model,
                    &mut self.scratch[..n],
                ),
                ClipperEngineId::Strings => strings_render_block(
                    &mut v.strings,
                    &self.strings_lfo,
                    &self.params,
                    note,
                    sr,
                    adsr,
                    &mut self.scratch[..n],
                ),
                _ => {}
            }
            for i in 0..n {
                left[i] += self.scratch[i];
                right[i] += self.scratch[i];
            }
        }

        if !self.sustain {
            for v in self.voices.iter_mut() {
                if v.pedal {
                    v.pedal = false;
                    v.releasing = true;
                    v.target = 0.0;
                }
            }
        }
    }

    pub fn silence(&mut self) {
        self.voices = [ClipperVoice::silent(); MAX_CLIPPER_VOICES];
        self.acid_nmono = 0;
        self.acid_mono_note = 0;
        self.acid_slide_glide = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipper_param_pack_round_trip() {
        for index in 0..CLIPPER_PARAM_COUNT {
            for unit in [0.0, 0.25, 0.5, 1.0] {
                let packed = pack_clipper_param(index, unit);
                let (i, u) = unpack_clipper_param(packed);
                assert_eq!(i, index);
                assert!((u - unit).abs() < 0.02);
            }
        }
    }

    #[test]
    fn lofi_bench_headroom_pi4_block() {
        let r = bench_lofi(48_000, 256, 3.0, 8);
        eprintln!(
            "clipper lofi bench: {:.2}% CPU worst {:.0}µs / {:.0}µs",
            r.cpu_percent_one_core, r.worst_block_us, r.block_us_budget
        );
        assert!(r.cpu_percent_one_core < 80.0, "LOFI should fit Pi 4 budget");
    }

    #[test]
    fn noise_bench_headroom_pi4_block() {
        let r = bench_noise(48_000, 256, 3.0, 8);
        eprintln!(
            "clipper noise bench: {:.2}% CPU worst {:.0}µs / {:.0}µs",
            r.cpu_percent_one_core, r.worst_block_us, r.block_us_budget
        );
        assert!(r.cpu_percent_one_core < 80.0, "NOISE should fit Pi 4 budget");
    }

    #[test]
    fn acid_bench_headroom_pi4_block() {
        // Clipper ACID is mono (poly=1); bench one voice.
        let r = bench_acid(48_000, 256, 3.0, 1);
        eprintln!(
            "clipper acid bench: {:.2}% CPU worst {:.0}µs / {:.0}µs",
            r.cpu_percent_one_core, r.worst_block_us, r.block_us_budget
        );
        assert!(r.cpu_percent_one_core < 80.0, "ACID should fit Pi 4 budget");
    }

    #[test]
    fn acid_legato_keeps_single_voice_and_skips_env_restart() {
        let mut synth = ClipperSynth::new(ClipperEngineId::Acid);
        synth.note_on(0, 36, 100);
        assert_eq!(synth.active_count(), 1);
        let fenv0 = synth.voices[0].acid.fenv;
        // Decay a bit via render so fenv drops, then legato to new note.
        let mut l = [0.0f32; 256];
        let mut r = [0.0f32; 256];
        let ctx = test_ctx(44100.0);
        for _ in 0..8 {
            l.fill(0.0);
            r.fill(0.0);
            synth.render_stereo(&mut l, &mut r, ctx);
        }
        let fenv_mid = synth.voices[0].acid.fenv;
        assert!(fenv_mid < fenv0);
        synth.note_on(0, 40, 100);
        assert_eq!(synth.active_count(), 1);
        assert_eq!(synth.voices[0].note, 40);
        // LEGATO: no acid_note_on → fenv not restarted to 32767.
        assert!(synth.voices[0].acid.fenv < 32767);
        assert_eq!(synth.voices[0].acid.fenv, fenv_mid);
    }

    #[test]
    fn acid_mono_retrig_restarts_fenv() {
        let mut synth = ClipperSynth::new(ClipperEngineId::Acid);
        synth.set_acid_voice_mode(AcidVoiceMode::Mono);
        synth.note_on(0, 36, 100);
        let mut l = [0.0f32; 256];
        let mut r = [0.0f32; 256];
        let ctx = test_ctx(44100.0);
        for _ in 0..8 {
            l.fill(0.0);
            r.fill(0.0);
            synth.render_stereo(&mut l, &mut r, ctx);
        }
        assert!(synth.voices[0].acid.fenv < 32767);
        synth.note_on(0, 40, 100);
        assert_eq!(synth.voices[0].acid.fenv, 32767);
    }

    #[test]
    fn acid_defaults_to_mono_flag() {
        let synth = ClipperSynth::new(ClipperEngineId::Acid);
        assert!(synth.acid_mono());
    }

    #[test]
    fn acid_poly_mode_allows_multiple_voices() {
        let mut synth = ClipperSynth::new(ClipperEngineId::Acid);
        synth.set_acid_mono(false);
        assert!(!synth.acid_mono());
        synth.note_on(0, 36, 100);
        synth.note_on(0, 40, 110);
        synth.note_on(0, 43, 120);
        assert_eq!(synth.active_count(), 3);
        // Per-voice filter/accent state.
        let accents: Vec<_> = synth
            .voices
            .iter()
            .filter(|v| v.active)
            .map(|v| (v.note, v.acid.velocity, v.acid.accent || v.acid.velocity >= 120))
            .collect();
        assert!(accents.iter().any(|&(n, _, a)| n == 43 && a));
        assert!(accents.iter().any(|&(n, vel, a)| n == 36 && vel == 100 && !a));
        // Independent envs: two voices after decay mid have different ladder/ph.
        let mut l = [0.0f32; 256];
        let mut r = [0.0f32; 256];
        let ctx = test_ctx(44100.0);
        for _ in 0..4 {
            l.fill(0.0);
            r.fill(0.0);
            synth.render_stereo(&mut l, &mut r, ctx);
        }
        let states: Vec<_> = synth
            .voices
            .iter()
            .filter(|v| v.active)
            .map(|v| (v.acid.ph, v.acid.fenv, v.acid.ladder))
            .collect();
        assert!(states.windows(2).any(|w| w[0] != w[1]));
        synth.note_off_latched(0, 40, 0.0);
        assert_eq!(synth.voices.iter().filter(|v| v.active && !v.releasing).count(), 2);
    }

    #[test]
    fn acid_mono_poly_flag_switch_collapses_to_one_voice() {
        let mut synth = ClipperSynth::new(ClipperEngineId::Acid);
        synth.set_acid_mono(false);
        synth.note_on(0, 36, 100);
        synth.note_on(0, 48, 100);
        assert_eq!(synth.active_count(), 2);
        synth.set_acid_mono(true);
        assert!(synth.acid_mono());
        let live = synth
            .voices
            .iter()
            .filter(|v| v.active && !v.releasing)
            .count();
        assert_eq!(live, 1);
        // Mono path still last-note-wins / single voice after switch.
        synth.note_on(0, 40, 100);
        assert_eq!(
            synth.voices.iter().filter(|v| v.active && !v.releasing).count(),
            1
        );
    }

    #[test]
    fn acid_poly_ignores_glide() {
        let mut synth = ClipperSynth::new(ClipperEngineId::Acid);
        synth.set_acid_mono(false);
        synth.set_acid_glide(80);
        synth.note_on(0, 36, 100);
        synth.note_on(0, 48, 100);
        let v48 = synth.voices.iter().find(|v| v.active && v.note == 48).unwrap();
        assert_eq!(v48.acid.pitch_cur, 48 * 16);
        assert_eq!(v48.acid.gstep, 0);
    }

    #[test]
    fn acid_glide_time_moves_pitch_cur() {
        let mut synth = ClipperSynth::new(ClipperEngineId::Acid);
        synth.set_acid_glide(40);
        synth.note_on(0, 36, 100);
        assert_eq!(synth.voices[0].acid.pitch_cur, 36 * 16);
        synth.note_on(0, 48, 100);
        assert!(synth.voices[0].acid.gstep > 0);
        assert!(synth.voices[0].acid.pitch_cur < 48 * 16);
        let mut l = [0.0f32; 512];
        let mut r = [0.0f32; 512];
        let ctx = test_ctx(44100.0);
        for _ in 0..40 {
            l.fill(0.0);
            r.fill(0.0);
            synth.render_stereo(&mut l, &mut r, ctx);
        }
        assert_eq!(synth.voices[0].acid.pitch_cur, 48 * 16);
    }

    fn test_ctx(sample_rate: f32) -> VoiceContext {
        VoiceContext {
            sample_rate,
            pitch_mul: 1.0,
            wheel_mul: 1.0,
            release_drift_semis: 0.0,
            bend_slew_dt: 0.0,
            attack_sec: 0.01,
            decay_sec: 0.2,
            sustain_level: 0.8,
            release_sec: 0.2,
            live_gain: 0.85,
            clip_gains: [1.0; MAX_CLIPS],
            live_tone: 1.0,
            tone_lfo_amount: 0.0,
            tone_lfo_rate_hz: 5.0,
            tone_lfo_phase: 0.0,
            stereo_width: 0.0,
            morph: 0.0,
        }
    }

    fn render_peak(engine: ClipperEngineId) -> f32 {
        let mut synth = ClipperSynth::new(engine);
        synth.note_on(0, 36, 127);
        let ctx = VoiceContext {
            sample_rate: 48_000.0,
            pitch_mul: 1.0,
            wheel_mul: 1.0,
            release_drift_semis: 0.0,
            bend_slew_dt: 0.0,
            attack_sec: 0.01,
            decay_sec: 0.2,
            sustain_level: 0.8,
            release_sec: 0.2,
            live_gain: 0.85,
            clip_gains: [1.0; MAX_CLIPS],
            live_tone: 1.0,
            tone_lfo_amount: 0.0,
            tone_lfo_rate_hz: 5.0,
            tone_lfo_phase: 0.0,
            stereo_width: 0.0,
            morph: 0.0,
        };
        let mut l = [0.0f32; 256];
        let mut r = [0.0f32; 256];
        for _ in 0..8 {
            l.fill(0.0);
            r.fill(0.0);
            synth.render_stereo(&mut l, &mut r, ctx);
        }
        l.iter().map(|x| x.abs()).fold(0.0f32, f32::max)
    }

    #[test]
    fn noise_renders_nonzero() {
        let peak = render_peak(ClipperEngineId::Noise);
        assert!(peak > 1e-4, "NOISE should produce audible output, peak={peak}");
    }

    #[test]
    fn acid_renders_nonzero() {
        let peak = render_peak(ClipperEngineId::Acid);
        assert!(peak > 1e-4, "ACID should produce audible output, peak={peak}");
    }

    #[test]
    fn analog_bench_headroom_pi4_block() {
        let r = bench_analog(48_000, 256, 3.0, 8);
        eprintln!(
            "clipper analog bench: {:.2}% CPU worst {:.0}µs / {:.0}µs",
            r.cpu_percent_one_core, r.worst_block_us, r.block_us_budget
        );
        assert!(
            r.cpu_percent_one_core < 80.0,
            "ANALOG should fit Pi 4 budget"
        );
    }

    #[test]
    fn analog_renders_nonzero() {
        let peak = render_peak(ClipperEngineId::Analog);
        assert!(
            peak > 1e-4,
            "ANALOG should produce audible output, peak={peak}"
        );
    }

    #[test]
    fn strings_bench_headroom_pi4_block() {
        let r = bench_strings(48_000, 256, 3.0, 8);
        eprintln!(
            "clipper strings bench: {:.2}% CPU worst {:.0}µs / {:.0}µs",
            r.cpu_percent_one_core, r.worst_block_us, r.block_us_budget
        );
        assert!(
            r.cpu_percent_one_core < 80.0,
            "STRINGS should fit Pi 4 budget"
        );
    }

    #[test]
    fn strings_renders_nonzero() {
        let peak = render_peak(ClipperEngineId::Strings);
        assert!(
            peak > 1e-4,
            "STRINGS should produce audible output, peak={peak}"
        );
    }
}

fn bench_clipper(
    engine: ClipperEngineId,
    sample_rate: u32,
    block: usize,
    seconds: f64,
    voices: u8,
) -> BenchReport {
    let mut synth = ClipperSynth::new(engine);
    synth.set_envelope(0.01, 0.2, 0.8, 0.2);
    for i in 0..voices.min(MAX_CLIPPER_VOICES as u8) {
        synth.note_on(0, 48 + i, 110);
    }
    let ctx = VoiceContext {
        sample_rate: sample_rate as f32,
        pitch_mul: 1.0,
        wheel_mul: 1.0,
        release_drift_semis: 0.0,
        bend_slew_dt: 0.0,
        attack_sec: 0.01,
        decay_sec: 0.2,
        sustain_level: 0.8,
        release_sec: 0.2,
        live_gain: 0.85,
        clip_gains: [1.0; MAX_CLIPS],
        live_tone: 1.0,
        tone_lfo_amount: 0.0,
        tone_lfo_rate_hz: 5.0,
        tone_lfo_phase: 0.0,
        stereo_width: 0.0,
        morph: 0.0,
    };
    let mut l = vec![0.0f32; block];
    let mut r = vec![0.0f32; block];
    synth.render_stereo(&mut l, &mut r, ctx);

    let blocks = ((seconds * sample_rate as f64) / block as f64).ceil() as usize;
    let block_budget = block as f64 / sample_rate as f64;
    let mut worst = 0.0f64;
    let started = std::time::Instant::now();
    for _ in 0..blocks {
        l.fill(0.0);
        r.fill(0.0);
        let t0 = std::time::Instant::now();
        synth.render_stereo(&mut l, &mut r, ctx);
        worst = worst.max(t0.elapsed().as_secs_f64());
    }
    let wall = started.elapsed().as_secs_f64();
    let audio = blocks as f64 * block_budget;
    BenchReport {
        audio_seconds: audio,
        wall_seconds: wall,
        cpu_percent_one_core: wall / audio * 100.0,
        worst_block_us: worst * 1e6,
        block_us_budget: block_budget * 1e6,
    }
}

pub fn bench_lofi(sample_rate: u32, block: usize, seconds: f64, voices: u8) -> BenchReport {
    bench_clipper(ClipperEngineId::Lofi, sample_rate, block, seconds, voices)
}

pub fn bench_noise(sample_rate: u32, block: usize, seconds: f64, voices: u8) -> BenchReport {
    bench_clipper(ClipperEngineId::Noise, sample_rate, block, seconds, voices)
}

pub fn bench_acid(sample_rate: u32, block: usize, seconds: f64, voices: u8) -> BenchReport {
    bench_clipper(ClipperEngineId::Acid, sample_rate, block, seconds, voices)
}

pub fn bench_analog(sample_rate: u32, block: usize, seconds: f64, voices: u8) -> BenchReport {
    bench_clipper(ClipperEngineId::Analog, sample_rate, block, seconds, voices)
}

pub fn bench_strings(sample_rate: u32, block: usize, seconds: f64, voices: u8) -> BenchReport {
    bench_clipper(ClipperEngineId::Strings, sample_rate, block, seconds, voices)
}