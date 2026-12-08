/* SPDX-License-Identifier: GPL-3.0-only
 * Ported from Clipper FM-1 eng_fmx.c (GPL-3.0-only)
 * Copyright (C) 2026 3dSam (Clipper)
 *
 * 6-op WAVE/PM/FM/RING over vendored FMX_FACTORY + FMX_ALG/P10/LVL + FMX_WAVE.
 * EDIT: PTCH/ALG/MOD/FB/TIME/DTN/VEL/KTRK. Defaults FMX EP.
 */

#![allow(dead_code)]

use super::fmx_algo::{FMX_ALG, FMX_LVL, FMX_NALG, FMX_P10};
use super::fmx_patches::{FmxPatch, FMX_FACTORY, FMX_NFACTORY};
use super::fmx_wave::{fmx_wave, FXW_SINE};
use super::q15::{
    clamp_i32, mulq15, pitch_inc_host, q15_to_f32, soft_knee, voice_fs, CLIPPER_CTL,
};
use super::synth::FmxVoiceState;
use super::tables::ENV_EXP;

const FMX_NOP: usize = 6;
const FXM_PM: u8 = 0;
const FXM_FM: u8 = 1;
const FXM_RING: u8 = 2;
const FXM_FIX: u8 = 4;

#[derive(Clone, Copy, Default)]
struct FmxEff {
    ok: bool,
    carriers: u8,
    n: [u8; FMX_NOP],
    src: [[u8; FMX_NOP]; FMX_NOP],
    amt: [[i16; FMX_NOP]; FMX_NOP],
    outg: [i16; FMX_NOP],
    wave: [u8; FMX_NOP],
    mode: [u8; FMX_NOP],
    ratio: [u32; FMX_NOP],
    adsr: [[u8; 4]; FMX_NOP],
}

fn patch(params: &[u8; 8]) -> &'static FmxPatch {
    &FMX_FACTORY[(params[0] as usize) % FMX_NFACTORY]
}

fn fmx_ratio(o_mode: u8, coarse: u8, fine: u8, dtn: u8) -> u32 {
    let f = (fine as u32).min(99);
    if o_mode & FXM_FIX != 0 {
        const HZ_INC: [u32; 4] = [97391, 973_911, 9_739_112, 97_391_116];
        return ((HZ_INC[(coarse & 3) as usize] as u64 * FMX_P10[f as usize] as u64) >> 16) as u32;
    }
    let c = (coarse as u32).min(31);
    let mut r = if c == 0 { 1u32 << 15 } else { c << 16 };
    r = r.wrapping_add((((r as u64 * f as u64) * 655) >> 16) as u32);
    let det = (dtn.min(14) as i32) - 7;
    r = (r as i32).wrapping_add(det * ((r >> 11) as i32)) as u32;
    r
}

fn compile(p: &FmxPatch, params: &[u8; 8]) -> FmxEff {
    // EDIT layout: PTCH ALG MOD FB TIME DTN VEL KTRK
    let alg = (params[1] as usize).min(FMX_NALG);
    let modk = params[2] as i32;
    let fb = (params[3] as i32) - 64;
    let tm = (params[4] as i32) - 64;
    let dt = params[5] as i32;
    let mut f = FmxEff::default();
    let mut car = 0u8;
    for d in 0..FMX_NOP {
        if p.out[d] != 0 {
            car |= 1 << d;
        }
    }
    if alg != 0 {
        car = FMX_ALG[alg - 1][6];
    }
    f.carriers = car;
    for d in 0..FMX_NOP {
        let o = &p.op[d];
        f.n[d] = 0;
        for s in 0..FMX_NOP {
            let mut a = p.modm[d][s] as i32;
            if alg != 0 {
                let bit = (FMX_ALG[alg - 1][d] >> s) & 1;
                a = if bit != 0 {
                    if a != 0 {
                        a
                    } else if s == d {
                        60
                    } else {
                        100
                    }
                } else {
                    0
                };
            }
            if a == 0 {
                continue;
            }
            a = if s == d { a + fb } else { a * modk >> 6 };
            if a <= 0 {
                continue;
            }
            a = a.min(255);
            let ni = f.n[d] as usize;
            f.src[d][ni] = s as u8;
            f.amt[d][ni] = if s == d { a as i16 } else { (a << 3) as i16 };
            f.n[d] += 1;
        }
        f.outg[d] = if (car >> d) & 1 != 0 {
            let og = if alg != 0 { 100 } else { p.out[d] as i32 };
            (og * 258) as i16
        } else {
            0
        };
        f.wave[d] = if o.wave < 10 { o.wave } else { FXW_SINE as u8 };
        f.mode[d] = o.mode;
        f.ratio[d] = fmx_ratio(o.mode, o.coarse, o.fine, o.dtn);
        if dt != 0 && o.mode & FXM_FIX == 0 {
            let sign = if d & 1 != 0 { -1 } else { 1 };
            f.ratio[d] = (f.ratio[d] as i32)
                .wrapping_add(sign * ((f.ratio[d] >> 14) as i32) * dt / 32) as u32;
        }
        for k in 0..4 {
            let mut v = o.adsr[k] as i32;
            if (car >> d) & 1 == 0 && k != 2 {
                v += tm;
            }
            f.adsr[d][k] = clamp_i32(v, 0, 127) as u8;
        }
    }
    f.ok = true;
    f
}

fn env_tick(e: &mut i32, st: &mut u8, adsr: &[u8; 4], gate: bool) -> i32 {
    if !gate {
        *st = 3;
    }
    let a = 1 + adsr[0] as i32 * 8;
    let d = 1 + adsr[1] as i32 * 8;
    let s = (adsr[2] as i32) << 17;
    let r = 1 + adsr[3] as i32 * 8;
    match *st {
        0 => {
            *e += (1 << 24) / a.max(1);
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
        2 => *e = s,
        _ => {
            *e -= *e / r.max(1);
            if *e < 64 {
                *e = 0;
            }
        }
    }
    (*e >> 9).clamp(0, 32767)
}

pub fn fmx_note_on(v: &mut FmxVoiceState, params: &[u8; 8], from_silence: bool) {
    let p = patch(params);
    if from_silence {
        *v = FmxVoiceState::default();
        v.rnd = 0x51FEED;
        if p.peg != 64 {
            // PEG in ~1/4096 semitone units from bipolar mid 64 (±24 st at extremes)
            v.peg = ((p.peg as i32) - 64) * (4096 * 24) / 64;
        }
    }
    for i in 0..FMX_NOP {
        v.est[i] = 0;
        v.env[i] = 1 << 24;
    }
}

pub fn fmx_spread(v: &mut FmxVoiceState, r: u32) {
    for k in 0..FMX_NOP {
        v.ph[k] = v.ph[k].wrapping_add(r.wrapping_mul((k as u32) + 1));
    }
}

pub fn fmx_render_block(
    v: &mut FmxVoiceState,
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
    let f = compile(p, params);
    if !f.ok {
        return;
    }
    let host = sample_rate.max(8000.0).round() as u32;
    let pitch16 = (note.round().clamp(0.0, 127.0) as i32) * 16;
    let keyo = (note.round() as i32) - 60;
    let vel = 100i32; // synth amp path already scales; operator vel uses note velocity via amp
    let vmod = (params[6] as i32) - 64;
    let ktk = (params[7] as i32) - 64;

    let mut off = 0usize;
    while off < out.len() {
        let n = (out.len() - off).min(CLIPPER_CTL as usize);
        // PEG decay
        if v.peg != 0 {
            let exp = ENV_EXP[(p.ptime & 127) as usize] as i64;
            v.peg -= ((v.peg as i64 * exp) >> 16) as i32;
            if v.peg > -64 && v.peg < 64 {
                v.peg = 0;
            }
        }
        let base = if v.peg != 0 {
            // pitch16*256 + peg as 1/4096 offs → pitch_inc_host
            let p16 = clamp_i32(pitch16 + v.peg / 256, 0, 2047) as u32;
            pitch_inc_host(p16, host)
        } else {
            pitch_inc_host(clamp_i32(pitch16, 0, 2047) as u32, host)
        };

        let mut g0 = [0i32; FMX_NOP];
        let mut dg = [0i32; FMX_NOP];
        let mut inc = [0u32; FMX_NOP];
        let mut hi = [false; FMX_NOP];
        let mut act = 0u32;
        let mut amt = [[0i16; FMX_NOP]; FMX_NOP];

        for k in 0..FMX_NOP {
            let o = &p.op[k];
            let e = env_tick(&mut v.env[k], &mut v.est[k], &f.adsr[k], gate);
            for j in 0..f.n[k] as usize {
                amt[k][j] = f.amt[k][j];
            }
            let car = (f.carriers >> k) & 1 != 0;
            let mut lv = o.level as i32;
            if o.ksc != 0 && keyo > 0 {
                lv -= (o.ksc as i32) * keyo / 96;
            }
            if !car {
                lv += (vmod * (vel - 64)) / 64 - ktk * keyo / 24;
            }
            let mut g = FMX_LVL[clamp_i32(lv, 0, 127) as usize] as i32;
            g = (g * e) >> 15;
            if o.vel != 0 {
                g = ((g as i64
                    * (32768 - (o.vel as i32) * (127 - vel) * 2) as i64)
                    >> 15) as i32;
            }
            g0[k] = v.g[k];
            dg[k] = (g - g0[k]) / n as i32;
            v.g[k] = g;
            inc[k] = if f.mode[k] & FXM_FIX != 0 {
                // scale fixed Hz increment from Clipper FS to host
                let r = f.ratio[k];
                if host == 44_100 {
                    r
                } else {
                    ((r as u64 * 44_100) / host as u64) as u32
                }
            } else {
                ((base as u64 * f.ratio[k] as u64) >> 16) as u32
            };
            if inc[k] > 0x7FFF_FFFF {
                inc[k] = 0x7FFF_FFFF;
            }
            hi[k] = inc[k] > 44_700_000;
            if g0[k] != 0 || g != 0 {
                act |= 1 << k;
            } else {
                v.ph[k] = v.ph[k].wrapping_add(inc[k].wrapping_mul(n as u32));
                v.y1[k] = 0;
                v.y2[k] = 0;
            }
        }

        for i in 0..n {
            let mut y = [0i32; FMX_NOP];
            let mut s = 0i32;
            for k in (0..FMX_NOP).rev() {
                if (act >> k) & 1 == 0 {
                    y[k] = 0;
                    continue;
                }
                let ph = v.ph[k];
                let mut acc = 0i32;
                for j in 0..f.n[k] as usize {
                    let q = f.src[k][j] as usize;
                    let inn = if q > k {
                        y[q]
                    } else if q == k {
                        (v.y1[q] as i32 + v.y2[q] as i32) >> 1
                    } else {
                        v.y1[q] as i32
                    };
                    acc += inn * amt[k][j] as i32;
                }
                let w = match f.mode[k] & 3 {
                    FXM_FM => {
                        v.ph[k] = ph
                            .wrapping_add(inc[k])
                            .wrapping_add(
                                ((((inc[k] >> 1) as i32 as i64) * acc as i64) >> 22) as u32,
                            );
                        fmx_wave(f.wave[k] as u32, ph, hi[k], &mut v.rnd)
                    }
                    FXM_RING => {
                        let mut w = fmx_wave(f.wave[k] as u32, ph, hi[k], &mut v.rnd);
                        if f.n[k] != 0 {
                            w = (w * clamp_i32(acc >> 10, -32767, 32767)) >> 15;
                        }
                        v.ph[k] = ph.wrapping_add(inc[k]);
                        w
                    }
                    _ => {
                        let w = fmx_wave(
                            f.wave[k] as u32,
                            ph.wrapping_add((acc as u32) << 8),
                            hi[k],
                            &mut v.rnd,
                        );
                        v.ph[k] = ph.wrapping_add(inc[k]);
                        w
                    }
                };
                let w = (w * (g0[k] + dg[k] * i as i32)) >> 15;
                y[k] = w;
                if f.outg[k] != 0 {
                    s += (w * f.outg[k] as i32) >> 15;
                }
            }
            for k in 0..FMX_NOP {
                if (act >> k) & 1 != 0 {
                    v.y2[k] = v.y1[k];
                    v.y1[k] = clamp_i32(y[k], -32767, 32767) as i16;
                }
            }
            s = (s * p.level as i32) >> 8;
            if s > 20000 || s < -20000 {
                s = soft_knee(s, 20000);
            }
            let y = mulq15(mulq15(s << 1, (amp * 32767.0) as i32), voice_fs()) << 1;
            out[off + i] += q15_to_f32(y);
        }
        off += n;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fmx_factory_ep() {
        assert_eq!(FMX_FACTORY[0].name, "FMX EP");
        assert_eq!(FMX_NFACTORY, 16);
        assert_eq!(FMX_NALG, 40);
    }

    #[test]
    fn fmx_ep_renders_nonzero() {
        let mut v = FmxVoiceState::default();
        let params = [0u8, 0, 64, 64, 64, 0, 64, 64];
        fmx_note_on(&mut v, &params, true);
        let mut out = [0.0f32; 256];
        fmx_render_block(&mut v, &params, 60.0, 44_100.0, 1.0, true, &mut out);
        let peak = out.iter().map(|x| x.abs()).fold(0.0f32, f32::max);
        assert!(peak > 1e-5, "FMX peak {peak}");
    }
}
