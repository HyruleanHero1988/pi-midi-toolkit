/* SPDX-License-Identifier: GPL-3.0-only
 * Fixed-point Clipper DSP primitives from firmware/src/dsp.c and engines.c.
 * Copyright (C) 2026 Leo Kuroshita (@kurogedelic), Hügelton Instruments
 * Copyright (C) 2026 3dSam (Clipper) — soft_knee / hy_saw usage sites
 */

#![allow(dead_code)]

use super::tables::{PITCH_OCT, SINE, SVF_G, TANH_Q15, VOICE_FS};

pub use super::tables::{CLIPPER_CTL, CLIPPER_FS};

#[inline]
pub fn mulq15(a: i32, b: i32) -> i32 {
    (a * b) >> 15
}

/// `a * k / 65536` without requiring a 64-bit multiply path for the high half (`dsp.c`).
#[inline]
pub fn mulq16(a: i32, k: u32) -> i32 {
    ((a >> 16) * k as i32) + ((((a as u32) & 0xFFFF) * k) >> 16) as i32
}

#[inline]
pub fn clamp_i32(v: i32, lo: i32, hi: i32) -> i32 {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

/// Phase increment for pitch in 1/16 semitone (MIDI 0..127 → 0..2047), at Clipper FS=44100.
#[inline]
pub fn pitch_inc(mut p: u32) -> u32 {
    if p > 2047 {
        p = 2047;
    }
    let k = (2047 - p) / 192;
    PITCH_OCT[(p + 192 * k - (2048 - 192)) as usize] >> k
}

/// Scale a Clipper-FS phase increment to the host sample rate.
#[inline]
pub fn pitch_inc_host(p: u32, host_sr: u32) -> u32 {
    let inc = pitch_inc(p);
    if host_sr == 0 || host_sr == CLIPPER_FS {
        return inc;
    }
    ((inc as u64 * CLIPPER_FS as u64) / host_sr as u64) as u32
}

#[inline]
pub fn softclip(x: i32) -> i32 {
    let a = if x < 0 { -x } else { x };
    let i = (a >> 8) as usize;
    let y = if i >= 256 {
        TANH_Q15[256] as i32
    } else {
        let a0 = TANH_Q15[i] as i32;
        let a1 = TANH_Q15[i + 1] as i32;
        a0 + (((a1 - a0) * (a & 255)) >> 8)
    };
    if x < 0 {
        -y
    } else {
        y
    }
}

/// Linear up to `k`, then only the peaks saturate (`engines.c`).
#[inline]
pub fn soft_knee(y: i32, k: i32) -> i32 {
    let a = if y < 0 { -y } else { y };
    if a <= k {
        return y;
    }
    let a = k + (softclip((a - k) * 2) >> 1);
    if y < 0 {
        -a
    } else {
        a
    }
}

#[inline]
pub fn sine_i(ph: u32) -> i32 {
    let i = (ph >> 22) as usize;
    let a = SINE[i] as i32;
    let b = SINE[(i + 1) & 1023] as i32;
    a + (((b - a) * ((ph >> 7) & 0x7FFF) as i32) >> 15)
}

#[inline]
pub fn osc_sine(ph: u32) -> i32 {
    sine_i(ph)
}

#[inline]
pub fn blep(ph: u32, inc: u32) -> i32 {
    let d = inc >> 15;
    if d == 0 {
        return 0;
    }
    if ph < inc {
        let x = (ph / d) as i32;
        return x + x - ((x * x) >> 15) - 32768;
    }
    if ph > u32::MAX - inc {
        let x = -(((u32::MAX - ph) / d) as i32);
        return ((x * x) >> 15) + x + x + 32768;
    }
    0
}

#[inline]
pub fn osc_tri(ph: u32) -> i32 {
    let s = (ph >> 15) as i32; // 0..131071
    if s < 65536 {
        s - 32768
    } else {
        98303 - s
    }
}

#[inline]
pub fn osc_saw(ph: u32, inc: u32) -> i32 {
    ((ph >> 16) as i32 - 32768) - blep(ph, inc)
}

/// Clipper `osc_pulse`: difference of two saws at pulse width `pw` (Q32).
#[inline]
pub fn osc_pulse(ph: u32, inc: u32, pw: u32) -> i32 {
    (osc_saw(ph, inc) - osc_saw(ph.wrapping_add(pw), inc)) >> 1
}

/// Clipper `blamp_res`: `(1 - x)^3 / 6` in Q15, `x = dist / (d << 15)`.
#[inline]
fn blamp_res(dist: u32, d: u32) -> i32 {
    let mut c = 32768 - (dist / d) as i32;
    c = (((c * c) >> 15) * c) >> 15;
    (c * 5461) >> 15
}

/// Clipper 0.2 band-limited triangle (`osc_tri_bl`): polyBLAMP at slope corners.
#[inline]
pub fn osc_tri_bl(ph: u32, inc: u32) -> i32 {
    let mut s = osc_tri(ph);
    let d_slope = (inc >> 14) as i32;
    let d = inc >> 15;
    if d == 0 {
        return s;
    }
    // Bottom corner (slope up: +D)
    let q = ph;
    if q < inc {
        s += (d_slope * blamp_res(q, d)) >> 15;
    } else if (!q) < inc {
        s += (d_slope * blamp_res(!q, d)) >> 15;
    }
    // Top corner (slope down: -D)
    let q = ph.wrapping_sub(0x8000_0000);
    if q < inc {
        s -= (d_slope * blamp_res(q, d)) >> 15;
    } else if (!q) < inc {
        s -= (d_slope * blamp_res(!q, d)) >> 15;
    }
    s
}

/// Clipper `uni_turns`: map unison phase offset `r` from pitch `p16` onto detuned osc `p16+d16`.
#[inline]
pub fn uni_turns(r: u32, p16: i32, d16: i32) -> u32 {
    let b = pitch_inc(clamp_i32(p16, 0, 2047) as u32);
    if b == 0 {
        return r;
    }
    let a = pitch_inc(clamp_i32(p16 + d16, 0, 2047) as u32);
    ((r as u64 * a as u64) / b as u64) as u32
}

/// Clipper filter MODEL enum (`core.h` FM_*); groovebox default is `FM_SVF`.
pub const FM_SVF: i32 = 1;
pub const FM_MOOG: i32 = 2;
pub const FM_MS20: i32 = 3;
pub const FM_DIODE: i32 = 4;
pub const FM_SEM: i32 = 5;
pub const FM_NOTCH: i32 = 6;
pub const FM_BP: i32 = 7;
pub const FM_HP: i32 = 8;

#[derive(Clone, Copy, Default)]
pub struct LadderCoef {
    pub g: i32,
    pub h: i32,
    pub g4: i32,
    pub inv: i32,
    pub k: i32,
}

#[inline]
fn mul_sh(a: i32, b: i32, sh: i32) -> i32 {
    ((a as i64 * b as i64) >> sh) as i32
}

/// Clipper `ladder_coef` (Zavalishin TPT Moog ladder).
#[inline]
pub fn ladder_coef(cut: i32, res: i32) -> LadderCoef {
    let cut = clamp_i32(cut, 0, 127 << 8);
    let i = (cut >> 8) as usize;
    let mut g = SVF_G[i] as i32;
    if i < 127 {
        g += ((SVF_G[i + 1] as i32 - g) * (cut & 255)) >> 8;
    }
    g = clamp_i32(g, 1, 3 * 4096);
    let g_coef = (((g as u32) << 16) / (4096 + g) as u32) as i32;
    let g2 = mul_sh(g_coef, g_coef, 16);
    let k = clamp_i32(res, 0, 127) * 16900 / 127;
    let g4 = mul_sh(g2, g2, 16);
    let inv = (0xFFFF_FFFFu32 / (65536u32.wrapping_add(mul_sh(k, g4, 12) as u32))) as i32;
    LadderCoef {
        g: g_coef,
        h: 65536 - g_coef,
        g4,
        inv,
        k,
    }
}

/// Clipper `ladder_tick`: input full-scale, output ~full-scale (caller often `>> 1`).
#[inline]
pub fn ladder_tick(c: &LadderCoef, x: i32, s: &mut [i32; 4]) -> i32 {
    let mut inn = (clamp_i32(x, -131_072, 131_072) as i64) << 12;
    inn += (inn * c.k as i64) >> 13;
    let g = c.g as i64;
    let mut ss = (g * s[0] as i64 >> 16) + s[1] as i64;
    ss = (g * ss >> 16) + s[2] as i64;
    ss = (g * ss >> 16) + s[3] as i64;
    ss = (c.h as i64 * ss) >> 16;
    let y = ((((c.g4 as i64 * inn) >> 16) + ss) * c.inv as i64) >> 16;
    let u = inn - ((c.k as i64 * y) >> 12);
    let h = u >> 13;
    let mut uq = if h <= -65536 || h >= 65536 {
        (softclip(if h < 0 { -65536 } else { 65536 }) as i64) << 13
    } else {
        ((softclip(h as i32) as i64) << 13) + (u - (h << 13))
    };
    for j in 0..4 {
        let v = ((g * (uq - s[j] as i64) + 32768) >> 16) as i32;
        uq = v as i64 + s[j] as i64;
        s[j] = (uq as i32) + v;
    }
    ((uq + 2048) >> 12) as i32
}

/// Clipper `acid_block_k`: `DECAY_K[idx]^32` in Q16 (five squarings for CTL=32).
#[inline]
pub fn acid_block_k(idx: u32) -> i32 {
    let mut k = super::tables::DECAY_K[(idx & 127) as usize] as u32;
    for _ in 0..5 {
        k = (k.wrapping_mul(k)) >> 16;
    }
    k as i32
}

/// Clipper `zdf_t` (Q16 gains; `k` Q12) for MS20 / DIODE MODELs.
#[derive(Clone, Copy, Default)]
pub struct ZdfCoef {
    pub g: i32,
    pub h: i32,
    pub g1: i32,
    pub h1: i32,
    pub pg: i32,
    pub inv: i32,
    pub k: i32,
}

/// Clipper `fmod_t`: FX > FILTER > MODL circuit for ANALOG / WAVE / VECTOR.
#[derive(Clone, Copy, Default)]
pub struct FmodCoef {
    pub model: u8,
    pub sv: TsvfCoefQ,
    /// SVF-family damping Q12 (SEM / NOTCH / BP / HP).
    pub k: i32,
    pub lad: LadderCoef,
    pub z: ZdfCoef,
}

#[inline]
fn clamp64(x: i64, lo: i64, hi: i64) -> i64 {
    if x < lo {
        lo
    } else if x > hi {
        hi
    } else {
        x
    }
}

/// Clipper `zdf_sat`: ladder tanh at 65536 (Q12).
#[inline]
pub fn zdf_sat(u: i64) -> i32 {
    let h = u >> 13;
    if h <= -65536 || h >= 65536 {
        return softclip(if h < 0 { -65536 } else { 65536 }) << 13;
    }
    (softclip(h as i32) << 13) + (u - (h << 13)) as i32
}

/// Clipper `fmod_g`: prewarped g (Q12) from `SVF_G[]`.
#[inline]
pub fn fmod_g(cut: i32) -> i32 {
    let cut = clamp_i32(cut, 0, 127 << 8);
    let i = (cut >> 8) as usize;
    let mut g = SVF_G[i] as i32;
    if i < 127 {
        g += ((SVF_G[i + 1] as i32 - g) * (cut & 255)) >> 8;
    }
    clamp_i32(g, 1, 3 * 4096)
}

/// Clipper `fmod_coef` (`dsp.c`): cut 0..127<<8, res 0..127.
#[inline]
pub fn fmod_coef(model: i32, cut: i32, res: i32) -> FmodCoef {
    let mut f = FmodCoef {
        model: model as u8,
        ..Default::default()
    };
    let res = clamp_i32(res, 0, 127);
    if model == FM_MOOG {
        f.lad = ladder_coef(cut, res);
    } else if model == FM_MS20 || model == FM_DIODE {
        let g = fmod_g(cut);
        let g_coef = (((g as u32) << 16) / (4096 + g) as u32) as i32;
        f.z.g = g_coef;
        f.z.h = 65536 - g_coef;
        let g2 = mul_sh(g_coef, g_coef, 16);
        if model == FM_MS20 {
            f.z.k = res * 9000 / 127;
            f.z.pg = g2;
        } else {
            let g1 = g >> 1;
            f.z.g1 = (((g1 as u32) << 16) / (4096 + g1) as u32) as i32;
            f.z.h1 = 65536 - f.z.g1;
            f.z.k = res * 19000 / 127;
            f.z.pg = mul_sh(mul_sh(f.z.g1, g2, 16), g_coef, 16);
        }
        f.z.inv = (0xFFFF_FFFFu32
            / (65536u32.wrapping_add(mul_sh(f.z.k, f.z.pg, 12) as u32))) as i32;
    } else {
        let r = if model == FM_SEM {
            res * 100 / 127
        } else {
            res
        };
        f.sv = tsvf_coef_q(cut, r);
        f.k = 8192 - r * 7600 / 127;
    }
    f
}

/// Clipper `fmod_tick`: full-scale in → half-scale out (same as `tsvf_lp(x/2)` / `ladder_tick>>1`).
#[inline]
pub fn fmod_tick(f: &FmodCoef, x: i32, sv: &mut [i32; 2], ls: &mut [i32; 4]) -> i32 {
    match f.model as i32 {
        FM_MOOG => ladder_tick(&f.lad, x, ls) >> 1,
        FM_MS20 => {
            let z = &f.z;
            let mut inn = (clamp_i32(x, -131_072, 131_072) as i64) << 12;
            inn += (inn * z.k as i64) >> 14;
            let s = ((((z.g as i64 * ls[0] as i64) >> 16) * z.h as i64) >> 16)
                + ((z.h as i64 * ls[1] as i64) >> 16);
            let y = ((((z.pg as i64 * inn) >> 16) + s) * z.inv as i64) >> 16;
            let mut u = clamp64(
                inn - ((z.k as i64 * zdf_sat(y) as i64) >> 12),
                -400_000_000,
                400_000_000,
            ) as i32;
            let v = (((z.g as i64 * (u as i64 - ls[0] as i64) + 32768) >> 16) as i32);
            u = v + ls[0];
            ls[0] = u + v;
            let v = (((z.g as i64 * (u as i64 - ls[1] as i64) + 32768) >> 16) as i32);
            u = v + ls[1];
            ls[1] = u + v;
            (u + 4096) >> 13
        }
        FM_DIODE => {
            let z = &f.z;
            let mut inn = (clamp_i32(x, -131_072, 131_072) as i64) << 12;
            inn += (inn * z.k as i64) >> 13;
            let mut t = ((z.g as i64 * ls[1] as i64) >> 16) + ls[2] as i64;
            t = ((z.g as i64 * t) >> 16) + ls[3] as i64;
            t = (z.h as i64 * t) >> 16;
            let mut s = mul_sh(mul_sh(mul_sh(z.g, z.g, 16), z.g, 16), z.h1, 16) as i64;
            s = ((s * ls[0] as i64) >> 16) + t;
            let y = ((((z.pg as i64 * inn) >> 16) + s) * z.inv as i64) >> 16;
            let mut u = zdf_sat(inn - ((z.k as i64 * y) >> 12));
            let v = (((z.g1 as i64 * (u as i64 - ls[0] as i64) + 32768) >> 16) as i32);
            u = v + ls[0];
            ls[0] = u + v;
            for j in 1..4 {
                let v = (((z.g as i64 * (u as i64 - ls[j] as i64) + 32768) >> 16) as i32);
                u = v + ls[j];
                ls[j] = u + v;
            }
            (u + 4096) >> 13
        }
        FM_SVF => {
            let (s0, s1) = sv.split_at_mut(1);
            tsvf_lp_q(&f.sv, x >> 1, &mut s0[0], &mut s1[0])
        }
        _ => {
            // SEM / NOTCH / BP / HP
            let c = &f.sv;
            let mut inn = x >> 1;
            if f.model as i32 == FM_SEM {
                let a = if inn < 0 { -inn } else { inn };
                if a > 12000 {
                    let soft = 12000 + (softclip((a - 12000) * 2) >> 1);
                    inn = if inn < 0 { -soft } else { soft };
                }
            }
            let v3 = inn - sv[1];
            let v1 = (c.a1 * sv[0] + c.a2 * v3) >> 13;
            let v2 = sv[1] + ((c.a2 * sv[0] + c.a3 * v3) >> 13);
            sv[0] = clamp_i32(2 * v1 - sv[0], -150_000, 150_000);
            sv[1] = clamp_i32(2 * v2 - sv[1], -150_000, 150_000);
            match f.model as i32 {
                FM_NOTCH => inn - ((f.k * v1) >> 12),
                FM_BP => (f.k * v1) >> 12,
                FM_HP => inn - ((f.k * v1) >> 12) - v2,
                _ => v2, // SEM → LP
            }
        }
    }
}

/// Clamp Clipper `P_FMODEL` into `FM_SVF..=FM_HP` (engines.c `fm_model` without duck).
#[inline]
pub fn fm_model_clamp(model: i32) -> i32 {
    clamp_i32(model, FM_SVF, FM_HP)
}

/// Band-limited saw used by HYBRID / STRINGS (`eng_hybrid.c` hy_saw).
#[inline]
pub fn hy_saw(ph: u32, inc: u32) -> i32 {
    let mut s = (ph >> 16) as i32 - 32768;
    if ph.wrapping_add(inc) < (inc << 1) {
        s -= blep(ph, inc);
    }
    s
}

#[derive(Clone, Copy, Default)]
pub struct TsvfCoefQ {
    pub a1: i32,
    pub a2: i32,
    pub a3: i32,
}

/// `cut`: 0..127 << 8. Uses Clipper SVF_G table (built for FS=44100).
#[inline]
pub fn tsvf_coef_q(cut: i32, reso: i32) -> TsvfCoefQ {
    let k = 8192 - reso * 7600 / 127;
    let cut = clamp_i32(cut, 0, 127 << 8);
    let i = (cut >> 8) as usize;
    let mut g = SVF_G[i] as i32;
    if i < 127 {
        g += ((SVF_G[i + 1] as i32 - g) * (cut & 255)) >> 8;
    }
    let den = 4096 + ((g * (g + k)) >> 12);
    let a1 = ((4096u32 << 13) / den as u32) as i32;
    let a2 = (a1 * g) >> 12;
    let a3 = (a2 * g) >> 12;
    TsvfCoefQ { a1, a2, a3 }
}

/// Host-rate SVF: rebuild g = tan(π fc / sr) in Q12 when sr ≠ Clipper FS.
#[inline]
pub fn tsvf_coef_q_sr(cut: i32, reso: i32, host_sr: f32) -> TsvfCoefQ {
    let sr = host_sr.max(8000.0);
    if (sr - CLIPPER_FS as f32).abs() < 1.0 {
        return tsvf_coef_q(cut, reso);
    }
    let k = 8192 - reso * 7600 / 127;
    let cut = clamp_i32(cut, 0, 127 << 8);
    let i = cut >> 8;
    let fc0 = super::tables::CUTOFF_HZ[i as usize] as f32;
    let fc = if i < 127 {
        let fc1 = super::tables::CUTOFF_HZ[(i + 1) as usize] as f32;
        fc0 + (fc1 - fc0) * ((cut & 255) as f32 / 256.0)
    } else {
        fc0
    };
    let fc = fc.min(0.45 * sr);
    let g = (4096.0 * (std::f32::consts::PI * fc / sr).tan()).round() as i32;
    let g = g.max(1);
    let den = 4096 + ((g * (g + k)) >> 12);
    let a1 = ((4096u32 << 13) / den as u32) as i32;
    let a2 = (a1 * g) >> 12;
    let a3 = (a2 * g) >> 12;
    TsvfCoefQ { a1, a2, a3 }
}

#[inline]
pub fn tsvf_lp_q(c: &TsvfCoefQ, input: i32, ic1: &mut i32, ic2: &mut i32) -> i32 {
    let v3 = input - *ic2;
    let v1 = (c.a1 * *ic1 + c.a2 * v3) >> 13;
    let v2 = *ic2 + ((c.a2 * *ic1 + c.a3 * v3) >> 13);
    *ic1 = clamp_i32(2 * v1 - *ic1, -150_000, 150_000);
    *ic2 = clamp_i32(2 * v2 - *ic2, -150_000, 150_000);
    v2
}

#[inline]
/// Hybrid/macro SVF coefficients (`eng_hybrid.c` `hsvf_t`).
#[derive(Clone, Copy, Default)]
pub struct HsvfCoefQ {
    pub a1: i32,
    pub a2: i32,
    pub a3: i32,
    pub k: i32,
}

#[inline]
pub fn hy_damp(res: i32) -> i32 {
    8192 - clamp_i32(res, 0, 127) * 7600 / 127
}

#[inline]
pub fn hsvf_coef_q(cut: i32, k: i32) -> HsvfCoefQ {
    let cut = clamp_i32(cut, 0, 127 << 8);
    let i = cut >> 8;
    let mut g = SVF_G[i as usize] as i32;
    if i < 127 {
        g += ((SVF_G[(i + 1) as usize] as i32 - g) * (cut & 255)) >> 8;
    }
    let den = 4096 + ((g * (g + k)) >> 12);
    let a1 = ((4096u32 << 13) / den as u32) as i32;
    let a2 = (a1 * g) >> 12;
    let a3 = (a2 * g) >> 12;
    HsvfCoefQ { a1, a2, a3, k }
}

#[inline]
fn hsvf_sat(x: i32) -> i32 {
    let a = if x < 0 { -x } else { x };
    if a <= 96000 {
        return x;
    }
    let a = 96000 + ((softclip(((a - 96000) * 155) >> 8) * 54000) >> 15);
    if x < 0 {
        -a
    } else {
        a
    }
}

/// Run hybrid SVF over a buffer. `mode`: 0 LP, 1 BP, 2 HP, 3 NOTCH, 4 PEAK.
pub fn hsvf_run_q(c: &HsvfCoefQ, x: &mut [i32], st: &mut [i32; 2], mode: u32) {
    let mut ic1 = st[0];
    let mut ic2 = st[1];
    let (a1, a2, a3, k) = (c.a1, c.a2, c.a3, c.k);
    for sample in x.iter_mut() {
        let input = *sample;
        let v3 = input - ic2;
        let v1 = (a1 * ic1 + a2 * v3) >> 13;
        let v2 = ic2 + ((a2 * ic1 + a3 * v3) >> 13);
        ic1 = hsvf_sat(2 * v1 - ic1);
        ic2 = hsvf_sat(2 * v2 - ic2);
        *sample = match mode {
            0 => v2,
            1 => v1,
            2 => input - ((k * v1) >> 12) - v2,
            3 => input - ((k * v1) >> 12),
            _ => 2 * v2 - input + ((k * v1) >> 12),
        };
    }
    st[0] = ic1;
    st[1] = ic2;
}


pub fn noise32(st: &mut i32) -> u32 {
    let mut s = *st as u32;
    s ^= s << 13;
    s ^= s >> 17;
    s ^= s << 5;
    *st = s as i32;
    s
}

/// Convert a Q15-ish Clipper voice sample (already × VOICE_FS scaled in-engine) to f32.
#[inline]
pub fn q15_to_f32(x: i32) -> f32 {
    x as f32 / 32768.0
}

/// Full-scale reference used when an engine writes `out[i] += … VOICE_FS …`.
#[inline]
pub fn voice_fs() -> i32 {
    VOICE_FS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn softclip_golden() {
        let xs = [0, 4096, 8192, 12288, 16384, 20480, 24576, 28672, 32768];
        let want = [0, 4074, 8025, 11742, 15142, 18172, 20811, 23064, 24955];
        for (x, w) in xs.iter().zip(want.iter()) {
            assert_eq!(softclip(*x), *w, "softclip({x})");
        }
    }

    #[test]
    fn hy_saw_c4_16_prime_golden() {
        let inc = pitch_inc(60 * 16) >> 1;
        let mut ph = 0u32;
        let want = [
            0, -32574, -32380, -32185, -31991, -31797, -31602, -31408, -31213, -31019, -30825,
            -30630, -30436, -30241, -30047, -29853,
        ];
        for w in want {
            assert_eq!(hy_saw(ph, inc), w);
            ph = ph.wrapping_add(inc);
        }
    }

    /// Fixed impulse → 8 ticks per MODEL (cut=40<<8, res=90, x=20000 then zeros).
    #[test]
    fn fmod_tick_models_impulse_golden() {
        let cut = 40 << 8;
        let res = 90;
        let models = [FM_SVF, FM_MOOG, FM_MS20, FM_DIODE, FM_SEM, FM_NOTCH, FM_BP, FM_HP];
        let want: [[i32; 8]; 8] = [
            [1, 6, 14, 22, 30, 38, 45, 51],
            [0, 0, 0, 0, 0, 0, 0, 1],
            [3, 13, 24, 36, 46, 56, 65, 73],
            [0, 0, 0, 0, 0, 0, 0, 0],
            [1, 6, 14, 22, 30, 37, 43, 49],
            [9897, -204, -198, -193, -187, -182, -176, -171],
            [103, 204, 198, 193, 187, 182, 176, 171],
            [9896, -210, -212, -215, -217, -220, -221, -222],
        ];
        for (mi, model) in models.into_iter().enumerate() {
            let fm = fmod_coef(model, cut, res);
            let mut sv = [0i32; 2];
            let mut ls = [0i32; 4];
            let mut got = [0i32; 8];
            for t in 0..8 {
                let x = if t == 0 { 20_000 } else { 0 };
                got[t] = if model == FM_SVF {
                    let (s0, s1) = sv.split_at_mut(1);
                    tsvf_lp_q(&fm.sv, x >> 1, &mut s0[0], &mut s1[0])
                } else {
                    fmod_tick(&fm, x, &mut sv, &mut ls)
                };
            }
            assert_eq!(got, want[mi], "model {model}");
        }
    }

    /// Sustained drive so MOOG/DIODE ladders leave the zero basin within 32 ticks.
    #[test]
    fn fmod_tick_ladder_models_sustain_golden() {
        let cut = 64 << 8;
        let res = 100;
        let x = 24_000i32;
        for (model, want_tail) in [
            (FM_MOOG, [5625, 6110, 6595, 7076, 7549, 8012, 8460, 8890]),
            (FM_DIODE, [3772, 4146, 4529, 4919, 5315, 5714, 6114, 6514]),
        ] {
            let fm = fmod_coef(model, cut, res);
            let mut sv = [0i32; 2];
            let mut ls = [0i32; 4];
            let mut last8 = [0i32; 8];
            for t in 0..32 {
                let y = fmod_tick(&fm, x, &mut sv, &mut ls);
                if t >= 24 {
                    last8[t - 24] = y;
                }
            }
            assert_eq!(last8, want_tail, "model {model}");
        }
    }
}
