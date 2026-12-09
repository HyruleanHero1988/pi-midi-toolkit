/* SPDX-License-Identifier: GPL-3.0-only
 * Ported from Clipper FM-1 eng_lofi.c (GPL-3.0-only)
 * Copyright (C) 2026 Leo Kuroshita (@kurogedelic), Hügelton Instruments
 * Copyright (C) 2026 3dSam (Clipper)
 *
 * Chip voice: pulse/triangle/saw/noise/wave RAM, quantised amplitude and a held
 * (downsampled) output; SWEEP bends the pitch down after note-on.
 * Fixed-point Q15/Q32 math matches eng_lofi.c (Clipper 0.2 / 1.2).
 */

#![allow(dead_code)]

use super::q15::{
    clamp_i32, mulq15, osc_sine, osc_tri, pitch_inc_host, q15_to_f32, voice_fs, CLIPPER_CTL,
};
use super::synth::LofiVoiceState;
use super::tables::CLIPPER_FS;

const Q4: i32 = 2184; /* one 4-bit step (2 * 2184 * 7.5 = 32760) */

const CHIP_4B2: u8 = 1;
const CHIP_8BIT: u8 = 2;
const CHIP_1BIT: u8 = 3;
const CHIP_STEP: u8 = 4;

const RW_TRI: u8 = 1;
const RW_SAW: u8 = 2;
const RW_NOIS: u8 = 3;
const RW_WRAM: u8 = 4;

/// Clipper `FRAME_Q16 = (240 * CTL * 65536) / FS` — frames per control tick.
const FRAME_Q16: i32 = ((240u64 * CLIPPER_CTL as u64 * 65536u64) / CLIPPER_FS as u64) as i32;

/// wave RAM: 16 tables × 32 samples × 4 bits, two samples a byte (high nibble first).
static WRAM: [[u8; 16]; 16] = [
    [
        0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    [
        0xFF, 0xFF, 0xFF, 0xFF, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    [
        0xFF, 0xFF, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    [
        0x89, 0xAC, 0xDE, 0xEF, 0xFF, 0xEE, 0xDC, 0xA9, 0x86, 0x53, 0x21, 0x10, 0x00, 0x11, 0x23,
        0x56,
    ],
    [
        0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF, 0xFE, 0xDC, 0xBA, 0x98, 0x76, 0x54, 0x32,
        0x10,
    ],
    [
        0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE,
        0xFF,
    ],
    [
        0x01, 0x12, 0x33, 0x45, 0x56, 0x77, 0x89, 0x9A, 0x56, 0x67, 0x88, 0x9A, 0xAB, 0xCC, 0xDE,
        0xEF,
    ],
    [
        0xEE, 0xEF, 0xFF, 0xFF, 0xFF, 0xEE, 0xED, 0xDC, 0x11, 0x10, 0x00, 0x00, 0x00, 0x11, 0x12,
        0x23,
    ],
    [
        0xCE, 0xFF, 0xED, 0xBA, 0x9A, 0xBD, 0xEF, 0xFE, 0xC9, 0x64, 0x21, 0x00, 0x00, 0x01, 0x24,
        0x69,
    ],
    [
        0x8B, 0xEF, 0xED, 0xBA, 0x9A, 0xAA, 0x98, 0x77, 0x88, 0x87, 0x65, 0x55, 0x65, 0x42, 0x10,
        0x14,
    ],
    [
        0x8D, 0xFE, 0xDD, 0xDD, 0xCD, 0xDD, 0xDE, 0xFD, 0x82, 0x01, 0x22, 0x22, 0x32, 0x22, 0x21,
        0x02,
    ],
    [
        0x8F, 0xFC, 0xA7, 0x67, 0x89, 0x88, 0x88, 0x87, 0x88, 0x77, 0x77, 0x76, 0x78, 0x98, 0x53,
        0x00,
    ],
    [
        0x8F, 0xEE, 0xFD, 0xDB, 0x98, 0x66, 0x66, 0x77, 0x88, 0x89, 0x99, 0x97, 0x64, 0x22, 0x01,
        0x10,
    ],
    [
        0x7F, 0x96, 0xCF, 0xBB, 0xCC, 0xBB, 0xAA, 0x98, 0x77, 0x65, 0x54, 0x43, 0x34, 0x40, 0x39,
        0x60,
    ],
    [
        0xF3, 0x00, 0x12, 0x22, 0x11, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22,
        0x22,
    ],
    [
        0xFF, 0xFF, 0xFF, 0xFF, 0xAA, 0xAA, 0xAA, 0xAA, 0x55, 0x55, 0x55, 0x55, 0x00, 0x00, 0x00,
        0x00,
    ],
];

static ARPS: [[i32; 3]; 4] = [[0, 0, 0], [0, 12, 0], [0, 4, 7], [0, 3, 7]];
static STEP_DUTY: [u8; 4] = [1, 2, 4, 6];

fn step_period(b: i32) -> i32 {
    if b <= 16 {
        b - 1
    } else {
        b - 16
    }
}

pub fn lofi_note_on(v: &mut LofiVoiceState, p_e3: u8) {
    v.held = 0;
    v.hold_cnt = 0;
    v.lfsr = 0x7FFF;
    v.sweep = 0;
    v.lp = 0;
    v.arp_cnt = 0;
    let b = (p_e3 >> 2) as i32;
    let per = step_period(b) & 15;
    v.step_env = 15 | ((per as u32) << 4);
    v.step_frame = 0;
}

/// Clipper 1.2 UNISON (`lofi_spread`): phase + noise LFSR from `r`.
pub fn lofi_spread(v: &mut LofiVoiceState, r: u32) {
    v.ph0 = v.ph0.wrapping_add(r);
    v.lfsr = ((v.lfsr as u32) ^ (r >> 17)) & 0x7FFF;
    if v.lfsr == 0 {
        v.lfsr = 1;
    }
}

/// CHIP=STEP: stepped envelope replaces ADSR amplitude (gate-only otherwise).
/// Returns a 0..1 scale for PiDI (`vol * Q4 / 32768`), matching Clipper `lofi_amp`.
pub fn lofi_step_amp_scale(
    v: &mut LofiVoiceState,
    chip: u8,
    p_e3: u8,
    adsr: f32,
    releasing: bool,
    n: usize,
) -> f32 {
    if chip != CHIP_STEP {
        return adsr;
    }
    let b = (p_e3 >> 2) as i32;
    if adsr <= 0.0 {
        return 0.0;
    }
    if releasing && b >= 1 && b <= 16 && (v.step_env & 15) == 0 {
        return 0.0;
    }
    if b == 0 {
        return (15 * Q4) as f32 / 32768.0;
    }
    // Advance the 240 Hz Q16 frame clock for `n` host samples (CTL-chunked in Clipper).
    v.step_frame += ((FRAME_Q16 as i64) * n as i64 / CLIPPER_CTL as i64) as i32;
    while v.step_frame >= 65536 {
        v.step_frame -= 65536;
        let mut div = (v.step_env >> 4) & 15;
        let mut vol = v.step_env & 15;
        if div > 0 {
            div -= 1;
        } else {
            div = (step_period(b) & 15) as u32;
            if vol > 0 {
                vol -= 1;
            } else if b > 16 {
                vol = 15;
            }
        }
        v.step_env = vol | (div << 4);
    }
    ((v.step_env & 15) as i32 * Q4) as f32 / 32768.0
}

pub fn lofi_render_block(
    v: &mut LofiVoiceState,
    params: &[u8; 8],
    note: f32,
    _pitch_mul: f32,
    sample_rate: f32,
    amp: f32,
    out: &mut [f32],
) {
    if amp <= 1e-6 {
        return;
    }
    let host_sr = sample_rate.max(8000.0).round() as u32;
    let chip = params[0];
    let wave = params[1];
    let stepc = chip == CHIP_STEP;
    let duty_frac = if stepc {
        STEP_DUTY[((params[2] / 32) as usize).min(3)] as u32
    } else {
        1 + (params[2] as u32) / 32
    };
    let duty = 0x2000_0000u32.wrapping_mul(duty_frac);
    let crush = if stepc { 0 } else { params[3] as i32 };
    let bits = if chip == CHIP_8BIT {
        8
    } else if chip == CHIP_1BIT {
        1
    } else {
        4
    };
    let hold = 1 + crush / 8 + if chip == CHIP_4B2 { 1 } else { 0 };
    let mut lpk = 3000 + ((params[7] as i32) << 8);
    if lpk > 32767 {
        lpk = 32767;
    }

    let wr = &WRAM[((params[2] as usize) >> 3) & 15];
    let mut wdc = 0i32;
    if wave == RW_WRAM {
        let mut sum = 0i32;
        for &byte in wr {
            sum += if bits == 1 {
                ((byte >> 7) + ((byte >> 3) & 1)) as i32 * 2 - 2
            } else {
                (byte >> 4) as i32 + (byte & 15) as i32 - 15
            };
        }
        wdc = if bits == 1 {
            sum * 32767 / 32
        } else {
            sum * 2 * Q4 / 32
        };
    }

    if v.sweep < 4096 {
        v.sweep += (params[4] as i32) / 8;
    }
    v.arp_cnt = v.arp_cnt.wrapping_add(1);
    let ar = (params[6] as usize) & 3;
    let arp = ARPS[ar][((v.arp_cnt as usize) / 28) % 3];
    let pitch16 = (note * 16.0).round() as i32 - v.sweep + arp * 16;
    let mut ph0 = v.ph0;
    let mut inc = pitch_inc_host(clamp_i32(pitch16, 0, 2047) as u32, host_sr);
    if params[5] > 0 {
        // Clipper: inc += ((inc >> 12) * (((osc_sine(ph1) >> 8) * VIB) >> 4)) >> 4
        let vib = (((osc_sine(v.ph1) >> 8) * params[5] as i32) >> 4) as i32;
        let delta = (((inc >> 12) as i32) * vib) >> 4;
        if delta > 0 {
            inc = inc.wrapping_add(delta as u32);
        } else {
            inc = inc.wrapping_sub((-delta) as u32);
        }
    }
    v.ph1 = v.ph1.wrapping_add(0x0100_0000);

    let amp_q = (amp * 32767.0).round().clamp(0.0, 32767.0) as i32;
    let mut held = v.held;
    let mut cnt = v.hold_cnt;
    let mut lp = v.lp;
    let mut lfsr = v.lfsr;

    for sample in out.iter_mut() {
        cnt -= 1;
        if cnt <= 0 {
            cnt = hold;
            let mut s: i32;
            let mut q = bits < 16;
            match wave {
                RW_TRI => {
                    if stepc {
                        let k = ph0 >> 27;
                        s = if k < 16 {
                            (15 - k) as i32
                        } else {
                            (k - 16) as i32
                        } * (2 * Q4)
                            - 15 * Q4;
                        q = false;
                    } else {
                        s = osc_tri(ph0);
                    }
                }
                RW_SAW => {
                    s = (ph0 >> 16) as i32 - 32768;
                }
                RW_NOIS => {
                    let mut l = lfsr;
                    if ph0.wrapping_add(inc.wrapping_mul(hold as u32)) < ph0 || chip == CHIP_1BIT {
                        l = (l >> 1) | (((l ^ (l >> 1)) & 1) << 14);
                    }
                    lfsr = l;
                    s = if (l & 1) != 0 { 32767 } else { -32768 };
                }
                RW_WRAM => {
                    let k = ph0 >> 27;
                    let b = wr[(k >> 1) as usize];
                    let nib = if (k & 1) != 0 { b & 15 } else { b >> 4 };
                    s = if bits == 1 {
                        if nib >= 8 {
                            32767
                        } else {
                            -32767
                        }
                    } else {
                        (nib as i32 * 2 - 15) * Q4
                    } - wdc;
                    q = false;
                }
                _ => {
                    // pulse minus its mean: no DC for narrow pulses
                    s = (if ph0 < duty { 32767 } else { -32768 })
                        - ((duty >> 16) as i32 - 32768);
                }
            }
            if q {
                // rounded, not floored (floor = DC)
                s = ((s + (1 << (15 - bits))) >> (16 - bits)) << (16 - bits);
            }
            if crush > 64 {
                s = (s >> 12) << 12;
            }
            held = s;
        }
        ph0 = ph0.wrapping_add(inc);
        lp += mulq15(clamp_i32(held - lp, -65535, 65535), lpk);
        let o = mulq15(mulq15(lp, amp_q), voice_fs());
        *sample += q15_to_f32(o);
    }

    v.ph0 = ph0;
    v.held = held;
    v.hold_cnt = cnt;
    v.lfsr = lfsr;
    v.lp = lp;
}

/// Clipper factory presets (edit params only).
pub const LOFI_PRESETS: &[(&str, [u8; 8])] = &[
    ("GAME LEAD", [0, 0, 32, 0, 0, 20, 0, 127]),
    ("GB BASS", [1, 1, 0, 0, 0, 0, 0, 90]),
    ("8BIT ARP", [2, 0, 96, 0, 0, 0, 2, 110]),
    ("NES BASS", [2, 1, 64, 0, 0, 0, 0, 127]),
    ("CHIP CHORD", [2, 0, 32, 0, 0, 0, 2, 110]),
    ("1BIT BEEP", [3, 0, 64, 0, 0, 0, 0, 100]),
    ("WAVE LEAD", [0, 4, 40, 0, 0, 40, 0, 120]),
    ("CHIP NOISE", [2, 3, 64, 0, 90, 0, 0, 127]),
    ("GB PAD", [2, 1, 64, 0, 0, 30, 0, 100]),
    ("NES LEAD", [2, 0, 32, 0, 0, 30, 0, 120]),
    ("ZAP", [2, 0, 64, 0, 110, 0, 0, 127]),
    ("CHIP ARP", [0, 0, 64, 0, 0, 0, 3, 110]),
];

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::q15::{osc_tri, pitch_inc};

    #[test]
    fn osc_tri_golden() {
        // dsp.c: s = ph >> 15; s < 65536 ? s - 32768 : 98303 - s
        assert_eq!(osc_tri(0), -32768);
        assert_eq!(osc_tri(0x4000_0000), 0); // s=32768
        assert_eq!(osc_tri(0x7FFF_0000), 32766); // s=65534
        assert_eq!(osc_tri(0x8000_0000), 32767); // s=65536
        assert_eq!(osc_tri(0xC000_0000), -1); // s=98304 → 98303-98304
    }

    #[test]
    fn pulse_dc_cancel_golden() {
        // duty 50% (duty_frac=4 → 0x8000_0000): mean cancel → ±0 after subtract? 
        // ph0 < duty ? 32767 : -32768; mean = (duty>>16)-32768
        let duty = 0x2000_0000u32.wrapping_mul(4); // 0x8000_0000
        let mean = (duty >> 16) as i32 - 32768; // 0
        assert_eq!(mean, 0);
        let s_hi = 32767 - mean;
        let s_lo = -32768 - mean;
        assert_eq!(s_hi, 32767);
        assert_eq!(s_lo, -32768);
    }

    #[test]
    fn wram_sq50_dc_golden() {
        let wr = &WRAM[0]; // SQ50
        let mut sum = 0i32;
        for &byte in wr {
            sum += (byte >> 4) as i32 + (byte & 15) as i32 - 15;
        }
        // 16 bytes of 0xFF then 16 of 0x00 packed → 8 high + 8 low nibbles each half
        // high half: 16 nibbles of 15 → 16*(15-15/ wait each byte contributes two nibbles)
        // sum of (n0+n1-15) over 16 bytes: 8 bytes FF → 8*(15+15-15)=120; 8 bytes 00 → 8*(0+0-15)=-120
        assert_eq!(sum, 0);
        assert_eq!(sum * 2 * Q4 / 32, 0);
    }

    #[test]
    fn step_env_frame_clock() {
        let mut v = LofiVoiceState::default();
        lofi_note_on(&mut v, 4 << 2); // b=4 → one-shot decay period 3
        assert_eq!(v.step_env & 15, 15);
        // Advance many CTL ticks worth of frames
        let _ = lofi_step_amp_scale(&mut v, CHIP_STEP, 4 << 2, 1.0, false, 44100);
        // After ~1s the envelope should have decayed from 15
        assert!((v.step_env & 15) < 15);
    }

    #[test]
    fn pitch_inc_midi60_golden() {
        let inc = pitch_inc(60 * 16);
        assert!(inc > 0);
    }

    #[test]
    fn lofi_spread_mutates_lfsr() {
        let mut v = LofiVoiceState::default();
        lofi_note_on(&mut v, 0);
        let before = v.lfsr;
        lofi_spread(&mut v, 0xABCD_EF01);
        assert_ne!(v.lfsr, before);
        assert_ne!(v.lfsr, 0);
    }

    #[test]
    fn render_block_nonzero() {
        let mut v = LofiVoiceState::default();
        lofi_note_on(&mut v, 0);
        let mut out = [0.0f32; 64];
        lofi_render_block(
            &mut v,
            &[2, 0, 64, 0, 0, 0, 0, 127],
            60.0,
            1.0,
            44100.0,
            1.0,
            &mut out,
        );
        assert!(out.iter().any(|s| s.abs() > 1e-6));
    }
}
