//! Six-operator FM playground (DX7-sized), patched by drawing.
//!
//! Inspired by LOVE Synthesizers FIRST LOVE: you swipe one operator into
//! another instead of filling in a DX7 matrix. Each operator is a sine with
//! separate **fold** (true wavefolder) and **shape** (sine→square) controls,
//! applied **fold then shape** before the sample modulates. A 6×6 amount matrix
//! (including self = feedback) is the algorithm — any DX7 algorithm can be
//! drawn, plus ones it can't do. Operators E and F were added later; the stock
//! recipes leave them silent so older patches sound the same.
//!
//! Pre-split patches had a single `fold` that mixed both stages. On load that
//! value becomes **shape** and true fold defaults to 0, so existing recipes and
//! sessions keep their sound. The bright MIDI knob maps to **shape** for the
//! same reason.
//!
//! Bounded for the Pi 2: 8 voices, sine table lookup, no allocation after
//! [`FmSynth::new`].

use crate::clip::MAX_CLIPS;
use crate::mix::MixSource;
use crate::voice::{midi_to_hz, midi_to_hz_f, tone_svf_sample, VoiceContext};

const SINE_SIZE: usize = 2048;
const SINE_MASK: usize = SINE_SIZE - 1;
pub const MAX_FM_VOICES: usize = 8;
pub const FM_RECIPE_COUNT: usize = 10;
pub const FM_OP_COUNT: usize = 6;
/// Operator count before the 6-op upgrade (old sessions and wire links).
pub const LEGACY_FM_OP_COUNT: usize = 4;
/// Packed link indices below this are the legacy `from + to*4` form.
const LEGACY_LINK_SLOTS: usize = LEGACY_FM_OP_COUNT * LEGACY_FM_OP_COUNT;
/// Heard mix pad only. Never bake this into `last[]` or the envelope target —
/// that made every recipe a mild tone while the on-screen scope still looked
/// jagged (preview uses a full-scale wave).
const VOICE_AMP: f32 = 0.32;
/// Cross-mod: amount 1 ≈ 7.2 rad, matching the old 2-op BRIGHT-at-full index.
const INDEX_SCALE: f32 = SINE_SIZE as f32 / std::f32::consts::TAU * 7.2;
/// Self-mod (feedback) is hotter: one-sample delay needs more gain to rasp.
const FEEDBACK_SCALE: f32 = SINE_SIZE as f32 * 0.42;

/// Discrete operator frequency ratios, in order of "clang".
pub const CLANG_RATIOS: [f32; 10] = [0.5, 1.0, 1.414, 2.0, 3.0, 3.5, 5.0, 7.0, 11.0, 14.0];
pub const CLANG_LABELS: [&str; 10] = [
    "1/2", "1:1", "√2", "2:1", "3:1", "3.5", "5:1", "7:1", "11", "14",
];
pub const OP_NAMES: [&str; FM_OP_COUNT] = ["A", "B", "C", "D", "E", "F"];
pub const OP_COLORS: [u32; FM_OP_COUNT] =
    [0xfb4934, 0xfe8019, 0xb8bb26, 0x458588, 0xb16286, 0x8ec07c];

#[derive(Debug, Clone, Copy)]
pub struct FmRecipe {
    pub id: &'static str,
    pub label: &'static str,
    pub title: &'static str,
    pub hint: &'static str,
}

pub const FM_RECIPES: [FmRecipe; FM_RECIPE_COUNT] = [
    FmRecipe {
        id: "bell",
        label: "BELL",
        title: "Bell",
        hint: "A and B strike D, then die. The ring is D.",
    },
    FmRecipe {
        id: "ep",
        label: "E.PIANO",
        title: "E. piano",
        hint: "A is the tine tick. B is the warm body.",
    },
    FmRecipe {
        id: "bass",
        label: "BASS",
        hint: "A bites itself and D. Shape A for more growl.",
        title: "Bass",
    },
    FmRecipe {
        id: "brass",
        label: "BRASS",
        title: "Brass",
        hint: "A into B into D. Brightness fades in.",
    },
    FmRecipe {
        id: "flute",
        label: "FLUTE",
        title: "Flute",
        hint: "Mostly D. A little self-wobble is breath.",
    },
    FmRecipe {
        id: "organ",
        label: "ORGAN",
        title: "Organ",
        hint: "A B C D all sound. Stacked sines, almost no FM.",
    },
    FmRecipe {
        id: "pluck",
        label: "PLUCK",
        title: "Pluck",
        hint: "A into B into D, all die. Guitar snap.",
    },
    FmRecipe {
        id: "growl",
        label: "GROWL",
        title: "Growl",
        hint: "A onto itself and D, B into D. Messy.",
    },
    FmRecipe {
        id: "dx_ep",
        label: "DX E.PIANO",
        title: "DX e. piano",
        hint: "Three pairs, like DX7 algo 5: B→A, D→C, F→E.",
    },
    FmRecipe {
        id: "dx_brass",
        label: "DX BRASS",
        title: "DX brass",
        hint: "F fans into C D E, B into A. Four carriers swell in.",
    },
];

pub fn fm_recipe(index: usize) -> &'static FmRecipe {
    &FM_RECIPES[index % FM_RECIPE_COUNT]
}

pub fn clang_index(unit: f32) -> usize {
    let n = CLANG_RATIOS.len() as f32;
    ((unit.clamp(0.0, 1.0) * (n - 0.001)) as usize).min(CLANG_RATIOS.len() - 1)
}

pub fn clang_ratio(unit: f32) -> f32 {
    CLANG_RATIOS[clang_index(unit)]
}

pub fn clang_label(unit: f32) -> &'static str {
    CLANG_LABELS[clang_index(unit)]
}

/// Pack a drawn connection; the fraction is the amount.
///
/// Wire-compatible with the 4-op engine: links among A–D keep the old integer
/// `from + to*4` (0..15). Links touching E or F use `16 + from + to*6`
/// (16..51), which an old engine never produced.
pub fn pack_fm_link(from: usize, to: usize, amount: f32) -> f32 {
    let from = from % FM_OP_COUNT;
    let to = to % FM_OP_COUNT;
    let idx = if from < LEGACY_FM_OP_COUNT && to < LEGACY_FM_OP_COUNT {
        from + to * LEGACY_FM_OP_COUNT
    } else {
        LEGACY_LINK_SLOTS + from + to * FM_OP_COUNT
    };
    idx as f32 + amount.clamp(0.02, 0.99)
}

pub fn unpack_fm_link(value: f32) -> (usize, usize, f32) {
    let v = value.max(0.0);
    let idx = v.floor() as usize;
    let amount = v.fract().clamp(0.02, 1.0);
    if idx < LEGACY_LINK_SLOTS {
        (idx % LEGACY_FM_OP_COUNT, idx / LEGACY_FM_OP_COUNT, amount)
    } else {
        let idx = idx - LEGACY_LINK_SLOTS;
        (idx % FM_OP_COUNT, (idx / FM_OP_COUNT) % FM_OP_COUNT, amount)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct FmOpParams {
    /// 0..1 into [`CLANG_RATIOS`].
    pub ratio: f32,
    /// Mix into the heard output.
    pub audio: f32,
    /// True wavefolder amount (0 = off). Applied before [`Self::shape`].
    pub fold: f32,
    /// Sine→square shaper (0 = sine). Holds the pre-split combined "fold"
    /// algorithm so legacy patches sound the same when [`Self::fold`] is 0.
    pub shape: f32,
    /// 0 = snappy times, 1 = slow open.
    pub env: f32,
    /// Level held after the strike, while the key is down. 0 = dies even if held.
    pub sustain: f32,
}

impl Default for FmOpParams {
    fn default() -> Self {
        Self {
            ratio: 0.15,
            audio: 0.0,
            fold: 0.0,
            shape: 0.0,
            env: 0.35,
            sustain: 1.0,
        }
    }
}

impl FmOpParams {
    /// Build from a pre-split five-field op: the old combined `fold` becomes
    /// [`Self::shape`], and true [`Self::fold`] is 0 (sonic-compatible load).
    pub fn from_legacy_fold(
        ratio: f32,
        audio: f32,
        legacy_fold: f32,
        env: f32,
        sustain: f32,
    ) -> Self {
        Self {
            ratio,
            audio,
            fold: 0.0,
            shape: legacy_fold.clamp(0.0, 1.0),
            env,
            sustain: sustain.clamp(0.0, 1.0),
        }
    }

    fn attack_sec(self) -> f32 {
        0.002 * (0.50 / 0.002_f32).powf(self.env.clamp(0.0, 1.0))
    }

    fn decay_sec(self) -> f32 {
        0.022 * (0.40 / 0.022_f32).powf(self.env.clamp(0.0, 1.0))
    }

    fn release_sec(self) -> f32 {
        0.045 * (1.50 / 0.045_f32).powf(self.env.clamp(0.0, 1.0))
    }
}

/// Six operators plus who wiggles whom. `matrix[src][dst]` is the draw amount.
#[derive(Debug, Clone, Copy)]
pub struct FmPatch {
    pub ops: [FmOpParams; FM_OP_COUNT],
    pub matrix: [[f32; FM_OP_COUNT]; FM_OP_COUNT],
}

impl Default for FmPatch {
    fn default() -> Self {
        fm_recipe_patch(0)
    }
}

/// Recipe helper: `legacy_fold` is the pre-split combined amount → stored as shape.
fn op(ratio: f32, audio: f32, legacy_fold: f32, env: f32, sustain: f32) -> FmOpParams {
    FmOpParams::from_legacy_fold(ratio, audio, legacy_fold, env, sustain)
}

fn quiet(ratio: f32) -> FmOpParams {
    op(ratio, 0.0, 0.0, 0.3, 0.0)
}

/// Starting graphs. Each recipe is a different wiring, not a rerun of A→D.
pub fn fm_recipe_patch(index: usize) -> FmPatch {
    // E and F start unpatched (audio 0, no matrix links) so classic 4-op recipes
    // sound the same, but they hold at full sustain so raising OUT or drawing a
    // link into the graph is audible/visible — `quiet()` sustain 0 made the WAVE
    // scope and held notes ignore every E/F param tweak.
    let mut p = FmPatch {
        ops: [quiet(0.15); FM_OP_COUNT],
        matrix: [[0.0; FM_OP_COUNT]; FM_OP_COUNT],
    };
    p.ops[4].sustain = 1.0;
    p.ops[5].sustain = 1.0;
    match index % FM_RECIPE_COUNT {
        0 => {
            // Bell: two inharmonic strikes into a ringing D.
            p.ops[..4].copy_from_slice(&[
                op(0.52, 0.0, 0.06, 0.10, 0.0),
                op(0.82, 0.0, 0.0, 0.06, 0.0),
                quiet(0.15),
                op(0.12, 1.0, 0.0, 0.50, 0.48),
            ]);
            p.matrix[0][3] = 0.70;
            p.matrix[1][3] = 0.38;
        }
        1 => {
            // E.piano: 14:1 tine dies while held; B is a parallel warm sine.
            p.ops[..4].copy_from_slice(&[
                op(0.92, 0.0, 0.0, 0.03, 0.0),
                op(0.12, 0.48, 0.0, 0.32, 0.90),
                quiet(0.15),
                op(0.12, 0.72, 0.0, 0.42, 0.78),
            ]);
            p.matrix[0][3] = 0.55;
        }
        2 => {
            // Bass: folded A with feedback, 2:1 into D.
            p.ops[..4].copy_from_slice(&[
                op(0.32, 0.0, 0.48, 0.22, 0.92),
                quiet(0.15),
                quiet(0.15),
                op(0.12, 1.0, 0.10, 0.30, 1.0),
            ]);
            p.matrix[0][0] = 0.58;
            p.matrix[0][3] = 0.62;
        }
        3 => {
            // Brass: slow stack A→B→D, no fold — brightness after the press.
            p.ops[..4].copy_from_slice(&[
                op(0.12, 0.0, 0.0, 0.78, 1.0),
                op(0.12, 0.0, 0.0, 0.55, 1.0),
                quiet(0.15),
                op(0.12, 1.0, 0.0, 0.36, 1.0),
            ]);
            p.matrix[0][1] = 0.62;
            p.matrix[1][3] = 0.50;
        }
        4 => {
            // Flute: almost just D, tiny A puff + D feedback for air.
            p.ops[..4].copy_from_slice(&[
                op(0.12, 0.0, 0.0, 0.42, 0.25),
                quiet(0.15),
                quiet(0.15),
                op(0.12, 1.0, 0.0, 0.48, 1.0),
            ]);
            p.matrix[0][3] = 0.10;
            p.matrix[3][3] = 0.16;
        }
        5 => {
            // Organ: additive drawbars. Instant, holds, almost no FM.
            p.ops[..4].copy_from_slice(&[
                op(0.32, 0.52, 0.0, 0.02, 1.0),
                op(0.42, 0.36, 0.0, 0.02, 1.0),
                op(0.62, 0.20, 0.0, 0.02, 1.0),
                op(0.12, 0.62, 0.0, 0.02, 1.0),
            ]);
        }
        6 => {
            // Pluck: A→B→D, all percussive.
            p.ops[..4].copy_from_slice(&[
                op(0.42, 0.0, 0.18, 0.0, 0.0),
                op(0.32, 0.0, 0.0, 0.04, 0.0),
                quiet(0.15),
                op(0.12, 1.0, 0.0, 0.10, 0.0),
            ]);
            p.matrix[0][1] = 0.50;
            p.matrix[1][3] = 0.56;
        }
        8 => {
            // DX7 algorithm 5 (three 2-op stacks): tine pair, body pair, air pair.
            p.ops = [
                op(0.12, 0.62, 0.0, 0.40, 0.70),
                op(0.95, 0.0, 0.0, 0.03, 0.0),
                op(0.12, 0.46, 0.0, 0.34, 0.85),
                op(0.12, 0.0, 0.0, 0.28, 0.40),
                op(0.32, 0.22, 0.0, 0.30, 0.60),
                op(0.12, 0.0, 0.0, 0.20, 0.30),
            ];
            p.matrix[1][0] = 0.52;
            p.matrix[3][2] = 0.34;
            p.matrix[5][4] = 0.30;
            p.matrix[5][5] = 0.20;
        }
        9 => {
            // DX7 algorithm 22-style: one modulator (F, with feedback) drives
            // three carriers; B→A adds the bite. Slow envelopes = brass swell.
            p.ops = [
                op(0.12, 0.42, 0.0, 0.70, 1.0),
                op(0.12, 0.0, 0.0, 0.62, 0.85),
                op(0.12, 0.34, 0.0, 0.72, 1.0),
                op(0.32, 0.26, 0.0, 0.74, 1.0),
                op(0.42, 0.16, 0.0, 0.76, 1.0),
                op(0.12, 0.0, 0.0, 0.66, 0.90),
            ];
            p.matrix[1][0] = 0.50;
            p.matrix[5][2] = 0.46;
            p.matrix[5][3] = 0.36;
            p.matrix[5][4] = 0.30;
            p.matrix[5][5] = 0.28;
        }
        _ => {
            // Growl: silent A rasps itself then chews D. Dirt is FM, not a mixed square.
            p.ops[..4].copy_from_slice(&[
                op(0.12, 0.0, 0.58, 0.22, 0.90),
                op(0.32, 0.0, 0.22, 0.20, 0.80),
                quiet(0.15),
                op(0.12, 1.0, 0.06, 0.36, 1.0),
            ]);
            p.matrix[0][0] = 0.82;
            p.matrix[0][3] = 0.68;
            p.matrix[1][3] = 0.40;
        }
    }
    p
}

const MONO_HELD_MAX: usize = 8;

#[derive(Debug, Clone, Copy)]
struct FmVoice {
    active: bool,
    channel: u8,
    note: u8,
    recorded: bool,
    /// LIVE vs clip/SEQ MIX family (KEY pad fader, SEQ KEY, etc.).
    mix: MixSource,
    tone: f32,
    tone_lp: f32,
    tone_bp: f32,
    phase: [f32; FM_OP_COUNT],
    amp: [f32; FM_OP_COUNT],
    peaked: [bool; FM_OP_COUNT],
    target: f32,
    /// 0..1 note-on velocity — scales modulation index (timbre).
    vel_mod: f32,
    last: [f32; FM_OP_COUNT],
    releasing: bool,
    age: u64,
    /// Wheel semitones captured at note-off so the tail does not spring home.
    bend_semis: f32,
    release_age: f32,
    pedal: bool,
    /// Current sounding pitch (MIDI note float) while gliding in mono mode.
    glide_note: f32,
}

impl FmVoice {
    const fn silent() -> Self {
        Self {
            active: false,
            channel: 0,
            note: 0,
            recorded: false,
            mix: MixSource::Live,
            tone: 1.0,
            tone_lp: 0.0,
            tone_bp: 0.0,
            phase: [0.0; FM_OP_COUNT],
            amp: [0.0; FM_OP_COUNT],
            peaked: [false; FM_OP_COUNT],
            target: 0.0,
            vel_mod: 1.0,
            last: [0.0; FM_OP_COUNT],
            releasing: false,
            age: 0,
            bend_semis: 0.0,
            release_age: 0.0,
            pedal: false,
            glide_note: 0.0,
        }
    }
}

pub struct FmSynth {
    sine: [f32; SINE_SIZE],
    voices: [FmVoice; MAX_FM_VOICES],
    serial: u64,
    recipe: usize,
    selected: usize,
    patch: FmPatch,
    sustain: bool,
    /// Stereo width 0..1: low keys lean left, high keys right (same curve as
    /// the wavetable WIDTH). 0 = the old dual-mono output.
    width: f32,
    /// Last-note-wins mono for live keys. Recorded / clip voices stay poly.
    mono: bool,
    /// Portamento time in seconds (0 = instant). Only used while `mono`.
    glide_sec: f32,
    /// Live mono note stack: (note, velocity); last entry is the sounding note.
    held: [(u8, u8); MONO_HELD_MAX],
    held_len: usize,
}

impl Default for FmSynth {
    fn default() -> Self {
        Self::new()
    }
}

impl FmSynth {
    pub fn new() -> Self {
        let mut sine = [0.0f32; SINE_SIZE];
        let tau = std::f32::consts::TAU;
        for (i, sample) in sine.iter_mut().enumerate() {
            *sample = (i as f32 * tau / SINE_SIZE as f32).sin();
        }
        Self {
            sine,
            voices: [FmVoice::silent(); MAX_FM_VOICES],
            serial: 0,
            recipe: 0,
            selected: 3,
            patch: fm_recipe_patch(0),
            sustain: false,
            width: 0.0,
            mono: false,
            glide_sec: 0.0,
            held: [(0, 0); MONO_HELD_MAX],
            held_len: 0,
        }
    }

    pub fn active_count(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    pub fn recipe(&self) -> usize {
        self.recipe
    }

    pub fn patch(&self) -> FmPatch {
        self.patch
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    pub fn set_recipe(&mut self, index: usize) {
        let index = index % FM_RECIPE_COUNT;
        self.recipe = index;
        self.patch = fm_recipe_patch(index);
        self.selected = 3;
    }

    pub fn width(&self) -> f32 {
        self.width
    }

    pub fn set_width(&mut self, unit: f32) {
        self.width = unit.clamp(0.0, 1.0);
    }

    pub fn mono(&self) -> bool {
        self.mono
    }

    pub fn set_mono(&mut self, on: bool) {
        if self.mono == on {
            return;
        }
        self.mono = on;
        self.held_len = 0;
        if on {
            // Drop to a single live voice so mono doesn't stack leftovers.
            let mut kept = false;
            for v in self.voices.iter_mut() {
                if !v.active || v.recorded {
                    continue;
                }
                if !kept && !v.releasing {
                    kept = true;
                    continue;
                }
                v.releasing = true;
                v.target = 0.0;
            }
        }
    }

    pub fn glide_sec(&self) -> f32 {
        self.glide_sec
    }

    /// 0..1 → 0..0.45 s portamento.
    pub fn set_glide(&mut self, unit: f32) {
        self.glide_sec = unit.clamp(0.0, 1.0) * 0.45;
    }

    pub fn set_selected(&mut self, op: usize) {
        self.selected = op % FM_OP_COUNT;
    }

    pub fn set_op_ratio(&mut self, unit: f32) {
        self.patch.ops[self.selected].ratio = unit.clamp(0.0, 1.0);
    }

    pub fn set_op_audio(&mut self, unit: f32) {
        self.patch.ops[self.selected].audio = unit.clamp(0.0, 1.0);
    }

    pub fn set_op_fold(&mut self, unit: f32) {
        self.patch.ops[self.selected].fold = unit.clamp(0.0, 1.0);
    }

    pub fn set_op_shape(&mut self, unit: f32) {
        self.patch.ops[self.selected].shape = unit.clamp(0.0, 1.0);
    }

    pub fn set_op_env(&mut self, unit: f32) {
        self.patch.ops[self.selected].env = unit.clamp(0.0, 1.0);
    }

    pub fn set_op_sustain(&mut self, unit: f32) {
        self.patch.ops[self.selected].sustain = unit.clamp(0.0, 1.0);
    }

    /// MIDI knobs: bright=shape (legacy fold), clang=ratio, hit=env, tail=audio.
    pub fn set_bright(&mut self, unit: f32) {
        self.set_op_shape(unit);
    }
    pub fn set_clang(&mut self, unit: f32) {
        self.set_op_ratio(unit);
    }
    pub fn set_hit(&mut self, unit: f32) {
        self.set_op_env(unit);
    }
    pub fn set_tail(&mut self, unit: f32) {
        self.set_op_audio(unit);
    }

    pub fn set_link(&mut self, from: usize, to: usize, amount: f32) {
        let from = from % FM_OP_COUNT;
        let to = to % FM_OP_COUNT;
        self.patch.matrix[from][to] = amount.clamp(0.0, 1.0);
    }

    pub fn clear_links(&mut self) {
        self.patch.matrix = [[0.0; FM_OP_COUNT]; FM_OP_COUNT];
    }

    pub fn note_on(&mut self, channel: u8, note: u8, velocity: u8) {
        self.start_note(channel, note, velocity, false, 1.0, MixSource::Live);
    }

    pub fn note_on_recorded(
        &mut self,
        channel: u8,
        note: u8,
        velocity: u8,
        tone: f32,
        mix: MixSource,
    ) {
        self.start_note(channel, note, velocity, true, tone, mix);
    }

    fn start_note(
        &mut self,
        channel: u8,
        note: u8,
        velocity: u8,
        recorded: bool,
        tone: f32,
        mix: MixSource,
    ) {
        if velocity == 0 {
            self.release_note(channel, note, recorded);
            return;
        }
        self.serial = self.serial.wrapping_add(1);
        let vel = (velocity as f32 / 127.0).clamp(0.05, 1.0);
        let target = vel;
        let vel_mod = vel;

        // Live mono: last-note-wins with legato (no envelope retrigger) + glide.
        if self.mono && !recorded {
            self.mono_push(note, velocity);
            if let Some(slot) = self.find_live_mono_voice(channel) {
                let v = &mut self.voices[slot];
                v.note = note;
                v.mix = MixSource::Live;
                v.target = target;
                v.vel_mod = vel_mod;
                v.tone = tone.clamp(0.0, 1.0);
                v.releasing = false;
                v.pedal = false;
                v.age = self.serial;
                // Legato: keep phase/amp; only retarget pitch (glide handles the rest).
                if self.glide_sec <= 1e-4 {
                    v.glide_note = note as f32;
                }
                return;
            }
        }

        if let Some(slot) = self.find_playing(channel, note, recorded) {
            let v = &mut self.voices[slot];
            v.mix = mix;
            v.tone = tone.clamp(0.0, 1.0);
            v.tone_lp = 0.0;
            v.tone_bp = 0.0;
            v.phase = [0.0; FM_OP_COUNT];
            v.amp = [0.0; FM_OP_COUNT];
            v.peaked = [false; FM_OP_COUNT];
            v.last = [0.0; FM_OP_COUNT];
            v.target = target;
            v.vel_mod = vel_mod;
            v.releasing = false;
            v.age = self.serial;
            v.bend_semis = 0.0;
            v.release_age = 0.0;
            v.pedal = false;
            v.glide_note = note as f32;
            return;
        }

        let slot = self.free_slot().unwrap_or_else(|| self.steal_slot());
        self.voices[slot] = FmVoice {
            active: true,
            channel,
            note,
            recorded,
            mix,
            tone: tone.clamp(0.0, 1.0),
            tone_lp: 0.0,
            tone_bp: 0.0,
            phase: [0.0; FM_OP_COUNT],
            amp: [0.0; FM_OP_COUNT],
            peaked: [false; FM_OP_COUNT],
            target,
            vel_mod,
            last: [0.0; FM_OP_COUNT],
            releasing: false,
            age: self.serial,
            bend_semis: 0.0,
            release_age: 0.0,
            pedal: false,
            glide_note: note as f32,
        };
    }

    pub fn note_off_latched(&mut self, channel: u8, note: u8, bend_semis: f32) {
        if let Some(slot) = self.find_playing(channel, note, false) {
            let v = &mut self.voices[slot];
            v.bend_semis = bend_semis.clamp(-24.0, 24.0);
            if self.sustain {
                v.pedal = true;
                return;
            }
            v.releasing = true;
            v.target = 0.0;
            v.release_age = 0.0;
        }
    }

    pub fn note_off(&mut self, channel: u8, note: u8) {
        self.release_note(channel, note, false);
    }

    pub fn note_off_recorded(&mut self, channel: u8, note: u8) {
        self.release_note(channel, note, true);
    }

    fn release_note(&mut self, channel: u8, note: u8, recorded: bool) {
        if self.mono && !recorded {
            self.mono_remove(note);
            if self.held_len > 0 {
                let (prev, vel) = self.held[self.held_len - 1];
                if let Some(slot) = self.find_live_mono_voice(channel) {
                    let v = &mut self.voices[slot];
                    v.note = prev;
                    v.target = (vel as f32 / 127.0).clamp(0.05, 1.0);
                    v.vel_mod = v.target;
                    v.releasing = false;
                    v.pedal = false;
                    if self.glide_sec <= 1e-4 {
                        v.glide_note = prev as f32;
                    }
                    return;
                }
                // No sounding voice — start the remaining held note fresh.
                self.start_note(channel, prev, vel, false, 1.0, MixSource::Live);
                return;
            }
            // Fall through: release whatever is sounding for this channel.
            if let Some(slot) = self.find_live_mono_voice(channel) {
                let v = &mut self.voices[slot];
                if self.sustain {
                    v.pedal = true;
                    return;
                }
                v.pedal = false;
                v.releasing = true;
                v.target = 0.0;
                return;
            }
        }
        if let Some(slot) = self.find_playing(channel, note, recorded) {
            let v = &mut self.voices[slot];
            if self.sustain && !recorded {
                v.pedal = true;
                return;
            }
            v.pedal = false;
            v.releasing = true;
            v.target = 0.0;
        }
    }

    fn mono_push(&mut self, note: u8, velocity: u8) {
        self.mono_remove(note);
        if self.held_len < MONO_HELD_MAX {
            self.held[self.held_len] = (note, velocity);
            self.held_len += 1;
        } else {
            self.held[MONO_HELD_MAX - 1] = (note, velocity);
        }
    }

    fn mono_remove(&mut self, note: u8) {
        let mut w = 0usize;
        for i in 0..self.held_len {
            if self.held[i].0 != note {
                self.held[w] = self.held[i];
                w += 1;
            }
        }
        self.held_len = w;
    }

    fn find_live_mono_voice(&self, channel: u8) -> Option<usize> {
        // Prefer a non-releasing live voice; otherwise any live voice on channel.
        self.voices
            .iter()
            .position(|v| v.active && !v.recorded && !v.releasing && v.channel == channel)
            .or_else(|| {
                self.voices
                    .iter()
                    .position(|v| v.active && !v.recorded && v.channel == channel)
            })
    }

    pub fn set_sustain(&mut self, on: bool) {
        self.sustain = on;
        if on {
            return;
        }
        for v in self.voices.iter_mut() {
            if v.active && v.pedal {
                v.pedal = false;
                v.releasing = true;
                v.target = 0.0;
                v.release_age = 0.0;
            }
        }
    }

    pub fn all_notes_off(&mut self) {
        self.held_len = 0;
        for v in self.voices.iter_mut() {
            if v.active {
                v.releasing = true;
                v.target = 0.0;
            }
        }
    }

    pub fn silence(&mut self) {
        self.voices = [FmVoice::silent(); MAX_FM_VOICES];
        self.held_len = 0;
    }

    pub fn render(&mut self, out: &mut [f32], sample_rate: f32, pitch_mul: f32) {
        let mut unused = [0.0f32; 0];
        let ctx = VoiceContext {
            sample_rate,
            pitch_mul,
            wheel_mul: 1.0,
            release_drift_semis: 0.0,
            bend_slew_dt: 0.0,
            attack_sec: 0.0,
            decay_sec: 0.0,
            sustain_level: 1.0,
            release_sec: 0.0,
            live_gain: 1.0,
            clip_gains: [1.0; MAX_CLIPS],
            live_tone: 1.0,
            tone_lfo_amount: 0.0,
            tone_lfo_rate_hz: 5.0,
            tone_lfo_phase: 0.0,
            stereo_width: 0.0,
            morph: 0.0,
        };
        self.render_split(out, &mut unused, ctx);
    }

    /// Live FM → `live`; clip / SEQ / song FM → `recorded` (or into `live` if empty).
    /// Mono: width is ignored.
    pub fn render_split(&mut self, live: &mut [f32], recorded: &mut [f32], ctx: VoiceContext) {
        self.render_split_stereo(live, &mut [], recorded, ctx);
    }

    /// Like [`render_split`], but voices pan into `live` (L) / `live_r` (R) by
    /// key and [`FmSynth::set_width`]. Empty `live_r` = mono (width ignored).
    /// At width 0 both sides get unity gain, so output matches the old mix.
    pub fn render_split_stereo(
        &mut self,
        live: &mut [f32],
        live_r: &mut [f32],
        recorded: &mut [f32],
        ctx: VoiceContext,
    ) {
        let sample_rate = ctx.sample_rate;
        let pitch_mul = ctx.pitch_mul;
        let sr = sample_rate.max(8000.0);
        let patch = self.patch;
        let mut atk = [0.0f32; FM_OP_COUNT];
        let mut dec = [0.0f32; FM_OP_COUNT];
        let mut rel = [0.0f32; FM_OP_COUNT];
        let mut sus = [0.0f32; FM_OP_COUNT];
        let mut inc_ratio = [0.0f32; FM_OP_COUNT];
        let used = used_ops(&patch);
        for i in 0..FM_OP_COUNT {
            atk[i] = env_step(patch.ops[i].attack_sec(), sr);
            dec[i] = env_step(patch.ops[i].decay_sec(), sr);
            rel[i] = env_step(patch.ops[i].release_sec(), sr);
            sus[i] = patch.ops[i].sustain.clamp(0.0, 1.0);
            inc_ratio[i] = clang_ratio(patch.ops[i].ratio);
        }
        let size = SINE_SIZE as f32;
        let n = live.len();

        for v in self.voices.iter_mut() {
            if !v.active {
                continue;
            }
            let to_recorded = v.recorded && recorded.len() >= n;
            let stereo = !to_recorded && live_r.len() >= n;
            let (gl, gr) = if stereo {
                crate::mix::width_gains(v.note, self.width)
            } else {
                (1.0, 1.0)
            };
            let dest = if to_recorded {
                &mut recorded[..n]
            } else {
                &mut live[..n]
            };
            let glide_coef = if self.mono && !v.recorded && self.glide_sec > 1e-4 {
                let n_samp = (self.glide_sec * sr).max(1.0);
                1.0 - (-1.0 / n_samp).exp()
            } else {
                1.0
            };
            let target_note = v.note as f32;
            if glide_coef >= 0.999 {
                v.glide_note = target_note;
            }
            let mut inc = [0.0f32; FM_OP_COUNT];
            // Base increments at note 69; scaled per-sample by glide pitch ratio.
            let base_hz = midi_to_hz(69);
            for i in 0..FM_OP_COUNT {
                inc[i] = (base_hz * inc_ratio[i] as f64 * SINE_SIZE as f64 / sr as f64) as f32;
            }
            let vel_mod = v.vel_mod.clamp(0.05, 1.0);
            let wheel = ctx.wheel_mul.max(0.05);
            let voice = if v.releasing && !v.recorded {
                crate::voice::semis_to_ratio(v.bend_semis)
            } else {
                1.0
            };
            let body = if v.releasing && !v.recorded {
                pitch_mul / wheel
            } else {
                pitch_mul
            };
            let drift0 = if v.releasing {
                crate::voice::drift_ratio(v.release_age, ctx.release_sec, ctx.release_drift_semis)
            } else {
                1.0
            };
            let block_dt = n as f32 / sr;
            let drift1 = if v.releasing {
                crate::voice::drift_ratio(
                    v.release_age + block_dt,
                    ctx.release_sec,
                    ctx.release_drift_semis,
                )
            } else {
                1.0
            };
            if v.releasing {
                v.release_age += block_dt;
            }
            let mut scale = (body * voice * drift0).max(0.01);
            let scale_end = (body * voice * drift1).max(0.01);
            let scale_step = if n > 1 {
                (scale_end - scale) / (n as f32 - 1.0)
            } else {
                0.0
            };
            let use_lfo = !v.recorded && ctx.tone_lfo_amount > 0.01;
            let static_tone = if v.recorded { v.tone } else { ctx.live_tone };
            let filter_tone = !use_lfo && static_tone < 0.985;
            let mut tone_lp = v.tone_lp;
            let mut tone_bp = v.tone_bp;
            let mut lfo_phase = ctx.tone_lfo_phase;
            let lfo_inc = std::f64::consts::TAU * ctx.tone_lfo_rate_hz.max(0.01) as f64
                / ctx.sample_rate.max(8000.0) as f64;

            for (idx, sample) in dest.iter_mut().enumerate() {
                if glide_coef < 0.999 {
                    v.glide_note += (target_note - v.glide_note) * glide_coef;
                }
                let pitch_ratio = (midi_to_hz_f(v.glide_note) / base_hz).max(0.01) as f32;
                let mut mix = 0.0f32;
                let prev = v.last;
                for i in 0..FM_OP_COUNT {
                    if !used[i] {
                        continue;
                    }
                    v.amp[i] = step_env(
                        v.amp[i],
                        v.target,
                        sus[i],
                        v.releasing,
                        &mut v.peaked[i],
                        atk[i],
                        dec[i],
                        rel[i],
                    );
                    let mod_phase = phase_mod(&prev, &patch.matrix, i) * vel_mod;
                    let s = sine_at(&self.sine, v.phase[i] + mod_phase);
                    let wave = waveshape(s, patch.ops[i].fold, patch.ops[i].shape);
                    v.last[i] = wave * v.amp[i];
                    mix += v.last[i] * patch.ops[i].audio;
                    v.phase[i] += inc[i] * scale * pitch_ratio;
                    if v.phase[i] >= size {
                        v.phase[i] -= size * (v.phase[i] / size).floor();
                    }
                }
                if use_lfo {
                    lfo_phase += lfo_inc;
                    if lfo_phase > std::f64::consts::TAU {
                        lfo_phase %= std::f64::consts::TAU;
                    }
                    let lfo = 0.5 + 0.5 * lfo_phase.sin() as f32;
                    let tone = (ctx.live_tone * (1.0 - ctx.tone_lfo_amount)
                        + lfo * ctx.tone_lfo_amount)
                        .clamp(0.0, 1.0);
                    mix = tone_svf_sample(mix, tone, &mut tone_lp, &mut tone_bp, sample_rate);
                } else if filter_tone {
                    mix = tone_svf_sample(
                        mix,
                        static_tone,
                        &mut tone_lp,
                        &mut tone_bp,
                        sample_rate,
                    );
                }
                let out = mix
                    * VOICE_AMP
                    * crate::mix::note_presence(v.note)
                    * v.mix.gain(ctx.live_gain, &ctx.clip_gains);
                if stereo {
                    *sample += out * gl;
                    live_r[idx] += out * gr;
                } else {
                    *sample += out;
                }
                scale += scale_step;
            }
            v.tone_lp = tone_lp;
            v.tone_bp = tone_bp;

            if v.releasing && v.amp.iter().all(|a| *a < 0.0008) {
                *v = FmVoice::silent();
            }
        }
    }

    /// One cycle of the current patch at full sustain — for the on-screen scope.
    ///
    /// Mirrors the live voice: each operator is scaled by its sustain level
    /// (a sustain-0 modulator has died away while the key is held), the
    /// one-sample-delayed modulation runs oversampled so it behaves like the
    /// audio-rate render, and one settling cycle runs before capture so the
    /// feedback loop doesn't start from silence.
    pub fn preview_cycle(patch: FmPatch, out: &mut [f32]) {
        const OVERSAMPLE: usize = 8;
        if out.is_empty() {
            return;
        }
        let steps = out.len() * OVERSAMPLE;
        let mut sine = [0.0f32; SINE_SIZE];
        let tau = std::f32::consts::TAU;
        for (i, sample) in sine.iter_mut().enumerate() {
            *sample = (i as f32 * tau / SINE_SIZE as f32).sin();
        }
        let size = SINE_SIZE as f32;
        let mut inc = [0.0f32; FM_OP_COUNT];
        let mut level = [0.0f32; FM_OP_COUNT];
        for i in 0..FM_OP_COUNT {
            inc[i] = clang_ratio(patch.ops[i].ratio) * size / steps as f32;
            level[i] = patch.ops[i].sustain.clamp(0.0, 1.0);
        }
        let mut phase = [0.0f32; FM_OP_COUNT];
        let mut last = [0.0f32; FM_OP_COUNT];
        for pass in 0..2 {
            for step in 0..steps {
                let mut mix = 0.0f32;
                let prev = last;
                for i in 0..FM_OP_COUNT {
                    let mod_phase = phase_mod(&prev, &patch.matrix, i);
                    let s = sine_at(&sine, phase[i] + mod_phase);
                    last[i] = waveshape(s, patch.ops[i].fold, patch.ops[i].shape) * level[i];
                    mix += last[i] * patch.ops[i].audio;
                    phase[i] += inc[i];
                    if phase[i] >= size {
                        phase[i] -= size * (phase[i] / size).floor();
                    }
                }
                if pass == 1 && step % OVERSAMPLE == 0 {
                    out[step / OVERSAMPLE] = mix * 0.72;
                }
            }
        }
        // Stacked carriers can sum past full scale; fit them instead of clipping.
        let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        if peak > 0.95 {
            let gain = 0.95 / peak;
            out.iter_mut().for_each(|v| *v *= gain);
        }
    }

    fn find_playing(&self, channel: u8, note: u8, recorded: bool) -> Option<usize> {
        self.voices.iter().position(|v| {
            v.active
                && !v.releasing
                && v.recorded == recorded
                && v.channel == channel
                && v.note == note
        })
    }

    fn free_slot(&self) -> Option<usize> {
        self.voices.iter().position(|v| !v.active)
    }

    fn steal_slot(&self) -> usize {
        let mut best = 0usize;
        let mut best_key = (false, f32::MAX, u64::MAX);
        for (i, v) in self.voices.iter().enumerate() {
            let loud = v.amp.iter().copied().fold(0.0f32, f32::max);
            let key = (!v.releasing, loud, v.age);
            if key < best_key {
                best_key = key;
                best = i;
            }
        }
        best
    }

    #[cfg(test)]
    fn test_op_amps(&self) -> Option<[f32; FM_OP_COUNT]> {
        self.voices.iter().find(|v| v.active).map(|v| v.amp)
    }
}

/// One-sample-delayed FM: self-links use the hotter feedback scale.
#[inline]
/// Ops that are heard or modulate a heard op. Others (e.g. E/F on a
/// classic 4-op recipe) are skipped so six ops cost no more than four on the Pi.
fn used_ops(patch: &FmPatch) -> [bool; FM_OP_COUNT] {
    let mut used = [false; FM_OP_COUNT];
    for i in 0..FM_OP_COUNT {
        used[i] = patch.ops[i].audio > 0.0;
    }
    // Walk modulators backwards from the carriers until nothing changes.
    loop {
        let mut changed = false;
        for src in 0..FM_OP_COUNT {
            if used[src] {
                continue;
            }
            if (0..FM_OP_COUNT).any(|dst| dst != src && used[dst] && patch.matrix[src][dst] > 0.001) {
                used[src] = true;
                changed = true;
            }
        }
        if !changed {
            return used;
        }
    }
}

fn phase_mod(
    prev: &[f32; FM_OP_COUNT],
    matrix: &[[f32; FM_OP_COUNT]; FM_OP_COUNT],
    dst: usize,
) -> f32 {
    let mut mod_phase = 0.0f32;
    for src in 0..FM_OP_COUNT {
        let amt = matrix[src][dst];
        if amt > 0.001 {
            let scale = if src == dst {
                FEEDBACK_SCALE
            } else {
                INDEX_SCALE
            };
            mod_phase += prev[src] * amt * scale;
        }
    }
    mod_phase
}

#[inline]
fn sine_at(table: &[f32; SINE_SIZE], phase: f32) -> f32 {
    let p = phase.rem_euclid(SINE_SIZE as f32);
    let i = p as usize;
    let frac = p - i as f32;
    let a = table[i & SINE_MASK];
    let b = table[(i + 1) & SINE_MASK];
    a + (b - a) * frac
}

/// True wavefolder (sin fold). `fold` 0 leaves the sample unchanged.
#[inline]
fn apply_fold(s: f32, fold: f32) -> f32 {
    let fold = fold.clamp(0.0, 1.0);
    if fold < 0.01 {
        return s;
    }
    (s * (1.0 + fold * 3.4)).sin()
}

/// Pre-split combined operator shaper (sin-fold blend toward tanh square).
/// Kept as the **shape** stage so `fold=0, shape=legacy` matches old patches.
#[inline]
pub fn legacy_combined_waveshape(s: f32, amount: f32) -> f32 {
    let amount = amount.clamp(0.0, 1.0);
    if amount < 0.01 {
        return s;
    }
    let folded = (s * (1.0 + amount * 3.4)).sin();
    let driven = (s * (1.0 + amount * 7.0)).tanh();
    folded * (1.0 - 0.5 * amount) + driven * (0.5 * amount)
}

/// Operator waveshape: true fold, then shape. Order is fold → shape.
#[inline]
fn waveshape(s: f32, fold: f32, shape: f32) -> f32 {
    legacy_combined_waveshape(apply_fold(s, fold), shape)
}

#[inline]
fn env_step(seconds: f32, sample_rate: f32) -> f32 {
    1.0 / (seconds.max(0.001) * sample_rate).max(1.0)
}

#[inline]
fn step_env(
    amp: f32,
    peak: f32,
    sustain: f32,
    releasing: bool,
    peaked: &mut bool,
    attack: f32,
    decay: f32,
    release: f32,
) -> f32 {
    if releasing {
        *peaked = false;
        return (amp - release * amp.max(0.02)).max(0.0);
    }
    if !*peaked {
        let next = (amp + attack * peak.max(0.05)).min(peak);
        if next >= peak * 0.98 {
            *peaked = true;
        }
        return next;
    }
    let sus = peak * sustain.clamp(0.0, 1.0);
    if amp > sus {
        (amp - decay * amp.max(0.02)).max(sus)
    } else if amp < sus {
        (amp + attack * sus.max(0.05)).min(sus)
    } else {
        amp
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fm_ctx() -> VoiceContext {
        VoiceContext {
            sample_rate: 48_000.0,
            pitch_mul: 1.0,
            wheel_mul: 1.0,
            release_drift_semis: 0.0,
            bend_slew_dt: 0.0,
            attack_sec: 0.0,
            decay_sec: 0.0,
            sustain_level: 1.0,
            release_sec: 0.0,
            live_gain: 1.0,
            clip_gains: [1.0; MAX_CLIPS],
            live_tone: 1.0,
            tone_lfo_amount: 0.0,
            tone_lfo_rate_hz: 5.0,
            tone_lfo_phase: 0.0,
            stereo_width: 0.0,
            morph: 0.0,
        }
    }

    fn energy(buf: &[f32]) -> f32 {
        buf.iter().map(|s| s * s).sum()
    }

    #[test]
    fn fm_link_packing_is_wire_compatible_and_reaches_e_f() {
        // A–D links keep the old 4-op integers (old engines decode them right).
        for from in 0..4 {
            for to in 0..4 {
                let v = pack_fm_link(from, to, 0.5);
                assert_eq!(v.floor() as usize, from + to * 4);
                let (f, t, a) = unpack_fm_link(v);
                assert_eq!((f, t), (from, to));
                assert!((a - 0.5).abs() < 1e-4);
            }
        }
        for from in 0..FM_OP_COUNT {
            for to in 0..FM_OP_COUNT {
                let (f, t, _) = unpack_fm_link(pack_fm_link(from, to, 0.7));
                assert_eq!((f, t), (from, to));
            }
        }
        assert!(pack_fm_link(5, 4, 0.5) >= 16.0);
    }

    #[test]
    fn classic_recipes_leave_e_and_f_silent_and_dx_recipes_use_them() {
        for r in 0..8 {
            let p = fm_recipe_patch(r);
            for op in 4..FM_OP_COUNT {
                assert_eq!(p.ops[op].audio, 0.0, "recipe {r}");
                for k in 0..FM_OP_COUNT {
                    assert_eq!(p.matrix[op][k], 0.0);
                    assert_eq!(p.matrix[k][op], 0.0);
                }
            }
            assert!(!used_ops(&p)[4] && !used_ops(&p)[5]);
        }
        for r in 8..FM_RECIPE_COUNT {
            let u = used_ops(&fm_recipe_patch(r));
            assert!(u[4] && u[5], "recipe {r} should use all six ops");
        }
    }

    #[test]
    fn six_op_recipe_renders_audio() {
        let mut fm = FmSynth::new();
        fm.set_recipe(8);
        fm.note_on(0, 60, 110);
        let mut l = [0.0f32; 512];
        fm.render_split(&mut l, &mut [], fm_ctx());
        assert!(energy(&l) > 0.01);
    }

    #[test]
    fn fm_width_zero_is_dual_mono_and_width_pans_by_key() {
        let mut fm = FmSynth::new();
        fm.note_on(0, 36, 110); // low key
        let (mut l, mut r) = ([0.0f32; 256], [0.0f32; 256]);
        fm.render_split_stereo(&mut l, &mut r, &mut [], fm_ctx());
        assert_eq!(l, r, "width 0 must keep the old dual-mono output");

        let mut fm = FmSynth::new();
        fm.set_width(1.0);
        fm.note_on(0, 36, 110);
        let (mut l, mut r) = ([0.0f32; 256], [0.0f32; 256]);
        fm.render_split_stereo(&mut l, &mut r, &mut [], fm_ctx());
        assert!(energy(&l) > energy(&r) * 1.5, "low key leans left");

        let mut fm = FmSynth::new();
        fm.set_width(1.0);
        fm.note_on(0, 84, 110);
        let (mut l, mut r) = ([0.0f32; 256], [0.0f32; 256]);
        fm.render_split_stereo(&mut l, &mut r, &mut [], fm_ctx());
        assert!(energy(&r) > energy(&l) * 1.5, "high key leans right");
    }


    #[test]
    fn recipes_have_unique_ids() {
        let mut seen = std::collections::BTreeSet::new();
        for rec in FM_RECIPES {
            assert!(seen.insert(rec.id), "duplicate recipe {}", rec.id);
            assert!(!rec.label.is_empty());
            assert!(!rec.hint.is_empty());
        }
        assert_eq!(seen.len(), FM_RECIPE_COUNT);
    }

    #[test]
    fn bell_note_makes_sound_and_releases() {
        let mut fm = FmSynth::new();
        fm.set_recipe(0);
        fm.note_on(0, 72, 120);
        assert_eq!(fm.active_count(), 1);
        let mut buf = vec![0.0f32; 2048];
        fm.render(&mut buf, 48_000.0, 1.0);
        let peak = buf.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.01, "FM bell should be audible, peak={peak}");

        fm.note_off(0, 72);
        for _ in 0..80 {
            buf.iter_mut().for_each(|s| *s = 0.0);
            fm.render(&mut buf, 48_000.0, 1.0);
        }
        assert_eq!(fm.active_count(), 0);
    }

    #[test]
    fn clang_steps_through_musical_ratios() {
        assert_eq!(clang_ratio(0.0), 0.5);
        assert_eq!(clang_ratio(0.15), 1.0);
        assert_eq!(clang_ratio(0.55), 3.5);
        assert_eq!(clang_ratio(1.0), 14.0);
    }

    #[test]
    fn spare_e_and_f_ratio_moves_preview_after_out() {
        for op in [4usize, 5] {
            let mut p = fm_recipe_patch(0);
            assert!(
                p.ops[op].sustain > 0.5,
                "spare {} must hold so OUT/ratio are hearable",
                OP_NAMES[op]
            );
            assert_eq!(p.ops[op].audio, 0.0);
            p.ops[op].audio = 1.0;
            p.ops[op].ratio = 0.9;
            let mut a = [0.0f32; 256];
            let mut b = [0.0f32; 256];
            FmSynth::preview_cycle(p, &mut a);
            p.ops[op].ratio = 0.1;
            FmSynth::preview_cycle(p, &mut b);
            let diff: f32 = a.iter().zip(b.iter()).map(|(x, y)| (x - y).abs()).sum();
            assert!(
                diff > 1.0,
                "op {} ratio must move WAVE preview after OUT, diff={diff}",
                OP_NAMES[op]
            );
        }
    }

    #[test]
    fn selecting_ops_4_and_5_maps_clang_onto_e_and_f() {
        let mut fm = FmSynth::new();
        fm.set_recipe(0);
        let d_ratio = fm.patch().ops[3].ratio;
        fm.set_selected(4);
        fm.set_clang(0.95);
        assert!((fm.patch().ops[4].ratio - 0.95).abs() < 1e-5);
        assert!((fm.patch().ops[3].ratio - d_ratio).abs() < 1e-5);
        fm.set_selected(5);
        fm.set_clang(0.05);
        assert!((fm.patch().ops[5].ratio - 0.05).abs() < 1e-5);
        assert!((fm.patch().ops[4].ratio - 0.95).abs() < 1e-5);
    }

    #[test]
    fn e_to_d_link_lets_e_ratio_shape_preview() {
        let mut p = fm_recipe_patch(0);
        p.matrix[4][3] = 0.7;
        p.ops[4].ratio = 0.95;
        let mut a = [0.0f32; 256];
        let mut b = [0.0f32; 256];
        FmSynth::preview_cycle(p, &mut a);
        p.ops[4].ratio = 0.05;
        FmSynth::preview_cycle(p, &mut b);
        let diff: f32 = a.iter().zip(b.iter()).map(|(x, y)| (x - y).abs()).sum();
        assert!(diff > 1.0, "E→D matrix route must let E ratio move preview, diff={diff}");
    }

    #[test]
    fn preview_cycle_is_nonzero_for_bright_patch() {
        let patch = fm_recipe_patch(0);
        let mut cycle = [0.0f32; 128];
        FmSynth::preview_cycle(patch, &mut cycle);
        let peak = cycle.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.15, "preview peak={peak}");
    }

    #[test]
    fn polyphony_is_capped() {
        let mut fm = FmSynth::new();
        for n in 0..MAX_FM_VOICES + 4 {
            fm.note_on(0, 48 + n as u8, 100);
        }
        assert_eq!(fm.active_count(), MAX_FM_VOICES);
    }

    #[test]
    fn drawing_a_link_packs_and_changes_the_graph() {
        let (from, to, amt) = unpack_fm_link(pack_fm_link(0, 3, 0.7));
        assert_eq!(from, 0);
        assert_eq!(to, 3);
        assert!((amt - 0.7).abs() < 0.02);

        let mut fm = FmSynth::new();
        fm.clear_links();
        fm.set_link(0, 3, 0.8);
        assert!((fm.patch().matrix[0][3] - 0.8).abs() < 1e-5);
        fm.clear_links();
        assert_eq!(fm.patch().matrix[0][3], 0.0);
    }

    #[test]
    fn growl_self_link_is_feedback() {
        let p = fm_recipe_patch(7);
        assert!(p.matrix[0][0] > 0.5);
        assert!(p.ops[0].fold.abs() < 1e-6, "true fold defaults 0 after split");
        assert!(p.ops[0].shape > 0.4, "legacy fold lives in shape");
        assert!(p.matrix[1][3] > 0.2);
    }

    #[test]
    fn legacy_fold_migrates_to_shape_with_fold_zero() {
        let op = FmOpParams::from_legacy_fold(0.2, 0.5, 0.58, 0.3, 0.9);
        assert!((op.fold - 0.0).abs() < 1e-6);
        assert!((op.shape - 0.58).abs() < 1e-6);
        assert!((op.ratio - 0.2).abs() < 1e-6);
        assert!((op.audio - 0.5).abs() < 1e-6);
        assert!((op.env - 0.3).abs() < 1e-6);
        assert!((op.sustain - 0.9).abs() < 1e-6);
    }

    #[test]
    fn shape_alone_matches_pre_split_fold_waveshape() {
        for &s in &[-1.0f32, -0.7, -0.3, 0.0, 0.25, 0.6, 0.95, 1.0] {
            for &amount in &[0.0f32, 0.01, 0.06, 0.22, 0.48, 0.58, 0.85, 1.0] {
                let legacy = legacy_combined_waveshape(s, amount);
                let split = waveshape(s, 0.0, amount);
                assert!(
                    (legacy - split).abs() < 1e-6,
                    "fold=0 shape={amount} must equal legacy fold at s={s}: {legacy} vs {split}"
                );
            }
        }
    }

    #[test]
    fn recipes_keep_legacy_fold_amounts_in_shape() {
        // Hard-coded pre-split fold values from the recipe table.
        let expected: &[(usize, usize, f32)] = &[
            (0, 0, 0.06), // bell A
            (2, 0, 0.48), // bass A
            (2, 3, 0.10), // bass D
            (6, 0, 0.18), // pluck A
            (7, 0, 0.58), // growl A
            (7, 1, 0.22), // growl B
            (7, 3, 0.06), // growl D
        ];
        for &(recipe, op_i, legacy) in expected {
            let p = fm_recipe_patch(recipe);
            assert!(
                p.ops[op_i].fold.abs() < 1e-6,
                "recipe {recipe} op {op_i}: fold must be 0"
            );
            assert!(
                (p.ops[op_i].shape - legacy).abs() < 1e-6,
                "recipe {recipe} op {op_i}: shape want {legacy} got {}",
                p.ops[op_i].shape
            );
        }
    }

    #[test]
    fn recipe_previews_match_legacy_combined_fold() {
        // Sonic compat: current recipes (shape=old fold, fold=0) must match a
        // patch that still ran the pre-split waveshape on the old fold field.
        for recipe in 0..FM_RECIPE_COUNT {
            let modern = fm_recipe_patch(recipe);
            let mut legacy_patch = modern;
            for op in legacy_patch.ops.iter_mut() {
                // Simulate pre-split: single fold field held today's shape value.
                op.fold = op.shape;
                op.shape = 0.0;
            }
            // Re-run modern waveshape path by restoring shape and zeroing fold —
            // already true for `modern`. Compare against applying legacy_combined
            // via a hand-rolled preview that uses fold as the only amount.
            let mut a = [0.0f32; 128];
            let mut b = [0.0f32; 128];
            FmSynth::preview_cycle(modern, &mut a);
            preview_cycle_legacy_fold(legacy_patch, &mut b);
            let diff: f32 = a
                .iter()
                .zip(b.iter())
                .map(|(x, y)| (x - y).abs())
                .sum();
            assert!(
                diff < 1e-3,
                "recipe {recipe} preview diverged from legacy fold waveshape, diff={diff}"
            );
        }
    }

    /// Like [`FmSynth::preview_cycle`] but waveshapes with the pre-split single
    /// `fold` field only (ignores `shape`). Used for sonic-compat tests.
    fn preview_cycle_legacy_fold(patch: FmPatch, out: &mut [f32]) {
        const OVERSAMPLE: usize = 8;
        if out.is_empty() {
            return;
        }
        let steps = out.len() * OVERSAMPLE;
        let mut sine = [0.0f32; SINE_SIZE];
        let tau = std::f32::consts::TAU;
        for (i, sample) in sine.iter_mut().enumerate() {
            *sample = (i as f32 * tau / SINE_SIZE as f32).sin();
        }
        let size = SINE_SIZE as f32;
        let mut inc = [0.0f32; FM_OP_COUNT];
        let mut level = [0.0f32; FM_OP_COUNT];
        for i in 0..FM_OP_COUNT {
            inc[i] = clang_ratio(patch.ops[i].ratio) * size / steps as f32;
            level[i] = patch.ops[i].sustain.clamp(0.0, 1.0);
        }
        let mut phase = [0.0f32; FM_OP_COUNT];
        let mut last = [0.0f32; FM_OP_COUNT];
        for pass in 0..2 {
            for step in 0..steps {
                let mut mix = 0.0f32;
                let prev = last;
                for i in 0..FM_OP_COUNT {
                    let mod_phase = phase_mod(&prev, &patch.matrix, i);
                    let s = sine_at(&sine, phase[i] + mod_phase);
                    last[i] = legacy_combined_waveshape(s, patch.ops[i].fold) * level[i];
                    mix += last[i] * patch.ops[i].audio;
                    phase[i] += inc[i];
                    if phase[i] >= size {
                        phase[i] -= size * (phase[i] / size).floor();
                    }
                }
                if pass == 1 && step % OVERSAMPLE == 0 {
                    out[step / OVERSAMPLE] = mix * 0.72;
                }
            }
        }
        let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        if peak > 0.95 {
            let gain = 0.95 / peak;
            out.iter_mut().for_each(|v| *v *= gain);
        }
    }

    #[test]
    fn recipes_are_not_the_same_graph() {
        let mut seen = std::collections::BTreeSet::new();
        for i in 0..FM_RECIPE_COUNT {
            let p = fm_recipe_patch(i);
            let mut key = [0u8; FM_OP_COUNT * FM_OP_COUNT];
            for src in 0..FM_OP_COUNT {
                for dst in 0..FM_OP_COUNT {
                    key[src * FM_OP_COUNT + dst] = (p.matrix[src][dst] * 25.0).round() as u8;
                }
            }
            assert!(
                seen.insert(key),
                "recipe {} reuses another program's wiring",
                fm_recipe(i).id
            );
        }
        assert_eq!(seen.len(), FM_RECIPE_COUNT);
        let brass = fm_recipe_patch(3);
        let bass = fm_recipe_patch(2);
        assert!(
            bass.matrix[0][0] > 0.3 && brass.matrix[0][1] > 0.3,
            "bass is A feedback, brass is A→B→D"
        );
        assert!(fm_recipe_patch(5).ops[..4].iter().all(|o| o.audio > 0.1));
        assert_eq!(fm_recipe_patch(5).matrix, [[0.0; FM_OP_COUNT]; FM_OP_COUNT]);
    }

    #[test]
    fn electric_piano_tine_dies_while_the_key_is_held() {
        let mut fm = FmSynth::new();
        fm.set_recipe(1);
        fm.note_on(0, 60, 120);
        let mut buf = vec![0.0f32; 256];
        fm.render(&mut buf, 48_000.0, 1.0);
        let early = fm.test_op_amps().unwrap();
        assert!(
            early[0] > 0.05,
            "tine should speak on the attack, amp={}",
            early[0]
        );

        for _ in 0..40 {
            buf.iter_mut().for_each(|s| *s = 0.0);
            fm.render(&mut buf, 48_000.0, 1.0);
        }
        let late = fm.test_op_amps().unwrap();
        assert!(
            late[0] < 0.02,
            "14:1 tine must die while held, amp={}",
            late[0]
        );
        assert!(late[1] > 0.08, "warm body B should still be held");
        assert!(late[3] > 0.08, "D body should still be held");
        assert_eq!(fm.active_count(), 1);
    }

    fn waveform_edge(buf: &[f32]) -> f32 {
        let mut delta = 0.0f32;
        let mut mag = 0.0f32;
        for w in buf.windows(2) {
            delta += (w[1] - w[0]).abs();
            mag += w[1].abs();
        }
        delta / mag.max(1e-8)
    }

    fn held_note(recipe: usize) -> Vec<f32> {
        let mut fm = FmSynth::new();
        fm.set_recipe(recipe);
        fm.note_on(0, 48, 127);
        let mut buf = vec![0.0f32; 2048];
        for _ in 0..24 {
            buf.iter_mut().for_each(|s| *s = 0.0);
            fm.render(&mut buf, 48_000.0, 1.0);
        }
        buf.iter_mut().for_each(|s| *s = 0.0);
        fm.render(&mut buf, 48_000.0, 1.0);
        buf
    }

    #[test]
    fn growl_held_note_has_more_bite_than_flute() {
        let growl = waveform_edge(&held_note(7));
        let flute = waveform_edge(&held_note(4));
        assert!(
            growl > flute * 1.8,
            "growl should rasp, not sit as a tone: growl={growl} flute={flute}"
        );
        let organ = waveform_edge(&held_note(5));
        assert!(
            growl > organ * 1.15,
            "growl should be brighter than stacked sines: growl={growl} organ={organ}"
        );
    }

    #[test]
    fn feedback_is_what_puts_the_rasp_on_growl() {
        let with_fb = fm_recipe_patch(7);
        let mut no_fb = with_fb;
        no_fb.matrix[0][0] = 0.0;

        let mut a = [0.0f32; 256];
        let mut b = [0.0f32; 256];
        FmSynth::preview_cycle(with_fb, &mut a);
        FmSynth::preview_cycle(no_fb, &mut b);
        let hot = waveform_edge(&a);
        let flat = waveform_edge(&b);
        assert!(
            hot > flat * 1.25,
            "A→A feedback should add bite: with={hot} without={flat}"
        );
    }

    #[test]
    fn voice_pad_does_not_crush_fm_index() {
        // A full-velocity note's modulator must reach ~1 so INDEX_SCALE is real.
        let mut fm = FmSynth::new();
        fm.set_recipe(7);
        fm.note_on(0, 48, 127);
        let mut buf = vec![0.0f32; 512];
        fm.render(&mut buf, 48_000.0, 1.0);
        let amps = fm.test_op_amps().unwrap();
        assert!(
            amps[0] > 0.7,
            "envelope target must not include VOICE_AMP, ampA={}",
            amps[0]
        );
        assert!(
            amps[3] > 0.7,
            "carrier envelope must not include VOICE_AMP, ampD={}",
            amps[3]
        );
    }

    #[test]
    fn mono_legato_keeps_one_voice_and_retunes() {
        let mut fm = FmSynth::new();
        fm.set_mono(true);
        fm.set_glide(0.0);
        fm.note_on(0, 60, 100);
        fm.note_on(0, 64, 100);
        assert_eq!(fm.active_count(), 1, "mono must not stack live voices");
        let slot = fm.find_live_mono_voice(0).unwrap();
        assert_eq!(fm.voices[slot].note, 64);
        // Legato: envelope should still be peaked / sounding, not restarted at 0.
        assert!(fm.voices[slot].amp.iter().any(|a| *a > 0.01) || !fm.voices[slot].releasing);
        fm.note_off(0, 64);
        assert_eq!(fm.voices[fm.find_live_mono_voice(0).unwrap()].note, 60);
        fm.note_off(0, 60);
        assert!(fm.find_live_mono_voice(0).is_none() || {
            let v = &fm.voices[fm.find_live_mono_voice(0).unwrap()];
            v.releasing
        });
    }
}
