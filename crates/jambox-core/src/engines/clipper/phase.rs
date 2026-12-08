/* SPDX-License-Identifier: GPL-3.0-only
 * Ported from Clipper FM-1 eng_phase.c (GPL-3.0-only)
 * Copyright (C) 2026 Leo Kuroshita (@kurogedelic), Hügelton Instruments
 *
 * Phase-distortion oscillator (CrispyZebra / Casio CZ style). Fixed-point
 * Q15/Q32 math matches eng_phase.c.
 */

#![allow(dead_code)]

use super::q15::{
    clamp_i32, mulq15, osc_sine, pitch_inc, pitch_inc_host, q15_to_f32, sine_i, uni_turns, voice_fs,
};
use super::synth::PhaseVoiceState;

#[inline]
fn pd_cos(ph16: u32) -> i32 {
    // -cos, Q15, from the 16-bit PD phase
    -sine_i(((ph16 & 0xFFFF) << 16).wrapping_add(0x4000_0000))
}

#[derive(Clone, Copy, Default)]
struct PdBend {
    w: u32,
    x: u32,
    peak: u32,
    rez: u32,
    k0: u32,
    k1: u32,
}

#[inline]
fn pd_slope(span: u32, len: u32) -> u32 {
    (span << 16) / if len != 0 { len } else { 1 }
}

fn pd_setup(w: u32, dcw: u32) -> PdBend {
    let mut b = PdBend {
        w,
        ..PdBend::default()
    };
    let x;
    match w {
        0 => {
            // SAW
            x = 32768 + ((dcw * 32767) >> 16);
            b.k0 = pd_slope(32768, x);
            b.k1 = pd_slope(32767, 65535 - x);
        }
        1 => {
            // SQUARE
            x = 32768 - ((dcw * 31120) >> 16);
            b.k0 = pd_slope(32768, x);
            b.k1 = pd_slope(32767, x);
        }
        2 => {
            // PULSE
            x = 65535 - ((dcw * 63487) >> 16);
            b.k0 = pd_slope(65535, x);
        }
        3 => {
            // DOUBLE SINE
            x = 65535 - ((dcw * 49151) >> 16);
            b.k0 = pd_slope(65535, x);
            b.k1 = pd_slope(65535, 65535 - x);
        }
        4 => {
            // SAW-PULSE
            x = 65535 - ((dcw * 32767) >> 16);
            b.peak = (x * (32768 + ((dcw * 29491) >> 16))) >> 16;
            if b.peak == 0 {
                b.peak = 1;
            }
            b.k0 = pd_slope(32768, b.peak);
            b.k1 = pd_slope(32767, x - b.peak);
        }
        _ => {
            // RESONANCE
            x = 0;
            b.rez = (dcw * 44000) >> 16;
        }
    }
    b.x = x;
    b
}

fn pd_wave(b: &PdBend, ph: u32) -> i32 {
    let x = b.x;
    let pd = match b.w {
        0 => {
            if ph < x {
                (ph * b.k0) >> 16
            } else {
                32768 + (((ph - x) * b.k1) >> 16)
            }
        }
        1 => {
            if ph < x {
                (ph * b.k0) >> 16
            } else if ph < 32768 {
                32768
            } else if ph < 32768 + x {
                32768 + (((ph - 32768) * b.k1) >> 16)
            } else {
                65535
            }
        }
        2 => {
            if ph < x {
                (ph * b.k0) >> 16
            } else {
                65535
            }
        }
        3 => {
            if ph < x {
                (ph * b.k0) >> 16
            } else {
                ((ph - x) * b.k1) >> 16
            }
        }
        4 => {
            if ph >= x {
                65535
            } else if ph < b.peak {
                (ph * b.k0) >> 16
            } else {
                32768 + (((ph - b.peak) * b.k1) >> 16)
            }
        }
        _ => {
            let rp = (ph.wrapping_add(((ph * b.rez) >> 16).wrapping_mul(7))) & 0xFFFF;
            let core = (pd_cos(rp) * 5) >> 3;
            let mut win = if b.w == 5 {
                65535 - ph
            } else if b.w == 6 {
                if ph < 32768 {
                    ph << 1
                } else {
                    (65535 - ph) << 1
                }
            } else if ph < 16384 {
                ph << 2
            } else if ph > 49152 {
                (65535 - ph) << 2
            } else {
                65535
            };
            if win > 65535 {
                win = 65535;
            }
            return (core * win as i32) >> 16;
        }
    };
    pd_cos(pd)
}

pub fn phase_note_on(v: &mut PhaseVoiceState) {
    v.ph1 = 0;
    v.ph2 = 0;
    v.tg0 = 0;
    v.tg1 = 0;
}

/// Clipper 1.2 `phase_spread`.
pub fn phase_spread(v: &mut PhaseVoiceState, r: u32, pitch16: i32, dtn: i32) {
    v.ph0 = v.ph0.wrapping_add(r);
    v.ph1 = v.ph1.wrapping_add(uni_turns(r, pitch16, dtn * 16 / 100));
    v.ph2 = v.ph2.wrapping_add(r >> 1);
}

pub fn phase_render_block(
    v: &mut PhaseVoiceState,
    params: &[u8; 8],
    note: f32,
    sample_rate: f32,
    amp: f32,
    env_for_dcw: f32,
    out: &mut [f32],
) {
    if amp <= 1e-6 {
        return;
    }
    let host_sr = sample_rate.max(8000.0).round() as u32;
    let w1 = (params[0] as u32) & 7;
    let w2 = params[1] as u32;
    let det = params[4] as i32;
    let ring = params[5] != 0;
    let sub = params[6] as i32 * 200;
    let line2 = det != 0 || params[5] != 0;

    // depth = (DCW<<8) + cutoff_mod + mulq15(env, ENV*256); PiDI: cutoff_mod=0, env from ADSR.
    let env_q15 = (env_for_dcw.clamp(0.0, 1.0) * 32767.0).round() as i32;
    let mut depth = (params[2] as i32) << 8;
    depth += mulq15(env_q15, params[3] as i32 * 256);
    depth = clamp_i32(depth, 0, 127 << 8);
    let mut dcw = (depth as u32) * 65535 / (127 << 8);
    dcw = (dcw * 56000) >> 16;

    let pitch16 = (note * 16.0).round() as i32;
    let note_u = note.round().clamp(0.0, 127.0) as u32;
    let inc = pitch_inc_host(note_u * 16, host_sr);
    let d16 = det * 16 / 100;
    let rem = det * 16 - d16 * 100;
    let mut inc2 = pitch_inc_host(clamp_i32(pitch16 + d16, 0, 2047) as u32, host_sr);
    // Clipper: inc2 += (inc2 >> 12) * (rem * 2367 / 16000) at FS=44100; scale rem term for host SR.
    let base_inc2 = pitch_inc(clamp_i32(pitch16 + d16, 0, 2047) as u32);
    let rem_add = ((base_inc2 >> 12) as i32) * (rem * 2367 / 16000);
    let rem_host = if host_sr == 0 {
        rem_add
    } else {
        (rem_add as i64 * super::tables::CLIPPER_FS as i64 / host_sr as i64) as i32
    };
    inc2 = (inc2 as i64 + rem_host as i64).max(0) as u32;

    let b1 = pd_setup(w1, dcw);
    let b2 = pd_setup(if w2 != 0 { w2 - 1 } else { w1 }, dcw);

    let amp_q = (amp * 32767.0).round().clamp(0.0, 32767.0) as i32;
    let mut ph0 = v.ph0;
    let mut ph1 = v.ph1;
    let mut ph2 = v.ph2;
    let mut tg0 = v.tg0;
    let mut tg1 = v.tg1;

    for sample in out.iter_mut() {
        let old = ph0;
        let mut s = pd_wave(if tg0 != 0 { &b2 } else { &b1 }, ph0 >> 16);
        ph0 = ph0.wrapping_add(inc);
        if ph0 < old {
            tg0 ^= 1;
        }
        if line2 {
            let old2 = ph1;
            let s2 = pd_wave(if tg1 != 0 { &b2 } else { &b1 }, ph1 >> 16);
            ph1 = ph1.wrapping_add(inc2);
            if ph1 < old2 {
                tg1 ^= 1;
            }
            s = if ring {
                mulq15(s, s2)
            } else {
                (s + s2) >> 1
            };
        }
        if sub != 0 {
            ph2 = ph2.wrapping_add(inc >> 1);
            s += mulq15(osc_sine(ph2), sub);
        }
        let o = mulq15(mulq15(s, amp_q), voice_fs()) << 1;
        *sample += q15_to_f32(o);
    }

    v.ph0 = ph0;
    v.ph1 = ph1;
    v.ph2 = ph2;
    v.tg0 = tg0;
    v.tg1 = tg1;
}

pub const PHASE_PRESETS: &[(&str, [u8; 8])] = &[
    ("CZ BASS", [5, 0, 36, 70, 0, 0, 72, 0]),
    ("SOFT KEYS", [3, 0, 40, 70, 0, 0, 0, 0]),
    ("CZ STRING", [0, 4, 50, 40, 12, 0, 0, 0]),
    ("RESO PLUCK", [5, 0, 60, 60, 0, 0, 0, 0]),
    ("CZ BRASS", [0, 0, 30, 90, 0, 0, 0, 0]),
    ("CZ LEAD", [0, 0, 70, 60, 6, 0, 0, 0]),
    ("CZ PAD", [1, 4, 45, 30, 14, 0, 0, 0]),
    ("CZ RESO", [6, 0, 80, 90, 0, 0, 0, 0]),
    ("CZ SYNBASS", [1, 0, 50, 80, 0, 0, 60, 0]),
    ("CZ ORGAN", [3, 3, 30, 0, 0, 0, 30, 0]),
    ("CZ BELLS", [6, 0, 70, 90, 8, 1, 0, 0]),
    ("CZ SWEEP", [7, 0, 90, 100, 6, 0, 0, 0]),
    ("CZ CHOIR", [3, 4, 40, 40, 10, 0, 0, 0]),
    ("CZ PLUCK", [0, 0, 70, 90, 0, 0, 0, 0]),
    ("CZ SOLO", [5, 0, 60, 60, 6, 0, 0, 0]),
    ("CZ EPIANO", [3, 0, 55, 70, 0, 0, 0, 0]),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pd_cos_quarter() {
        // ph16=0 → -cos(π/2 phase offset via +0x40000000) → -sin(0) wait:
        // sine_i(0x40000000) = cos(0) = 32767; pd_cos = -32767
        assert_eq!(pd_cos(0), -32767);
    }

    #[test]
    fn pd_setup_saw_zero_dcw() {
        let b = pd_setup(0, 0);
        assert_eq!(b.x, 32768);
        assert_eq!(b.k0, pd_slope(32768, 32768));
    }

    #[test]
    fn phase_spread_moves_all() {
        let mut v = PhaseVoiceState::default();
        phase_spread(&mut v, 0x1000_0000, 60 * 16, 10);
        assert_ne!(v.ph0, 0);
        assert_ne!(v.ph2, 0);
    }
}
