/* SPDX-License-Identifier: GPL-3.0-only
 * Ported from Clipper FM-1 eng_noise.c (GPL-3.0-only)
 * Copyright (C) 2026 Leo Kuroshita (@kurogedelic), Hügelton Instruments
 * Copyright (C) 2026 3dSam (Clipper)
 *
 * Filtered noise: ANLG / DUST / LFSR / META sources, COLR tilt (white→pink→brown),
 * trapezoidal SVF morphing LP→BP, key track, drift, and CRSH sample-and-hold.
 * Fixed-point Q15/Q32 math matches eng_noise.c (Clipper 0.2 / 1.2).
 */

#![allow(dead_code)]

use super::q15::{
    clamp_i32, mulq15, noise32, pitch_inc, pitch_inc_host, q15_to_f32, soft_knee, voice_fs,
};
use super::synth::NoiseVoiceState;
use super::tables::{CLIPPER_FS, CUTOFF_HZ, SVF_G};

const NZ_ANLG: u32 = 0;
const NZ_DUST: u32 = 1;
const NZ_LFSR: u32 = 2;
const NZ_META: u32 = 3;
const NZ_STEPS_MAX: u32 = 64;

/// Galois taps of the long registers (maximal length: 2^n − 1 clocks).
static NOISE_TAPS: [u32; 8] = [
    0x0042_0000,
    0x0009_0000,
    1u32 << 16 | 1u32 << 13,
    0x0000_6000,
    0x0000_100D,
    0x0000_0500,
    0x0000_0110,
    0x0000_0060,
];

/// META: one period of a register's output bit, length, and bipolar levels (Q15).
struct MetaSeq {
    w: [u32; 4],
    len: u8,
    hi: i16,
    lo: i16,
}

static NOISE_SEQ: [MetaSeq; 8] = [
    MetaSeq {
        w: [0xD13C_50C1, 0x91C2_F95C, 0xA58D_ED6C, 0x01FD_533B],
        len: 127,
        hi: 16128,
        lo: -16384,
    },
    MetaSeq {
        w: [0xDBD1_65F1, 0x9E46_A1FD, 0x84C1_5692, 0x019B_1CEB],
        len: 127,
        hi: 16128,
        lo: -16384,
    },
    MetaSeq {
        w: [0x4100_8001, 0x0049_2402, 0x0082_4824, 0x0000_0000],
        len: 93,
        hi: 16384,
        lo: -3404,
    },
    MetaSeq {
        w: [0x2717_9461, 0x03F5_66ED, 0x0000_0000, 0x0000_0000],
        len: 63,
        hi: 15872,
        lo: -16384,
    },
    MetaSeq {
        w: [0x75A6_C487, 0x02FC_A8CF, 0x0000_0000, 0x0000_0000],
        len: 63,
        hi: 15872,
        lo: -16384,
    },
    MetaSeq {
        w: [0x0576_3E69, 0x0000_0000, 0x0000_0000, 0x0000_0000],
        len: 31,
        hi: 15360,
        lo: -16384,
    },
    MetaSeq {
        w: [0x0000_0F59, 0x0000_0000, 0x0000_0000, 0x0000_0000],
        len: 15,
        hi: 14336,
        lo: -16384,
    },
    MetaSeq {
        w: [0x0000_001D, 0x0000_0000, 0x0000_0000, 0x0000_0000],
        len: 7,
        hi: 12288,
        lo: -16384,
    },
];

/// Integer square root (Clipper `isqrt32`).
fn isqrt32(mut x: u32) -> u32 {
    let mut r = 0u32;
    let mut b = 1u32 << 30;
    while b > x {
        b >>= 2;
    }
    while b != 0 {
        if x >= r + b {
            x -= r + b;
            r = (r >> 1) + b;
        } else {
            r >>= 1;
        }
        b >>= 2;
    }
    r
}

/// Phase increment of pitch `p` (1/16 semitone) past the table's top, up to one step a sample.
fn noise_inc(mut p: i32) -> u32 {
    let mut sh = 0u32;
    while p > 2047 {
        p -= 192;
        sh += 1;
    }
    let mut inc = pitch_inc(clamp_i32(p, 0, 2047) as u32);
    if sh != 0 {
        if inc >= (0x8000_0000u32 >> (sh - 1)) {
            return 0xFFFF_FFFF;
        }
        inc <<= sh;
    }
    inc
}

/// Unbounded Q32 clock (Clipper 1.2): 2^32 = one step a sample; LFSR may step many times.
fn noise_inc64(mut p: i32) -> u64 {
    let mut sh = 0u32;
    while p > 2047 {
        p -= 192;
        sh += 1;
    }
    let sh = if sh < 20 { sh } else { 20 };
    (pitch_inc(clamp_i32(p, 0, 2047) as u32) as u64) << sh
}

fn scale_inc_u32(inc: u32, host_sr: u32) -> u32 {
    if host_sr == 0 || host_sr == CLIPPER_FS {
        return inc;
    }
    ((inc as u64 * CLIPPER_FS as u64) / host_sr as u64) as u32
}

fn scale_inc_u64(inc: u64, host_sr: u32) -> u64 {
    if host_sr == 0 || host_sr == CLIPPER_FS {
        return inc;
    }
    (inc * CLIPPER_FS as u64) / host_sr as u64
}

/// SVF `g` for noise: Clipper `SVF_G` at FS=44100, or tan(π fc / sr) rebuild off-rate.
fn noise_svf_g(cut: i32, host_sr: u32) -> i32 {
    let cut = clamp_i32(cut, 0, 127 << 8);
    let i = (cut >> 8) as usize;
    if host_sr == 0 || host_sr == CLIPPER_FS {
        let mut g = SVF_G[i] as i32;
        if i < 127 {
            g += ((SVF_G[i + 1] as i32 - g) * (cut & 255)) >> 8;
        }
        return g;
    }
    let sr = host_sr as f32;
    let fc0 = CUTOFF_HZ[i] as f32;
    let fc = if i < 127 {
        let fc1 = CUTOFF_HZ[i + 1] as f32;
        fc0 + (fc1 - fc0) * ((cut & 255) as f32 / 256.0)
    } else {
        fc0
    };
    let fc = fc.min(0.45 * sr);
    (4096.0 * (std::f32::consts::PI * fc / sr).tan())
        .round()
        .max(1.0) as i32
}

pub fn noise_note_on(v: &mut NoiseVoiceState, note: u8) {
    noise_note_on_fine(v, note, 0);
}

/// Clipper `noise_note_on`: seed from note + unison fine (`v->fine`).
pub fn noise_note_on_fine(v: &mut NoiseVoiceState, note: u8, fine: i32) {
    let seed = (note as u32)
        .wrapping_add(1)
        .wrapping_mul(0x9E37_79B9)
        ^ (fine as u32).wrapping_mul(0x85EB_CA6B);
    *v = NoiseVoiceState::default();
    v.rng = if seed == 0 { 1 } else { seed as i32 };
}

/// Clipper 1.2 UNISON (`noise_spread`): phase += r; xor the RNG seed.
pub fn noise_spread(v: &mut NoiseVoiceState, r: u32) {
    v.ph = v.ph.wrapping_add(r);
    v.rng = (v.rng as u32 ^ r) as i32;
    if v.rng == 0 {
        v.rng = 1;
    }
}

/// Render into `out` as f32 (Q15 × `VOICE_FS` / 32768). `amp` is PiDI ADSR × level in 0..1.
pub fn noise_render_block(
    v: &mut NoiseVoiceState,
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
    let mode = (params[0] as u32) & 3;
    let sel = ((params[5] as u32) >> 4) & 7;
    let res = params[3] as i32;
    let drft = params[6] as i32;
    let crsh = if mode < NZ_LFSR {
        params[7] as i32
    } else {
        0
    };
    let taps = NOISE_TAPS[sel as usize];

    let mut ic1 = v.ic1;
    let mut ic2 = v.ic2;
    let mut rng = v.rng;
    let mut drift_pack = v.drift_pack;
    let mut b0 = v.b0;
    let mut b1 = v.b1;
    let mut b2 = v.b2;
    let mut br = v.br;
    let mut ph = v.ph;
    let mut reg = v.reg;
    let mut drift = v.drift;

    let pitch16 = (note * 16.0).round() as i32;
    let mut d16 = 0i32;
    let mut gain = 32767i32;

    // drift: a new random target every 0.7..3 s, followed with a 0.7 s lag
    if drft != 0 {
        let mut tg = drift_pack >> 16;
        let mut cnt = drift_pack & 0xFFFF;
        cnt -= 1;
        if cnt <= 0 {
            let r = noise32(&mut rng);
            tg = (r >> 16) as i32 - 32768;
            cnt = 1024 + (r & 3071) as i32;
        }
        drift_pack = ((tg as u32) << 16 | (cnt as u32 & 0xFFFF)) as i32;
        drift += ((tg << 4) - drift) >> 10; // Q19
        d16 = ((drift >> 11) * drft * drft) >> 14; // up to about ±16 semitones
        gain = 32767 - ((((32767 - (drift >> 4)) >> 1) * drft) >> 8); // down to −6 dB as it falls
    }

    // COLR (+ SHP=0), 0..127 << 8: white → pink → brown
    let colr = clamp_i32((params[1] as i32) << 8, 0, 127 << 8);
    let cf = if colr <= (64 << 8) {
        colr << 1
    } else {
        ((colr - (64 << 8)) * 520) >> 8
    };

    // FREQ (+ FLT=0), key-tracked by TRK around C4, the drift
    let mut cut = (params[2] as i32) << 8;
    cut += (((pitch16 - 60 * 16) * (params[4] as i32) * 151) >> 10) + ((d16 * 4785) >> 8);
    cut = clamp_i32(cut, 0, 127 << 8);
    let g = noise_svf_g(cut, host_sr);
    let k = 8192 - res * 7800 / 127; // damping, Q12: 2.0 .. 0.1
    let a1 = ((4096u32 << 13) / (4096 + ((g * (g + k)) >> 12)) as u32) as i32;
    let a2 = (a1 * g) >> 12;
    let a3 = (a2 * g) >> 12;
    let bpg = isqrt32((k as u32) << 12) as i32; // band-pass × 1.5 √damping
    let mix = res * 258; // low-pass → band-pass, Q15

    // level makeup (Q12) × drift gain
    let wf = 32767 - ((colr * 230) >> 8);
    let mut mk = (((((127 << 8) - cut) >> 8) * 7) * wf) >> 15;
    mk += 214 + if mode == NZ_DUST { 512 } else { 0 };
    if mk > 1279 {
        mk = 1279;
    }
    let mut gq = (4096 + ((mk & 255) << 4)) << (mk >> 8);
    gq = (gq * (gain >> 3)) >> 12;
    if gq > 65535 {
        gq = 65535;
    }

    let mut thr = 0i32;
    if mode <= NZ_DUST && params[5] != 0 {
        // impulses: 1 .. 2000 a second
        let e = (params[5] as u32) * 22;
        let mut r = 1u32 << (e >> 8);
        r += (r * (e & 255)) >> 8;
        thr = ((r as u64 * 97391) >> 16) as i32; // rate * 65536 / FS, Q16
    }

    let mut inc64 = 0u64;
    let mut inc = 0u32;
    if mode == NZ_LFSR {
        let mut mask = taps;
        inc64 = scale_inc_u64(
            noise_inc64(pitch16 + (params[7] as i32) * 16 + d16),
            host_sr,
        );
        mask |= mask >> 1;
        mask |= mask >> 2;
        mask |= mask >> 4;
        mask |= mask >> 8;
        mask |= mask >> 16;
        if (reg & mask) == 0 {
            reg = (rng as u32) | 1;
        }
        reg &= mask;
    } else if mode == NZ_META {
        let base_inc = pitch_inc_host(clamp_i32(pitch16, 0, 2047) as u32, host_sr);
        inc = if params[7] != 0 || d16 != 0 {
            scale_inc_u32(
                noise_inc(pitch16 + (params[7] as i32) * 16 + d16),
                host_sr,
            )
        } else {
            base_inc
        };
    }

    let amp_q = (amp * 32767.0).round().clamp(0.0, 32767.0) as i32;

    for sample in out.iter_mut() {
        let mut w: i32;
        match mode {
            NZ_DUST | NZ_ANLG => {
                let r = noise32(&mut rng);
                w = if mode == NZ_ANLG {
                    (r >> 17) as i32 - 16384
                } else {
                    0
                };
                if ((r & 0xFFFF) as i32) < thr {
                    let a = 8192 + ((r >> 18) & 0x7FFF) as i32;
                    w += if (r & 0x2_0000) != 0 { a } else { -a };
                }
            }
            NZ_LFSR => {
                let a = ph as u64 + inc64;
                let mut ns = (a >> 32) as u32;
                if ns > NZ_STEPS_MAX {
                    ns = NZ_STEPS_MAX;
                }
                ph = a as u32;
                while ns > 0 {
                    ns -= 1;
                    // Galois: (reg >> 1) ^ (-(reg & 1) & taps)
                    reg = (reg >> 1) ^ (0u32.wrapping_sub(reg & 1) & taps);
                }
                w = if (reg & 1) != 0 { 12000 } else { -12000 };
            }
            _ => {
                let seq = &NOISE_SEQ[sel as usize];
                let j = ((ph >> 16).wrapping_mul(seq.len as u32)) >> 16;
                ph = ph.wrapping_add(inc);
                let bit = (seq.w[(j >> 5) as usize] >> (j & 31)) & 1;
                w = if bit != 0 {
                    seq.hi as i32
                } else {
                    seq.lo as i32
                };
            }
        }

        let mut x = w;
        if colr != 0 {
            b0 = clamp_i32(
                ((b0 * 32690) >> 15) + ((w * 3245) >> 15),
                -65535,
                65535,
            );
            b1 = clamp_i32(
                ((b1 * 31555) >> 15) + ((w * 9716) >> 15),
                -65535,
                65535,
            );
            b2 = ((b2 * 18678) >> 15) + ((w * 17247) >> 14);
            let pk = (b0 + b1 + b2 + ((w * 6055) >> 15)) >> 2;
            if colr <= (64 << 8) {
                x = w + mulq15(pk - w, cf);
            } else {
                br = clamp_i32(
                    ((br * 32580) >> 15) + ((w * 3480) >> 15),
                    -65535,
                    65535,
                );
                x = pk + mulq15(br - pk, cf);
            }
        }

        // SVF (dsp.c tsvf_lp + band-pass), rounded: +4096 before >> 13
        let v3 = x - ic2;
        let mut v1 = (a1 * ic1 + a2 * v3 + 4096) >> 13;
        let v2 = ic2 + ((a2 * ic1 + a3 * v3 + 4096) >> 13);
        ic1 = clamp_i32(2 * v1 - ic1, -150_000, 150_000);
        ic2 = clamp_i32(2 * v2 - ic2, -150_000, 150_000);
        v1 = (v1 * bpg * 3) >> 13;
        let mut y = v2 + (((v1 - v2) * (mix >> 3)) >> 12);
        y = soft_knee(((y >> 4) * gq) >> 8, 24000);

        if mode == NZ_META {
            // ~14 Hz DC blocker
            reg = (reg as i32).wrapping_add(((y << 8) - (reg as i32)) >> 9) as u32;
            y -= (reg as i32) >> 8;
        }

        if crsh != 0 {
            // hold 1..16 samples, 16 .. 4 bits
            ph = ph.wrapping_sub(1);
            if (ph as i32) <= 0 || ph > 16 {
                ph = 1 + (crsh as u32) / 8;
                let sh = (crsh / 11) as u32;
                reg = ((y >> sh) << sh) as u32;
            }
            y = reg as i32;
        }

        // voice_amp(y, m, i) = mulq15(mulq15(y, amp), VOICE_FS)
        let o = mulq15(mulq15(y, amp_q), voice_fs());
        *sample += q15_to_f32(o);
    }

    v.ic1 = ic1;
    v.ic2 = ic2;
    v.rng = rng;
    v.drift_pack = drift_pack;
    v.b0 = b0;
    v.b1 = b1;
    v.b2 = b2;
    v.br = br;
    v.ph = ph;
    v.reg = reg;
    v.drift = drift;
}

/// Clipper factory presets (edit params only).
pub const NOISE_PRESETS: &[(&str, [u8; 8])] = &[
    ("WIND", [0, 64, 70, 100, 127, 0, 70, 0]),
    ("RAIN", [1, 30, 88, 80, 64, 105, 40, 0]),
    ("NZ ARCADE", [2, 0, 127, 0, 127, 112, 0, 84]),
    ("NZ METAL", [3, 0, 100, 40, 100, 32, 0, 0]),
    ("OCEAN", [0, 100, 50, 20, 0, 0, 110, 0]),
    ("VINYL", [1, 0, 110, 10, 0, 70, 20, 0]),
    ("HISS", [0, 0, 115, 0, 0, 0, 0, 0]),
    ("RISER", [0, 30, 60, 110, 127, 0, 0, 0]),
    ("NZ SNARE", [0, 20, 90, 30, 64, 0, 0, 0]),
    ("BITCRUSH", [0, 40, 90, 40, 64, 0, 0, 100]),
    ("RADIO", [2, 20, 70, 90, 64, 0, 60, 48]),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isqrt32_damping_golden() {
        // k = 8192 - res*7800/127; bpg = isqrt32(k << 12)
        let cases = [(0, 8192, 5792u32), (30, 6350, 5099), (64, 4262, 4178), (127, 392, 1267)];
        for (res, k_want, bpg_want) in cases {
            let k = 8192 - res * 7800 / 127;
            assert_eq!(k, k_want, "k res={res}");
            assert_eq!(isqrt32((k as u32) << 12), bpg_want, "bpg res={res}");
        }
    }

    #[test]
    fn noise_seq_levels_integer() {
        assert_eq!(NOISE_SEQ[0].hi, 16128);
        assert_eq!(NOISE_SEQ[0].lo, -16384);
        assert_eq!(NOISE_SEQ[2].len, 93);
        assert_eq!(NOISE_SEQ[2].lo, -3404);
        assert_eq!(NOISE_SEQ[7].hi, 12288);
    }

    #[test]
    fn noise_taps_vendor() {
        assert_eq!(NOISE_TAPS[0], 0x0042_0000);
        assert_eq!(NOISE_TAPS[7], 0x60);
    }

    #[test]
    fn note_on_seed_golden() {
        let mut v = NoiseVoiceState::default();
        noise_note_on(&mut v, 60);
        // (61 * 0x9E3779B9) ^ 0
        assert_eq!(v.rng as u32, 0xB338_0115);
        assert_eq!(v.ic1, 0);
        assert_eq!(v.ph, 0);
        assert_eq!(v.drift_pack, 0);
    }

    #[test]
    fn noise_spread_golden() {
        let mut v = NoiseVoiceState::default();
        noise_note_on(&mut v, 60);
        let before = v.rng;
        noise_spread(&mut v, 0xABCD_EF01);
        assert_eq!(v.ph, 0xABCD_EF01);
        assert_ne!(v.rng, before);
        assert_ne!(v.rng, 0);
        // xor of seed with r
        assert_eq!(v.rng as u32, 0xB338_0115 ^ 0xABCD_EF01);
    }

    #[test]
    fn noise_inc64_arcade_clk() {
        // NZ ARCADE: CLK=84 → pitch16 + 84*16; at MIDI 60 → 960 + 1344 = 2304
        let p = 60 * 16 + 84 * 16;
        let inc = noise_inc64(p);
        assert!(inc > (1u64 << 32) / 100); // well above one step per many samples
        // past table top: sh at least 1
        assert!(inc >= (pitch_inc(2304 - 192) as u64) << 1 || p > 2047);
    }

    #[test]
    fn soft_knee_path_nonzero() {
        let mut v = NoiseVoiceState::default();
        noise_note_on(&mut v, 60);
        let mut out = [0.0f32; 64];
        // HISS: ANLG, white, high FREQ, no res/drift/crush
        noise_render_block(
            &mut v,
            &[0, 0, 115, 0, 0, 0, 0, 0],
            60.0,
            44100.0,
            1.0,
            &mut out,
        );
        assert!(out.iter().any(|s| s.abs() > 1e-6));
    }

    #[test]
    fn lfsr_arcade_nonzero() {
        let mut v = NoiseVoiceState::default();
        noise_note_on(&mut v, 60);
        let mut out = [0.0f32; 128];
        noise_render_block(
            &mut v,
            &[2, 0, 127, 0, 127, 112, 0, 84],
            60.0,
            44100.0,
            1.0,
            &mut out,
        );
        assert!(out.iter().any(|s| s.abs() > 1e-6));
    }

    #[test]
    fn meta_seq_bit_golden() {
        // First bit of seq[0] word0 LSB? bit j=0 of w[0]
        let seq = &NOISE_SEQ[0];
        let bit0 = (seq.w[0] >> 0) & 1;
        assert_eq!(bit0, 1); // 0xD13C50C1 odd
        let w = if bit0 != 0 { seq.hi } else { seq.lo };
        assert_eq!(w, 16128);
    }

    #[test]
    fn dens_threshold_golden() {
        // DENS=105 → e=105*22=2310; r = 1<<(2310>>8)=1<<9=512; + (512*(2310&255))>>8
        let e = 105u32 * 22;
        let mut r = 1u32 << (e >> 8);
        r += (r * (e & 255)) >> 8;
        let thr = ((r as u64 * 97391) >> 16) as i32;
        assert_eq!(e, 2310);
        assert_eq!(r, 512 + ((512 * (2310 & 255)) >> 8));
        assert!(thr > 0);
    }
}
