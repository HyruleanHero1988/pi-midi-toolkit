/* SPDX-License-Identifier: GPL-3.0-only
 * Ported from Clipper FM-1 eng_vector.c (GPL-3.0-only)
 * Copyright (C) 2026 3dSam (Clipper)
 *
 * Four-corner vector morph over Clipper VEC_WAVE tables. Fixed-point Q15/Q32.
 * Filter: Clipper FX > FILTER > MODL via `fmod_coef` / `fmod_tick`.
 */

#![allow(dead_code)]

use super::q15::{
    clamp_i32, fm_model_clamp, fmod_coef, fmod_tick, mulq15, osc_sine, pitch_inc_host, q15_to_f32,
    soft_knee, tsvf_lp_q, voice_fs, CLIPPER_CTL, FM_DIODE, FM_MOOG, FM_MS20, FM_SVF,
};
use super::synth::VectorVoiceState;
use super::vector_tables::{VEC_NW, VEC_WAVE};

const VM_OFF: u32 = 0;
const VM_CIRC: u32 = 1;
const VM_CIRCF: u32 = 2;
const VM_EIGHT: u32 = 3;
const VM_EIGHTF: u32 = 4;
const VM_SWEEP: u32 = 5;
const VM_SWEEPF: u32 = 6;
const VM_LOOP: u32 = 7;
const VM_LOOPF: u32 = 8;
const VM_RND: u32 = 9;
const VM_RNDF: u32 = 10;
const VM_N: u32 = 11;
const VEC_RADIUS: i32 = 13107;
const VEC_OFF: [usize; 3] = [0, 512, 640];
const CTL_LOG2: u32 = 5;

#[inline]
fn vec_lo(w: i32) -> i32 {
    (w as i16) as i32
}

#[inline]
fn vec_hi(w: i32) -> i32 {
    w >> 16
}

#[inline]
fn vec_pk(x: i32, y: i32) -> i32 {
    ((x as u16 as u32) | ((y as u32) << 16)) as i32
}

pub fn vector_note_on(v: &mut VectorVoiceState, note: u8, from_silence: bool) {
    v.ph[1] = 0;
    v.s[4] = 0;
    v.s[5] = 0;
    v.s[6] = -1;
    if v.ph[2] == 0 {
        v.ph[2] = 0x2545_F491 ^ ((note as u32).wrapping_mul(2_654_435_761));
    }
    if from_silence {
        v.s[0] = 0;
        v.s[1] = 0;
        v.s[2] = 0;
        v.s[3] = 0;
    }
}

pub fn vector_spread(v: &mut VectorVoiceState, r: u32) {
    v.ph[0] = v.ph[0].wrapping_add(r);
}

fn vector_point(v: &mut VectorVoiceState, params: &[u8; 8], n: u32) -> (i32, i32) {
    let mv = clamp_i32(params[6] as i32, 0, (VM_N - 1) as i32) as u32;
    let fast = mv != 0 && (mv & 1) == 0;
    let mut inc = ((if fast { 6_233_054u32 } else { 779_132u32 }) >> CTL_LOG2).wrapping_mul(n);
    let ph = v.ph[1];
    // BIPCT mid=64
    let mut x = (clamp_i32(params[4] as i32 - 64, -64, 63) + 64) * 258;
    let mut y = (clamp_i32(params[5] as i32 - 64, -64, 63) + 64) * 258;
    let mut dx = 0i32;
    let mut dy = 0i32;
    match mv {
        VM_CIRC | VM_CIRCF => {
            dx = mulq15(osc_sine(ph.wrapping_add(0x4000_0000)), VEC_RADIUS);
            dy = mulq15(osc_sine(ph), VEC_RADIUS);
        }
        VM_EIGHT | VM_EIGHTF => {
            dx = mulq15(osc_sine(ph), VEC_RADIUS);
            dy = mulq15(osc_sine(ph << 1), VEC_RADIUS * 3 / 4);
        }
        VM_SWEEP | VM_SWEEPF => {
            let q = (ph >> 17) as i32;
            let e = 32767 - (((32767 - q) * (32767 - q)) >> 15);
            x = mulq15(clamp_i32(x, 0, 32767), e);
            y = mulq15(clamp_i32(y, 0, 32767), e);
            if ph.wrapping_add(inc) < ph {
                inc = 0xFFFF_FFFF - ph;
            }
        }
        VM_LOOP | VM_LOOPF => {
            let side = ph >> 30;
            let f = ((ph >> 15) & 0x7FFF) as i32 - 16384;
            dx = match side {
                0 => f,
                1 => 16384,
                2 => -f,
                _ => -16384,
            };
            dy = match side {
                0 => -16384,
                1 => f,
                2 => 16384,
                _ => -f,
            };
        }
        VM_RND | VM_RNDF => {
            if ph.wrapping_add(inc) < ph || v.s[6] < 0 {
                let r = v.ph[2]
                    .wrapping_mul(1_664_525)
                    .wrapping_add(1_013_904_223);
                v.ph[2] = r;
                v.s[5] = vec_pk(
                    mulq15((r >> 16) as i32 - 32768, VEC_RADIUS),
                    mulq15((r & 0xFFFF) as i32 - 32768, VEC_RADIUS),
                );
            }
            dx = vec_lo(v.s[4]);
            dy = vec_hi(v.s[4]);
            let shift = if fast { 2 } else { 5 };
            dx += (vec_lo(v.s[5]) - dx) >> shift;
            dy += (vec_hi(v.s[5]) - dy) >> shift;
            v.s[4] = vec_pk(dx, dy);
        }
        _ => {}
    }
    v.ph[1] = ph.wrapping_add(inc);
    (clamp_i32(x + dx, 0, 32767), clamp_i32(y + dy, 0, 32767))
}

pub fn vector_render_block(
    v: &mut VectorVoiceState,
    params: &[u8; 8],
    note: f32,
    sample_rate: f32,
    amp: f32,
    out: &mut [f32],
) {
    vector_render_block_model(v, params, note, sample_rate, amp, FM_SVF, out);
}

/// Same as [`vector_render_block`] with Clipper `P_FMODEL` (`FM_*`).
pub fn vector_render_block_model(
    v: &mut VectorVoiceState,
    params: &[u8; 8],
    note: f32,
    sample_rate: f32,
    amp: f32,
    filter_model: i32,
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

    let lv = if inc < 20_270_000 {
        0usize
    } else if inc < 81_100_000 {
        1
    } else {
        2
    };
    let sh = 23u32 + 2 * lv as u32;
    let mask = (512u32 >> (2 * lv as u32)) - 1;
    let fsh = sh - 15;
    let off = VEC_OFF[lv];
    let wa = &VEC_WAVE[(params[0] as usize).min(VEC_NW - 1)][off..];
    let wb = &VEC_WAVE[(params[1] as usize).min(VEC_NW - 1)][off..];
    let wc = &VEC_WAVE[(params[2] as usize).min(VEC_NW - 1)][off..];
    let wd = &VEC_WAVE[(params[3] as usize).min(VEC_NW - 1)][off..];

    let (x1, y1) = vector_point(v, params, n as u32);
    let (x0, y0) = if v.s[6] < 0 {
        (x1, y1)
    } else {
        (v.s[6], v.s[7])
    };

    let mut a0 = ((32767 - x0) * (32767 - y0)) >> 16;
    let mut b0 = (x0 * (32767 - y0)) >> 16;
    let mut c0 = ((32767 - x0) * y0) >> 16;
    let mut d0 = 16383 - a0 - b0 - c0;
    let a1 = ((32767 - x1) * (32767 - y1)) >> 16;
    let b1 = (x1 * (32767 - y1)) >> 16;
    let c1 = ((32767 - x1) * y1) >> 16;
    let d1 = 16383 - a1 - b1 - c1;
    let n_i = n as i32;
    let da = (a1 - a0) / n_i;
    let db = (b1 - b0) / n_i;
    let dc = (c1 - c0) / n_i;
    let dd = (d1 - d0) / n_i;

    let cut = clamp_i32(
        ((params[7] as i32) << 8) + ((pitch16 - 60 * 16) << 3),
        0,
        127 << 8,
    );
    let model = fm_model_clamp(filter_model);
    // eng_vector.c: res 24 for SVF, 64 for other MODELs.
    let res = if model == FM_SVF { 24 } else { 64 };
    let fm = fmod_coef(model, cut, res);
    let mut ph = v.ph[0];
    // Shared st[4]: SVF uses [0],[1]; ladder/ZDF use all four (C: fmod_tick(..., st, st)).
    let mut st = [v.s[0], v.s[1], v.s[2], v.s[3]];

    for i in 0..n {
        let k = (ph >> sh) as usize;
        let k1 = ((k as u32 + 1) & mask) as usize;
        let fr = ((ph >> fsh) & 0x7FFF) as i32;
        let mut s = (wa[k] as i32 + (((wa[k1] as i32 - wa[k] as i32) * fr) >> 15)) * a0;
        s += (wb[k] as i32 + (((wb[k1] as i32 - wb[k] as i32) * fr) >> 15)) * b0;
        s += (wc[k] as i32 + (((wc[k1] as i32 - wc[k] as i32) * fr) >> 15)) * c0;
        s += (wd[k] as i32 + (((wd[k1] as i32 - wd[k] as i32) * fr) >> 15)) * d0;
        a0 += da;
        b0 += db;
        c0 += dc;
        d0 += dd;
        let mut y = (s >> 14) * 3 >> 2;
        // eng_vector.c: `y = model == FM_SVF ? tsvf_lp(...) : fmod_tick(..., st, st)`.
        y = if model == FM_SVF {
            let (s0, s1) = st.split_at_mut(1);
            tsvf_lp_q(&fm.sv, y, &mut s0[0], &mut s1[0])
        } else {
            let mut sv = [st[0], st[1]];
            let mut ls = st;
            let out_y = fmod_tick(&fm, y << 1, &mut sv, &mut ls);
            match model {
                FM_MOOG | FM_MS20 | FM_DIODE => st = ls,
                _ => {
                    st[0] = sv[0];
                    st[1] = sv[1];
                }
            }
            out_y
        };
        if y > 16000 || y < -16000 {
            y = soft_knee(y, 16000);
        }
        let o = mulq15(mulq15(y << 1, amp_q), voice_fs()) << 1;
        out[i] += q15_to_f32(o);
        ph = ph.wrapping_add(inc);
    }

    v.ph[0] = ph;
    v.s[0] = st[0];
    v.s[1] = st[1];
    v.s[2] = st[2];
    v.s[3] = st[3];
    v.s[6] = x1;
    v.s[7] = y1;
}

pub const VECTOR_PRESETS: &[(&str, [u8; 8])] = &[
    // VS PAD: X/Y BIPCT 0 → 64; MOVE=CIRC=1
    ("VS PAD", [2, 7, 14, 9, 64, 64, 1, 100]),
    ("VECTOR SWEEP", [0, 11, 13, 12, 94, 94, 5, 110]),
    ("VS BRASS", [11, 2, 3, 12, 24, 44, 0, 84]),
];

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::q15::{FM_BP, FM_DIODE, FM_HP, FM_MOOG, FM_MS20, FM_NOTCH, FM_SEM};

    #[test]
    fn vector_tables_vendored() {
        assert_eq!(VEC_WAVE.len(), 16);
        assert_eq!(VEC_WAVE[0].len(), 672);
        // SINE first sample 0, peak near mid-quarter
        assert_eq!(VEC_WAVE[0][0], 0);
        assert!(VEC_WAVE[0][128] > 20000);
    }

    #[test]
    fn vec_pk_roundtrip() {
        let p = vec_pk(-1000, 2000);
        assert_eq!(vec_lo(p), -1000);
        assert_eq!(vec_hi(p), 2000);
    }

    #[test]
    fn vector_all_fmod_models_nonzero() {
        for model in [FM_SVF, FM_MOOG, FM_MS20, FM_DIODE, FM_SEM, FM_NOTCH, FM_BP, FM_HP] {
            let mut v = VectorVoiceState::default();
            vector_note_on(&mut v, 48, true);
            let mut out = [0.0f32; 64];
            // VS BRASS-ish, high res so non-SVF MODELs engage.
            vector_render_block_model(
                &mut v,
                &[11, 2, 3, 12, 24, 44, 0, 84],
                48.0,
                44100.0,
                1.0,
                model,
                &mut out,
            );
            assert!(
                out.iter().any(|s| s.abs() > 1e-6),
                "model {model} silent"
            );
        }
    }
}
