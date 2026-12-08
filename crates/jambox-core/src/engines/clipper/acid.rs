/* SPDX-License-Identifier: GPL-3.0-only
 * Ported from Clipper FM-1 eng_acid.c (GPL-3.0-only)
 * Copyright (C) 2026 3dSam (Clipper)
 *
 * TB-303-style bass: polyBLEP saw/square → four-pole ladder → HPF + drive.
 * Filter envelope + accent / sweep capacitor match eng_acid.c intent; PiDI
 * uses f32 (not Q15) and remains polyphonic (Clipper ACID is mono).
 */

#![allow(dead_code)]

use crate::osc::{pulse_polyblep, saw_polyblep};

use super::synth::AcidVoiceState;

#[inline]
fn softclip_f(x: f32) -> f32 {
    x.tanh()
}

#[inline]
fn cutoff_hz(index: f32) -> f32 {
    let t = index.clamp(0.0, 127.0) / 127.0;
    30.0 * (16000.0_f32 / 30.0).powf(t)
}

/// Per-block exponential decay factor approximating Clipper DECAY_K^32.
fn block_decay(idx: f32, block: usize, sample_rate: f32) -> f32 {
    // Clipper: 5 ms .. 4 s to -60 dB (~e^-6.9)
    let t = (idx.clamp(0.0, 127.0) / 127.0).clamp(0.0, 1.0);
    let ms = 5.0 * 800f32.powf(t);
    let samples = (ms / 1000.0) * sample_rate.max(8000.0);
    (-6.9 * block as f32 / samples.max(1.0)).exp()
}

/// Zero-delay feedback Moog-style ladder (f32 TPT approximation).
#[inline]
fn ladder_tick(x: f32, g: f32, k: f32, s: &mut [f32; 4]) -> f32 {
    let g = g.clamp(1e-5, 0.75);
    let g2 = g * g;
    let g4 = g2 * g2;
    let h = 1.0 - g;
    let inv = 1.0 / (1.0 + k * g4);

    let mut input = x.clamp(-4.0, 4.0);
    input += input * (k * 0.5); // passband compensation

    let mut ss = g * s[0] + s[1];
    ss = g * ss + s[2];
    ss = g * ss + s[3];
    ss *= h;

    let y = (g4 * input + ss) * inv;
    let mut u = input - k * y;
    u = softclip_f(u * 0.5) * 2.0; // tanh at input pair

    for stage in s.iter_mut() {
        let v = g * (u - *stage);
        let lp = v + *stage;
        *stage = lp + v;
        u = lp;
    }
    u
}

pub fn acid_note_on(v: &mut AcidVoiceState, velocity: u8, from_silence: bool) {
    let accent = velocity >= 120;
    if from_silence {
        v.ph = 0.0;
        v.ladder = [0.0; 4];
        v.hp = 0.0;
        v.sweep = 0.0;
    }
    v.fenv = 1.0;
    v.aenv = if accent { 1.0 } else { 0.0 };
    v.accent = accent;
    v.velocity = velocity;
}

pub fn acid_render_block(
    v: &mut AcidVoiceState,
    params: &[u8; 8],
    note: f32,
    sample_rate: f32,
    amp: f32,
    out: &mut [f32],
) {
    if amp <= 1e-6 {
        return;
    }
    let n = out.len();
    if n == 0 {
        return;
    }
    let sr = sample_rate.max(8000.0);
    let square = params[0] >= 1;
    let cut0 = params[1] as f32;
    let res0 = params[2] as f32;
    let env_amt = params[3] as f32 / 127.0;
    let dec = params[4] as f32;
    let acc_amt = params[5] as f32 / 127.0;
    let dist = params[6] as f32 / 127.0;
    let swp_amt = params[7] as f32 / 127.0;

    // Envelopes once per block (Clipper CTL-rate)
    let f_idx = if v.accent {
        60.0
    } else {
        50.0 + dec * 3.0 / 5.0
    };
    v.fenv *= block_decay(f_idx, n, sr);
    v.aenv *= block_decay(55.0, n, sr);
    // Sweep capacitor
    v.sweep += (v.aenv - v.sweep) * (1.0 / 16.0) - v.sweep * (1.0 / 512.0);
    v.sweep = v.sweep.clamp(0.0, 1.0);

    let accent_boost = if v.accent { acc_amt } else { 0.0 };
    let cut = cut0
        + v.fenv * env_amt * 127.0 * 0.7
        + v.aenv * accent_boost * 40.0
        + v.sweep * swp_amt * 40.0;
    let res = (res0 + v.aenv * params[5] as f32 * 0.15).clamp(0.0, 118.0);
    let fc = cutoff_hz(cut);
    // g ≈ tan(π fc / sr) / (1+…) style one-pole coef for ladder stages
    let g = (std::f32::consts::PI * fc.min(0.45 * sr) / sr).tan().clamp(1e-5, 0.75);
    let k = (res / 127.0) * 4.0;

    let hz = 440.0 * 2f32.powf((note - 69.0) / 12.0);
    let inc = (hz / sr).clamp(0.0, 0.49);
    let mut ph = v.ph;
    let mut ladder = v.ladder;
    let mut hp = v.hp;

    let gain = 1.0 + if v.accent { v.aenv * 0.25 + 0.25 } else { 0.0 };
    let voice_gain = 0.32 * amp * gain;
    let dg = 1.0 + dist * 3.0;

    for sample in out.iter_mut() {
        let osc = if square {
            // ~45% pulse like Clipper (0x73333333 / 2^32 ≈ 0.45)
            pulse_polyblep(ph, inc, 0.45)
        } else {
            saw_polyblep(ph, inc)
        };
        ph += inc;
        if ph >= 1.0 {
            ph -= 1.0;
        }

        let mut s = ladder_tick(osc, g, k, &mut ladder);
        hp += (s - hp) * (1.0 / 512.0); // ~14 Hz HPF
        s -= hp;
        if dist > 0.0 {
            let driven = softclip_f(s * dg);
            s += (driven - s) * dist;
        }
        *sample += s * voice_gain;
    }

    v.ph = ph;
    v.ladder = ladder;
    v.hp = hp;
}
