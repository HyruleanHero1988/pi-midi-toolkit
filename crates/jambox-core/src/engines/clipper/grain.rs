/* SPDX-License-Identifier: GPL-3.0-only
 * Ported from Clipper FM-1 eng_grain.c (GPL-3.0-only)
 * Copyright (C) 2026 Leo Kuroshita (@kurogedelic), Hügelton Instruments
 *
 * Granular over Clipper SAMPLE ROM (IMA ADPCM). Seek via decode-from-start
 * (same ADPCM state as Clipper's GR_SEG index for VOX/GLASS/PAD/AIR zones).
 */

#![allow(dead_code)]

use super::q15::{clamp_i32, mulq15, q15_to_f32, voice_fs, CLIPPER_CTL};
use super::sample::{ima_dec, pow2_q16, IMA_STEP};
use super::sample_rom::{SMP_NSETS, SMP_SETS, SMP_ZONES};
use super::synth::GrainVoiceState;

const GR_POLY: usize = 3;
const GR_OUT_SH: i32 = 2;
const GR_NG: usize = 12;
const GR_RB: usize = 128;
const GR_LOAD_MAX: u32 = 8 << 16;
const GR_STEP_MAX: u32 = GR_LOAD_MAX;

static GR_HANN: [i16; 257] = [
    0, 5, 20, 44, 79, 123, 177, 241, 315, 398, 491, 593, 705, 827, 958, 1098, 1247, 1406, 1573,
    1749, 1935, 2128, 2331, 2542, 2761, 2989, 3224, 3468, 3719, 3978, 4244, 4518, 4799, 5086, 5381,
    5682, 5990, 6304, 6624, 6950, 7281, 7618, 7961, 8308, 8660, 9017, 9379, 9744, 10114, 10487,
    10864, 11244, 11628, 12014, 12403, 12794, 13187, 13583, 13980, 14378, 14778, 15178, 15580,
    15981, 16383, 16786, 17187, 17589, 17989, 18389, 18787, 19184, 19580, 19973, 20364, 20753,
    21139, 21523, 21903, 22280, 22653, 23023, 23388, 23750, 24107, 24459, 24806, 25149, 25486,
    25817, 26143, 26463, 26777, 27085, 27386, 27681, 27968, 28249, 28523, 28789, 29048, 29299,
    29543, 29778, 30006, 30225, 30436, 30639, 30832, 31018, 31194, 31361, 31520, 31669, 31809,
    31940, 32062, 32174, 32276, 32369, 32452, 32526, 32590, 32644, 32688, 32723, 32747, 32762,
    32767, 32762, 32747, 32723, 32688, 32644, 32590, 32526, 32452, 32369, 32276, 32174, 32062,
    31940, 31809, 31669, 31520, 31361, 31194, 31018, 30832, 30639, 30436, 30225, 30006, 29778,
    29543, 29299, 29048, 28789, 28523, 28249, 27968, 27681, 27386, 27085, 26777, 26463, 26143,
    25817, 25486, 25149, 24806, 24459, 24107, 23750, 23388, 23023, 22653, 22280, 21903, 21523,
    21139, 20753, 20364, 19973, 19580, 19184, 18787, 18389, 17989, 17589, 17187, 16786, 16384,
    15981, 15580, 15178, 14778, 14378, 13980, 13583, 13187, 12794, 12403, 12014, 11628, 11244,
    10864, 10487, 10114, 9744, 9379, 9017, 8660, 8308, 7961, 7618, 7281, 6950, 6624, 6304, 5990,
    5682, 5381, 5086, 4799, 4518, 4244, 3978, 3719, 3468, 3224, 2989, 2761, 2542, 2331, 2128, 1935,
    1749, 1573, 1406, 1247, 1098, 958, 827, 705, 593, 491, 398, 315, 241, 177, 123, 79, 44, 20, 5,
    0,
];

static GR_NORM: [i16; GR_NG + 1] = [
    32767, 32767, 23170, 18918, 16384, 14654, 13377, 12385, 11585, 10922, 10362, 9880, 9459,
];

#[derive(Clone, Copy)]
struct Grain {
    owner: u8,
    rev: u8,
    zl: u8,
    step: u32,
    frac: i32,
    wph: u32,
    winc: u32,
    left: u32,
    pos: u32,
    pred: i32,
    idx: i32,
    a: i32,
    b: i32,
    gain: i32,
    rlo: u32,
}

impl Default for Grain {
    fn default() -> Self {
        Self {
            owner: 0,
            rev: 0,
            zl: 0,
            step: 0,
            frac: 0,
            wph: 0,
            winc: 0,
            left: 0,
            pos: 0,
            pred: 0,
            idx: 0,
            a: 0,
            b: 0,
            gain: 0,
            rlo: 0,
        }
    }
}

/// Per-part GRAIN arena.
pub struct GrainArena {
    pub src: u8, // 1 + set index, 0 = unset
    rng: u32,
    g: [Grain; GR_NG],
    rb: [[i16; GR_RB]; GR_NG],
    wait: bool,
}

impl Default for GrainArena {
    fn default() -> Self {
        Self {
            src: 0,
            rng: 0x2545_F491,
            g: [Grain::default(); GR_NG],
            rb: [[0; GR_RB]; GR_NG],
            wait: false,
        }
    }
}

fn gr_rnd(a: &mut GrainArena) -> u32 {
    let mut x = a.rng;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    a.rng = if x == 0 { 1 } else { x };
    a.rng
}

fn gr_scale(n: u32, x: u32) -> u32 {
    ((n as u64 * x as u64) >> 16) as u32
}

fn gr_find(src: usize, note: u8) -> i32 {
    let set = &SMP_SETS[src % SMP_NSETS];
    let mut zi = set.z0 as i32;
    for i in 0..set.nz as usize {
        let z = &SMP_ZONES[set.z0 as usize + i];
        if note >= z.lo && note <= z.hi {
            zi = (set.z0 as usize + i) as i32;
        }
    }
    zi
}

fn gr_seek(z_off: u32, p: u32, pred: &mut i32, idx: &mut i32) {
    *pred = 0;
    *idx = 0;
    for q in 0..p {
        ima_dec(z_off, q, pred, idx);
    }
}

fn gr_win(wph: u32) -> i32 {
    let wi = (wph >> 24) as usize;
    let wi = wi.min(255);
    GR_HANN[wi] as i32
        + (((GR_HANN[wi + 1] as i32 - GR_HANN[wi] as i32) * ((wph >> 9) & 0x7FFF) as i32) >> 15)
}

fn gr_fill(a: &mut GrainArena, gi: usize, zl: usize, hi: u32) {
    let z = &SMP_ZONES[zl];
    let lo = if hi >= GR_RB as u32 - 1 {
        hi - (GR_RB as u32 - 1)
    } else {
        0
    };
    let mut pred = 0i32;
    let mut idx = 0i32;
    gr_seek(z.off, lo, &mut pred, &mut idx);
    for q in lo..=hi {
        a.rb[gi][(q - lo) as usize] = ima_dec(z.off, q, &mut pred, &mut idx) as i16;
    }
    a.g[gi].rlo = lo;
}

fn gr_spawn(
    a: &mut GrainArena,
    params: &[u8; 8],
    vi: usize,
    zl: usize,
    iv: u32,
    pitch16: i32,
    gate: bool,
) {
    let z = &SMP_ZONES[zl];
    let n = z.n;
    let gi = a.g.iter().position(|g| g.owner == 0);
    let Some(gi) = gi else { return };
    if n < 8 {
        return;
    }
    let len = (441u32 * pow2_q16(params[2] as i32 * 8)) >> 16;
    let amt = params[6] as i32 * params[6] as i32 * 192 / (127 * 127);
    let r1 = gr_rnd(a);
    let r2 = gr_rnd(a);
    let d16 = pitch16 - z.root16 as i32
        + params[4] as i32 * 16
        + ((((r1 & 0xFFFF) as i32) - 32768) * amt >> 15);
    let mut step = (pow2_q16(clamp_i32(d16, -1536, 1536)) >> 8) * (z.rate >> 8);
    step = step.clamp(256, GR_STEP_MAX);
    let rev = (((r1 >> 16) & 255) < params[6] as u32) as u8;
    let mut span = ((len as u64 * step as u64) >> 16) as u32;
    let mut len = len;
    if span + 3 > n {
        span = n - 3;
        len = (span << 8) / (step >> 8);
    }
    if len < 16 {
        return;
    }
    let posq = clamp_i32((params[1] as i32) << 8, 0, 127 << 8);
    let c = gr_scale(n - 1, (posq as u32) * 65535 / (127u32 << 8));
    let sp = gr_scale(n, params[5] as u32 * 516);
    let mut pos = c as i32 + gr_scale(sp, r2 & 0xFFFF) as i32 - (sp >> 1) as i32;
    if rev != 0 {
        pos = clamp_i32(pos, span as i32, n as i32 - 2);
    } else {
        pos = clamp_i32(pos, 0, (n - 3 - span) as i32);
    }
    let mut load = step << rev;
    for g in &a.g {
        if g.owner != 0 {
            load += g.step << g.rev;
        }
    }
    if load > GR_LOAD_MAX {
        if gate {
            a.wait = true;
        }
        return;
    }
    if gate {
        a.wait = false;
    }
    let ov = len / iv.max(1);
    let gain = GR_NORM[ov.clamp(1, GR_NG as u32) as usize] as i32;
    let g = &mut a.g[gi];
    g.step = step;
    g.frac = 0;
    g.wph = 0;
    g.winc = 0xFFFFFFFFu32 / len;
    g.left = len;
    g.rev = rev;
    g.zl = zl as u8;
    g.gain = gain;
    g.owner = (vi + 1) as u8;
    if rev != 0 {
        g.pos = pos as u32;
        // fill reverse window
        let hi = pos as u32 + 1;
        let lo = if hi >= GR_RB as u32 - 1 {
            hi - (GR_RB as u32 - 1)
        } else {
            0
        };
        let mut pred = 0i32;
        let mut idx = 0i32;
        gr_seek(z.off, lo, &mut pred, &mut idx);
        for q in lo..=hi {
            a.rb[gi][(q - lo) as usize] = ima_dec(z.off, q, &mut pred, &mut idx) as i16;
        }
        a.g[gi].rlo = lo;
        let g = &mut a.g[gi];
        g.a = a.rb[gi][(g.pos - g.rlo) as usize] as i32;
        g.b = a.rb[gi][(g.pos + 1 - g.rlo) as usize] as i32;
    } else {
        let mut pred = 0;
        let mut idx = 0;
        gr_seek(z.off, pos as u32, &mut pred, &mut idx);
        g.a = ima_dec(z.off, pos as u32, &mut pred, &mut idx);
        g.b = ima_dec(z.off, pos as u32 + 1, &mut pred, &mut idx);
        g.pred = pred;
        g.idx = idx;
        g.pos = pos as u32 + 2;
    }
}

fn gr_run(a: &mut GrainArena, gi: usize, acc: &mut [i32], n: usize) -> bool {
    let left0 = a.g[gi].left;
    if left0 == 0 || a.g[gi].owner == 0 {
        return false;
    }
    let m = n.min(left0 as usize) as u32;
    let step = a.g[gi].step;
    let mut pos = a.g[gi].pos;
    let mut aa = a.g[gi].a;
    let mut bb = a.g[gi].b;
    let mut frac = a.g[gi].frac;
    let zl = a.g[gi].zl as usize;
    let z = &SMP_ZONES[zl];
    let w0 = mulq15(gr_win(a.g[gi].wph), a.g[gi].gain);
    a.g[gi].wph = a.g[gi].wph.wrapping_add(a.g[gi].winc.wrapping_mul(m));
    a.g[gi].left -= m;
    let w1 = if a.g[gi].left != 0 {
        mulq15(gr_win(a.g[gi].wph), a.g[gi].gain)
    } else {
        0
    };
    let mut wq = w0 * 1024;
    let dq = if m == CLIPPER_CTL {
        ((w1 - w0) * 1024) >> 5
    } else if m != 0 {
        (w1 - w0) * 1024 / m as i32
    } else {
        0
    };
    if a.g[gi].rev == 0 {
        let mut pred = a.g[gi].pred;
        let mut idx = a.g[gi].idx;
        for i in 0..m as usize {
            let s = aa + (((bb - aa) * (frac >> 1)) >> 15);
            acc[i] += (s * (wq >> 10)) >> 15;
            wq += dq;
            frac += step as i32;
            while frac >= 65536 {
                frac -= 65536;
                aa = bb;
                bb = if pos < z.n {
                    let y = ima_dec(z.off, pos, &mut pred, &mut idx);
                    pos += 1;
                    y
                } else {
                    aa
                };
            }
        }
        a.g[gi].pred = pred;
        a.g[gi].idx = idx;
    } else {
        for i in 0..m as usize {
            let s = aa + (((bb - aa) * (frac >> 1)) >> 15);
            acc[i] += (s * (wq >> 10)) >> 15;
            wq += dq;
            frac -= step as i32;
            while frac < 0 {
                frac += 65536;
                bb = aa;
                if pos > 0 {
                    pos -= 1;
                    if pos < a.g[gi].rlo {
                        gr_fill(a, gi, zl, pos);
                    }
                }
                aa = a.rb[gi][(pos - a.g[gi].rlo) as usize] as i32;
            }
        }
    }
    a.g[gi].pos = pos;
    a.g[gi].a = aa;
    a.g[gi].b = bb;
    a.g[gi].frac = frac;
    if a.g[gi].left == 0 {
        a.g[gi].owner = 0;
    }
    a.g[gi].left != 0
}

pub fn grain_note_on(
    arena: &mut GrainArena,
    v: &mut GrainVoiceState,
    params: &[u8; 8],
    note: u8,
    voice_idx: usize,
    from_silence: bool,
) {
    let src = (params[0] as usize) % SMP_NSETS;
    if arena.src != (src as u8) + 1 {
        *arena = GrainArena {
            src: (src as u8) + 1,
            rng: arena.rng | 1,
            ..GrainArena::default()
        };
        arena.src = (src as u8) + 1;
    }
    v.zone = gr_find(src, note);
    v.countdown = 0;
    v.voice_idx = voice_idx as u8;
    if from_silence {
        for g in &mut arena.g {
            if g.owner == voice_idx as u8 + 1 {
                g.owner = 0;
            }
        }
        v.lp = 0;
    }
}

pub fn grain_block(arena: &mut GrainArena, params: &[u8; 8]) {
    let src = (params[0] as usize) % SMP_NSETS;
    if arena.src != (src as u8) + 1 {
        let rng = arena.rng | 1;
        *arena = GrainArena::default();
        arena.src = (src as u8) + 1;
        arena.rng = rng;
    }
    if arena.rng == 0 {
        arena.rng = 0x2545_F491;
    }
}

pub fn grain_render_block(
    arena: &mut GrainArena,
    v: &mut GrainVoiceState,
    params: &[u8; 8],
    note: f32,
    sample_rate: f32,
    amp: f32,
    n_active: usize,
    gate: bool,
    out: &mut [f32],
) {
    if amp <= 1e-6 || v.zone < 0 {
        return;
    }
    let zl = v.zone as usize;
    if zl >= SMP_ZONES.len() {
        return;
    }
    let host = sample_rate.max(8000.0).round() as u32;
    let pitch16 = (note.round().clamp(0.0, 127.0) as i32) * 16;
    let vi = v.voice_idx as usize;

    let mut off = 0usize;
    while off < out.len() {
        let n = (out.len() - off).min(CLIPPER_CTL as usize);
        let mut acc = [0i32; CLIPPER_CTL as usize];
        let mut mine = 0u32;
        for gi in 0..GR_NG {
            if arena.g[gi].owner == vi as u8 + 1 {
                if gr_run(arena, gi, &mut acc, n) {
                    mine += 1;
                }
            }
        }
        let mut iv = (44100u32 * pow2_q16(-(params[3] as i32) * 10)) >> 16;
        if host != 44100 {
            iv = ((iv as u64 * host as u64) / 44100) as u32;
        }
        v.countdown -= n as i32;
        if v.countdown <= 0 {
            let r = gr_rnd(arena);
            let j = ((((r & 0xFFFF) as i32) - 32768) * params[5] as i32) / 254;
            v.countdown += iv as i32 + mulq15(iv as i32, j);
            if v.countdown < 0 {
                v.countdown = 0;
            }
            let share = if n_active > 1 {
                (GR_NG / n_active).max(2)
            } else {
                GR_NG
            };
            if (mine as usize) < share && (gate || !arena.wait) {
                gr_spawn(arena, params, vi, zl, iv.max(1), pitch16, gate);
            }
        }
        let lp = 4000
            + ((clamp_i32((params[7] as i32) << 8, 0, 127 << 8) * 28767) >> 15);
        for i in 0..n {
            let x = clamp_i32(acc[i], -65535, 65535);
            v.lp += mulq15(clamp_i32(x - v.lp, -65535, 65535), lp);
            out[off + i] += q15_to_f32(mulq15(v.lp, voice_fs()).wrapping_shl(GR_OUT_SH as u32)) * amp;
        }
        off += n;
    }
    let _ = IMA_STEP; // keep link
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grain_vox_cloud_renders_nonzero() {
        let mut arena = GrainArena::default();
        let mut v = GrainVoiceState::default();
        // VOX CLOUD with SRC remapped 0 = VOX
        let params = [0u8, 85, 96, 92, 0, 30, 8, 96];
        grain_note_on(&mut arena, &mut v, &params, 60, 0, true);
        grain_block(&mut arena, &params);
        let mut out = [0.0f32; 512];
        for _ in 0..8 {
            grain_render_block(
                &mut arena,
                &mut v,
                &params,
                60.0,
                44_100.0,
                1.0,
                1,
                true,
                &mut out,
            );
        }
        let peak = out.iter().map(|x| x.abs()).fold(0.0f32, f32::max);
        assert!(peak > 1e-5, "GRAIN peak {peak}");
    }
}
