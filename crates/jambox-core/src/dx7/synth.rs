//! Polyphonic DX7 voice host (msfa core via `dx7-msfa-sys`).

use dx7_msfa_sys::{
    factory_packed, lfo_delay_ramp, lfo_key, lfo_reset, lfo_sample, note_compute_block,
    note_done, note_init, note_key, DX7_CTL, DX7_LFO_SIZE, DX7_NFACTORY, DX7_NOTE_SIZE,
};

use crate::mix::MixSource;
use crate::voice::VoiceContext;

use super::patch::{
    algorithm, feedback, op_base, unpack_128_to_155, OP_DET, OP_OL, OP_R1, OP_L1, OP_STRIDE,
    DX7_FACTORY_COUNT, DX7_OP_COUNT, DX7_PACKED_BYTES, DX7_PATCH_BYTES,
};

pub const MAX_DX7_VOICES: usize = 16;

#[derive(Clone, Copy)]
pub struct Dx7Voice {
    note: [u8; DX7_NOTE_SIZE],
    channel: u8,
    midi: u8,
    velocity: u8,
    active: bool,
    recorded: bool,
    releasing: bool,
    sustain_held: bool,
}

impl Dx7Voice {
    fn silent() -> Self {
        Self {
            note: [0u8; DX7_NOTE_SIZE],
            channel: 0,
            midi: 0,
            velocity: 0,
            active: false,
            recorded: false,
            releasing: false,
            sustain_held: false,
        }
    }
}

pub struct Dx7Synth {
    patch: [u8; DX7_PATCH_BYTES],
    packed: [u8; DX7_PACKED_BYTES],
    lfo: [u8; DX7_LFO_SIZE],
    lfo_val: i32,
    lfo_delay: i32,
    factory_slot: usize,
    voices: [Dx7Voice; MAX_DX7_VOICES],
    selected: usize,
    sustain: bool,
}

impl Default for Dx7Synth {
    fn default() -> Self {
        Self::new()
    }
}

impl Dx7Synth {
    pub fn new() -> Self {
        let mut s = Self {
            patch: [0u8; DX7_PATCH_BYTES],
            packed: [0u8; DX7_PACKED_BYTES],
            lfo: [0u8; DX7_LFO_SIZE],
            lfo_val: 1 << 23,
            lfo_delay: 1 << 24,
            factory_slot: 0,
            voices: [Dx7Voice::silent(); MAX_DX7_VOICES],
            selected: 0,
            sustain: false,
        };
        s.load_factory(0);
        s
    }

    pub fn patch(&self) -> &[u8] {
        &self.patch
    }

    pub fn packed(&self) -> &[u8; DX7_PACKED_BYTES] {
        &self.packed
    }

    pub fn selected(&self) -> usize {
        self.selected % DX7_OP_COUNT
    }

    pub fn factory_slot(&self) -> usize {
        self.factory_slot
    }

    pub fn active_count(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    pub fn load_factory(&mut self, slot: usize) {
        self.factory_slot = slot % DX7_FACTORY_COUNT.min(DX7_NFACTORY as usize);
        self.packed = factory_packed(self.factory_slot as u32);
        self.apply_packed();
    }

    pub fn load_packed(&mut self, packed: &[u8; DX7_PACKED_BYTES]) {
        self.packed = *packed;
        self.apply_packed();
        self.factory_slot = DX7_FACTORY_COUNT;
    }

    fn apply_packed(&mut self) {
        dx7_msfa_sys::unpack(&self.packed, &mut self.patch);
        lfo_reset(&mut self.lfo, &mut self.patch);
        self.lfo_val = lfo_sample(&mut self.lfo);
        self.lfo_delay = lfo_delay_ramp(&mut self.lfo);
    }

    pub fn set_selected(&mut self, op: usize) {
        self.selected = op % DX7_OP_COUNT;
    }

    pub fn set_byte(&mut self, index: usize, value: u8) {
        if index >= DX7_PATCH_BYTES {
            return;
        }
        self.patch[index] = value;
        self.repack_from_155();
    }

    fn repack_from_155(&mut self) {
        self.packed = super::patch::pack_155_to_128(&self.patch);
        lfo_reset(&mut self.lfo, &self.patch);
    }

    pub fn set_op_param(&mut self, op: usize, field: Dx7OpField, value: u8) {
        let base = op_base(op);
        let idx = base + field.offset();
        self.set_byte(idx, field.clamp(value));
    }

    pub fn set_algorithm(&mut self, alg: u8) {
        self.patch[super::patch::VOICE_ALG] = alg & 31;
        self.repack_from_155();
    }

    pub fn set_feedback(&mut self, fb: u8) {
        self.patch[super::patch::VOICE_FB] = fb & 7;
        self.repack_from_155();
    }

    pub fn set_sustain(&mut self, on: bool) {
        self.sustain = on;
        if !on {
            for v in self.voices.iter_mut() {
                if v.active && !v.recorded && v.releasing {
                    v.releasing = false;
                    note_key(&mut v.note, &self.patch, false);
                }
            }
        }
    }

    pub fn silence(&mut self) {
        self.all_notes_off();
    }

    pub fn all_notes_off(&mut self) {
        for v in self.voices.iter_mut() {
            if v.active && !v.recorded {
                v.active = false;
                v.releasing = false;
                note_key(&mut v.note, &self.patch, false);
            }
        }
    }

    pub fn note_on(&mut self, channel: u8, note: u8, velocity: u8) {
        self.note_on_mix(channel, note, velocity, MixSource::Live);
    }

    pub fn note_on_recorded(
        &mut self,
        channel: u8,
        note: u8,
        velocity: u8,
        _tone: f32,
        mix: MixSource,
    ) {
        self.note_on_mix(channel, note, velocity, mix);
    }

    pub fn note_off_recorded(&mut self, channel: u8, note: u8) {
        for v in self.voices.iter_mut() {
            if v.active && v.recorded && v.channel == channel && v.midi == note {
                v.releasing = true;
                note_key(&mut v.note, &self.patch, false);
            }
        }
    }

    pub fn note_on_mix(&mut self, channel: u8, note: u8, velocity: u8, mix: MixSource) {
        let recorded = !matches!(mix, MixSource::Live);
        if velocity == 0 {
            self.note_off(channel, note);
            return;
        }
        if let Some(i) = self.voices.iter().position(|v| !v.active) {
            let fresh = self.active_count() == 0;
            let v = &mut self.voices[i];
            note_init(&mut v.note, &self.patch, note as i32, velocity as i32, fresh);
            if fresh {
                lfo_key(&mut self.lfo);
            }
            v.channel = channel;
            v.midi = note;
            v.velocity = velocity;
            v.active = true;
            v.recorded = recorded;
            v.releasing = false;
            v.sustain_held = false;
            return;
        }
    }

    pub fn note_off(&mut self, channel: u8, note: u8) {
        for v in self.voices.iter_mut() {
            if v.active && v.channel == channel && v.midi == note && !v.recorded {
                if self.sustain {
                    v.sustain_held = true;
                } else {
                    v.releasing = true;
                    note_key(&mut v.note, &self.patch, false);
                }
            }
        }
    }

    pub fn note_off_latched(&mut self, channel: u8, note: u8, _bend: f32) {
        self.note_off(channel, note);
    }

    fn advance_lfo(&mut self) {
        self.lfo_val = lfo_sample(&mut self.lfo);
        self.lfo_delay = lfo_delay_ramp(&mut self.lfo);
    }

    pub fn render_split_stereo(
        &mut self,
        live_l: &mut [f32],
        live_r: &mut [f32],
        recorded: &mut [f32],
        ctx: VoiceContext,
    ) {
        let n = live_l.len().min(live_r.len());
        if n == 0 {
            return;
        }
        self.advance_lfo();
        let alg = algorithm(&self.patch) as u32;
        let fb = feedback(&self.patch) as i32;
        let dt = [0i32; 6];
        for v in self.voices.iter_mut() {
            if !v.active {
                continue;
            }
            let trnsp = self.patch[super::patch::VOICE_TRNSP] as i32;
            let pitch16 = (v.midi as i32) * 16 + (trnsp - 24) * 16;
            let gate = !v.releasing;
            if !gate {
                note_key(&mut v.note, &self.patch, false);
            }
            let done = note_done(&v.note, &self.patch, alg);
            if done && !gate {
                v.active = false;
                continue;
            }
            let mut off = 0usize;
            while off < n {
                let chunk = (n - off).min(DX7_CTL);
                let mut bus = [0i32; DX7_CTL];
                let ok = note_compute_block(
                    &mut v.note,
                    &self.patch,
                    &mut bus,
                    self.lfo_val,
                    self.lfo_delay,
                    pitch16,
                    0,
                    alg,
                    fb,
                    &dt,
                    0,
                );
                if ok {
                    let vel_gain = (v.velocity as f32 / 127.0) * ctx.live_gain;
                    for i in 0..chunk {
                        let s = (bus[i] as f32) / (1u32 << 24) as f32 * vel_gain * 0.35;
                        if v.recorded {
                            recorded[off + i] += s;
                        } else {
                            let pan = ((v.midi as f32 - 60.0) / 48.0).clamp(-1.0, 1.0);
                            let l = (1.0 - pan.max(0.0)) * s;
                            let r = (1.0 + pan.min(0.0)) * s;
                            live_l[off + i] += l;
                            live_r[off + i] += r;
                        }
                    }
                }
                off += chunk;
                if done && !gate {
                    v.active = false;
                    break;
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Dx7OpField {
    Rate1,
    Level1,
    Rate2,
    Level2,
    Rate3,
    Level3,
    Rate4,
    Level4,
    Output,
    Detune,
}

impl Dx7OpField {
    pub fn offset(self) -> usize {
        match self {
            Self::Rate1 => OP_R1,
            Self::Level1 => OP_L1,
            Self::Rate2 => OP_R1 + 1,
            Self::Level2 => OP_L1 + 1,
            Self::Rate3 => OP_R1 + 2,
            Self::Level3 => OP_L1 + 2,
            Self::Rate4 => OP_R1 + 3,
            Self::Level4 => OP_L1 + 3,
            Self::Output => OP_OL,
            Self::Detune => OP_DET,
        }
    }

    pub fn clamp(self, v: u8) -> u8 {
        match self {
            Self::Detune => v.min(14),
            _ => v.min(99),
        }
    }
}

/// UI slider index 0..5 maps to op fields for the selected operator.
pub fn dx7_slider_field(index: usize) -> Dx7OpField {
    match index {
        0 => Dx7OpField::Rate1,
        1 => Dx7OpField::Level1,
        2 => Dx7OpField::Rate2,
        3 => Dx7OpField::Level2,
        4 => Dx7OpField::Output,
        _ => Dx7OpField::Detune,
    }
}

pub fn pack_dx7_param(byte_index: usize, value: u8) -> f32 {
    (byte_index as f32) + (value.min(99) as f32) * 0.0099
}

pub fn unpack_dx7_param(packed: f32) -> (usize, u8) {
    let index = packed.floor().max(0.0) as usize;
    let unit = packed.fract().clamp(0.0, 0.999);
    (index, (unit / 0.0099).round() as u8)
}

pub fn factory_name(slot: usize) -> String {
    let packed = factory_packed((slot % DX7_NFACTORY as usize) as u32);
    let mut patch = [0u8; DX7_PATCH_BYTES];
    unpack_128_to_155(&packed, &mut patch);
    super::patch::patch_name(&patch)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice::VoiceContext;

    fn ctx() -> VoiceContext {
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
            clip_gains: [1.0; crate::clip::MAX_CLIPS],
            live_tone: 1.0,
            tone_lfo_amount: 0.0,
            tone_lfo_rate_hz: 5.0,
            tone_lfo_phase: 0.0,
            stereo_width: 0.0,
            morph: 0.0,
        }
    }

    #[test]
    fn dx7_tine_renders() {
        let mut dx = Dx7Synth::new();
        dx.note_on(0, 60, 100);
        let mut l = [0.0f32; 512];
        let mut r = [0.0f32; 512];
        dx.render_split_stereo(&mut l, &mut r, &mut [], ctx());
        let e: f32 = l.iter().chain(r.iter()).map(|x| x * x).sum();
        assert!(e > 1e-4, "energy {e}");
    }

    #[test]
    fn eg_byte_roundtrip() {
        let mut dx = Dx7Synth::new();
        dx.set_op_param(0, Dx7OpField::Rate1, 55);
        let base = op_base(0);
        assert_eq!(dx.patch[base + OP_R1], 55);
    }
}