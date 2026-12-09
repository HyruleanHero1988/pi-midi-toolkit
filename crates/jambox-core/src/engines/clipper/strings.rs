/* SPDX-License-Identifier: GPL-3.0-only
 * Ported from Clipper FM-1 eng_strings.c (GPL-3.0-only)
 * Copyright (C) 2026 3dSam (Clipper)
 *
 * String-machine ensemble: divide-down 16'/8'/4' polyBLEP registers, three
 * chorus taps with slow+fast LFOs, then a 12 dB SVF.
 * Fixed-point Q15/Q32 math matches eng_strings.c (Clipper 0.2 / 1.2).
 */

#![allow(dead_code)]

use super::q15::{
    hy_saw, mulq15, osc_sine, pitch_inc_host, q15_to_f32, soft_knee, tsvf_coef_q_sr, tsvf_lp_q,
    CLIPPER_CTL,
};
use super::synth::StringsVoiceState;

/// Per-part ensemble LFO phases (Clipper `str_lfo[NPART][2]`). PiDI maps one
/// `ClipperSynth` to one part, so a single pair is the correct NPART=1 case.
#[derive(Clone, Copy, Default)]
pub struct StringsLfoState {
    pub slow: u32,
    pub fast: u32,
}

/// Advance ensemble LFOs for `n` samples (Clipper `strings_block` used CTL=32).
pub fn strings_block(lfo: &mut StringsLfoState, rate: u8, _sample_rate: f32, n: usize) {
    let rate = rate as i32;
    let k = 8192u32 + (rate as u32) * 448; // Q15, ×0.25 .. ×2
    let n = n as u64;
    // Clipper: += (58000 * CTL * k) >> 15 per CTL samples → per-sample ×n
    lfo.slow = lfo
        .slow
        .wrapping_add((((58000u64 * n) * k as u64) >> 15) as u32);
    lfo.fast = lfo
        .fast
        .wrapping_add((((584000u64 * n) * k as u64) >> 15) as u32);
}

pub fn strings_note_on(v: &mut StringsVoiceState, from_silence: bool) {
    if from_silence {
        // Taps start together (BBD lines share one input).
        v.ph = [0; 3];
        v.ic1 = 0;
        v.ic2 = 0;
    }
}

/// Clipper 1.2 UNISON (`strings_spread`): move all three taps by `r >> 1`.
pub fn strings_spread(v: &mut StringsVoiceState, r: u32) {
    let d = r >> 1;
    v.ph[0] = v.ph[0].wrapping_add(d);
    v.ph[1] = v.ph[1].wrapping_add(d);
    v.ph[2] = v.ph[2].wrapping_add(d);
}

#[inline]
pub(crate) fn str_reg(ph: u32, inc: u32, x: i32) -> i32 {
    let a = hy_saw(ph, inc);
    if x == 0 {
        return a;
    }
    a + mulq15(((a - hy_saw(ph.wrapping_add(0x8000_0000), inc)) >> 1) - a, x)
}

/// Render into `out` as f32 (Q15 voice sum / 32768). `amp` is PiDI ADSR × level in 0..1;
/// mapped to Q15 like Clipper `amp_at` held constant over the block.
pub fn strings_render_block(
    v: &mut StringsVoiceState,
    lfo: &StringsLfoState,
    params: &[u8; 8],
    note: f32,
    sample_rate: f32,
    amp: f32,
    out: &mut [f32],
) {
    if amp <= 1e-6 {
        return;
    }
    let sr = sample_rate.max(8000.0);
    let host_sr = sr.round() as u32;

    let g16 = params[0] as i32 * 34;
    let g8 = params[1] as i32 * 34;
    let g4 = params[2] as i32 * 34;
    let ens = params[3] as i32;
    let shp = params[6] as i32 * 258;
    let cut_p = params[4] as i32;
    let res = params[7] as i32;

    // pitch16 ≈ MIDI note × 16 (Clipper voice pitch in 1/16 semitone)
    let pitch16 = (note * 16.0).round() as i32;
    let note_u = note.round().clamp(0.0, 127.0) as u32;
    let inc16 = pitch_inc_host(note_u * 16, host_sr) >> 1;

    let mut tap_inc = [0u32; 3];
    for k in 0..3u32 {
        let s1 = osc_sine(lfo.slow.wrapping_add(k.wrapping_mul(0x5555_5555)));
        let s2 = osc_sine(lfo.fast.wrapping_add(k.wrapping_mul(0x5555_5555)));
        let dq = ((s1 * 14 + s2 * 4) >> 4) * ens;
        let fq = dq * 38 / 260096;
        let delta = ((inc16 as i64) * (fq as i64)) >> 16;
        tap_inc[k as usize] = (inc16 as i64 + delta).max(0) as u32;
    }

    // Keyboard tracking ~40%: (p[E4]<<8) + cutoff_mod + ((pitch16 - 60*16)<<3)
    // PiDI has no separate cutoff mod envelope here → 0.
    let cut = (cut_p << 8) + ((pitch16 - 60 * 16) << 3);
    let coef = tsvf_coef_q_sr(cut, res, sr);

    let amp_q = (amp * 32767.0).round().clamp(0.0, 32767.0) as i32;
    let mut ph = v.ph;
    let mut ic1 = v.ic1;
    let mut ic2 = v.ic2;

    for sample in out.iter_mut() {
        let mut acc = 0i32;
        for k in 0..3 {
            let inc = tap_inc[k];
            let mut s = 0i32;
            if g16 != 0 {
                s += mulq15(str_reg(ph[k], inc, shp), g16);
            }
            if g8 != 0 {
                s += mulq15(str_reg(ph[k] << 1, inc << 1, shp), g8);
            }
            if g4 != 0 {
                s += mulq15(str_reg(ph[k] << 2, inc << 2, shp), g4);
            }
            acc += s;
            ph[k] = ph[k].wrapping_add(inc);
        }
        let mut y = tsvf_lp_q(&coef, acc >> 1, &mut ic1, &mut ic2);
        if y > 16000 || y < -16000 {
            y = soft_knee(y, 16000);
        }
        // out += mulq15(mulq15(y << 1, amp), VOICE_FS) << 1
        let o = mulq15(mulq15(y << 1, amp_q), super::q15::voice_fs()) << 1;
        *sample += q15_to_f32(o);
    }

    v.ph = ph;
    v.ic1 = ic1;
    v.ic2 = ic2;
}

/// Clipper factory presets (edit params only; ADSR/FX live on the track in Clipper).
pub const STRINGS_PRESETS: &[(&str, [u8; 8])] = &[
    ("SOLINA", [40, 127, 70, 100, 92, 50, 0, 10]),
    ("VIOLINS", [0, 127, 100, 90, 100, 60, 20, 15]),
    ("CELLOS", [127, 80, 0, 80, 76, 45, 30, 20]),
    ("ENSEMBLE", [90, 110, 90, 127, 96, 55, 10, 10]),
    ("STR MACHINE", [60, 127, 40, 110, 84, 40, 0, 25]),
    ("GLASS STR", [0, 90, 127, 120, 110, 70, 50, 30]),
    ("DARK ENS", [127, 100, 20, 100, 64, 35, 0, 15]),
    ("PULSE STR", [50, 127, 60, 90, 90, 50, 110, 10]),
    ("OMNI STR", [60, 127, 90, 110, 96, 55, 10, 15]),
    ("SLOW STR", [40, 127, 60, 100, 84, 40, 0, 10]),
    ("STR STAB", [50, 127, 80, 90, 100, 60, 0, 10]),
    ("CHOIR STR", [20, 127, 90, 127, 80, 30, 60, 30]),
    ("BRIGHT STR", [0, 127, 127, 100, 112, 60, 0, 20]),
    ("LOW STR", [127, 60, 0, 90, 70, 40, 10, 10]),
    ("80S STR", [40, 127, 60, 60, 96, 80, 40, 10]),
    ("TAPE STR", [60, 127, 50, 127, 80, 20, 0, 10]),
];

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::q15::{hy_saw, pitch_inc, softclip};

    #[test]
    fn str_reg_shp50_golden() {
        let inc = pitch_inc(60 * 16) >> 1;
        let shp = 50 * 258;
        let mut ph = 0u32;
        let want = [
            0, -26201, -26083, -25965, -25847, -25730, -25612, -25494, -25376, -25258, -25140,
            -25022, -24905, -24786, -24669, -24551,
        ];
        for w in want {
            assert_eq!(str_reg(ph, inc, shp), w);
            ph = ph.wrapping_add(inc);
        }
    }

    #[test]
    fn strings_block_lfo_golden() {
        let mut lfo = StringsLfoState::default();
        strings_block(&mut lfo, 50, 44100.0, CLIPPER_CTL as usize);
        assert_eq!(lfo.slow, 1_732_750);
        assert_eq!(lfo.fast, 17_447_000);
    }

    #[test]
    fn strings_spread_golden() {
        let mut seed = 0x0123_4567u32;
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let mut v = StringsVoiceState {
            ph: [0; 3],
            ic1: 0,
            ic2: 0,
        };
        strings_spread(&mut v, seed);
        assert_eq!(v.ph, [seed >> 1; 3]);
    }

    #[test]
    fn tap_mod_after_1ctl_golden() {
        let mut lfo = StringsLfoState::default();
        strings_block(&mut lfo, 50, 44100.0, CLIPPER_CTL as usize);
        let ens = 100i32;
        let expect = [
            [83, 836, 28100, 4],
            [28335, 27949, 3_178_000, 464],
            // C/Rust truncate toward zero: -3206400*38/260096 == -468 (Python // floors to -469)
            [-28419, -28787, -3_206_400, -468],
        ];
        for (k, exp) in expect.iter().enumerate() {
            let s1 = osc_sine(lfo.slow.wrapping_add((k as u32).wrapping_mul(0x5555_5555)));
            let s2 = osc_sine(lfo.fast.wrapping_add((k as u32).wrapping_mul(0x5555_5555)));
            let dq = ((s1 * 14 + s2 * 4) >> 4) * ens;
            let fq = dq * 38 / 260096;
            assert_eq!([s1, s2, dq, fq], *exp, "tap {k}");
        }
    }

    #[test]
    fn softclip_sanity() {
        assert_eq!(softclip(0), 0);
        assert_eq!(hy_saw(0, pitch_inc(60 * 16) >> 1), 0);
    }
}
