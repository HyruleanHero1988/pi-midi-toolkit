/* SPDX-License-Identifier: GPL-3.0-only
 * Ported from Clipper FM-1 eng_noise.c (GPL-3.0-only)
 * Copyright (C) 2026 Leo Kuroshita (@kurogedelic), Hügelton Instruments
 *
 * Filtered noise: ANLG / DUST / LFSR / META sources, COLR tilt (white→pink→brown),
 * trapezoidal SVF morphing LP→BP, key track, drift, and CRSH sample-and-hold.
 * Algorithm matches eng_noise.c; PiDI uses f32 samples instead of Q15.
 */

#![allow(dead_code)]

use super::synth::NoiseVoiceState;

const NZ_ANLG: u8 = 0;
const NZ_DUST: u8 = 1;
const NZ_LFSR: u8 = 2;
const NZ_META: u8 = 3;
const NZ_STEPS_MAX: u32 = 64;

/// Galois taps for long LFSR lengths (L23 … L7).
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

/// META register sequences (bit i of words; lengths / bipolar levels from Clipper).
struct MetaSeq {
    w: [u32; 4],
    len: u8,
    hi: f32,
    lo: f32,
}

static NOISE_SEQ: [MetaSeq; 8] = [
    MetaSeq {
        w: [0xD13C_50C1, 0x91C2_F95C, 0xA58D_ED6C, 0x01FD_533B],
        len: 127,
        hi: 16128.0 / 32768.0,
        lo: -16384.0 / 32768.0,
    },
    MetaSeq {
        w: [0xDBD1_65F1, 0x9E46_A1FD, 0x84C1_5692, 0x019B_1CEB],
        len: 127,
        hi: 16128.0 / 32768.0,
        lo: -16384.0 / 32768.0,
    },
    MetaSeq {
        w: [0x4100_8001, 0x0049_2402, 0x0082_4824, 0x0000_0000],
        len: 93,
        hi: 16384.0 / 32768.0,
        lo: -3404.0 / 32768.0,
    },
    MetaSeq {
        w: [0x2717_9461, 0x03F5_66ED, 0x0000_0000, 0x0000_0000],
        len: 63,
        hi: 15872.0 / 32768.0,
        lo: -16384.0 / 32768.0,
    },
    MetaSeq {
        w: [0x75A6_C487, 0x02FC_A8CF, 0x0000_0000, 0x0000_0000],
        len: 63,
        hi: 15872.0 / 32768.0,
        lo: -16384.0 / 32768.0,
    },
    MetaSeq {
        w: [0x0576_3E69, 0x0000_0000, 0x0000_0000, 0x0000_0000],
        len: 31,
        hi: 15360.0 / 32768.0,
        lo: -16384.0 / 32768.0,
    },
    MetaSeq {
        w: [0x0000_0F59, 0x0000_0000, 0x0000_0000, 0x0000_0000],
        len: 15,
        hi: 14336.0 / 32768.0,
        lo: -16384.0 / 32768.0,
    },
    MetaSeq {
        w: [0x0000_001D, 0x0000_0000, 0x0000_0000, 0x0000_0000],
        len: 7,
        hi: 12288.0 / 32768.0,
        lo: -16384.0 / 32768.0,
    },
];

#[inline]
fn noise32(st: &mut i32) -> u32 {
    let mut s = *st as u32;
    s ^= s << 13;
    s ^= s >> 17;
    s ^= s << 5;
    *st = s as i32;
    s
}

#[inline]
fn softclip_f(x: f32) -> f32 {
    x.tanh()
}

#[inline]
fn soft_knee(y: f32, k: f32) -> f32 {
    let a = y.abs();
    if a <= k {
        return y;
    }
    let a = k + softclip_f((a - k) * 2.0) * 0.5;
    if y < 0.0 {
        -a
    } else {
        a
    }
}

#[inline]
fn clamp_f(x: f32, lo: f32, hi: f32) -> f32 {
    x.clamp(lo, hi)
}

/// Clipper cutoff index 0..127 → Hz (30 .. 16 kHz exponential).
fn cutoff_hz(index: f32) -> f32 {
    let t = index.clamp(0.0, 127.0) / 127.0;
    30.0 * (16000.0_f32 / 30.0).powf(t)
}

/// Trapezoidal SVF g = tan(π fc / sr), matching Clipper SVF_G intent.
fn svf_g(cut_index: f32, sample_rate: f32) -> f32 {
    let sr = sample_rate.max(8000.0);
    let fc = cutoff_hz(cut_index).min(0.45 * sr);
    (std::f32::consts::PI * fc / sr).tan()
}

fn phase_inc_note(note: f32, semis: f32, sample_rate: f32) -> u32 {
    let hz = 440.0f64 * 2.0_f64.powf((note + semis - 69.0) as f64 / 12.0);
    let inc = hz / sample_rate.max(8000.0) as f64 * u32::MAX as f64;
    inc.clamp(0.0, u32::MAX as f64) as u32
}

fn phase_inc64_note(note: f32, semis: f32, sample_rate: f32) -> u64 {
    let hz = 440.0f64 * 2.0_f64.powf((note + semis - 69.0) as f64 / 12.0);
    let inc = hz / sample_rate.max(8000.0) as f64 * (1u64 << 32) as f64;
    inc.clamp(0.0, (u64::MAX >> 1) as f64) as u64
}

pub fn noise_note_on(v: &mut NoiseVoiceState, note: u8) {
    let seed = (note as u32 + 1).wrapping_mul(0x9E37_79B9);
    *v = NoiseVoiceState::default();
    v.rng = if seed == 0 { 1 } else { seed as i32 };
}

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

    let mode = params[0] & 3;
    let sel = ((params[5] as usize) >> 4) & 7;
    let res = params[3] as f32;
    let drft = params[6] as f32;
    let crsh = if mode < NZ_LFSR {
        params[7] as i32
    } else {
        0
    };
    let taps = NOISE_TAPS[sel];

    let mut ic1 = v.ic1;
    let mut ic2 = v.ic2;
    let mut rng = v.rng;
    let mut b0 = v.b0;
    let mut b1 = v.b1;
    let mut b2 = v.b2;
    let mut br = v.br;
    let mut ph = v.ph;
    let mut reg = v.reg;
    let mut drift = v.drift;
    let mut drift_tg = v.drift_tg;
    let mut drift_cnt = v.drift_cnt;
    let mut crush_held = v.crush_held;
    let mut crush_cnt = v.crush_cnt;

    let mut d_semis = 0.0f32;
    let mut gain = 1.0f32;
    if drft > 0.0 {
        drift_cnt -= 1;
        if drift_cnt <= 0 {
            let r = noise32(&mut rng);
            drift_tg = (r >> 16) as f32 / 32768.0 - 1.0;
            drift_cnt = 1024 + (r & 3071) as i32;
        }
        // ~0.7 s lag toward target (±1), then map to ±16 semis at DRFT=127
        drift += (drift_tg - drift) * (1.0 / 1024.0);
        let drft_n = drft / 127.0;
        d_semis = drift * 16.0 * drft_n * drft_n;
        gain = 1.0 - ((1.0 - drift) * 0.5 * drft_n);
        gain = gain.clamp(0.5, 1.0);
    }

    // COLR 0..127: white → pink (64) → brown (127)
    let colr = params[1] as f32;
    let cf = if colr <= 64.0 {
        (colr / 64.0).clamp(0.0, 1.0)
    } else {
        ((colr - 64.0) * 520.0 / 256.0 / 127.0).clamp(0.0, 1.0)
    };

    // FREQ + TRK around C4 + drift
    let trk = params[4] as f32 / 127.0;
    let cut_idx = (params[2] as f32)
        + ((note - 60.0) * trk * (151.0 / 1024.0) * 16.0)
        + (d_semis * 4785.0 / 256.0);
    let cut_idx = cut_idx.clamp(0.0, 127.0);
    let g = svf_g(cut_idx, sample_rate);
    // damping Q: 2.0 .. 0.1
    let k = 2.0 - res * (7800.0 / 127.0) / 4096.0;
    let k = k.max(0.1);
    let a1 = 1.0 / (1.0 + g * (g + k));
    let a2 = a1 * g;
    let a3 = a2 * g;
    let bpg = k.sqrt();
    let mix = (res / 127.0).clamp(0.0, 1.0);

    // Makeup gain (Clipper mk in 1/256 octaves → ~×16 max)
    let wf = 1.0 - (colr / 127.0) * (230.0 / 32767.0) * 127.0;
    let wf = wf.clamp(0.0, 1.0);
    let mut mk = ((127.0 - cut_idx) / 127.0) * 7.0 * wf + 214.0 / 256.0;
    if mode == NZ_DUST {
        mk += 2.0;
    }
    mk = mk.min(5.0);
    let mut gq = 2f32.powf(mk) * gain;
    gq = gq.min(16.0);

    let mut thr = 0.0f32;
    if mode <= NZ_DUST && params[5] > 0 {
        // Impulses ~1..2000 / s → probability per sample
        let dens = params[5] as f32 / 127.0;
        let rate = dens.powf(1.6) * 2000.0;
        thr = (rate / sample_rate.max(8000.0)).clamp(0.0, 1.0);
    }

    let mut inc64 = 0u64;
    let mut inc = 0u32;
    if mode == NZ_LFSR {
        let clk = params[7] as f32; // semitones above key
        inc64 = phase_inc64_note(note, clk + d_semis, sample_rate);
        let mut mask = taps;
        mask |= mask >> 1;
        mask |= mask >> 2;
        mask |= mask >> 4;
        mask |= mask >> 8;
        mask |= mask >> 16;
        if reg & mask == 0 {
            reg = (rng as u32) | 1;
        }
        reg &= mask;
    } else if mode == NZ_META {
        let clk = params[7] as f32;
        inc = if params[7] > 0 || d_semis.abs() > 0.01 {
            phase_inc_note(note, clk + d_semis, sample_rate)
        } else {
            phase_inc_note(note, 0.0, sample_rate)
        };
    }

    let voice_gain = 0.35 * amp;
    let knee = 24000.0 / 32768.0;

    for sample in out.iter_mut() {
        let mut w = 0.0f32;
        match mode {
            NZ_DUST | NZ_ANLG => {
                let r = noise32(&mut rng);
                if mode == NZ_ANLG {
                    w = (r >> 17) as f32 / 16384.0 - 1.0;
                }
                if (r & 0xFFFF) as f32 / 65536.0 < thr {
                    let a = 0.25 + ((r >> 18) & 0x7FFF) as f32 / 65536.0;
                    w += if r & 0x2_0000 != 0 { a } else { -a };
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
                    let lsb = reg & 1;
                    reg = (reg >> 1) ^ (0u32.wrapping_sub(lsb) & taps);
                }
                w = if reg & 1 != 0 {
                    12000.0 / 32768.0
                } else {
                    -12000.0 / 32768.0
                };
            }
            _ => {
                let seq = &NOISE_SEQ[sel];
                let j = ((ph >> 16) as u32).wrapping_mul(seq.len as u32) >> 16;
                ph = ph.wrapping_add(inc);
                let bit = (seq.w[(j >> 5) as usize] >> (j & 31)) & 1;
                w = if bit != 0 { seq.hi } else { seq.lo };
            }
        }

        let mut x = w;
        if colr > 0.0 {
            b0 = clamp_f(b0 * (32690.0 / 32768.0) + w * (3245.0 / 32768.0), -2.0, 2.0);
            b1 = clamp_f(b1 * (31555.0 / 32768.0) + w * (9716.0 / 32768.0), -2.0, 2.0);
            b2 = b2 * (18678.0 / 32768.0) + w * (17247.0 / 16384.0);
            let pk = (b0 + b1 + b2 + w * (6055.0 / 32768.0)) * 0.25;
            if colr <= 64.0 {
                x = w + (pk - w) * cf;
            } else {
                br = clamp_f(br * (32580.0 / 32768.0) + w * (3480.0 / 32768.0), -2.0, 2.0);
                x = pk + (br - pk) * cf;
            }
        }

        // Trapezoidal SVF (Simper), LP→BP morph
        let v3 = x - ic2;
        let v1 = a1 * ic1 + a2 * v3;
        let v2 = ic2 + a2 * ic1 + a3 * v3;
        ic1 = clamp_f(2.0 * v1 - ic1, -5.0, 5.0);
        ic2 = clamp_f(2.0 * v2 - ic2, -5.0, 5.0);
        let bp = v1 * bpg * 1.5;
        let mut y = v2 + (bp - v2) * mix;
        y = soft_knee(y * gq, knee);

        if mode == NZ_META {
            // ~14 Hz DC blocker
            reg = (reg as i32).wrapping_add((((y * 256.0) as i32) - reg as i32) >> 9) as u32;
            y -= (reg as i32 >> 8) as f32 / 256.0;
        }

        if crsh > 0 {
            crush_cnt -= 1;
            if crush_cnt <= 0 || crush_cnt > 16 {
                crush_cnt = 1 + crsh / 8;
                let shift = (crsh / 11).clamp(0, 12);
                let levels = 1i32 << (15 - shift);
                let step = 1.0 / levels as f32;
                crush_held = (y / step).round() * step;
            }
            y = crush_held;
        }

        *sample += y * voice_gain;
    }

    v.ic1 = ic1;
    v.ic2 = ic2;
    v.rng = rng;
    v.b0 = b0;
    v.b1 = b1;
    v.b2 = b2;
    v.br = br;
    v.ph = ph;
    v.reg = reg;
    v.drift = drift;
    v.drift_tg = drift_tg;
    v.drift_cnt = drift_cnt;
    v.crush_held = crush_held;
    v.crush_cnt = crush_cnt;
}
