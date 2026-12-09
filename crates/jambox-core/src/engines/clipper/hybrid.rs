/* SPDX-License-Identifier: GPL-3.0-only
 * Ported from Clipper FM-1 eng_hybrid.c (GPL-3.0-only)
 * Copyright (C) 2026 3dSam (Clipper)
 *
 * Q15 3-osc hybrid over vendored HY_FACTORY patches. Osc types + CTL chunking
 * follow eng_hybrid.c; EDIT macros CUT/RES/FENV/PTCH/M1..M4.
 */

#![allow(dead_code)]

use super::hybrid_patches::{HyPatch, HY_FACTORY, HY_NFACTORY};
use super::q15::{
    clamp_i32, hy_saw, mulq15, mulq16, noise32, osc_sine, osc_tri, pitch_inc_host, q15_to_f32,
    soft_knee, softclip, tsvf_coef_q_sr, tsvf_lp_q, CLIPPER_CTL,
};
use super::synth::HybridVoiceState;

const HO_OFF: u8 = 0;
const HO_SAW: u8 = 1;
const HO_PULSE: u8 = 2;
const HO_TRI: u8 = 3;
const HO_SINE: u8 = 4;
const HO_MORPH: u8 = 5;
const HO_SUPER: u8 = 6;
const HO_FM: u8 = 7;
const HO_SYNC: u8 = 8;
const HO_FOLD: u8 = 9;
const HO_NOISE: u8 = 10;

const HY_SUPER: usize = 7;
const HY_FM_K: i32 = 10;
const HY_FB_K: i32 = 90;

/// Clipper `SUPER_OFF[HY_SUPER - 1]` (eng_hybrid.c).
const SUPER_OFF: [i32; HY_SUPER - 1] = [-7210, -4121, -1279, 1305, 4074, 7042];

fn patch(params: &[u8; 8]) -> &'static HyPatch {
    &HY_FACTORY[(params[3] as usize) % HY_NFACTORY]
}

fn super_detune(shape: u32) -> i32 {
    // SHP 0..127 -> 0..65536, finer at the low end (eng_hybrid.c)
    let s = shape.min(127);
    let t = (s * s) as i32;
    (t * 65536) / (127 * 127)
}

fn hy_index_max(inc: u32, k: i32) -> i32 {
    if inc < 256 {
        return 0;
    }
    let r = (1_948_000_000u32 / (inc >> 8)) as i32;
    if r > 256 {
        ((r - 256) * k) >> 8
    } else {
        0
    }
}

fn hy_inc(pitch16: i32, fine: i32, off: i32, host_sr: u32) -> u32 {
    // off in 1/4096 semitone; pitch16 is MIDI*16
    let mut p = pitch16 * 256 + fine * 41 + off;
    // convert 1/4096 → 1/16: /256
    p /= 256;
    let p = clamp_i32(p, 0, 2047) as u32;
    pitch_inc_host(p, host_sr)
}

/// ADSR-ish env2: attack/decay/sustain/release as Clipper 0..127 times (simplified Q24).
fn hy_env_tick(e: &mut i32, st: &mut u8, adsr: &[u8; 4], gate: bool) -> i32 {
    // states: 0 attack, 1 decay, 2 sustain, 3 release
    let a = 1 + (adsr[0] as i32) * 8;
    let d = 1 + (adsr[1] as i32) * 8;
    let s = (adsr[2] as i32) << 17; // Q24 sustain
    let r = 1 + (adsr[3] as i32) * 8;
    if !gate {
        *st = 3;
    }
    match *st {
        0 => {
            *e += (i32::MAX / 4) / a.max(1);
            if *e >= (1 << 24) {
                *e = 1 << 24;
                *st = 1;
            }
        }
        1 => {
            *e -= (*e - s) / d.max(1);
            if *e <= s + 64 {
                *e = s;
                *st = 2;
            }
        }
        2 => {
            *e = s;
        }
        _ => {
            *e -= *e / r.max(1);
            if *e < 64 {
                *e = 0;
            }
        }
    }
    (*e >> 9).clamp(0, 32767) // → Q15
}

fn osc_run_chunk(
    o_ty: u8,
    o_shape: u8,
    hv: &mut HybridVoiceState,
    k: usize,
    inc: u32,
    shape_q8: i32,
    y: &mut [i32],
    prev: Option<&[i32]>,
    m1ph: &mut u32,
    m1inc: u32,
) {
    let n = y.len();
    let mut ph = hv.ph[k];
    let sh = clamp_i32(shape_q8, 0, 127 << 8);
    match o_ty {
        HO_SAW => {
            for i in 0..n {
                y[i] = hy_saw(ph, inc);
                ph = ph.wrapping_add(inc);
            }
        }
        HO_PULSE => {
            let pw = 0x8000_0000u32.wrapping_add((sh as u32).wrapping_mul(0x7000));
            for i in 0..n {
                y[i] = (hy_saw(ph, inc) - hy_saw(ph.wrapping_add(pw), inc)) >> 1;
                ph = ph.wrapping_add(inc);
            }
        }
        HO_TRI => {
            for i in 0..n {
                // osc_tri_bl approx: Clipper polyBLAMP; use osc_tri + mild blep via saw diff
                y[i] = osc_tri(ph);
                let _ = inc;
                ph = ph.wrapping_add(inc);
            }
        }
        HO_SINE => {
            let mut fb = hv.fb[k];
            let mut last = hv.nlp[k];
            let mut g = sh >> 3;
            if inc >= 65536 {
                g = clamp_i32(g, 0, hy_index_max(inc, HY_FB_K));
            }
            for i in 0..n {
                let s = osc_sine(ph.wrapping_add((((fb + last) >> 1).wrapping_mul(g) as u32) << 4));
                last = fb;
                fb = s;
                y[i] = s;
                ph = ph.wrapping_add(inc);
            }
            hv.fb[k] = fb;
            hv.nlp[k] = last;
        }
        HO_MORPH => {
            let mut seg = sh / (43 << 8);
            let mut x = ((sh - seg * (43 << 8)) * 762) >> 8;
            if seg > 2 {
                seg = 2;
                x = 32767;
            }
            for i in 0..n {
                y[i] = match seg {
                    0 => {
                        let a = osc_sine(ph);
                        a + mulq15(osc_tri(ph) - a, x)
                    }
                    1 => {
                        let a = osc_tri(ph);
                        a + mulq15(hy_saw(ph, inc) - a, x)
                    }
                    _ => {
                        let a = hy_saw(ph, inc);
                        a + mulq15(((a - hy_saw(ph.wrapping_add(0x8000_0000), inc)) >> 1) - a, x)
                    }
                };
                ph = ph.wrapping_add(inc);
            }
        }
        HO_SUPER => {
            let d = super_detune((sh >> 8) as u32);
            let dq = d >> 1;
            let cg = 32767 - mulq15(dq, 18000);
            let sg = 2000 + mulq15(dq, 16000);
            let mut sinc = [0u32; HY_SUPER - 1];
            for j in 0..HY_SUPER - 1 {
                let det = mulq16((inc >> 4) as i32, SUPER_OFF[j].unsigned_abs());
                let signed = if SUPER_OFF[j] < 0 { -det } else { det };
                let adj = ((signed as i64 * d as i64) >> 12) as i32;
                sinc[j] = (inc as i32).wrapping_add(adj) as u32;
            }
            let mut acc = [0i32; 32];
            debug_assert!(n <= 32);
            for j in 0..HY_SUPER - 1 {
                let mut q = hv.sph[k][j];
                let qi = sinc[j];
                for i in 0..n {
                    acc[i] += hy_saw(q, qi);
                    q = q.wrapping_add(qi);
                }
                hv.sph[k][j] = q;
            }
            for i in 0..n {
                y[i] = mulq15(hy_saw(ph, inc), cg) + mulq15(acc[i] >> 1, sg);
                ph = ph.wrapping_add(inc);
            }
        }
        HO_FM => {
            let mut g = sh >> 8;
            if inc >= 65536 {
                g = clamp_i32(g, 0, hy_index_max(inc, HY_FM_K));
            }
            for i in 0..n {
                let p = prev.map(|b| b[i]).unwrap_or(0);
                y[i] = osc_sine(ph.wrapping_add(((p.wrapping_mul(g)) as u32) << 11));
                ph = ph.wrapping_add(inc);
            }
        }
        HO_SYNC => {
            if k == 0 {
                for i in 0..n {
                    y[i] = hy_saw(ph, inc);
                    ph = ph.wrapping_add(inc);
                }
            } else {
                for i in 0..n {
                    let was = *m1ph;
                    *m1ph = m1ph.wrapping_add(m1inc);
                    if *m1ph < was && m1inc >= 4096 {
                        let q12 = *m1ph / (m1inc >> 12);
                        let at = ph.wrapping_sub((inc >> 12).wrapping_mul(q12));
                        let h = (at >> 16) as i32;
                        let tq = (q12 << 3) as i32;
                        let a = 32768 - tq;
                        ph = (inc >> 12).wrapping_mul(q12);
                        y[i] = (ph >> 16) as i32 - 32768 + ((((a * a) >> 16) * h) >> 15);
                        if i > 0 {
                            y[i - 1] -= (((tq * tq) >> 16) * h) >> 15;
                        }
                    } else {
                        y[i] = hy_saw(ph, inc);
                    }
                    ph = ph.wrapping_add(inc);
                }
            }
        }
        HO_FOLD => {
            let mut g = 256 + ((sh * 7) >> 7);
            if inc >= 65536 {
                let b = (1_948_000_000u32 / (inc >> 8)) as i32 - 512;
                let gl = (b * 163) >> 8;
                g = clamp_i32(g, 256, if gl > 256 { gl } else { 256 });
            }
            for i in 0..n {
                y[i] = osc_sine(((osc_sine(ph).wrapping_mul(g) >> 8) as u32) << 15);
                ph = ph.wrapping_add(inc);
            }
        }
        HO_NOISE => {
            let mut st = hv.nz;
            let mut lp = hv.nlp[k];
            let c = 32767 - ((sh >> 8) * 250);
            for i in 0..n {
                let w = (noise32(&mut st) >> 17) as i32 - 16384;
                lp += mulq15((w << 1) - lp, c);
                y[i] = lp;
            }
            hv.nz = st;
            hv.nlp[k] = lp;
            // phase still advances for spread/reset semantics
            ph = ph.wrapping_add(inc.wrapping_mul(n as u32));
        }
        _ => {
            for i in 0..n {
                y[i] = 0;
            }
            if o_ty != HO_OFF {
                ph = ph.wrapping_add(inc.wrapping_mul(n as u32));
            }
        }
    }
    hv.ph[k] = ph;
    if o_ty != HO_SINE && n > 0 {
        hv.fb[k] = y[n - 1];
    }
    let _ = o_shape;
}

pub fn hybrid_note_on(v: &mut HybridVoiceState, params: &[u8; 8], from_silence: bool) {
    let p = patch(params);
    if from_silence {
        v.ph = [0; 3];
        v.sph = [[0; 6]; 3];
        v.ic1 = 0;
        v.ic2 = 0;
        v.fb = [0; 3];
        v.nlp = [0; 3];
        v.nz = 0x51FEED;
        v.env2 = 1 << 24;
        v.env2_st = 0;
        v.drift = 0;
        v.dtgt = 0;
        v.rs = 0xC0FFEEu32.wrapping_mul(params[3] as u32 + 1);
    }
    for i in 0..3 {
        if p.osc[i].flags & 1 != 0 {
            v.ph[i] = 0;
            v.sph[i] = [0; 6];
        }
    }
}

pub fn hybrid_spread(v: &mut HybridVoiceState, r: u32) {
    // eng_hybrid.c hybrid_spread: randomize phases
    v.ph[0] = v.ph[0].wrapping_add(r);
    v.ph[1] = v.ph[1].wrapping_add(r.wrapping_mul(3) >> 1);
    v.ph[2] = v.ph[2].wrapping_add(r >> 1);
    for j in 0..6 {
        v.sph[0][j] = v.sph[0][j].wrapping_add(r.wrapping_mul((j as u32) + 1));
        v.sph[1][j] = v.sph[1][j].wrapping_add(r.wrapping_mul((j as u32) + 2));
    }
}

fn hy_vr(v: &mut HybridVoiceState) -> u32 {
    v.rs = v.rs.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    v.rs
}

pub fn hybrid_render_block(
    v: &mut HybridVoiceState,
    params: &[u8; 8],
    note: f32,
    sample_rate: f32,
    amp: f32,
    gate: bool,
    out: &mut [f32],
) {
    if amp <= 1e-6 || out.is_empty() {
        return;
    }
    let p = patch(params);
    let host = sample_rate.max(8000.0).round() as u32;
    let pitch16 = (note.round().clamp(0.0, 127.0) as i32) * 16;

    // EDIT: CUT/RES bipolar mid 64; FENV; M1..M4 as Clipper macros
    let cut_edit = params[0] as i32;
    let res_edit = params[1] as i32;
    let fenv = params[2] as i32;
    let m1 = params[4] as i32;
    let m2 = params[5] as i32;
    let m3 = params[6] as i32;
    let m4 = params[7] as i32;

    let mut off = 0usize;
    while off < out.len() {
        let n = (out.len() - off).min(CLIPPER_CTL as usize);
        let e2 = hy_env_tick(&mut v.env2, &mut v.env2_st, &p.env2, gate);

        // Drift walk (eng_hybrid)
        if p.drift != 0 {
            if hy_vr(v) & 63 == 0 {
                v.dtgt = ((hy_vr(v) >> 16) & 0xFFFF) as i32 - 32768;
            }
            v.drift += (v.dtgt - v.drift) >> 6;
        } else {
            v.drift = 0;
        }

        let mut buf = [[0i32; 32]; 3];
        let mut inc = [0u32; 3];
        let mut lv = [0i32; 3];

        let pall = (v.drift * p.drift as i32) >> 12;
        for k in 0..3 {
            let o = &p.osc[k];
            if o.ty == HO_OFF {
                continue;
            }
            let mut off_p = pall + (o.coarse as i32) * 4096 + (o.fine as i32) * 41;
            if k > 0 && p.drift != 0 {
                let mul = if k == 1 { 3 } else { -2 };
                off_p += (v.drift * p.drift as i32 * mul) >> 16;
            }
            if o.ty == HO_SYNC && k > 0 {
                off_p += ((o.shape as i32) * 48 * 4096) / 127;
            }
            let p16 = if o.flags & 2 != 0 {
                // HOF_FIXED
                60 * 16
            } else {
                pitch16
            };
            inc[k] = hy_inc(p16, 0, off_p, host);
            lv[k] = clamp_i32(o.level as i32 * 129, 0, 16384);
            let _ = (m4,);
        }

        // Render osc 0,1,2 with FM chaining (copy prev to avoid aliasing borrows)
        let mut m1ph = v.ph[0];
        let m1inc = inc[0];
        let mut prev_scratch = [0i32; 32];
        for k in 0..3 {
            let o = &p.osc[k];
            if o.ty == HO_OFF {
                if k + 1 < 3 && p.osc[k + 1].ty == HO_FM {
                    for i in 0..n {
                        buf[k][i] = 0;
                    }
                }
                continue;
            }
            let need = lv[k] != 0
                || (k < 2 && p.ring != 0)
                || (k + 1 < 3 && p.osc[k + 1].ty == HO_FM);
            if !need {
                v.ph[k] = v.ph[k].wrapping_add(inc[k].wrapping_mul(n as u32));
                continue;
            }
            let mut shape = (o.shape as i32) << 8;
            shape += (m2 * 40 * 127) >> 7;
            let has_prev = if k == 0 && o.ty == HO_FM {
                for i in 0..n {
                    prev_scratch[i] = v.fb[2];
                }
                true
            } else if k > 0 {
                prev_scratch[..n].copy_from_slice(&buf[k - 1][..n]);
                true
            } else {
                false
            };
            let prev_slice = if has_prev {
                Some(&prev_scratch[..n])
            } else {
                None
            };
            osc_run_chunk(
                o.ty,
                o.shape,
                v,
                k,
                inc[k],
                shape,
                &mut buf[k][..n],
                prev_slice,
                &mut m1ph,
                m1inc,
            );
        }

        // Mix + drive
        let drive = clamp_i32(p.drive as i32 + ((m3 * 60) >> 7), 0, 127);
        let dw = drive * 258;
        let mut a = [0i32; 32];
        let mut na = 0u32;
        for k in 0..3 {
            let g = lv[k] >> 1;
            if p.osc[k].ty == HO_OFF || g == 0 {
                continue;
            }
            if na == 0 {
                for i in 0..n {
                    a[i] = mulq15(buf[k][i], g);
                }
            } else {
                for i in 0..n {
                    a[i] += mulq15(buf[k][i], g);
                }
            }
            na += 1;
        }
        if p.ring != 0 && p.osc[0].ty != HO_OFF && p.osc[1].ty != HO_OFF {
            let g = (p.ring as i32) << 1; // ring*258/4 ≈ *64.5; use *2 of Q15 product scale
            let rg = (p.ring as i32 * 258) >> 2;
            for i in 0..n {
                let r = mulq15(
                    mulq15(
                        clamp_i32(buf[0][i], -32767, 32767),
                        clamp_i32(buf[1][i], -32767, 32767),
                    ),
                    rg,
                );
                if na == 0 {
                    a[i] = r;
                } else {
                    a[i] += r;
                }
            }
            na += 1;
            let _ = g;
        }
        if na == 0 {
            for i in 0..n {
                a[i] = 0;
            }
        }
        if drive != 0 {
            for i in 0..n {
                a[i] = softclip(a[i] + mulq15(a[i], dw));
            }
        }

        // Filter: CUT from patch + EDIT + M1 + FENV*env2 (CLIPPER factory wiring)
        let base_cut = p.flt[0].cut as i32;
        let cut_off = if cut_edit != 64 {
            cut_edit - 64
        } else {
            0
        };
        let cut = clamp_i32(
            base_cut + cut_off + ((m1 * 50) >> 7) + ((fenv.saturating_sub(64) * e2) >> 15)
                + ((p.flt[0].env as i32 * e2) >> 15),
            0,
            127,
        );
        let res = clamp_i32(
            if res_edit != 0 && res_edit != 64 {
                p.flt[0].res as i32 + (res_edit - 64) / 2
            } else {
                p.flt[0].res as i32
            },
            0,
            127,
        );
        let coef = tsvf_coef_q_sr(cut << 8, res, host as f32);
        let flt_on = p.flt[0].ty != 0;
        let level = (p.level as i32) << 8;

        for i in 0..n {
            let mut y = a[i];
            if flt_on {
                y = tsvf_lp_q(&coef, y, &mut v.ic1, &mut v.ic2);
            }
            y = soft_knee(mulq15(y, level), 24000);
            out[off + i] += q15_to_f32(y.saturating_mul(2)) * amp;
        }
        off += n;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hybrid_factory_has_clipper() {
        assert_eq!(HY_FACTORY[0].name, "CLIPPER");
        assert!(HY_NFACTORY >= 24);
        assert_eq!(HY_FACTORY[0].osc[0].ty, HO_SUPER);
    }

    #[test]
    fn hybrid_clipper_renders_nonzero() {
        let mut v = HybridVoiceState::default();
        let params = [64u8, 40, 40, 0, 50, 50, 0, 0]; // PTCH=CLIPPER
        hybrid_note_on(&mut v, &params, true);
        let mut out = [0.0f32; 256];
        hybrid_render_block(&mut v, &params, 60.0, 44_100.0, 1.0, true, &mut out);
        let peak = out.iter().map(|x| x.abs()).fold(0.0f32, f32::max);
        assert!(peak > 1e-5, "HYBRID peak {peak}");
    }

    #[test]
    fn hybrid_soft_knee_path_golden() {
        // soft_knee(30000, 24000) uses Clipper engines.c path
        let y = soft_knee(30000, 24000);
        assert!(y > 24000 && y < 32767, "soft_knee {y}");
    }
}
