/* SPDX-License-Identifier: GPL-3.0-only
 * Ported from Clipper FM-1 eng_strings.c (GPL-3.0-only)
 * Copyright (C) 2026 3dSam (Clipper)
 *
 * String-machine ensemble: divide-down 16'/8'/4' polyBLEP registers, three
 * chorus taps with slow+fast LFOs, then a 12 dB SVF. Algorithm matches
 * eng_strings.c; PiDI uses f32 and per-synth (not per-part) ensemble LFOs.
 */

#![allow(dead_code)]

use crate::osc::saw_polyblep;

use super::dsp::{phase_inc_f, soft_knee, tsvf_coef, tsvf_lp};
use super::synth::StringsVoiceState;

#[inline]
fn str_reg(phase: f32, inc: f32, shp: f32) -> f32 {
    let a = saw_polyblep(phase, inc);
    if shp <= 0.0 {
        return a;
    }
    let sq = (a - saw_polyblep(phase + 0.5, inc)) * 0.5;
    a + (sq - a) * shp
}

#[inline]
fn osc_sine(ph: f32) -> f32 {
    (ph * std::f32::consts::TAU).sin()
}

#[derive(Clone, Copy, Default)]
pub struct StringsLfoState {
    pub slow: f32,
    pub fast: f32,
}

/// Advance shared ensemble LFOs once per render call (Clipper strings_block).
pub fn strings_block(synth_lfo: &mut StringsLfoState, rate: u8, sample_rate: f32, n: usize) {
    let sr = sample_rate.max(8000.0);
    let k = 0.25 + (rate as f32 / 127.0) * 1.75; // ×0.25 .. ×2
    let slow = 0.6 * k / sr;
    let fast = 6.0 * k / sr;
    synth_lfo.slow = (synth_lfo.slow + slow * n as f32).rem_euclid(1.0);
    synth_lfo.fast = (synth_lfo.fast + fast * n as f32).rem_euclid(1.0);
}

pub fn strings_note_on(v: &mut StringsVoiceState, from_silence: bool) {
    if from_silence {
        v.ph = [0.0; 3];
        v.ic1 = 0.0;
        v.ic2 = 0.0;
    }
}

pub fn strings_render_block(
    v: &mut StringsVoiceState,
    lfo: &StringsLfoState,
    params: &[u8; 8],
    note: f32,
    sample_rate: f32,
    amp: f32,
    out: &mut [f32],
) {
    if amp <= 1e-6 {
        return;
    }
    let sr = sample_rate.max(8000.0);
    let g16 = params[0] as f32 / 127.0 * 0.35;
    let g8 = params[1] as f32 / 127.0 * 0.35;
    let g4 = params[2] as f32 / 127.0 * 0.35;
    let ens = params[3] as f32 / 127.0;
    let cut = params[4] as f32;
    let shp = params[6] as f32 / 127.0;
    let res = params[7] as f32;

    let cut_idx = cut + (note - 60.0) * 0.4;
    let coef = tsvf_coef(cut_idx, res, sr);
    let inc16 = phase_inc_f(note - 12.0, sr);

    // Per-tap pitch factors (constant over the block, matching Clipper)
    let mut tap_inc = [0.0f32; 3];
    for k in 0..3 {
        let s1 = osc_sine(lfo.slow + k as f32 / 3.0);
        let s2 = osc_sine(lfo.fast + k as f32 / 3.0);
        let cents = (s1 * 14.0 + s2 * 4.0) * ens;
        let factor = 1.0 + cents * 0.0005946;
        tap_inc[k] = (inc16 * factor).clamp(0.0, 0.49);
    }

    let mut ph = v.ph;
    let mut ic1 = v.ic1;
    let mut ic2 = v.ic2;
    let voice_gain = 0.28 * amp;
    let knee = 16000.0 / 32768.0;

    for sample in out.iter_mut() {
        let mut s = 0.0f32;
        for k in 0..3 {
            let inc = tap_inc[k];
            let p = ph[k];
            if g16 > 0.0 {
                s += str_reg(p, inc, shp) * g16;
            }
            if g8 > 0.0 {
                s += str_reg(p * 2.0, (inc * 2.0).min(0.49), shp) * g8;
            }
            if g4 > 0.0 {
                s += str_reg(p * 4.0, (inc * 4.0).min(0.49), shp) * g4;
            }
            ph[k] = (p + inc).rem_euclid(1.0);
        }
        let mut y = tsvf_lp(&coef, s * 0.5, &mut ic1, &mut ic2);
        if y.abs() > knee {
            y = soft_knee(y, knee);
        }
        *sample += y * 2.0 * voice_gain;
    }

    v.ph = ph;
    v.ic1 = ic1;
    v.ic2 = ic2;
}
