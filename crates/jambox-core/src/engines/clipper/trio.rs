/* SPDX-License-Identifier: GPL-3.0-only
 * Ported from Clipper FM-1 eng_trio.c (GPL-3.0-only)
 * Copyright (C) 2026 Leo Kuroshita (@kurogedelic), Hügelton Instruments
 *
 * Three oscillators with RING + hard SYNC into a multimode trapezoidal SVF.
 * Fixed-point Q15/Q32 math matches eng_trio.c.
 */

#![allow(dead_code)]

use super::q15::{
    clamp_i32, mulq15, noise32, osc_tri, pitch_inc_host, q15_to_f32, softclip, uni_turns, voice_fs,
    CLIPPER_CTL,
};
use super::synth::TrioVoiceState;
use super::tables::SVF_G;

const TW_OFF: u8 = 0;
const TW_TRI: u8 = 1;
const TW_SAW: u8 = 2;
const TW_PLS: u8 = 3;
const TW_NOI: u8 = 4;
const TW_ST: u8 = 5;
const TW_PS: u8 = 6;

const TRIO_RING: u8 = 1;
const TRIO_SYNC: u8 = 2;
const TRIO_G3: i16 = 11_000;
const TRIO_G2: i16 = 15_000;
const TRIO_G1: i16 = 24_000;

struct TrioSet {
    w: [u8; 3],
    flags: u8,
    g: [i16; 3],
}

static TRIO_SETS: [TrioSet; 16] = [
    TrioSet {
        w: [TW_SAW, TW_SAW, TW_SAW],
        flags: 0,
        g: [TRIO_G3, TRIO_G3, TRIO_G3],
    },
    TrioSet {
        w: [TW_PLS, TW_PLS, TW_PLS],
        flags: 0,
        g: [TRIO_G3, TRIO_G3, TRIO_G3],
    },
    TrioSet {
        w: [TW_PLS, TW_PLS, TW_TRI],
        flags: 0,
        g: [TRIO_G3, TRIO_G3, TRIO_G3 + 3000],
    },
    TrioSet {
        w: [TW_SAW, TW_SAW, TW_TRI],
        flags: 0,
        g: [TRIO_G3, TRIO_G3, TRIO_G3 + 3000],
    },
    TrioSet {
        w: [TW_TRI, TW_TRI, TW_TRI],
        flags: 0,
        g: [TRIO_G3 + 2000, TRIO_G3 + 2000, TRIO_G3 + 2000],
    },
    TrioSet {
        w: [TW_ST, TW_ST, TW_TRI],
        flags: 0,
        g: [TRIO_G3 + 3000, TRIO_G3 + 3000, TRIO_G3],
    },
    TrioSet {
        w: [TW_PS, TW_PS, TW_TRI],
        flags: 0,
        g: [TRIO_G3 + 3000, TRIO_G3 + 3000, TRIO_G3],
    },
    TrioSet {
        w: [TW_PLS, TW_OFF, TW_NOI],
        flags: 0,
        g: [TRIO_G2, 0, TRIO_G2 - 4000],
    },
    TrioSet {
        w: [TW_NOI, TW_OFF, TW_OFF],
        flags: 0,
        g: [TRIO_G1, 0, 0],
    },
    TrioSet {
        w: [TW_SAW, TW_SAW, TW_OFF],
        flags: TRIO_SYNC,
        g: [TRIO_G2 - 5000, TRIO_G2 + 5000, 0],
    },
    TrioSet {
        w: [TW_PLS, TW_PLS, TW_OFF],
        flags: TRIO_SYNC,
        g: [TRIO_G2 - 5000, TRIO_G2 + 5000, 0],
    },
    TrioSet {
        w: [TW_SAW, TW_SAW, TW_TRI],
        flags: TRIO_SYNC,
        g: [TRIO_G3 - 3000, TRIO_G3 + 4000, TRIO_G3],
    },
    TrioSet {
        w: [TW_TRI, TW_OFF, TW_OFF],
        flags: TRIO_RING,
        g: [TRIO_G1, 0, 0],
    },
    TrioSet {
        w: [TW_TRI, TW_OFF, TW_TRI],
        flags: TRIO_RING,
        g: [TRIO_G2 + 2000, 0, TRIO_G2 - 3000],
    },
    TrioSet {
        w: [TW_TRI, TW_SAW, TW_OFF],
        flags: TRIO_RING | TRIO_SYNC,
        g: [TRIO_G2 + 2000, TRIO_G2, 0],
    },
    TrioSet {
        w: [TW_TRI, TW_PLS, TW_OFF],
        flags: TRIO_RING | TRIO_SYNC,
        g: [TRIO_G2 + 2000, TRIO_G2, 0],
    },
];

/// filter output = (in * a + bp * b + lp * c) >> 10
static TRIO_MIX: [[i16; 3]; 4] = [
    [0, 0, 1024],
    [0, 1400, 0],
    [1024, 0, -1024],
    [1024, 0, 0],
];

#[derive(Clone, Copy)]
struct TrioPw {
    pw: u32,
    pdc: i32,
    psm: i32,
}

#[inline]
fn trio_blep(j: i32, x: i32, g: i32, cr: &mut [i32], i: usize) {
    let h = ((j >> 1) * g) >> 15;
    let y = 32767 - x;
    cr[i] += (h * ((x * x) >> 15)) >> 15;
    cr[i + 1] -= (h * ((y * y) >> 15)) >> 15;
}

#[inline]
fn trio_frac(past: u32, inc: u32) -> i32 {
    let d = inc >> 15;
    if d == 0 {
        return 0;
    }
    let x = past / d;
    if x > 32767 {
        32767
    } else {
        x as i32
    }
}

#[inline]
fn trio_tri16(ph: u32) -> i32 {
    (((if ph & 0x8000_0000 != 0 { !ph } else { ph }) >> 15) as i32) & 0xFFFF
}

#[inline]
fn trio_st(ph: u32) -> i32 {
    ((ph >> 16) as i32 & trio_tri16(ph)) - 16384
}

#[inline]
fn trio_ps(ph: u32, q: &TrioPw) -> i32 {
    (if ph >= q.pw {
        (ph >> 16) as i32
    } else {
        0
    }) - q.psm
}

fn trio_naive(w: u8, ph: u32, q: &TrioPw) -> i32 {
    match w {
        TW_TRI => osc_tri(ph),
        TW_SAW => (ph >> 16) as i32 - 32768,
        TW_PLS => (if ph < q.pw { 32767 } else { -32768 }) - q.pdc,
        TW_ST => trio_st(ph),
        TW_PS => trio_ps(ph, q),
        _ => 0,
    }
}

fn trio_pass(
    w: u8,
    php: &mut u32,
    inc: u32,
    g: i32,
    q: &TrioPw,
    nz: &mut i32,
    nst: &mut i32,
    mix: &mut [i32],
    cr: &mut [i32],
    mut wx: Option<&mut [i16]>,
    n: usize,
) {
    let mut ph = *php;
    let pw = q.pw;
    let pdc = q.pdc;
    let mut z = *nz;
    match w {
        TW_TRI => {
            for i in 0..n {
                ph = ph.wrapping_add(inc);
                mix[i] += ((osc_tri(ph) as i64 * g as i64) >> 15) as i32;
            }
        }
        TW_SAW => {
            for i in 0..n {
                let o = ph;
                ph = ph.wrapping_add(inc);
                if ph < o {
                    let x = trio_frac(ph, inc);
                    trio_blep(-65536, x, g, cr, i);
                    if let Some(ref mut wx) = wx {
                        wx[i] = x as i16;
                    }
                }
                mix[i] += ((((ph >> 16) as i32 - 32768) as i64 * g as i64) >> 15) as i32;
            }
        }
        TW_PLS => {
            for i in 0..n {
                let o = ph;
                ph = ph.wrapping_add(inc);
                if ph < o {
                    let x = trio_frac(ph, inc);
                    trio_blep(65535, x, g, cr, i);
                    if let Some(ref mut wx) = wx {
                        wx[i] = x as i16;
                    }
                }
                if ph.wrapping_sub(pw) < o.wrapping_sub(pw) {
                    trio_blep(-65535, trio_frac(ph.wrapping_sub(pw), inc), g, cr, i);
                }
                mix[i] += ((((if ph < pw { 32767 } else { -32768 }) - pdc) as i64 * g as i64) >> 15)
                    as i32;
            }
        }
        TW_NOI => {
            for i in 0..n {
                let o = ph;
                ph = ph.wrapping_add(inc);
                if (o ^ ph) & 0x0800_0000 != 0 {
                    z = (noise32(nst) >> 16) as i32 - 32768;
                }
                mix[i] += ((z as i64 * g as i64) >> 15) as i32;
            }
        }
        TW_ST => {
            for i in 0..n {
                ph = ph.wrapping_add(inc);
                mix[i] += ((trio_st(ph) as i64 * g as i64) >> 15) as i32;
            }
        }
        TW_PS => {
            for i in 0..n {
                ph = ph.wrapping_add(inc);
                mix[i] += ((trio_ps(ph, q) as i64 * g as i64) >> 15) as i32;
            }
        }
        _ => {
            ph = ph.wrapping_add(inc.wrapping_mul(n as u32));
        }
    }
    *php = ph;
    *nz = z;
}

fn trio_ring(
    php: &mut u32,
    inc: u32,
    g: i32,
    mut p3: u32,
    inc3: u32,
    mix: &mut [i32],
    cr: &mut [i32],
    mut wx: Option<&mut [i16]>,
    n: usize,
) {
    let mut ph = *php;
    for i in 0..n {
        let o = ph;
        ph = ph.wrapping_add(inc);
        let o3 = p3;
        p3 = p3.wrapping_add(inc3);
        if let Some(ref mut wx) = wx {
            if ph < o {
                wx[i] = trio_frac(ph, inc) as i16;
            }
        }
        let s = osc_tri(ph);
        let sg = if p3 & 0x8000_0000 != 0 { -g } else { g };
        if (o3 ^ p3) & 0x8000_0000 != 0 {
            trio_blep(2 * s, trio_frac(p3 & 0x7FFF_FFFF, inc3), sg, cr, i);
        }
        mix[i] += ((s as i64 * sg as i64) >> 15) as i32;
    }
    *php = ph;
}

fn trio_sync(
    w: u8,
    php: &mut u32,
    inc: u32,
    g: i32,
    q: &TrioPw,
    wx: &[i16],
    mix: &mut [i32],
    cr: &mut [i32],
    n: usize,
) {
    let mut ph = *php;
    let pw = q.pw;
    let pdc = q.pdc;
    let pls = w == TW_PLS;
    for i in 0..n {
        let mut o = ph;
        ph = ph.wrapping_add(inc);
        if wx[i] >= 0 {
            let back = (wx[i] as u32).wrapping_mul(inc >> 15);
            let jump = trio_naive(w, 0, q) - trio_naive(w, ph.wrapping_sub(back), q);
            trio_blep(jump, wx[i] as i32, g, cr, i);
            ph = back;
            o = back;
        }
        if pls {
            if ph < o {
                trio_blep(65535, trio_frac(ph, inc), g, cr, i);
            }
            if ph.wrapping_sub(pw) < o.wrapping_sub(pw) {
                trio_blep(-65535, trio_frac(ph.wrapping_sub(pw), inc), g, cr, i);
            }
            mix[i] += ((((if ph < pw { 32767 } else { -32768 }) - pdc) as i64 * g as i64) >> 15) as i32;
        } else {
            if ph < o {
                trio_blep(-65536, trio_frac(ph, inc), g, cr, i);
            }
            mix[i] += ((((ph >> 16) as i32 - 32768) as i64 * g as i64) >> 15) as i32;
        }
    }
    *php = ph;
}

fn trio_inc(pitch16: i32, semi: i32, ct: i32, fine: i32, host_sr: u32) -> u32 {
    let d16 = ct * 16 / 100;
    let rem = ct * 16 - d16 * 100;
    let inc = pitch_inc_host(
        clamp_i32(pitch16 + semi * 16 + d16, 0, 2047) as u32,
        host_sr,
    );
    let adj = rem * 2367 / 16000 + fine;
    inc.wrapping_add((((inc >> 12) as i32).wrapping_mul(adj)) as u32)
}

fn signed_semi(p: u8) -> i32 {
    ((p as i32) - 64).clamp(-24, 24)
}

pub fn trio_note_on(v: &mut TrioVoiceState) {
    v.ph[0] = 0;
    v.ph[1] = 0x1C00_0000;
    v.ph[2] = 0x3800_0000;
    v.ic1 = 0;
    v.ic2 = 0;
    if v.nst == 0 {
        v.nst = 0x0246_8ACE;
    }
    v.nz = 0;
    v.prev = 0;
    v.drift = 0;
}

/// Clipper 1.2 `trio_spread` (UNISON).
pub fn trio_spread(v: &mut TrioVoiceState, r: u32, pitch16: i32, params: &[u8; 8]) {
    let int2 = signed_semi(params[1]);
    let int3 = signed_semi(params[2]);
    let dtn = params[3] as i32;
    v.ph[0] = v.ph[0].wrapping_add(r);
    v.ph[1] = v.ph[1].wrapping_add(uni_turns(r, pitch16, int2 * 16 + dtn * 16 / 100));
    v.ph[2] = v.ph[2].wrapping_add(uni_turns(r, pitch16, int3 * 16 - dtn * 16 / 100));
}

pub fn trio_render_block(
    v: &mut TrioVoiceState,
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
    let ws = &TRIO_SETS[(params[0] as usize) & 15];
    let w1 = ws.w[0];
    let w2 = ws.w[1];
    let w3 = ws.w[2];
    let ring = ws.flags & TRIO_RING != 0;
    let sync = ws.flags & TRIO_SYNC != 0;
    let g1 = ws.g[0] as i32;
    let g2 = ws.g[1] as i32;
    let g3 = ws.g[2] as i32;

    let base = pitch_inc_host(pitch16 as u32, host_sr);
    let inc1 = base;
    let fine = 0i32;
    let int2 = signed_semi(params[1]);
    let int3 = signed_semi(params[2]);
    let dtn = params[3] as i32;
    let inc2 = trio_inc(pitch16, int2, dtn, fine, host_sr);
    let inc3 = trio_inc(pitch16, int3, -dtn, fine, host_sr);

    let duty = clamp_i32((params[7] as i32) << 8, 768, 32000);
    let q = TrioPw {
        pw: (duty as u32) << 17,
        pdc: 2 * duty - 32768,
        psm: 32768 - ((duty * duty) >> 15),
    };

    let mode = (params[4] as usize) & 3;
    let reso = params[6] as i32;
    let k = 8192 - reso * 7168 / 127;
    let ma = TRIO_MIX[mode][0] as i32;
    let mut mb = TRIO_MIX[mode][1] as i32;
    let mc = TRIO_MIX[mode][2] as i32;
    if mode >= 2 {
        mb = -(k >> 2);
    }

    let mut nst = v.nst;
    let mut drift = v.drift;
    drift += ((((noise32(&mut nst) >> 22) as i32) - 512) - drift) >> 3;
    let cut = clamp_i32(((params[5] as i32) << 8) + drift, 0, 127 << 8);
    let idx = (cut >> 8) as usize;
    let mut g = SVF_G[idx] as i32;
    if idx < 127 {
        g += ((SVF_G[idx + 1] as i32 - g) * (cut & 255)) >> 8;
    }
    let a1 = ((4096u32 << 13) / (4096 + ((g * (g + k)) >> 12)) as u32) as i32;
    let a2 = (a1 * g) >> 12;
    let a3 = (a2 * g) >> 12;

    let mut mix = [0i32; CLIPPER_CTL as usize];
    let mut cr = [0i32; CLIPPER_CTL as usize + 1];
    let mut wx = [-1i16; CLIPPER_CTL as usize];
    let mut ph0 = v.ph[0];
    let mut ph1 = v.ph[1];
    let mut ph2 = v.ph[2];
    let ph3s = ph2;
    let mut ic1 = v.ic1;
    let mut ic2 = v.ic2;
    let mut nz = v.nz;
    let mut prev = v.prev;
    let amp_q = (amp * 32767.0).round().clamp(0.0, 32767.0) as i32;

    trio_pass(
        w3,
        &mut ph2,
        inc3,
        g3,
        &q,
        &mut nz,
        &mut nst,
        &mut mix,
        &mut cr,
        None,
        n,
    );
    if ring {
        trio_ring(
            &mut ph0,
            inc1,
            g1,
            ph3s,
            inc3,
            &mut mix,
            &mut cr,
            if sync { Some(&mut wx) } else { None },
            n,
        );
    } else {
        trio_pass(
            w1,
            &mut ph0,
            inc1,
            g1,
            &q,
            &mut nz,
            &mut nst,
            &mut mix,
            &mut cr,
            if sync { Some(&mut wx) } else { None },
            n,
        );
    }
    if sync {
        trio_sync(w2, &mut ph1, inc2, g2, &q, &wx, &mut mix, &mut cr, n);
    } else {
        trio_pass(
            w2,
            &mut ph1,
            inc2,
            g2,
            &q,
            &mut nz,
            &mut nst,
            &mut mix,
            &mut cr,
            None,
            n,
        );
    }

    let mut cur = prev;
    for i in 0..n {
        let mut x = cur + cr[i];
        cur = mix[i];
        let mut a = if x < 0 { -x } else { x };
        if a > 16000 {
            a = 16000 + (softclip((a - 16000) * 2) >> 1);
            x = if x < 0 { -a } else { a };
        }
        x >>= 1;
        let v3 = x - ic2;
        let v1 = (a1 * ic1 + a2 * v3) >> 13;
        let v2 = ic2 + ((a2 * ic1 + a3 * v3) >> 13);
        ic1 = 2 * v1 - ic1;
        ic2 = clamp_i32(2 * v2 - ic2, -150_000, 150_000);
        let a_bp = clamp_i32(ic1, -49152, 49152);
        ic1 = a_bp + ((ic1 - a_bp) >> 2);
        let mut y = (x * ma + v1 * mb + v2 * mc) >> 10;
        a = if y < 0 { -y } else { y };
        if a > 16000 {
            a = 16000 + (softclip((a - 16000) * 2) >> 1);
            y = if y < 0 { -a } else { a };
        }
        let o = mulq15(mulq15(y << 1, amp_q), voice_fs()) << 1;
        out[i] += q15_to_f32(o);
    }
    prev = cur + cr[n];

    v.ph[0] = ph0;
    v.ph[1] = ph1;
    v.ph[2] = ph2;
    v.ic1 = ic1;
    v.ic2 = ic2;
    v.nst = nst;
    v.nz = nz;
    v.prev = prev;
    v.drift = drift;
}

pub const TRIO_PRESETS: &[(&str, [u8; 8])] = &[
    ("FAT BASS", [0, 64, 52, 9, 0, 72, 45, 64]),
    ("MIN STAB", [0, 67, 71, 6, 0, 82, 20, 64]),
    ("SYNC LEAD", [9, 73, 64, 0, 0, 82, 30, 64]),
    ("RING BELL", [12, 71, 76, 0, 0, 100, 10, 64]),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trio_sets_saw3_gains() {
        assert_eq!(TRIO_SETS[0].g[0], TRIO_G3);
        assert_eq!(TRIO_SETS[0].flags, 0);
    }

    #[test]
    fn trio_frac_half() {
        let inc = 1u32 << 16;
        assert_eq!(trio_frac(inc / 2, inc), 16384);
    }

    #[test]
    fn osc_tri_zero_phase() {
        assert_eq!(osc_tri(0), -32768);
    }
}
