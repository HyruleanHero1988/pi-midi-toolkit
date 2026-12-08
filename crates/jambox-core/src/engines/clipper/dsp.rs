/* SPDX-License-Identifier: GPL-3.0-only
 * Shared Clipper DSP helpers ported for PiDI (from dsp.c / engines.c).
 * Copyright (C) 2026 Leo Kuroshita (@kurogedelic), Hügelton Instruments
 *
 * Legacy f32 helpers for engines not yet migrated to `q15` / `tables`.
 * New / fidelity-fixed engines must use `q15` (Clipper Q15/Q32 math).
 */

#![allow(dead_code)]

#[inline]
pub fn softclip(x: f32) -> f32 {
    x.tanh()
}

#[inline]
pub fn soft_knee(y: f32, k: f32) -> f32 {
    let a = y.abs();
    if a <= k {
        return y;
    }
    let a = k + softclip((a - k) * 2.0) * 0.5;
    if y < 0.0 {
        -a
    } else {
        a
    }
}

#[inline]
pub fn noise32(st: &mut i32) -> u32 {
    let mut s = *st as u32;
    s ^= s << 13;
    s ^= s >> 17;
    s ^= s << 5;
    *st = s as i32;
    s
}

/// Clipper cutoff index 0..127 → Hz (30 .. 16 kHz exponential @ table intent).
#[inline]
pub fn cutoff_hz(index: f32) -> f32 {
    let t = index.clamp(0.0, 127.0) / 127.0;
    30.0 * (16000.0_f32 / 30.0).powf(t)
}

/// Trapezoidal SVF g = tan(π fc / sr).
#[inline]
pub fn svf_g(cut_index: f32, sample_rate: f32) -> f32 {
    let sr = sample_rate.max(8000.0);
    let fc = cutoff_hz(cut_index).min(0.45 * sr);
    (std::f32::consts::PI * fc / sr).tan()
}

#[derive(Clone, Copy, Default)]
pub struct TsvfCoef {
    pub a1: f32,
    pub a2: f32,
    pub a3: f32,
}

#[inline]
pub fn tsvf_coef(cut_index: f32, reso: f32, sample_rate: f32) -> TsvfCoef {
    let g = svf_g(cut_index, sample_rate);
    // damping 2.0 .. ~0.15
    let k = (2.0 - reso * (7600.0 / 127.0) / 4096.0).max(0.15);
    let a1 = 1.0 / (1.0 + g * (g + k));
    let a2 = a1 * g;
    let a3 = a2 * g;
    TsvfCoef { a1, a2, a3 }
}

#[inline]
pub fn tsvf_lp(c: &TsvfCoef, input: f32, ic1: &mut f32, ic2: &mut f32) -> f32 {
    let v3 = input - *ic2;
    let v1 = c.a1 * *ic1 + c.a2 * v3;
    let v2 = *ic2 + c.a2 * *ic1 + c.a3 * v3;
    *ic1 = (2.0 * v1 - *ic1).clamp(-5.0, 5.0);
    *ic2 = (2.0 * v2 - *ic2).clamp(-5.0, 5.0);
    v2
}

/// Zero-delay feedback Moog-style ladder (f32 TPT approximation).
#[inline]
pub fn ladder_tick(x: f32, g: f32, k: f32, s: &mut [f32; 4]) -> f32 {
    let g = g.clamp(1e-5, 0.75);
    let g2 = g * g;
    let g4 = g2 * g2;
    let h = 1.0 - g;
    let inv = 1.0 / (1.0 + k * g4);

    let mut input = x.clamp(-4.0, 4.0);
    input += input * (k * 0.5);

    let mut ss = g * s[0] + s[1];
    ss = g * ss + s[2];
    ss = g * ss + s[3];
    ss *= h;

    let y = (g4 * input + ss) * inv;
    let mut u = input - k * y;
    u = softclip(u * 0.5) * 2.0;

    for stage in s.iter_mut() {
        let v = g * (u - *stage);
        let lp = v + *stage;
        *stage = lp + v;
        u = lp;
    }
    u
}

#[inline]
pub fn midi_hz(note: f32) -> f32 {
    440.0 * 2f32.powf((note - 69.0) / 12.0)
}

#[inline]
pub fn phase_inc_f(note: f32, sample_rate: f32) -> f32 {
    (midi_hz(note) / sample_rate.max(8000.0)).clamp(0.0, 0.49)
}
