/* SPDX-License-Identifier: GPL-3.0-only
 * Ported from Clipper FM-1 eng_analog.c (GPL-3.0-only)
 * Copyright (C) 2026 Leo Kuroshita (@kurogedelic), Hügelton Instruments
 * Copyright (C) 2026 3dSam (Clipper)
 *
 * Two band-limited oscillators (saw / square / tri / sine / PWM), noise,
 * drive, and Clipper FX > FILTER > MODL (`fmod_coef` / `fmod_tick`).
 * Fixed-point Q15/Q32 math matches eng_analog.c (Clipper 0.2 / 0.9 / 1.2).
 */

#![allow(dead_code)]

use super::q15::{
    clamp_i32, fm_model_clamp, fmod_coef, fmod_tick, mulq15, noise32, osc_pulse, osc_saw, osc_sine,
    osc_tri_bl, pitch_inc_host, q15_to_f32, soft_knee, softclip, tsvf_lp_q, uni_turns, voice_fs,
    FM_SVF,
};
use super::synth::AnalogVoiceState;

const WAVE_SAW: u32 = 0;
const WAVE_SQR: u32 = 1;
const WAVE_TRI: u32 = 2;
const WAVE_SIN: u32 = 3;
const WAVE_PWM: u32 = 4;

pub fn analog_note_on(v: &mut AnalogVoiceState, from_silence: bool) {
    if from_silence {
        v.ph0 = 0;
    }
    v.ph1 = v.ph0.wrapping_add(0x4000_0000);
    v.ic1 = 0;
    v.ic2 = 0;
    v.ladder = [0; 4];
    if v.rng == 0 {
        // Clipper: 0x1234567 + age; PiDI has no voice age → fixed seed.
        v.rng = 0x0123_4567;
    }
}

/// Clipper 1.2 UNISON (`analog_spread`): both oscillators moved by `r` (Q32)
/// of a turn of the note; osc 2 uses `uni_turns` for DTN cents.
pub fn analog_spread(v: &mut AnalogVoiceState, r: u32, pitch16: i32, det_cents: i32) {
    v.ph0 = v.ph0.wrapping_add(r);
    v.ph1 = v.ph1.wrapping_add(uni_turns(r, pitch16, det_cents * 16 / 100));
}

/// Render into `out` as f32. `amp` is PiDI ADSR × level in 0..1 → Q15.
/// Default MODEL is Clipper groovebox `FM_SVF`.
pub fn analog_render_block(
    v: &mut AnalogVoiceState,
    params: &[u8; 8],
    note: f32,
    sample_rate: f32,
    amp: f32,
    out: &mut [f32],
) {
    analog_render_block_model(v, params, note, sample_rate, amp, FM_SVF, out);
}

/// Same as [`analog_render_block`] with explicit Clipper `P_FMODEL` (`FM_*`).
pub fn analog_render_block_model(
    v: &mut AnalogVoiceState,
    params: &[u8; 8],
    note: f32,
    sample_rate: f32,
    amp: f32,
    filter_model: i32,
    out: &mut [f32],
) {
    if amp <= 1e-6 || out.is_empty() {
        return;
    }
    let host_sr = sample_rate.max(8000.0).round() as u32;

    let wave = params[0] as u32;
    let det = params[1] as i32;
    let mix = params[2] as i32;
    let noise = params[3] as i32;
    let cut_p = params[4] as i32;
    let res = params[5] as i32;
    let drv = params[6] as i32;
    let ktr = params[7] as i32;

    let pitch16 = (note * 16.0).round() as i32;
    // m->cutoff held at 0 (no track FLT mod in PiDI voice path).
    let cut = (cut_p << 8) + (ktr * (pitch16 - 60 * 16) >> 4);

    let drive = 32768 + drv * 768; // 1x .. 4x
    let dw = drv * 258;
    let m2 = mix * 258;
    let m1 = 32767 - m2;
    let nz = noise * 200;

    let inc1 = pitch_inc_host(clamp_i32(pitch16, 0, 2047) as u32, host_sr);
    // DTN in cents: whole 1/16 semitones + fine factor (eng_analog.c).
    let d16 = det * 16 / 100;
    let rem = det * 16 - d16 * 100;
    let mut inc2 = pitch_inc_host(clamp_i32(pitch16 + d16, 0, 2047) as u32, host_sr);
    inc2 = inc2.wrapping_add(
        ((inc2 >> 12) as i32).wrapping_mul(rem * 2367 / 16000) as u32,
    );
    if det == 0 {
        inc2 = inc1;
    }
    // m->shape default 64<<8 → pw = 0x80000000 (50%).
    let pw = 0x8000_0000u32;

    let model = fm_model_clamp(filter_model);
    let fm = fmod_coef(model, cut, res);

    let amp_q = (amp * 32767.0).round().clamp(0.0, 32767.0) as i32;
    let mut ph0 = v.ph0;
    let mut ph1 = v.ph1;
    let mut sv = [v.ic1, v.ic2];
    let mut nst = v.rng;
    let mut ls = v.ladder;

    for sample in out.iter_mut() {
        let a = match wave {
            WAVE_SQR => osc_pulse(ph0, inc1, 0x8000_0000),
            WAVE_TRI => osc_tri_bl(ph0, inc1),
            WAVE_SIN => osc_sine(ph0),
            WAVE_PWM => osc_pulse(ph0, inc1, pw),
            _ => osc_saw(ph0, inc1),
        };
        let b = if m2 != 0 {
            match wave {
                WAVE_SQR => osc_pulse(ph1, inc2, 0x8000_0000),
                WAVE_TRI => osc_tri_bl(ph1, inc2),
                WAVE_SIN => osc_sine(ph1),
                WAVE_PWM => osc_pulse(ph1, inc2, pw),
                _ => osc_saw(ph1, inc2),
            }
        } else {
            0
        };
        ph0 = ph0.wrapping_add(inc1);
        ph1 = ph1.wrapping_add(inc2);

        let mut s = if m2 != 0 {
            mulq15(a, m1) + mulq15(b, m2)
        } else {
            a
        };
        if nz != 0 {
            s += mulq15((noise32(&mut nst) >> 17) as i32 - 16384, nz);
        }
        if drv != 0 {
            s += mulq15(
                softclip(((s >> 2) * (drive >> 2)) >> 11) - s,
                dw,
            );
        }
        // eng_analog.c: SVF fast-path vs fmod_tick; soft-knee @ 16000.
        let mut y = if model == FM_SVF {
            let (s0, s1) = sv.split_at_mut(1);
            tsvf_lp_q(&fm.sv, s >> 1, &mut s0[0], &mut s1[0])
        } else {
            fmod_tick(&fm, s, &mut sv, &mut ls)
        };
        if y > 16000 || y < -16000 {
            y = soft_knee(y, 16000);
        }
        s = y << 1;
        let o = mulq15(mulq15(s, amp_q), voice_fs()) << 1;
        *sample += q15_to_f32(o);
    }

    v.ph0 = ph0;
    v.ph1 = ph1;
    v.ic1 = sv[0];
    v.ic2 = sv[1];
    v.ladder = ls;
    v.rng = nst;
}

/// Clipper factory presets (edit params only).
pub const ANALOG_PRESETS: &[(&str, [u8; 8])] = &[
    ("808 BOOM", [3, 0, 0, 0, 127, 0, 48, 0]),
    ("808 DIRTY", [3, 0, 0, 0, 96, 12, 118, 30]),
    ("SUB BASS", [3, 0, 0, 0, 127, 0, 10, 0]),
    ("808 SLIDE", [3, 0, 0, 0, 127, 0, 72, 0]),
    ("ACID 303", [0, 0, 0, 0, 36, 112, 44, 64]),
    ("PLUGG BASS", [2, 0, 0, 0, 92, 0, 30, 0]),
    ("REESE", [0, 22, 64, 0, 56, 22, 36, 40]),
    ("WOBBLE", [0, 9, 64, 0, 38, 72, 62, 30]),
    ("FUNK BASS", [1, 6, 50, 0, 50, 30, 22, 64]),
    ("G-FUNK LD", [2, 0, 0, 0, 92, 0, 10, 64]),
    ("TRAP PLUCK", [0, 8, 64, 0, 52, 35, 20, 64]),
    ("SYN BRASS", [0, 10, 64, 0, 45, 20, 16, 64]),
    ("SUPERSAW", [0, 14, 64, 0, 96, 12, 10, 64]),
    ("WARM PAD", [4, 12, 64, 6, 52, 8, 0, 32]),
    ("DARK STR", [0, 18, 64, 0, 48, 6, 0, 32]),
    ("ATMOS PAD", [4, 25, 64, 20, 60, 15, 0, 32]),
    ("PAN FLUTE", [2, 0, 0, 30, 70, 10, 0, 64]),
    ("FAT LEAD", [0, 8, 64, 0, 70, 30, 30, 64]),
    ("MONO BASS", [0, 4, 64, 0, 48, 36, 30, 64]),
    ("PWM LEAD", [4, 0, 0, 0, 80, 20, 10, 64]),
    ("SAW BASS", [0, 6, 64, 0, 52, 30, 40, 64]),
    ("SINE PAD", [3, 10, 64, 4, 90, 0, 0, 32]),
    ("MINI BASS", [0, 6, 64, 0, 42, 60, 40, 64]),
    ("MINI LEAD", [0, 9, 64, 0, 62, 80, 30, 64]),
];

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::q15::{
        fmod_coef, fmod_tick, osc_pulse, osc_saw, osc_tri_bl, pitch_inc, uni_turns, FM_BP, FM_DIODE,
        FM_HP, FM_MOOG, FM_MS20, FM_NOTCH, FM_SEM, FM_SVF,
    };

    #[test]
    fn osc_saw_c4_golden() {
        let inc = pitch_inc(60 * 16);
        let mut ph = 0u32;
        // ph=0: raw -32768 minus blep(-32768) → 0.
        let want = [
            0, -32380, -31991, -31602, -31213, -30825, -30436, -30047, -29658, -29269, -28881,
            -28492, -28103, -27714, -27325, -26937,
        ];
        for w in want {
            assert_eq!(osc_saw(ph, inc), w, "ph={ph:#x}");
            ph = ph.wrapping_add(inc);
        }
    }

    #[test]
    fn osc_pulse_50_golden() {
        let inc = pitch_inc(60 * 16);
        let pw = 0x8000_0000u32;
        let mut ph = 0u32;
        let want = [
            0, -16384, -16384, -16384, -16384, -16384, -16384, -16384, -16384, -16384, -16384,
            -16384, -16384, -16384, -16384, -16384,
        ];
        for (i, w) in want.iter().enumerate() {
            assert_eq!(osc_pulse(ph, inc, pw), *w, "i={i} ph={ph:#x}");
            ph = ph.wrapping_add(inc);
        }
    }

    #[test]
    fn osc_tri_bl_c4_golden() {
        let inc = pitch_inc(60 * 16);
        let mut ph = 0u32;
        let want = [
            -32509, -31991, -31213, -30436, -29658, -28881, -28103, -27325, -26548, -25770,
            -24993, -24215, -23437, -22660, -21882, -21105,
        ];
        for w in want {
            assert_eq!(osc_tri_bl(ph, inc), w, "ph={ph:#x}");
            ph = ph.wrapping_add(inc);
        }
    }

    #[test]
    fn uni_turns_identity_and_detune() {
        let r = 0x1000_0000u32;
        assert_eq!(uni_turns(r, 60 * 16, 0), r);
        let up = uni_turns(r, 60 * 16, 16); // +1 semitone
        assert!(up > r);
    }

    #[test]
    fn analog_spread_moves_both_phases() {
        let mut v = AnalogVoiceState::default();
        analog_note_on(&mut v, true);
        assert_eq!(v.ph0, 0);
        assert_eq!(v.ph1, 0x4000_0000);
        analog_spread(&mut v, 0x0100_0000, 60 * 16, 22);
        assert_eq!(v.ph0, 0x0100_0000);
        assert_ne!(v.ph1, 0x4000_0000);
    }

    #[test]
    fn note_on_from_silence_clears_filter() {
        let mut v = AnalogVoiceState {
            ph0: 0x1234,
            ph1: 0x5678,
            ic1: 99,
            ic2: -42,
            ladder: [1, 2, 3, 4],
            rng: 0,
        };
        analog_note_on(&mut v, true);
        assert_eq!(v.ph0, 0);
        assert_eq!(v.ph1, 0x4000_0000);
        assert_eq!(v.ic1, 0);
        assert_eq!(v.ic2, 0);
        assert_eq!(v.ladder, [0; 4]);
        assert_eq!(v.rng, 0x0123_4567);
    }

    #[test]
    fn analog_saw_svf_nonzero() {
        let mut v = AnalogVoiceState::default();
        analog_note_on(&mut v, true);
        let mut out = [0.0f32; 64];
        // SAW BASS-ish: saw, mix 64, cut 52, res 30, drv 40
        analog_render_block(
            &mut v,
            &[0, 6, 64, 0, 52, 30, 40, 64],
            36.0,
            44100.0,
            1.0,
            &mut out,
        );
        assert!(out.iter().any(|s| s.abs() > 1e-6));
    }

    #[test]
    fn analog_moog_path_nonzero() {
        let mut v = AnalogVoiceState::default();
        analog_note_on(&mut v, true);
        let mut out = [0.0f32; 64];
        analog_render_block_model(
            &mut v,
            &[0, 6, 64, 0, 42, 60, 40, 64],
            36.0,
            44100.0,
            1.0,
            FM_MOOG,
            &mut out,
        );
        assert!(out.iter().any(|s| s.abs() > 1e-6));
    }

    #[test]
    fn analog_all_fmod_models_nonzero() {
        for model in [FM_SVF, FM_MOOG, FM_MS20, FM_DIODE, FM_SEM, FM_NOTCH, FM_BP, FM_HP] {
            let mut v = AnalogVoiceState::default();
            analog_note_on(&mut v, true);
            let mut out = [0.0f32; 64];
            analog_render_block_model(
                &mut v,
                &[0, 6, 64, 0, 52, 80, 20, 64],
                40.0,
                44100.0,
                1.0,
                model,
                &mut out,
            );
            assert!(
                out.iter().any(|s| s.abs() > 1e-6),
                "model {model} silent"
            );
        }
    }

    #[test]
    fn fmod_tick_models_finite_golden() {
        // Fixed impulse through each MODEL; outputs must stay finite and diverge by circuit.
        let cut = 40 << 8;
        let res = 90;
        let x = 20_000i32;
        let mut ys = [0i32; 8];
        for (i, model) in [FM_SVF, FM_MOOG, FM_MS20, FM_DIODE, FM_SEM, FM_NOTCH, FM_BP, FM_HP]
            .into_iter()
            .enumerate()
        {
            let fm = fmod_coef(model, cut, res);
            let mut sv = [0i32; 2];
            let mut ls = [0i32; 4];
            let y = if model == FM_SVF {
                let (s0, s1) = sv.split_at_mut(1);
                super::super::q15::tsvf_lp_q(&fm.sv, x >> 1, &mut s0[0], &mut s1[0])
            } else {
                fmod_tick(&fm, x, &mut sv, &mut ls)
            };
            assert!(y.abs() < 200_000, "model {model} y={y}");
            ys[i] = y;
        }
        // Distinct circuits → not all identical after one tick.
        assert!(ys.windows(2).any(|w| w[0] != w[1]));
    }

    #[test]
    fn mix0_uses_single_osc() {
        let mut v = AnalogVoiceState::default();
        analog_note_on(&mut v, true);
        let mut out = [0.0f32; 32];
        analog_render_block(
            &mut v,
            &[3, 0, 0, 0, 127, 0, 0, 0],
            36.0,
            44100.0,
            1.0,
            &mut out,
        );
        assert!(out.iter().any(|s| s.abs() > 1e-6));
    }

    #[test]
    fn detune_inc_formula() {
        // rem path: det=22 → d16=3, rem=52; fine bump non-zero
        let det = 22i32;
        let d16 = det * 16 / 100;
        let rem = det * 16 - d16 * 100;
        assert_eq!(d16, 3);
        assert_eq!(rem, 52);
        assert_eq!(rem * 2367 / 16000, 7);
    }
}
