/* SPDX-License-Identifier: GPL-3.0-only
 * Ported from Clipper FM-1 eng_analog.c (GPL-3.0-only)
 * Copyright (C) 2026 Leo Kuroshita (@kurogedelic), Hügelton Instruments
 *
 * Two band-limited oscillators (saw / square / tri / sine / PWM), noise,
 * drive, and a trapezoidal low-pass. Algorithm matches eng_analog.c; PiDI
 * uses f32 and defaults the filter model to SVF (Clipper groovebox path).
 */

#![allow(dead_code)]

use crate::osc::{poly_blep, pulse_polyblep, saw_polyblep};

use super::dsp::{noise32, soft_knee, softclip, tsvf_coef, tsvf_lp, phase_inc_f};
use super::synth::AnalogVoiceState;

const WAVE_SAW: u8 = 0;
const WAVE_SQR: u8 = 1;
const WAVE_TRI: u8 = 2;
const WAVE_SIN: u8 = 3;
const WAVE_PWM: u8 = 4;

#[inline]
fn osc_tri_bl(phase: f32, inc: f32) -> f32 {
    // Naive triangle + polyBLAMP-ish corner soften via polyBLEP on slope flips
    let p = phase - phase.floor();
    let naive = if p < 0.5 {
        4.0 * p - 1.0
    } else {
        3.0 - 4.0 * p
    };
    // Approximate band-limit with BLEP at corners
    let d = (4.0 * inc).min(2.0);
    naive + d * poly_blep(p, inc) - d * poly_blep((p + 0.5) % 1.0, inc)
}

#[inline]
fn osc_sine(phase: f32) -> f32 {
    (phase * std::f32::consts::TAU).sin()
}

pub fn analog_note_on(v: &mut AnalogVoiceState, from_silence: bool) {
    if from_silence {
        v.ph0 = 0.0;
    }
    v.ph1 = v.ph0 + 0.25;
    v.ic1 = 0.0;
    v.ic2 = 0.0;
    if v.rng == 0 {
        v.rng = 0x0123_4567;
    }
}

pub fn analog_render_block(
    v: &mut AnalogVoiceState,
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
    let wave = params[0].min(4);
    let det_cents = params[1] as f32; // 0..127 cents-ish (Clipper DTN)
    let mix = params[2] as f32 / 127.0;
    let noise_amt = params[3] as f32 / 127.0;
    let cut = params[4] as f32;
    let res = params[5] as f32;
    let drive = params[6] as f32 / 127.0;
    let ktr = params[7] as f32 / 127.0;

    let cut_idx = cut + ((note - 60.0) * ktr * (16.0 / 16.0));
    let coef = tsvf_coef(cut_idx, res, sr);

    let inc1 = phase_inc_f(note, sr);
    let det_semis = det_cents / 100.0;
    let mut inc2 = phase_inc_f(note + det_semis, sr);
    if params[1] == 0 {
        inc2 = inc1;
    }
    // PWM width; Clipper modulates from m->shape (default 50%)
    let pw = 0.5;

    let m2 = mix;
    let m1 = 1.0 - m2;
    let nz = noise_amt * 0.6;
    let dw = drive;
    let dg = 1.0 + drive * 3.0;

    let mut ph0 = v.ph0;
    let mut ph1 = v.ph1;
    let mut ic1 = v.ic1;
    let mut ic2 = v.ic2;
    let mut rng = v.rng;
    let voice_gain = 0.30 * amp;

    for sample in out.iter_mut() {
        let (a, b) = match wave {
            WAVE_SQR => (
                pulse_polyblep(ph0, inc1, 0.5),
                if m2 > 0.0 {
                    pulse_polyblep(ph1, inc2, 0.5)
                } else {
                    0.0
                },
            ),
            WAVE_TRI => (
                osc_tri_bl(ph0, inc1),
                if m2 > 0.0 {
                    osc_tri_bl(ph1, inc2)
                } else {
                    0.0
                },
            ),
            WAVE_SIN => (
                osc_sine(ph0),
                if m2 > 0.0 { osc_sine(ph1) } else { 0.0 },
            ),
            WAVE_PWM => (
                pulse_polyblep(ph0, inc1, pw),
                if m2 > 0.0 {
                    pulse_polyblep(ph1, inc2, pw)
                } else {
                    0.0
                },
            ),
            _ => (
                saw_polyblep(ph0, inc1),
                if m2 > 0.0 {
                    saw_polyblep(ph1, inc2)
                } else {
                    0.0
                },
            ),
        };
        ph0 += inc1;
        ph1 += inc2;
        if ph0 >= 1.0 {
            ph0 -= 1.0;
        }
        if ph1 >= 1.0 {
            ph1 -= 1.0;
        }

        let mut s = if m2 > 0.0 { a * m1 + b * m2 } else { a };
        if nz > 0.0 {
            let r = noise32(&mut rng);
            let n = (r >> 17) as f32 / 16384.0 - 1.0;
            s += n * nz;
        }
        if drive > 0.0 {
            let driven = softclip(s * dg);
            s += (driven - s) * dw;
        }

        // SVF at half scale then soft knee (Clipper style)
        let mut y = tsvf_lp(&coef, s * 0.5, &mut ic1, &mut ic2);
        let a = y.abs();
        if a > (16000.0 / 32768.0) {
            let lim = 16000.0 / 32768.0;
            let shaped = lim + softclip((a - lim) * 2.0) * 0.5;
            y = if y < 0.0 { -shaped } else { shaped };
        }
        let mut out_s = y * 2.0;
        if out_s.abs() > 0.9 {
            out_s = soft_knee(out_s, 0.9);
        }
        *sample += out_s * voice_gain;
    }

    v.ph0 = ph0;
    v.ph1 = ph1;
    v.ic1 = ic1;
    v.ic2 = ic2;
    v.rng = rng;
}
