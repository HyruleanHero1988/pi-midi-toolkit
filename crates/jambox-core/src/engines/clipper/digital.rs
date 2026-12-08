/* SPDX-License-Identifier: GPL-3.0-only
 * Ported from Clipper FM-1 eng_digital.c (GPL-3.0-only)
 * Copyright (C) 2026 Leo Kuroshita (@kurogedelic), Hügelton Instruments
 *
 * Four-operator FM. Fixed-point Q15/Q32 math matches eng_digital.c.
 */

#![allow(dead_code)]

use super::q15::{
    clamp_i32, mulq15, mulq16, pitch_inc_host, q15_to_f32, sine_i, voice_fs,
};
use super::synth::DigitalVoiceState;
use super::tables::ENV_EXP;

/// Ratios .5,1,2,…12,14,16 as Q8 (`RATIO_Q8` in eng_digital.c).
static RATIO_Q8: [u16; 15] = [
    128, 256, 512, 768, 1024, 1280, 1536, 1792, 2048, 2304, 2560, 2816, 3072, 3584, 4096,
];

/// Which ops modulate (bits): bit1=op2, bit2=op3, bit3=op4 — anti-alias cap.
static MODS: [u8; 8] = [14, 14, 14, 14, 10, 8, 8, 0];

#[inline]
fn fm_ratio_inc(inc: u32, r: u32) -> u32 {
    let lim = 0x7300_0000u32 / r;
    if (inc >> 8) > lim {
        0x7300_0000
    } else {
        (inc >> 8) * r
    }
}

#[inline]
fn digital_mod(x: i32, idx: i32) -> u32 {
    ((x * idx) as u32).wrapping_mul(2065)
}

pub fn digital_note_on(v: &mut DigitalVoiceState, velocity: u8) {
    v.ph = [0; 3];
    v.ph4 = 0;
    v.mod_env_q24 = 1 << 24;
    v.fb1 = 0;
    v.fb2 = 0;
    v.prev_idx = -1;
    v.velocity = velocity;
}

/// Clipper 1.2 `digital_spread`.
pub fn digital_spread(v: &mut DigitalVoiceState, r: u32, params: &[u8; 8]) {
    v.ph[0] = v.ph[0].wrapping_add(r);
    v.ph[1] = v.ph[1]
        .wrapping_add((((r as u64) * RATIO_Q8[(params[1] % 15) as usize] as u64) >> 8) as u32);
    v.ph[2] = v.ph[2]
        .wrapping_add((((r as u64) * RATIO_Q8[(params[2] % 15) as usize] as u64) >> 8) as u32);
    v.ph4 = v
        .ph4
        .wrapping_add((((r as u64) * RATIO_Q8[(params[3] % 15) as usize] as u64) >> 8) as u32);
}

pub fn digital_render_block(
    v: &mut DigitalVoiceState,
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
    let n = out.len().max(1) as u32;
    let alg = (params[0] as u32) & 7;
    let note_u = note.round().clamp(0.0, 127.0) as u32;
    let i1 = pitch_inc_host(note_u * 16, host_sr);
    let i2 = fm_ratio_inc(i1, RATIO_Q8[(params[1] % 15) as usize] as u32);
    let i3 = fm_ratio_inc(i1, RATIO_Q8[(params[2] % 15) as usize] as u32);
    let i4 = fm_ratio_inc(i1, RATIO_Q8[(params[3] % 15) as usize] as u32);
    let fb = params[6] as i32;

    // Modulator envelope → 25% (1<<22), per block via ENV_EXP.
    v.mod_env_q24 += mulq16(
        (1 << 22) - v.mod_env_q24,
        ENV_EXP[(params[5] & 127) as usize] as u32,
    );
    let me = v.mod_env_q24 >> 9; // Q15
    let mut idx = (params[4] as i32 * me) >> 15;
    idx = clamp_i32(idx + (v.velocity as i32 - 96) / 4, 0, 127);

    // Anti-aliasing (Clipper 0.9); fm Hz uses Clipper FS in firmware.
    let mk = MODS[alg as usize];
    let mut im = 0u32;
    if mk & 2 != 0 {
        im = i2;
    }
    if mk & 4 != 0 && i3 > im {
        im = i3;
    }
    if mk & 8 != 0 && i4 > im {
        im = i4;
    }
    // Firmware: fm = ((im >> 16) * 44100) >> 16. At host SR, scale im's Hz by host.
    let fm = if host_sr == 0 {
        0
    } else {
        // Reconstruct Hz from phase inc: f = inc * sr / 2^32
        ((im as u64 * host_sr as u64) >> 32) as u32
    };
    if fm > 0 {
        let cap = (161760i32 / fm as i32) - 10;
        idx = if idx < cap {
            idx
        } else if cap > 0 {
            cap
        } else {
            0
        };
    }

    let i0 = if v.prev_idx < 0 { idx } else { v.prev_idx };
    v.prev_idx = idx;
    let mut idq = i0 << 11;
    let didx = ((idx - i0) * 2048) / n as i32;

    let mut ph0 = v.ph[0];
    let mut ph1 = v.ph[1];
    let mut ph2 = v.ph[2];
    let mut ph4 = v.ph4;
    let mut fb1 = v.fb1;
    let mut fb2 = v.fb2;
    let amp_q = (amp * 32767.0).round().clamp(0.0, 32767.0) as i32;

    for sample in out.iter_mut() {
        let index = idq >> 11;
        idq += didx;

        let o4 = sine_i(ph4.wrapping_add(digital_mod((fb1 + fb2) >> 1, fb)));
        fb2 = fb1;
        fb1 = o4;

        let s = match alg {
            0 => {
                let o3 = sine_i(ph2.wrapping_add(digital_mod(o4, index)));
                let o2 = sine_i(ph1.wrapping_add(digital_mod(o3, index)));
                sine_i(ph0.wrapping_add(digital_mod(o2, index)))
            }
            1 => {
                let o3 = sine_i(ph2);
                let o2 = sine_i(ph1.wrapping_add(digital_mod((o3 + o4) >> 1, index)));
                sine_i(ph0.wrapping_add(digital_mod(o2, index)))
            }
            2 => {
                let o3 = sine_i(ph2);
                let o2 = sine_i(ph1.wrapping_add(digital_mod(o3, index)));
                sine_i(ph0.wrapping_add(digital_mod((o2 + o4) >> 1, index)))
            }
            3 => {
                let o3 = sine_i(ph2.wrapping_add(digital_mod(o4, index)));
                let o2 = sine_i(ph1);
                sine_i(ph0.wrapping_add(digital_mod((o2 + o3) >> 1, index)))
            }
            4 => {
                let o3 = sine_i(ph2.wrapping_add(digital_mod(o4, index)));
                let o2 = sine_i(ph1);
                let o1 = sine_i(ph0.wrapping_add(digital_mod(o2, index)));
                (o1 + o3) >> 1
            }
            5 => {
                let o3 = sine_i(ph2.wrapping_add(digital_mod(o4, index)));
                let o2 = sine_i(ph1.wrapping_add(digital_mod(o4, index)));
                let o1 = sine_i(ph0.wrapping_add(digital_mod(o4, index)));
                mulq15(o1 + o2 + o3, 10923)
            }
            6 => {
                let o3 = sine_i(ph2.wrapping_add(digital_mod(o4, index)));
                let o2 = sine_i(ph1);
                let o1 = sine_i(ph0);
                mulq15(o1 + o2 + o3, 10923)
            }
            _ => {
                let o3 = sine_i(ph2);
                let o2 = sine_i(ph1);
                let o1 = sine_i(ph0);
                (o1 + o2 + o3 + o4) >> 2
            }
        };

        ph0 = ph0.wrapping_add(i1);
        ph1 = ph1.wrapping_add(i2);
        ph2 = ph2.wrapping_add(i3);
        ph4 = ph4.wrapping_add(i4);
        // Clipper: out += mulq15(mulq15(s, amp), VOICE_FS) — no extra <<1 (6 dB quieter)
        let o = mulq15(mulq15(s, amp_q), voice_fs());
        *sample += q15_to_f32(o);
    }

    v.ph = [ph0, ph1, ph2];
    v.ph4 = ph4;
    v.fb1 = fb1;
    v.fb2 = fb2;
}

pub const DIGITAL_PRESETS: &[(&str, [u8; 8])] = &[
    ("RHODES", [4, 1, 1, 14, 26, 35, 0, 0]),
    ("DX RHODES", [4, 1, 1, 14, 85, 45, 0, 0]),
    ("WURLI", [4, 1, 2, 3, 62, 35, 8, 0]),
    ("CLAV", [3, 1, 3, 5, 84, 25, 7, 0]),
    ("M1 PIANO", [4, 1, 2, 13, 74, 30, 12, 0]),
    ("FM BASS", [0, 1, 1, 1, 34, 40, 8, 0]),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digital_mod_scaling() {
        // x=32767, idx=1 → (32767*1)*2065
        assert_eq!(digital_mod(32767, 1), (32767u32).wrapping_mul(2065));
    }

    #[test]
    fn digital_spread_ratios() {
        let mut v = DigitalVoiceState::default();
        let params = [0u8, 1, 2, 3, 0, 0, 0, 0]; // ratios 1,2,3
        digital_spread(&mut v, 0x100, &params);
        assert_eq!(v.ph[0], 0x100);
        assert_eq!(v.ph[1], ((0x100u64 * 256) >> 8) as u32);
        assert_eq!(v.ph[2], ((0x100u64 * 512) >> 8) as u32);
        assert_eq!(v.ph4, ((0x100u64 * 768) >> 8) as u32);
    }
}
