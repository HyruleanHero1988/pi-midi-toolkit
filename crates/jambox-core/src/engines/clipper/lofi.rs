/* SPDX-License-Identifier: GPL-3.0-only
 * Ported from Clipper FM-1 eng_lofi.c (GPL-3.0-only)
 * Copyright (C) 2026 Leo Kuroshita (@kurogedelic), Hügelton Instruments
 *
 * Chip voice: pulse/triangle/saw/noise/wave RAM, quantised amplitude and held
 * output; SWEEP bends pitch down after note-on. Algorithm matches eng_lofi.c;
 * PiDI uses f32 samples instead of Q15.
 */

#![allow(dead_code)]

use super::synth::LofiVoiceState;

const Q4: f32 = 2184.0 / 32768.0;

const CHIP_4BIT: u8 = 0;
const CHIP_4B2: u8 = 1;
const CHIP_8BIT: u8 = 2;
const CHIP_1BIT: u8 = 3;
const CHIP_STEP: u8 = 4;

const RW_PLS: u8 = 0;
const RW_TRI: u8 = 1;
const RW_SAW: u8 = 2;
const RW_NOIS: u8 = 3;
const RW_WRAM: u8 = 4;

static WRAM: [[u8; 16]; 16] = [
    [0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
    [0xFF, 0xFF, 0xFF, 0xFF, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
    [0xFF, 0xFF, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
    [0x89, 0xAC, 0xDE, 0xEF, 0xFF, 0xEE, 0xDC, 0xA9, 0x86, 0x53, 0x21, 0x10, 0x00, 0x11, 0x23, 0x56],
    [0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF, 0xFE, 0xDC, 0xBA, 0x98, 0x76, 0x54, 0x32, 0x10],
    [0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF],
    [0x01, 0x12, 0x33, 0x45, 0x56, 0x77, 0x89, 0x9A, 0x56, 0x67, 0x88, 0x9A, 0xAB, 0xCC, 0xDE, 0xEF],
    [0xEE, 0xEF, 0xFF, 0xFF, 0xFF, 0xEE, 0xED, 0xDC, 0x11, 0x10, 0x00, 0x00, 0x00, 0x11, 0x12, 0x23],
    [0xCE, 0xFF, 0xED, 0xBA, 0x9A, 0xBD, 0xEF, 0xFE, 0xC9, 0x64, 0x21, 0x00, 0x00, 0x01, 0x24, 0x69],
    [0x8B, 0xEF, 0xED, 0xBA, 0x9A, 0xAA, 0x98, 0x77, 0x88, 0x87, 0x65, 0x55, 0x65, 0x42, 0x10, 0x14],
    [0x8D, 0xFE, 0xDD, 0xDD, 0xCD, 0xDD, 0xDE, 0xFD, 0x82, 0x01, 0x22, 0x22, 0x32, 0x22, 0x21, 0x02],
    [0x8F, 0xFC, 0xA7, 0x67, 0x89, 0x88, 0x88, 0x87, 0x88, 0x77, 0x77, 0x76, 0x78, 0x98, 0x53, 0x00],
    [0x8F, 0xEE, 0xFD, 0xDB, 0x98, 0x66, 0x66, 0x77, 0x88, 0x89, 0x99, 0x97, 0x64, 0x22, 0x01, 0x10],
    [0x7F, 0x96, 0xCF, 0xBB, 0xCC, 0xBB, 0xAA, 0x98, 0x77, 0x65, 0x54, 0x43, 0x34, 0x40, 0x39, 0x60],
    [0xF3, 0x00, 0x12, 0x22, 0x11, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22],
    [0xFF, 0xFF, 0xFF, 0xFF, 0xAA, 0xAA, 0xAA, 0xAA, 0x55, 0x55, 0x55, 0x55, 0x00, 0x00, 0x00, 0x00],
];

static ARPS: [[i32; 3]; 4] = [[0, 0, 0], [0, 12, 0], [0, 4, 7], [0, 3, 7]];
static STEP_DUTY: [u8; 4] = [1, 2, 4, 6];

#[inline]
fn osc_tri(ph: u32) -> f32 {
    let k = ph >> 16;
    if k < 32768 {
        -1.0 + 2.0 * (k as f32 / 32768.0)
    } else {
        3.0 - 2.0 * (k as f32 / 32768.0)
    }
}

#[inline]
fn osc_sine(ph: u32) -> f32 {
    let t = ph as f64 / u32::MAX as f64 * std::f64::consts::TAU;
    t.sin() as f32
}

/// MIDI note + semitone offset → phase increment per sample (32-bit phase).
fn phase_inc_note(note: f32, semis: f32, sample_rate: f32) -> u32 {
    let hz = 440.0f64 * 2.0_f64.powf((note + semis - 69.0) as f64 / 12.0);
    let inc = hz / sample_rate.max(8000.0) as f64 * u32::MAX as f64;
    inc.clamp(0.0, u32::MAX as f64) as u32
}

fn step_period(b: i32) -> i32 {
    if b <= 16 {
        b - 1
    } else {
        b - 16
    }
}

pub fn lofi_note_on(v: &mut LofiVoiceState, p_e3: u8) {
    v.held = 0.0;
    v.hold_cnt = 0;
    v.lfsr = 0x7FFF;
    v.sweep = 0.0;
    v.lp = 0.0;
    v.arp_cnt = 0;
    let b = (p_e3 >> 2) as i32;
    let per = step_period(b).clamp(0, 15);
    v.step_env = 15 | ((per as u32) << 4);
    v.step_frame = 0.0;
}

/// Returns extra amplitude scale for CHIP=STEP (else 1 uses ADSR).
pub fn lofi_step_amp_scale(
    v: &mut LofiVoiceState,
    chip: u8,
    p_e3: u8,
    adsr: f32,
    releasing: bool,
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
        return 15.0 * Q4;
    }
    // ~240 Hz frame clock
    v.step_frame += 240.0 / 48_000.0;
    while v.step_frame >= 1.0 {
        v.step_frame -= 1.0;
        let mut div = (v.step_env >> 4) & 15;
        let mut vol = v.step_env & 15;
        if div > 0 {
            div -= 1;
        } else {
            div = step_period(b).clamp(0, 15) as u32;
            if vol > 0 {
                vol -= 1;
            } else if b > 16 {
                vol = 15;
            }
        }
        v.step_env = vol | (div << 4);
    }
    (v.step_env & 15) as f32 * Q4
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
    let mut lpk = 3000 + (params[7] as i32) * 256;
    lpk = lpk.min(32767);

    let wr = &WRAM[((params[2] as usize) >> 3) & 15];
    let mut wdc = 0.0f32;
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
            sum as f32 * 32767.0 / 32.0 / 32768.0
        } else {
            sum as f32 * 2.0 * Q4 / 32.0
        };
    }

    if v.sweep < 4096.0 {
        v.sweep += (params[4] as f32) / 8.0 / 16.0;
    }
    v.arp_cnt += 1;
    let ar = params[6] as usize & 3;
    let arp_step = ARPS[ar][(v.arp_cnt / 28) as usize % 3];
    let semis = -v.sweep / 16.0 + arp_step as f32;
    let mut ph0 = v.ph0;
    let mut inc = phase_inc_note(note, semis, sample_rate);
    let inc_f = inc as f32;
    if params[5] > 0 {
        let vib = osc_sine(v.ph1);
        let factor = 1.0 + (vib * (params[5] as f32 / 127.0) * 0.12);
        inc = (inc_f * factor) as u32;
    }
    v.ph1 = v.ph1.wrapping_add(0x0100_0000);

    let voice_gain = 0.28 * amp;
    let lpk_f = lpk as f32 / 32768.0;

    for (i, sample) in out.iter_mut().enumerate() {
        v.hold_cnt -= 1;
        if v.hold_cnt <= 0 {
            v.hold_cnt = hold;
            let mut s = 0.0f32;
            let q = bits < 16;
            match wave {
                RW_TRI => {
                    if stepc {
                        let k = ph0 >> 27;
                        let val = if k < 16 { 15 - k } else { k - 16 };
                        s = val as f32 * (2.0 * Q4) - 15.0 * Q4;
                    } else {
                        s = osc_tri(ph0);
                    }
                }
                RW_SAW => {
                    s = (ph0 >> 16) as f32 / 32768.0 - 1.0;
                }
                RW_NOIS => {
                    let l = v.lfsr as u32;
                    if ph0.wrapping_add(inc.wrapping_mul(hold as u32)) < ph0 || chip == CHIP_1BIT {
                        v.lfsr = ((l >> 1) | (((l ^ (l >> 1)) & 1) << 14)) as u16;
                    }
                    s = if v.lfsr & 1 != 0 { 1.0 } else { -1.0 };
                }
                RW_WRAM => {
                    let k = ph0 >> 27;
                    let b = wr[(k >> 1) as usize];
                    let nib = if k & 1 != 0 { b & 15 } else { b >> 4 };
                    s = if bits == 1 {
                        if nib >= 8 { 1.0 } else { -1.0 }
                    } else {
                        (nib as f32 * 2.0 - 15.0) * Q4
                    } - wdc;
                }
                _ => {
                    let mean = (duty >> 16) as f32 / 32768.0 - 1.0;
                    s = if ph0 < duty { 1.0 } else { -1.0 } - mean;
                }
            }
            if q && bits < 16 {
                let _shift = 16 - bits;
                let step = 1.0 / (1i32 << (15 - bits)) as f32;
                s = ((s + step * 0.5) / step).round() * step;
            }
            if crush > 64 {
                s = (s * 4096.0).round() / 4096.0;
            }
            v.held = s;
        }
        ph0 = ph0.wrapping_add(inc);
        v.lp += (v.held - v.lp) * lpk_f;
        *sample += v.lp * voice_gain;
        let _ = i;
    }
    v.ph0 = ph0;
}