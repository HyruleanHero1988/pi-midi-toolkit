/* SPDX-License-Identifier: GPL-3.0-only
 * Ported from Clipper FM-1 eng_wseq.c (GPL-3.0-only)
 * Copyright (C) 2026 3dSam (Clipper)
 *
 * Wave sequencing over FMX wave tables. Fixed-point Q15/Q32. Step length at 120 BPM
 * (Clipper default when song BPM unset).
 */

#![allow(dead_code)]

use super::fmx_wave::{
    fmx_wave, FXW_ABS, FXW_HALF, FXW_NOISE, FXW_PULSE, FXW_QUART, FXW_SAW, FXW_SIN8, FXW_SINE,
    FXW_SQR, FXW_TRI,
};
use super::q15::{
    clamp_i32, mulq15, pitch_inc_host, q15_to_f32, soft_knee, tsvf_coef_q_sr, tsvf_lp_q, voice_fs,
    CLIPPER_CTL, CLIPPER_FS,
};
use super::synth::WseqVoiceState;

const WSEQ_NSEQ: usize = 16;
const WSEQ_MAXST: usize = 16;
const WSEQ_STOP: i32 = 0x100;
const WL_FWD: u32 = 0;
const WL_BACK: u32 = 1;
const WL_PING: u32 = 2;
const WL_ONCE: u32 = 3;

/// Clipper `BEAT_U = FS * 60`.
const BEAT_U: u32 = CLIPPER_FS * 60;
const DIV_DEN: [u32; 6] = [1, 2, 4, 8, 3, 6];
const DIV_BEATS: [u32; 3] = [2, 4, 8];
const WSEQ_DIV: [u8; 8] = [3, 5, 2, 4, 1, 0, 6, 7];

#[derive(Clone, Copy)]
struct WseqStep {
    wave: u8,
    semi: i8,
    lvl: u8,
}

#[derive(Clone, Copy)]
struct WseqSeq {
    n: u8,
    st: [WseqStep; WSEQ_MAXST],
}

macro_rules! s {
    ($w:expr, $p:expr, $l:expr) => {
        WseqStep {
            wave: $w as u8,
            semi: $p,
            lvl: $l,
        }
    };
}

fn empty_st() -> [WseqStep; WSEQ_MAXST] {
    [WseqStep {
        wave: 0,
        semi: 0,
        lvl: 0,
    }; WSEQ_MAXST]
}

fn seq(n: u8, steps: &[WseqStep]) -> WseqSeq {
    let mut st = empty_st();
    for (i, s) in steps.iter().enumerate().take(WSEQ_MAXST) {
        st[i] = *s;
    }
    WseqSeq { n, st }
}

fn wseq_bank() -> [WseqSeq; WSEQ_NSEQ] {
    [
        seq(
            8,
            &[
                s!(FXW_SAW, 0, 15),
                s!(FXW_SQR, 12, 12),
                s!(FXW_PULSE, 7, 13),
                s!(FXW_TRI, 0, 11),
                s!(FXW_SAW, 12, 14),
                s!(FXW_SQR, 0, 12),
                s!(FXW_PULSE, 19, 11),
                s!(FXW_TRI, 7, 12),
            ],
        ),
        seq(
            8,
            &[
                s!(FXW_SAW, 0, 15),
                s!(FXW_SAW, 0, 6),
                s!(FXW_SQR, 0, 12),
                s!(FXW_SAW, 0, 6),
                s!(FXW_PULSE, 0, 14),
                s!(FXW_SAW, 0, 6),
                s!(FXW_SQR, 0, 12),
                s!(FXW_HALF, 0, 9),
            ],
        ),
        seq(
            6,
            &[
                s!(FXW_SINE, 0, 14),
                s!(FXW_TRI, 0, 14),
                s!(FXW_ABS, 0, 13),
                s!(FXW_PULSE, 0, 12),
                s!(FXW_SQR, 0, 12),
                s!(FXW_SAW, 0, 12),
            ],
        ),
        seq(
            4,
            &[
                s!(FXW_TRI, 0, 15),
                s!(FXW_TRI, 7, 13),
                s!(FXW_SINE, 12, 13),
                s!(FXW_TRI, 19, 11),
            ],
        ),
        seq(
            8,
            &[
                s!(FXW_SAW, 0, 15),
                s!(FXW_SAW, 3, 13),
                s!(FXW_SAW, 7, 13),
                s!(FXW_SAW, 10, 12),
                s!(FXW_SAW, 12, 14),
                s!(FXW_SAW, 10, 12),
                s!(FXW_SAW, 7, 13),
                s!(FXW_SAW, 3, 13),
            ],
        ),
        seq(
            8,
            &[
                s!(FXW_SQR, 0, 15),
                s!(FXW_SQR, 4, 13),
                s!(FXW_SQR, 7, 13),
                s!(FXW_SQR, 11, 12),
                s!(FXW_SQR, 12, 14),
                s!(FXW_SQR, 11, 12),
                s!(FXW_SQR, 7, 13),
                s!(FXW_SQR, 4, 13),
            ],
        ),
        seq(
            6,
            &[
                s!(FXW_PULSE, 0, 15),
                s!(FXW_PULSE, 12, 12),
                s!(FXW_SQR, 0, 14),
                s!(FXW_PULSE, 12, 12),
                s!(FXW_PULSE, 24, 10),
                s!(FXW_SQR, 12, 12),
            ],
        ),
        seq(
            8,
            &[
                s!(FXW_SAW, 0, 15),
                s!(FXW_SAW, 0, 0),
                s!(FXW_SAW, 0, 15),
                s!(FXW_SAW, 0, 0),
                s!(FXW_SAW, 0, 15),
                s!(FXW_SAW, 0, 15),
                s!(FXW_SAW, 0, 0),
                s!(FXW_SAW, 0, 12),
            ],
        ),
        seq(
            4,
            &[
                s!(FXW_SINE, 0, 15),
                s!(FXW_HALF, 12, 12),
                s!(FXW_ABS, 19, 10),
                s!(FXW_SINE, 24, 9),
            ],
        ),
        seq(
            8,
            &[
                s!(FXW_SIN8, 0, 15),
                s!(FXW_SQR, 12, 11),
                s!(FXW_SIN8, 7, 13),
                s!(FXW_SQR, 5, 11),
                s!(FXW_SIN8, 0, 14),
                s!(FXW_SQR, 12, 11),
                s!(FXW_SIN8, 3, 13),
                s!(FXW_SQR, 7, 11),
            ],
        ),
        seq(
            4,
            &[
                s!(FXW_SINE, 0, 15),
                s!(FXW_ABS, 0, 14),
                s!(FXW_HALF, 0, 14),
                s!(FXW_TRI, 0, 14),
            ],
        ),
        seq(
            6,
            &[
                s!(FXW_QUART, 0, 15),
                s!(FXW_HALF, 0, 13),
                s!(FXW_ABS, 12, 12),
                s!(FXW_QUART, 7, 13),
                s!(FXW_HALF, 5, 12),
                s!(FXW_ABS, 0, 13),
            ],
        ),
        seq(
            8,
            &[
                s!(FXW_SAW, 0, 15),
                s!(FXW_NOISE, 0, 5),
                s!(FXW_SQR, 0, 13),
                s!(FXW_NOISE, 0, 7),
                s!(FXW_SAW, 0, 15),
                s!(FXW_NOISE, 0, 4),
                s!(FXW_SQR, 0, 13),
                s!(FXW_NOISE, 0, 8),
            ],
        ),
        seq(
            4,
            &[
                s!(FXW_SQR, 0, 15),
                s!(FXW_SQR, -12, 14),
                s!(FXW_SQR, 0, 13),
                s!(FXW_SQR, -5, 13),
            ],
        ),
        seq(
            8,
            &[
                s!(FXW_SAW, 0, 14),
                s!(FXW_SAW, 2, 13),
                s!(FXW_SAW, 3, 13),
                s!(FXW_SAW, 5, 13),
                s!(FXW_SAW, 7, 14),
                s!(FXW_SAW, 9, 13),
                s!(FXW_SAW, 10, 13),
                s!(FXW_SAW, 12, 14),
            ],
        ),
        seq(
            4,
            &[
                s!(FXW_TRI, 0, 15),
                s!(FXW_PULSE, 7, 12),
                s!(FXW_SAW, 12, 13),
                s!(FXW_PULSE, 7, 12),
            ],
        ),
    ]
}

#[inline]
fn div_units(div: u32) -> u32 {
    if div < 6 {
        BEAT_U / DIV_DEN[div as usize]
    } else {
        BEAT_U * DIV_BEATS[((div - 6) % 3) as usize]
    }
}

fn wseq_next(k: i32, n: i32, lp: u32, dir: &mut i32) -> i32 {
    match lp {
        WL_BACK => {
            if k != 0 {
                k - 1
            } else {
                n - 1
            }
        }
        WL_PING => {
            if n < 2 {
                return 0;
            }
            if k + *dir < 0 || k + *dir >= n {
                *dir = -*dir;
            }
            k + *dir
        }
        WL_ONCE => {
            if k + 1 < n {
                k + 1
            } else {
                k
            }
        }
        _ => {
            if k + 1 < n {
                k + 1
            } else {
                0
            }
        }
    }
}

pub fn wseq_note_on(v: &mut WseqVoiceState, params: &[u8; 8], note: u8, from_silence: bool) {
    let bank = wseq_bank();
    let q = &bank[(params[0] as usize).min(WSEQ_NSEQ - 1)];
    v.ph[0] = 0;
    v.ph[1] = 0;
    v.ph[2] = 0;
    v.s[2] = clamp_i32(params[4] as i32, 0, 127) * q.n as i32 / 128;
    v.s[3] = 1;
    let k = v.s[2].clamp(0, q.n as i32 - 1) as usize;
    v.s[5] = q.st[k].lvl as i32 * 2184;
    if from_silence {
        v.s[0] = 0;
        v.s[1] = 0;
        v.s[6] = 0;
    }
    if v.s[4] == 0 {
        v.s[4] = (0x2545_F491u32 ^ ((note as u32).wrapping_mul(2_654_435_761))) as i32;
    }
}

pub fn wseq_spread(v: &mut WseqVoiceState, r: u32) {
    v.ph[0] = v.ph[0].wrapping_add(r);
    v.ph[1] = v.ph[1].wrapping_add(r);
    v.s[6] = r as i32;
    v.s[4] = (v.s[4] as u32 ^ r) as i32;
    if v.s[4] == 0 {
        v.s[4] = 1;
    }
}

pub fn wseq_render_block(
    v: &mut WseqVoiceState,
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
    let amp_q = (amp * 32767.0).round().clamp(0.0, 32767.0) as i32;
    let bank = wseq_bank();
    let q = &bank[(params[0] as usize).min(WSEQ_NSEQ - 1)];
    let lp = clamp_i32(params[3] as i32, 0, 3) as u32;
    let rate = (clamp_i32(params[1] as i32, 0, 127) as u32) * 8 / 128;
    let bpm = 120u32; // Clipper default when song BPM unset
    let mut len = div_units(WSEQ_DIV[rate as usize] as u32) / bpm;
    // Scale step length for host sample rate vs Clipper FS.
    if host_sr != CLIPPER_FS {
        len = ((len as u64 * host_sr as u64) / CLIPPER_FS as u64) as u32;
    }
    if len < 64 {
        len = 64;
    }
    let mut xf = len * clamp_i32(params[2] as i32, 0, 127) as u32 / 128;
    let xinv = if xf != 0 {
        (256u32 << 16) / xf
    } else {
        0
    };
    let into = len - xf;
    let pscale = clamp_i32(params[5] as i32, 0, 127);
    let mut k = v.s[2];
    let mut dir = if (v.s[3] & 0x80) != 0 { -1 } else { 1 };
    let mut stopped = (v.s[3] & WSEQ_STOP) != 0;
    let mut ic1 = v.s[0];
    let mut ic2 = v.s[1];
    let mut gs = v.s[5];
    let mut pa = v.ph[0];
    let mut pb = v.ph[1];
    let mut pos = v.ph[2];
    let mut rnd = v.s[4] as u32;
    let p0 = v.s[6] as u32;
    if k >= q.n as i32 || k < 0 {
        k = 0;
    }
    let mut nk = if stopped {
        k
    } else {
        let mut d2 = dir;
        wseq_next(k, q.n as i32, lp, &mut d2)
    };

    let step_inc = |semi: i8| -> u32 {
        let p16 = pitch16 + semi as i32 * 16 * pscale / 64;
        pitch_inc_host(p16.clamp(0, 2047) as u32, host_sr)
    };
    let mut ia = step_inc(q.st[k as usize].semi);
    let mut ib = step_inc(q.st[nk as usize].semi);
    let mut hia = ia > 44_700_000;
    let mut hib = ib > 44_700_000;

    let cut = clamp_i32(
        ((params[6] as i32) << 8) + ((pitch16 - 60 * 16) << 3),
        0,
        127 << 8,
    );
    let coef = tsvf_coef_q_sr(cut, params[7] as i32, sample_rate);

    for i in 0..n {
        let ya = fmx_wave(q.st[k as usize].wave as u32, pa, hia, &mut rnd);
        let ga = q.st[k as usize].lvl as i32 * 2184;
        let y = if xf != 0 && pos >= into && !stopped {
            let mut f = (((pos - into) as u64 * xinv as u64) >> 16) as i32;
            let gb = q.st[nk as usize].lvl as i32 * 2184;
            let yb = fmx_wave(q.st[nk as usize].wave as u32, pb, hib, &mut rnd);
            if f > 256 {
                f = 256;
            }
            pb = pb.wrapping_add(ib);
            ((ya * ((gs * (256 - f)) >> 8)) >> 15) + ((yb * ((gb * f) >> 8)) >> 15)
        } else {
            gs += (ga - gs) >> 5;
            (ya * gs) >> 15
        };
        pa = pa.wrapping_add(ia);
        pos += 1;
        if pos >= len {
            pos = 0;
            if !stopped {
                let mut d2 = dir;
                let k2 = wseq_next(k, q.n as i32, lp, &mut d2);
                if lp == WL_ONCE && k2 == k {
                    stopped = true;
                } else {
                    dir = d2;
                    k = k2;
                    if xf != 0 {
                        pa = pb;
                        gs = q.st[k as usize].lvl as i32 * 2184;
                    }
                    pb = p0;
                    ia = ib;
                    hia = hib;
                    let mut d3 = dir;
                    nk = wseq_next(k, q.n as i32, lp, &mut d3);
                    ib = step_inc(q.st[nk as usize].semi);
                    hib = ib > 44_700_000;
                }
            }
        }
        let mut x = tsvf_lp_q(&coef, y * 3 >> 2, &mut ic1, &mut ic2);
        if x > 16000 || x < -16000 {
            x = soft_knee(x, 16000);
        }
        let o = mulq15(mulq15(x << 1, amp_q), voice_fs()) << 1;
        out[i] += q15_to_f32(o);
    }

    v.ph[0] = pa;
    v.ph[1] = pb;
    v.ph[2] = pos;
    v.s[0] = ic1;
    v.s[1] = ic2;
    v.s[2] = k;
    v.s[3] = (if dir < 0 { 0x80 } else { 0x01 }) | (if stopped { WSEQ_STOP } else { 0 });
    v.s[4] = rnd as i32;
    v.s[5] = gs;
}

pub const WSEQ_PRESETS: &[(&str, [u8; 8])] = &[
    ("WAVE STEPS", [0, 40, 20, 0, 0, 64, 110, 10]),
    ("RHYTHM SEQ", [1, 40, 10, 0, 0, 64, 104, 20]),
    ("SWEEP PAD", [2, 110, 127, 2, 0, 64, 100, 10]),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wseq_next_fwd_wrap() {
        let mut d = 1;
        assert_eq!(wseq_next(7, 8, WL_FWD, &mut d), 0);
        assert_eq!(wseq_next(0, 8, WL_FWD, &mut d), 1);
    }

    #[test]
    fn div_units_quarter() {
        // div 0 = 1/4 note = BEAT_U
        assert_eq!(div_units(0), BEAT_U);
    }
}
