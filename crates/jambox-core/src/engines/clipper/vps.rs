/* SPDX-License-Identifier: GPL-3.0-only
 * Ported from Clipper FM-1 eng_vps.c (GPL-3.0-only)
 * Copyright (C) 2026 3dSam (Clipper)
 *
 * Vector phaseshaping: sine through a bent phase (D, V). Fixed-point Q15/Q32.
 */

#![allow(dead_code)]

use super::q15::{
    clamp_i32, mulq15, osc_sine, pitch_inc_host, q15_to_f32, soft_knee, tsvf_coef_q_sr, tsvf_lp_q,
    voice_fs, CLIPPER_CTL,
};
use super::synth::VpsVoiceState;

#[derive(Clone, Copy, Default)]
struct VpsSeg {
    d: i32,
    s1: i32,
    s2: i32,
    v: i32,
}

fn vps_seg(g: &mut VpsSeg, d16: i32, v8: i32) {
    g.d = d16;
    g.v = v8;
    g.s1 = (v8 << 16) / d16;
    g.s2 = (256 - v8) * 65536 / (65536 - d16);
}

#[inline]
fn vps_ph(g: &VpsSeg, ph: u32) -> u32 {
    let f = (ph >> 16) as i32;
    let p = if f < g.d {
        (f * g.s1) >> 8
    } else {
        (g.v << 8) + (((f - g.d) * g.s2) >> 8)
    };
    (p as u32) << 16
}

#[inline]
fn vps_out(a: &VpsSeg, b: &VpsSeg, fr: i32, ph: u32) -> i32 {
    let mut y = osc_sine(vps_ph(a, ph).wrapping_sub(0x4000_0000));
    if fr != 0 {
        let y1 = osc_sine(vps_ph(b, ph).wrapping_sub(0x4000_0000));
        y += ((y1 - y) * fr) >> 8;
    }
    y
}

pub fn vps_note_on(v: &mut VpsVoiceState, from_silence: bool) {
    if from_silence {
        v.ph[0] = 0;
        v.ph[1] = 0x4000_0000;
        v.ph[2] = 0;
        v.ic1 = 0;
        v.ic2 = 0;
        v.dc = 0;
    }
}

pub fn vps_spread(v: &mut VpsVoiceState, r: u32, dtn: i32) {
    v.ph[0] = v.ph[0].wrapping_add(r);
    v.ph[1] = v.ph[1]
        .wrapping_add(r)
        .wrapping_add((((r as u64) * (dtn as u32 * 30) as u64) >> 16) as u32);
    v.ph[2] = v.ph[2].wrapping_add(r >> 1);
}

pub fn vps_render_block(
    v: &mut VpsVoiceState,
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
    let n = out.len().min(CLIPPER_CTL as usize);
    let pitch16 = (note.round() as i32 * 16).clamp(0, 2047);
    let inc = pitch_inc_host(pitch16 as u32, host_sr);
    let envq15 = (amp * 32767.0).round().clamp(0.0, 32767.0) as i32;

    let mut d16 = 1310 + params[0] as i32 * 495;
    let mut v8 = params[1] as i32 * 16 + ((((params[2] as i32) - 64) * envq15) >> 11);
    let mut vmax = 2032;
    let over = pitch16 - 83 * 16;
    if over > 0 {
        let oc = (over as u32) / 192;
        let vo = if oc >= 11 { 0u32 } else { 2032u32 >> oc };
        vmax = (vo - vo * ((over as u32) % 192) / 384) as i32;
    }
    v8 = clamp_i32(v8, 0, vmax);
    d16 = clamp_i32(d16, 1310, 64226);
    let d2 = 65536 - d16;
    let fr = v8 & 255;
    let mut a1 = VpsSeg::default();
    let mut b1 = VpsSeg::default();
    let mut a2 = VpsSeg::default();
    let mut b2 = VpsSeg::default();
    vps_seg(&mut a1, d16, v8 & !255);
    vps_seg(&mut b1, d16, (v8 & !255) + 256);

    let mix2 = params[3] as i32 * 258;
    let sub = params[7] as i32 * 258;
    let mut inc2 = inc;
    if mix2 != 0 {
        let fq = params[6] as i32 * 30;
        inc2 = inc.wrapping_add((((inc as u64) * (fq as u32) as u64) >> 16) as u32);
        vps_seg(&mut a2, d2, v8 & !255);
        vps_seg(&mut b2, d2, (v8 & !255) + 256);
    }

    let cut = clamp_i32(
        ((params[4] as i32) << 8) + ((pitch16 - 60 * 16) << 3),
        0,
        127 << 8,
    );
    let coef = tsvf_coef_q_sr(cut, params[5] as i32, sample_rate);
    let mut ph0 = v.ph[0];
    let mut ph1 = v.ph[1];
    let mut ph2 = v.ph[2];
    let mut ic1 = v.ic1;
    let mut ic2 = v.ic2;
    let mut dc = v.dc;
    let amp_q = envq15;
    let inc_s = inc >> 1;

    for i in 0..n {
        let mut y = vps_out(&a1, &b1, fr, ph0);
        if mix2 != 0 {
            y += mulq15(vps_out(&a2, &b2, fr, ph1), mix2);
        }
        if sub != 0 {
            y += mulq15(osc_sine(ph2), sub);
        }
        ph0 = ph0.wrapping_add(inc);
        ph1 = ph1.wrapping_add(inc2);
        ph2 = ph2.wrapping_add(inc_s);
        dc += y - (dc >> 8);
        let mut x = (y - (dc >> 8)) * 5 >> 3;
        x = tsvf_lp_q(&coef, x, &mut ic1, &mut ic2);
        if x > 16000 || x < -16000 {
            x = soft_knee(x, 16000);
        }
        let o = mulq15(mulq15(x << 1, amp_q), voice_fs()) << 1;
        out[i] += q15_to_f32(o);
    }
    v.ph[0] = ph0;
    v.ph[1] = ph1;
    v.ph[2] = ph2;
    v.ic1 = ic1;
    v.ic2 = ic2;
    v.dc = dc;
}

pub const VPS_PRESETS: &[(&str, [u8; 8])] = &[
    ("VPS LEAD", [40, 40, 64, 0, 112, 10, 0, 0]),
    ("FORMANT PAD", [70, 56, 80, 80, 100, 10, 30, 0]),
    ("VPS BASS", [20, 24, 94, 0, 80, 30, 0, 90]),
    ("VPS BELL", [90, 100, 64, 90, 127, 0, 80, 0]),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vps_seg_slopes() {
        let mut g = VpsSeg::default();
        vps_seg(&mut g, 32768, 256); // D=0.5, V=1.0
        assert_eq!(g.s1, 512);
        assert_eq!(g.s2, 0);
    }

    #[test]
    fn vps_ph_at_inflection() {
        let mut g = VpsSeg::default();
        vps_seg(&mut g, 32768, 128); // V=0.5
        let ph = vps_ph(&g, 0x8000_0000); // mid cycle
        // at D, p = V<<8 = 128<<8 = 32768 → phase 0x8000_0000
        assert_eq!(ph, 0x8000_0000);
    }
}
