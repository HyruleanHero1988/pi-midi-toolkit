/* SPDX-License-Identifier: GPL-3.0-only
 * Ported from Clipper FM-1 eng_juno.c (GPL-3.0-only)
 * Copyright (C) 2026 3dSam (Clipper)
 *
 * Juno-style poly: band-limited DCO (saw/pulse/both) + sub + noise,
 * 4-position HPF, 24 dB Zavalishin ladder. CHOR is FX-side in Clipper.
 */

#![allow(dead_code)]

use super::q15::{
    clamp_i32, ladder_coef, ladder_tick, mulq15, osc_pulse, osc_saw, pitch_inc_host, q15_to_f32,
    softclip, voice_fs, CLIPPER_CTL,
};
use super::synth::JunoVoiceState;

const JW_SAW: u8 = 0;
const JW_PLS: u8 = 1;
const JW_SP: u8 = 2;

pub fn juno_note_on(v: &mut JunoVoiceState, note: u8, from_silence: bool) {
    if from_silence {
        v.ladder = [0; 4];
        v.hp = 0;
        v.bb = 0;
        if v.nz == 0 {
            v.nz = 0x2545_F491u32.wrapping_add((note as u32).wrapping_mul(0x9E37_79B9));
        }
    }
}

pub fn juno_spread(v: &mut JunoVoiceState, r: u32) {
    v.ph[0] = v.ph[0].wrapping_add(r);
    v.ph[1] = v.ph[1].wrapping_add(r >> 1);
    v.nz ^= r;
}

pub fn juno_render_block(
    v: &mut JunoVoiceState,
    params: &[u8; 8],
    note: f32,
    sample_rate: f32,
    amp: f32,
    out: &mut [f32],
) {
    if amp <= 1e-6 {
        return;
    }
    let host_sr = sample_rate.max(8000.0).round() as u32;
    let n = out.len().min(CLIPPER_CTL as usize);
    let pitch16 = (note.round() as i32 * 16).clamp(0, 2047);
    let inc = pitch_inc_host(pitch16 as u32, host_sr);
    let incs = inc >> 1;
    let wave = (params[0] as u32).min(2);
    let hpf = (params[4] as u32).min(3);
    let w = clamp_i32((params[1] as i32) * 256, 0, 127 * 256);
    let pw = 0x8000_0000u32.wrapping_sub((w as u32).wrapping_mul(59_000));
    let sub = params[2] as i32 * 200;
    let nois = params[3] as i32 * 160;
    let cut = clamp_i32(
        ((params[5] as i32) << 8) + ((pitch16 - 60 * 16) << 3),
        0,
        127 << 8,
    );
    let lad = ladder_coef(cut, params[6] as i32);
    let mut ph = v.ph[0];
    let mut phs = v.ph[1];
    let mut nz = v.nz;
    let mut ls = v.ladder;
    let mut hp = v.hp;
    let mut bb = v.bb;
    let amp_q = (amp * 32767.0).round().clamp(0.0, 32767.0) as i32;

    for i in 0..n {
        let mut s = if wave == JW_SAW as u32 {
            osc_saw(ph, inc)
        } else if wave == JW_PLS as u32 {
            osc_pulse(ph, inc, pw)
        } else {
            (osc_saw(ph, inc) + osc_pulse(ph, inc, pw)) * 5 >> 3
        };
        if sub != 0 {
            s += mulq15(osc_pulse(phs, incs, 0x8000_0000), sub);
        }
        if nois != 0 {
            nz = nz.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            s += mulq15((nz >> 16) as i32 - 32768, nois);
        }
        ph = ph.wrapping_add(inc);
        phs = phs.wrapping_add(incs);
        s = s * 5 >> 3;
        if hpf != 1 {
            if hpf == 0 {
                bb += ((s - bb) * 560) >> 15;
                s += bb >> 1;
            } else {
                let coef = if hpf == 2 { 1120 } else { 3360 };
                hp += ((s - hp) * coef) >> 15;
                s -= hp;
            }
        }
        let mut y = ladder_tick(&lad, s, &mut ls) >> 1;
        let mut a = if y < 0 { -y } else { y };
        if a > 16000 {
            a = 16000 + (softclip((a - 16000) * 2) >> 1);
            y = if y < 0 { -a } else { a };
        }
        let o = mulq15(mulq15(y << 1, amp_q), voice_fs()) << 1;
        out[i] += q15_to_f32(o);
    }
    v.ph[0] = ph;
    v.ph[1] = phs;
    v.nz = nz;
    v.ladder = ls;
    v.hp = hp;
    v.bb = bb;
    let _ = JW_SP;
}

pub const JUNO_PRESETS: &[(&str, [u8; 8])] = &[
    ("JUNO 106 PAD", [2, 40, 40, 0, 1, 88, 20, 1]),
    ("JUNO BRASS", [0, 0, 30, 0, 1, 62, 30, 0]),
    ("JUNO BASS", [1, 50, 110, 0, 0, 58, 40, 0]),
    ("POLY KEYS", [2, 30, 20, 0, 1, 70, 24, 1]),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ladder_coef_nonzero() {
        let c = ladder_coef(80 << 8, 40);
        assert!(c.g > 0 && c.g4 > 0 && c.inv > 0);
    }

    #[test]
    fn juno_spread_moves_phases() {
        let mut v = JunoVoiceState::default();
        juno_note_on(&mut v, 60, true);
        let p0 = v.ph[0];
        juno_spread(&mut v, 0x1000_0000);
        assert_ne!(v.ph[0], p0);
    }
}
