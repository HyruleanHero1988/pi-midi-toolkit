/* SPDX-License-Identifier: GPL-3.0-only
 * Ported from Clipper FM-1 eng_acid.c (GPL-3.0-only)
 * Copyright (C) 2026 3dSam (Clipper)
 *
 * TB-303-style bass: polyBLEP saw/square → four-pole ladder → HPF + drive.
 * Fixed-point Q15/Q32 math matches eng_acid.c (Clipper 0.2).
 * Mono/poly flag mirrors FM (`acid_mono`, default mono). Mono = Clipper
 * LEGATO/glide stack in `ClipperSynth`; poly = per-voice ladder/env/accent.
 * Accent is live vel>=120.
 */

#![allow(dead_code)]

use super::q15::{
    acid_block_k, clamp_i32, hy_saw, ladder_coef, ladder_tick, mulq15, pitch_inc_host, q15_to_f32,
    softclip, voice_fs, CLIPPER_CTL,
};
use super::synth::AcidVoiceState;

pub fn acid_note_on(v: &mut AcidVoiceState, velocity: u8, from_silence: bool) {
    let accent = velocity >= 120;
    if from_silence {
        v.ph = 0;
        v.ladder = [0; 4];
        v.hp = 0;
        v.sweep = 0;
    }
    v.fenv = 32767;
    v.aenv = if accent { 32767 } else { 0 };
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
    if amp <= 1e-6 || out.is_empty() {
        return;
    }
    let host_sr = sample_rate.max(8000.0).round() as u32;
    let sq = params[0] >= 1;
    let dist = params[6] as i32;
    let dg = 32768 + dist * 1024;
    let dw = dist * 258;
    // eng_acid.c: accent from live velocity each block, not only note_on latch.
    let accent = v.velocity >= 120;
    let acc_amt = if accent {
        params[5] as i32 * 258
    } else {
        0
    };

    let pitch16 = (note * 16.0).round() as i32;
    let inc = pitch_inc_host(clamp_i32(pitch16, 0, 2047) as u32, host_sr);
    let amp_q = (amp * 32767.0).round().clamp(0.0, 32767.0) as i32;

    let mut ph = v.ph;
    let mut ls = v.ladder;
    let mut fenv = v.fenv;
    let mut aenv = v.aenv;
    let mut swp = v.sweep;
    let mut hp = v.hp;
    // Envelope / coef refresh every Clipper CTL samples (eng_acid.c block rate).
    let refresh = |fenv: &mut i32, aenv: &mut i32, swp: &mut i32| -> (super::q15::LadderCoef, i32) {
        let f_idx = if accent {
            60u32
        } else {
            50 + (params[4] as u32) * 3 / 5
        };
        *fenv = ((*fenv as i64 * acid_block_k(f_idx) as i64) >> 16) as i32;
        *aenv = ((*aenv as i64 * acid_block_k(55) as i64) >> 16) as i32;
        *swp += ((*aenv - *swp) >> 4) - (*swp >> 9);
        *swp = clamp_i32(*swp, 0, 32767);
        let cut = ((params[1] as i32) << 8)
            + ((*fenv * params[3] as i32) >> 8)
            + ((*aenv * (acc_amt >> 7)) >> 10)
            + ((*swp * params[7] as i32) >> 9);
        let res = clamp_i32(params[2] as i32 + ((*aenv * params[5] as i32) >> 17), 0, 118);
        let gain = 32767 + if accent { (*aenv >> 2) + 8192 } else { 0 };
        (ladder_coef(cut, res), gain)
    };

    let (mut lad, mut gain) = refresh(&mut fenv, &mut aenv, &mut swp);
    let mut ctl_left = CLIPPER_CTL as usize;

    for sample in out.iter_mut() {
        if ctl_left == 0 {
            (lad, gain) = refresh(&mut fenv, &mut aenv, &mut swp);
            ctl_left = CLIPPER_CTL as usize;
        }
        ctl_left -= 1;

        let mut s = if sq {
            (hy_saw(ph, inc) - hy_saw(ph.wrapping_add(0x7333_3333), inc)) >> 1
        } else {
            hy_saw(ph, inc)
        };
        ph = ph.wrapping_add(inc);
        s = ladder_tick(&lad, s, &mut ls);
        hp += (s - hp) >> 9;
        s -= hp;
        if dist != 0 {
            s += mulq15(
                softclip(((s >> 2) * (dg >> 2)) >> 11) - s,
                dw,
            );
        }
        let o = mulq15(mulq15(mulq15(s, gain), amp_q), voice_fs()) << 1;
        *sample += q15_to_f32(o);
    }

    v.ph = ph;
    v.ladder = ls;
    v.fenv = fenv;
    v.aenv = aenv;
    v.sweep = swp;
    v.hp = hp;
}

/// Clipper factory presets (edit params only).
pub const ACID_PRESETS: &[(&str, [u8; 8])] = &[
    ("ACID LINE", [0, 30, 100, 70, 60, 90, 20, 60]),
    ("SQUELCH", [0, 24, 115, 90, 50, 127, 50, 100]),
    ("SQR ACID", [1, 34, 95, 60, 70, 80, 30, 50]),
    ("DEEP 303", [0, 20, 70, 40, 90, 60, 10, 30]),
    ("RUBBER", [0, 40, 80, 50, 40, 70, 0, 40]),
    ("DIST ACID", [0, 28, 108, 80, 55, 110, 110, 90]),
    ("ACID LEAD", [0, 50, 90, 60, 70, 70, 40, 60]),
    ("BUBBLE", [1, 44, 112, 40, 30, 100, 0, 80]),
    ("ACID HOUSE", [0, 36, 104, 64, 56, 100, 30, 70]),
    ("SQR SQUELCH", [1, 26, 118, 90, 46, 127, 40, 110]),
    ("SOFT 303", [0, 40, 60, 40, 80, 50, 0, 30]),
    ("ACID ARP", [0, 40, 100, 70, 50, 90, 20, 60]),
    ("SLIDE BASS", [0, 30, 90, 50, 70, 70, 10, 40]),
    ("FUZZ ACID", [0, 32, 110, 80, 50, 110, 127, 90]),
    ("LOW 303", [0, 18, 80, 50, 80, 60, 20, 40]),
    ("SQR LEAD", [1, 56, 80, 50, 70, 60, 30, 40]),
];

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::q15::{acid_block_k, ladder_coef, ladder_tick};

    #[test]
    fn acid_block_k_monotonic() {
        let a = acid_block_k(0);
        let b = acid_block_k(64);
        let c = acid_block_k(127);
        assert!(a < b && b < c);
        assert!(c < 65536);
    }

    #[test]
    fn ladder_tick_finite() {
        let c = ladder_coef(40 << 8, 100);
        let mut s = [0i32; 4];
        let y = ladder_tick(&c, 10000, &mut s);
        assert!(y.abs() < 200_000);
    }

    #[test]
    fn acid_render_nonzero() {
        let mut v = AcidVoiceState::default();
        acid_note_on(&mut v, 127, true);
        let mut out = [0.0f32; 64];
        acid_render_block(
            &mut v,
            &[0, 30, 100, 70, 60, 90, 20, 60],
            36.0,
            44100.0,
            1.0,
            &mut out,
        );
        assert!(out.iter().any(|s| s.abs() > 1e-6));
    }

    #[test]
    fn accent_restarts_aenv() {
        let mut v = AcidVoiceState::default();
        acid_note_on(&mut v, 100, true);
        assert_eq!(v.aenv, 0);
        acid_note_on(&mut v, 127, false);
        assert_eq!(v.aenv, 32767);
        assert!(v.accent);
        assert_eq!(v.velocity, 127);
    }

    #[test]
    fn live_accent_follows_velocity() {
        let mut v = AcidVoiceState::default();
        acid_note_on(&mut v, 100, true);
        assert_eq!(v.aenv, 0);
        v.velocity = 127; // mid-phrase accent (legato vel raise)
        let mut out = [0.0f32; 32];
        acid_render_block(
            &mut v,
            &[0, 30, 100, 70, 60, 90, 20, 60],
            36.0,
            44100.0,
            1.0,
            &mut out,
        );
        assert!(out.iter().any(|s| s.abs() > 1e-6));
    }
}
