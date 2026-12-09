/* SPDX-License-Identifier: GPL-3.0-only
 * Ported from Clipper FM-1 eng_sample.c (GPL-3.0-only)
 * Copyright (C) 2026 Leo Kuroshita (@kurogedelic), Hügelton Instruments
 *
 * IMA ADPCM over vendored Clipper SAMPLE ROM (gen_samples.py CLIPPER_SYNTH).
 * SET maps 0..3 → VOX/GLASS/PAD/AIR (Clipper factory after USR1..4).
 */

#![allow(dead_code)]

use super::q15::{clamp_i32, mulq15, pitch_inc, q15_to_f32, softclip, voice_fs, CLIPPER_CTL};
use super::sample_rom::{SmpZone, SMP_DATA, SMP_NSETS, SMP_NZONES, SMP_SETS, SMP_ZONES};
use super::synth::SampleVoiceState;

const SMP_LOOP_HELD: u8 = 2;
const SMP_STEP_MAX: u32 = 8 << 16;

pub(crate) static IMA_STEP: [i16; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73,
    80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494,
    544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272, 2499,
    2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493, 10442, 11487,
    12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];
pub(crate) static IMA_IDX: [i8; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];

pub(crate) fn pow2_q16(d16: i32) -> u32 {
    let u = (d16 + 192 * 16) as u32;
    let oct = u / 192;
    let r = pitch_inc(1600 + (u % 192)) / (pitch_inc(1600) >> 16);
    if oct >= 16 {
        r << (oct - 16)
    } else {
        r >> (16 - oct)
    }
}

fn zone(zi: usize) -> &'static SmpZone {
    &SMP_ZONES[zi % SMP_NZONES]
}


/// Decode one ADPCM nibble at sample index `pos` (updates pred/idx).
pub(crate) fn ima_dec(z_off: u32, pos: u32, pred: &mut i32, idx: &mut i32) -> i32 {
    let b = SMP_DATA[(z_off + (pos >> 1)) as usize % SMP_DATA.len()];
    let code = if (pos & 1) != 0 { b >> 4 } else { b & 15 };
    let si = if (*idx as u32) <= 88 { *idx as usize } else { 88 };
    let step = IMA_STEP[si] as i32;
    let mut vd = step >> 3;
    if (code & 4) != 0 { vd += step; }
    if (code & 2) != 0 { vd += step >> 1; }
    if (code & 1) != 0 { vd += step >> 2; }
    *pred = clamp_i32(*pred + if (code & 8) != 0 { -vd } else { vd }, -32768, 32767);
    *idx = clamp_i32(*idx + IMA_IDX[(code & 7) as usize] as i32, 0, 88);
    *pred
}

fn sample_next(z: &SmpZone, v: &mut SampleVoiceState, loop_on: bool, gate: bool) -> i32 {
    let pos = v.ph0;
    let b = SMP_DATA[(z.off + (pos >> 1)) as usize % SMP_DATA.len()];
    let code = if (pos & 1) != 0 { b >> 4 } else { b & 15 };
    let si = if (v.s1 as u32) <= 88 { v.s1 as usize } else { 88 };
    let step = IMA_STEP[si] as i32;
    let mut vd = step >> 3;
    if (code & 4) != 0 {
        vd += step;
    }
    if (code & 2) != 0 {
        vd += step >> 1;
    }
    if (code & 1) != 0 {
        vd += step >> 2;
    }
    v.s0 = clamp_i32(v.s0 + if (code & 8) != 0 { -vd } else { vd }, -32768, 32767);
    v.s1 = clamp_i32(v.s1 + IMA_IDX[(code & 7) as usize] as i32, 0, 88);
    let mut pos = pos + 1;
    if pos > z.le && z.looped != 0 && loop_on && (z.looped != SMP_LOOP_HELD || gate) {
        pos = z.ls;
        v.s0 = z.pred as i32;
        v.s1 = z.idx as i32;
    }
    v.ph0 = pos;
    v.s0
}

/// Clipper `sample_note_on` (factory sets only).
pub fn sample_note_on(v: &mut SampleVoiceState, params: &[u8; 8], note: u8, from_silence: bool) {
    let si = (params[0] as usize) % SMP_NSETS;
    let set = &SMP_SETS[si];
    let mut zi = set.z0 as usize;
    for i in 0..set.nz as usize {
        let z = &SMP_ZONES[set.z0 as usize + i];
        if note >= z.lo && note <= z.hi {
            zi = set.z0 as usize + i;
        }
    }
    v.zone = zi as u16;
    v.ph0 = 0;
    v.ph1 = 0;
    v.s0 = 0;
    v.s1 = 0;
    v.s2 = 0;
    v.s3 = 0;
    v.s5 = 0;
    v.s6 = 0;
    v.s7 = 0;
    v.note = note;
    if from_silence {
        // already zeroed
    }
}

/// Clipper 1.2 `sample_spread`.
pub fn sample_spread(v: &mut SampleVoiceState, params: &[u8; 8], pitch16: i32, r: u32) {
    let z = zone(v.zone as usize);
    if v.s6 != 0 || z.n == 0 || v.ph0 != 0 || v.ph1 != 0 {
        return;
    }
    let d16 = clamp_i32(pitch16 + params[1] as i32 * 16 - z.root16 as i32, -1536, 1536);
    let stepq = (pow2_q16(d16) >> 8) * (z.rate >> 8);
    let b = pitch_inc(clamp_i32(pitch16 + params[1] as i32 * 16, 0, 2047) as u32);
    if b == 0 || stepq == 0 {
        return;
    }
    let d = (0xFFFFFFFFu32 / b) << 2;
    let q = ((if z.n >> 2 < 256 { z.n >> 2 } else { 256 }) << 16) / stepq;
    v.s5 = (((if d < q { d } else { q }) as u64 * (r >> 16) as u64) >> 16) as i32;
}

/// Clipper `sample_render` (CTL-chunked by caller).
pub fn sample_render_block(
    v: &mut SampleVoiceState,
    params: &[u8; 8],
    note: f32,
    sample_rate: f32,
    amp: f32,
    out: &mut [f32],
) {
    if amp <= 1e-6 || out.is_empty() || v.s6 != 0 {
        return;
    }
    let z = zone(v.zone as usize);
    if z.n == 0 {
        v.s6 = 1;
        return;
    }
    let _sr = sample_rate; // pitch via zone rate + host is absorbed in pitch_inc path below
    let pitch16 = (note.round().clamp(0.0, 127.0) as i32) * 16;
    let d16 = clamp_i32(pitch16 + params[1] as i32 * 16 - z.root16 as i32, -1536, 1536);
    let r = pow2_q16(d16);
    let mut stepq = (r >> 8) * (z.rate >> 8);
    let lim = (pow2_q16(576) >> 8) * (z.rate >> 8);
    let cap = if lim > SMP_STEP_MAX { lim } else { SMP_STEP_MAX };
    if stepq > cap {
        stepq = cap;
    }
    // Host SR: scale step by CLIPPER_FS/host (Clipper assumes FS=44100).
    let host = sample_rate.max(8000.0).round() as u32;
    if host != 44100 {
        stepq = ((stepq as u64 * 44100) / host as u64) as u32;
    }

    let bits = params[2] as i32;
    let loop_on = params[3] > 0;
    let lp = 4000 + (((clamp_i32(params[4] as i32 * 256, 0, 127 * 256) as i32) * 28767) >> 15);
    let drv = params[6] as i32;
    let sh = bits / 10;
    let gate = true; // PiDI ADSR holds while voice active

    let mut off = 0usize;
    while off < out.len() {
        let mut n = (out.len() - off).min(CLIPPER_CTL as usize);
        if v.s5 != 0 {
            if (v.s5 as u32) >= n as u32 {
                v.s5 -= n as i32;
                break;
            }
            let skip = v.s5 as usize;
            v.s5 = 0;
            off += skip;
            n = (out.len() - off).min(CLIPPER_CTL as usize);
            if n == 0 {
                break;
            }
        }
        let mut frac = v.ph1;
        if v.ph0 == 0 && frac == 0 && v.s3 == 0 {
            v.s3 = sample_next(z, v, loop_on, gate);
        }
        for i in 0..n {
            frac = frac.wrapping_add(stepq);
            while frac >= 65536 {
                frac -= 65536;
                v.s2 = v.s3;
                if v.ph0 >= z.n {
                    v.s6 = 1;
                    v.s3 = 0;
                    break;
                }
                v.s3 = sample_next(z, v, loop_on, gate);
            }
            let mut s = v.s2 + (((v.s3 - v.s2) * (frac >> 1) as i32) >> 15);
            if sh != 0 {
                s = (s >> sh) << sh;
            }
            if drv != 0 {
                s = softclip(s + (((s >> 2) * (drv * 150)) >> 11));
            }
            v.s7 += mulq15(s - v.s7, lp);
            // eng_sample: out[i] += mulq15(mulq15(s7, amp_at), VOICE_FS) << 1
            out[off + i] += q15_to_f32(mulq15(v.s7, voice_fs()).wrapping_shl(1)) * amp;
            if v.s6 != 0 {
                v.ph1 = frac;
                return;
            }
        }
        v.ph1 = frac;
        off += n;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_rom_has_clipper_sets() {
        assert_eq!(SMP_NSETS, 4);
        assert_eq!(SMP_SETS[0].name, "VOX");
        assert!(SMP_DATA.len() > 1000);
    }

    #[test]
    fn sample_choir_renders_nonzero() {
        let mut v = SampleVoiceState::default();
        let params = [0u8, 0, 0, 1, 108, 0, 0, 0]; // SAMPLE CHOIR (VOX)
        sample_note_on(&mut v, &params, 60, true);
        let mut out = [0.0f32; 256];
        sample_render_block(&mut v, &params, 60.0, 44_100.0, 1.0, &mut out);
        let peak = out.iter().map(|x| x.abs()).fold(0.0f32, f32::max);
        assert!(peak > 1e-5, "SAMPLE peak {peak}");
    }
}
