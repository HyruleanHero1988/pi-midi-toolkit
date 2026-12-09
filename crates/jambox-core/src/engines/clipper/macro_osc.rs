/* SPDX-License-Identifier: GPL-3.0-only
 * Ported from Clipper FM-1 eng_macro.c (GPL-3.0-only)
 * Copyright (C) 2026 3dSam (Clipper)
 *
 * Plaits-inspired macro osc: CHORD / SWARM / ADDTV / SPEECH + LPG. Fixed-point Q15/Q32.
 */

#![allow(dead_code)]

use super::q15::{
    acid_block_k, clamp_i32, hsvf_coef_q, hsvf_run_q, hy_damp, hy_saw, mulq15, noise32, osc_sine,
    pitch_inc_host, q15_to_f32, soft_knee, tsvf_coef_q_sr, tsvf_lp_q, voice_fs, CLIPPER_CTL,
};
use super::strings::str_reg;
use super::synth::{MacroSharedState, MacroVoiceState};

static MAC_CHORD: [[i8; 4]; 11] = [
    [0, 12, -12, 24],
    [0, 7, 12, 19],
    [0, 5, 7, 12],
    [0, 3, 7, 12],
    [0, 3, 7, 10],
    [0, 3, 10, 14],
    [0, 3, 10, 17],
    [0, 4, 9, 14],
    [0, 4, 11, 14],
    [0, 4, 7, 11],
    [0, 4, 7, 12],
];

static MAC_SEMI: [u32; 49] = [
    32768, 34716, 36781, 38968, 41285, 43740, 46341, 49097, 52016, 55109, 58386, 61858, 65536,
    69433, 73562, 77936, 82570, 87480, 92682, 98193, 104032, 110218, 116772, 123715, 131072,
    138866, 147123, 155872, 165140, 174960, 185364, 196386, 208064, 220436, 233544, 247431,
    262144, 277732, 294247, 311744, 330281, 349920, 370728, 392772, 416128, 440872, 467088,
    494862, 524288,
];

const VA: u8 = 0;
const VE: u8 = 1;
const VI: u8 = 2;
const VO: u8 = 3;
const VU: u8 = 4;
const VW: u8 = 5;
const VY: u8 = 6;
const VM: u8 = 7;

static MAC_VOWEL: [[u16; 3]; 8] = [
    [16527, 18602, 22775],
    [14869, 21313, 22859],
    [11377, 22446, 23862],
    [15246, 17253, 22711],
    [11922, 17435, 22332],
    [11922, 15926, 22239],
    [10978, 22239, 23845],
    [10978, 18156, 22689],
];

static MAC_WORD: [[u8; 6]; 8] = [
    [2, VA, VI, 0, 0, 0],
    [2, VA, VU, 0, 0, 0],
    [2, VO, VI, 0, 0, 0],
    [2, VU, VA, 0, 0, 0],
    [3, VW, VA, VU, 0, 0],
    [3, VY, VE, VA, 0, 0],
    [5, VA, VE, VI, VO, VU],
    [4, VM, VA, VM, VA, 0],
];

#[inline]
fn mac_ph_get(v: &MacroVoiceState, k: u32) -> u32 {
    if k < 3 {
        v.ph[k as usize]
    } else {
        v.s[(k - 1) as usize] as u32
    }
}

#[inline]
fn mac_ph_set(v: &mut MacroVoiceState, k: u32, ph: u32) {
    if k < 3 {
        v.ph[k as usize] = ph;
    } else {
        v.s[(k - 1) as usize] = ph as i32;
    }
}

#[inline]
fn mac_inc(inc: u32, semi: i32) -> u32 {
    let idx = (clamp_i32(semi, -12, 36) + 12) as usize;
    ((inc as u64 * MAC_SEMI[idx] as u64) >> 16) as u32
}

pub fn macro_block(shared: &mut MacroSharedState) {
    shared.tick = shared.tick.wrapping_add(1);
}

pub fn macro_note_on(v: &mut MacroVoiceState, model: u8, from_silence: bool) {
    if model % 4 == 3 {
        v.s[6] = 0;
        if from_silence {
            for k in 0..6 {
                v.s[k] = 0;
            }
        }
    } else if from_silence {
        for k in 0..3u32 {
            v.ph[k as usize] = k.wrapping_mul(0x2E8B_A2E9);
        }
        for k in 2..7u32 {
            v.s[k as usize] = k.wrapping_mul(0x1D89_D89D) as i32;
        }
        v.s[0] = 0;
        v.s[1] = 0;
    }
    v.s[7] = 32767;
}

pub fn macro_spread(v: &mut MacroVoiceState, params: &[u8; 8], r: u32) {
    match (params[0] as u32) % 4 {
        0 => {
            let c = &MAC_CHORD[(params[1] as usize * 11 / 128).min(10)];
            let inv = params[2] as i32 * 5 / 128;
            for j in 0..4u32 {
                let semi = c[j as usize] as i32 + if (j as i32) < inv { 12 } else { 0 };
                let add = ((r as u64
                    * MAC_SEMI[(clamp_i32(semi, -12, 36) + 12) as usize] as u64)
                    >> 16) as u32;
                mac_ph_set(v, j, mac_ph_get(v, j).wrapping_add(add));
            }
        }
        1 => {
            for j in 0..8u32 {
                mac_ph_set(v, j, mac_ph_get(v, j).wrapping_add(r));
            }
        }
        _ => {
            v.ph[0] = v.ph[0].wrapping_add(r);
        }
    }
}

fn mac_chord(v: &mut MacroVoiceState, acc: &mut [i32], n: usize, inc: u32, harm: i32, timb: i32, morph: i32) {
    let c = &MAC_CHORD[(harm * 11 / 128).clamp(0, 10) as usize];
    let inv = timb * 5 / 128;
    let x = morph * 258;
    for j in 0..4u32 {
        let mut ph = mac_ph_get(v, j);
        let inn = mac_inc(inc, c[j as usize] as i32 + if (j as i32) < inv { 12 } else { 0 });
        if inn > 0x7000_0000 {
            continue;
        }
        for i in 0..n {
            acc[i] += mulq15(str_reg(ph, inn, x), 10923);
            ph = ph.wrapping_add(inn);
        }
        mac_ph_set(v, j, ph);
    }
}

fn mac_swarm(
    v: &mut MacroVoiceState,
    acc: &mut [i32],
    n: usize,
    inc: u32,
    tick: u32,
    harm: i32,
    timb: i32,
    morph: i32,
) {
    let x = morph * 258;
    for j in 0..8u32 {
        let base = (2 * j as i32 - 7) * harm * 100 / (7 * 127);
        let dr = (osc_sine(tick.wrapping_mul(300_000u32.wrapping_add(j.wrapping_mul(97_001)))
            .wrapping_add(j.wrapping_mul(0x2468_ACE1)))
            * timb)
            >> 16;
        let fq = (base + (dr * harm) / 127) * 38;
        let mut ph = mac_ph_get(v, j);
        let inn = inc.wrapping_add((((inc as i32 as i64) * (fq as i64)) >> 16) as u32);
        for i in 0..n {
            let a = hy_saw(ph, inn);
            let s = if x != 0 {
                a + mulq15(osc_sine(ph) - a, x)
            } else {
                a
            };
            acc[i] += mulq15(s, 7000);
            ph = ph.wrapping_add(inn);
        }
        mac_ph_set(v, j, ph);
    }
}

fn mac_additive(v: &mut MacroVoiceState, acc: &mut [i32], n: usize, inc: u32, harm: i32, timb: i32, morph: i32) {
    let mut a = [0i32; 16];
    let c = 256 + harm * 15 * 256 / 127;
    let w = 154 + timb * 6 * 256 / 127;
    let mut sum = 0i32;
    for h in 1..=16u32 {
        let d = (((h as i32) << 8) - c) * 256 / w;
        let mut ah = (2_147_418_112u32 / (65536u32.wrapping_add((d * d) as u32))) as i32;
        if h > 1 {
            let odd = clamp_i32(2 * (127 - morph) * 129, 0, 32767);
            let even = clamp_i32(2 * morph * 129, 0, 32767);
            ah = mulq15(ah, if h & 1 != 0 { odd } else { even });
        }
        if inc != 0 && h > 0x7333_3333u32 / inc {
            ah = 0;
        }
        a[(h - 1) as usize] = ah;
        sum += ah;
    }
    let g = if sum > 0 {
        (29_491u32 * 32768 / sum as u32) as i32
    } else {
        0
    };
    let ph0 = v.ph[0];
    for h in 1..=16u32 {
        let ah = mulq15(a[(h - 1) as usize], g);
        if ah < 100 {
            continue;
        }
        let mut ph = ph0.wrapping_mul(h);
        let inn = inc.wrapping_mul(h);
        for i in 0..n {
            acc[i] += mulq15(osc_sine(ph), ah);
            ph = ph.wrapping_add(inn);
        }
    }
    v.ph[0] = ph0.wrapping_add(inc.wrapping_mul(n as u32));
}

fn mac_speech(v: &mut MacroVoiceState, acc: &mut [i32], n: usize, inc: u32, harm: i32, timb: i32, morph: i32) {
    let mut src = [0i32; 32];
    let mut b = [0i32; 32];
    let w = &MAC_WORD[((harm * 8 / 128).clamp(0, 7)) as usize];
    let nv = w[0] as u32;
    for k in 0..6 {
        v.s[k] = clamp_i32(v.s[k], -150_000, 150_000);
    }
    let pos = if morph < 64 {
        morph * 65535 / 63
    } else {
        let mut p = clamp_i32(v.s[6], 0, 65535) + (morph - 63) * 12;
        if p > 65535 {
            p = 65535;
        }
        v.s[6] = p;
        p
    };
    let seg = ((pos as u32) * (nv - 1)) >> 16;
    let fr = (((pos as u32) * (nv - 1)) & 0xFFFF) as i32;
    let mut f = [0i32; 3];
    for k in 0..3 {
        let a = MAC_VOWEL[w[1 + seg as usize] as usize][k] as i32;
        let next = if seg + 1 < nv { seg + 1 } else { seg };
        let z = MAC_VOWEL[w[1 + next as usize] as usize][k] as i32;
        f[k] = a + ((((z - a) as i64) * (fr as i64)) >> 16) as i32 + (timb - 64) * 28;
    }
    {
        let mut ph = v.ph[0];
        let mut lp = v.ph[2] as i32;
        let mut nz = (v.ph[1] as i32) | 1;
        for i in 0..n {
            lp += (hy_saw(ph, inc) - lp) >> 1;
            src[i] = (lp >> 2) + (((noise32(&mut nz) >> 20) as i32 - 2048) >> 1);
            ph = ph.wrapping_add(inc);
        }
        v.ph[0] = ph;
        v.ph[2] = lp as u32;
        v.ph[1] = nz as u32;
    }
    const G: [i32; 3] = [4 * 592, 4 * 355, 4 * 207];
    for k in 0..3 {
        b[..n].copy_from_slice(&src[..n]);
        let c = hsvf_coef_q(f[k], hy_damp(127));
        let mut st = [v.s[2 * k], v.s[2 * k + 1]];
        hsvf_run_q(&c, &mut b[..n], &mut st, 1);
        v.s[2 * k] = st[0];
        v.s[2 * k + 1] = st[1];
        for i in 0..n {
            acc[i] += (b[i] * G[k]) >> 12;
        }
    }
}

pub fn macro_render_block(
    v: &mut MacroVoiceState,
    shared: &MacroSharedState,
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
    let amp_q = (amp * 32767.0).round().clamp(0.0, 32767.0) as i32;
    let model = (params[0] as u32) % 4;

    let mut env = v.s[7];
    let lpg = params[7] as i32 * 258;
    env = (((env as i64) * (acid_block_k(30 + (params[6] as u32) * 3 / 4) as i64)) >> 16) as i32;
    v.s[7] = env;
    let shut = mulq15(lpg, 32767 - env);
    let gain = 32767 - shut;

    let mut acc = [0i32; 32];
    match model {
        0 => mac_chord(v, &mut acc, n, inc, params[1] as i32, params[2] as i32, params[3] as i32),
        1 => mac_swarm(
            v,
            &mut acc,
            n,
            inc,
            shared.tick,
            params[1] as i32,
            params[2] as i32,
            params[3] as i32,
        ),
        2 => mac_additive(v, &mut acc, n, inc, params[1] as i32, params[2] as i32, params[3] as i32),
        _ => mac_speech(v, &mut acc, n, inc, params[1] as i32, params[2] as i32, params[3] as i32),
    }

    if model != 3 {
        let mut ic1 = v.s[0];
        let mut ic2 = v.s[1];
        let cut = ((params[4] as i32) << 8) - ((shut * 10767) >> 15);
        let coef = tsvf_coef_q_sr(cut, params[5] as i32, sample_rate);
        for i in 0..n {
            acc[i] = tsvf_lp_q(&coef, acc[i] >> 1, &mut ic1, &mut ic2) << 1;
        }
        v.s[0] = ic1;
        v.s[1] = ic2;
    }

    for i in 0..n {
        let mut y = acc[i] >> 1;
        if y > 16000 || y < -16000 {
            y = soft_knee(y, 16000);
        }
        let o = mulq15(mulq15(mulq15(y << 1, gain), amp_q), voice_fs()) << 2;
        out[i] += q15_to_f32(o);
    }
}

pub const MACRO_PRESETS: &[(&str, [u8; 8])] = &[
    ("CHORD STAB", [0, 50, 20, 20, 100, 10, 60, 90]),
    ("SWARM", [1, 70, 80, 0, 110, 10, 0, 0]),
    ("ADDITIVE", [2, 30, 40, 64, 127, 0, 0, 0]),
    ("YEAH", [3, 80, 64, 90, 127, 0, 0, 0]),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_inc_unison_octave() {
        let base = 0x0100_0000u32;
        let up = mac_inc(base, 12);
        assert_eq!(up, base << 1);
    }

    #[test]
    fn acid_block_k_positive() {
        assert!(acid_block_k(30) > 0);
        assert!(acid_block_k(30) < 65536);
    }
}
