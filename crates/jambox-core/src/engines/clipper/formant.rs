/* SPDX-License-Identifier: GPL-3.0-only
 * Ported from Clipper FM-1 eng_formant.c (GPL-3.0-only)
 * Copyright (C) 2026 Leo Kuroshita (@kurogedelic), Hügelton Instruments
 *
 * Formant / voice: glottal pulse into cascade resonators (A E I O U).
 * Fixed-point Q15/Q30/Q32 math matches eng_formant.c.
 */

#![allow(dead_code)]

use super::q15::{
    blep, clamp_i32, mulq15, noise32, pitch_inc_host, q15_to_f32, sine_i, softclip, voice_fs,
};
use super::synth::FormantVoiceState;
use super::tables::ENV_LIN;

const FMT_FOLOW: i32 = 30;
const FMT_TALK_MASK: u32 = 0x01FF_FFFF;

static VOWEL_F: [[u16; 3]; 5] = [
    [768, 1333, 2522],
    [580, 1799, 2605],
    [342, 2322, 3000],
    [497, 910, 2459],
    [378, 997, 2343],
];
static VOWEL_B: [[u8; 3]; 5] = [
    [90, 100, 160],
    [70, 100, 170],
    [50, 120, 200],
    [70, 80, 150],
    [60, 80, 150],
];
static SEMI_Q16: [u32; 13] = [
    65536, 69433, 73562, 77936, 82570, 87480, 92682, 98193, 104032, 110218, 116772, 123715, 131072,
];

/// 2^(st16 / 192) in Q16 (st16 in 1/16 semitone), clamped to 1/16 .. 16.
fn fmt_ratio(mut st16: i32) -> u32 {
    st16 = clamp_i32(st16, -4 * 192, 4 * 192 - 1) + 4 * 192;
    let o = (st16 * 2731) >> 19;
    let k = st16 - o * 192;
    let r = SEMI_Q16[(k >> 4) as usize]
        + (((SEMI_Q16[((k >> 4) + 1) as usize] - SEMI_Q16[(k >> 4) as usize]) * ((k & 15) as u32))
            >> 4);
    if o >= 4 {
        r << (o - 4)
    } else {
        r >> (4 - o)
    }
}

fn vowel_at(pos: i32, f: &mut [i32; 3], b: &mut [i32; 3]) {
    let x = (clamp_i32(pos, 0, 127 << 8) * 33027) >> 20;
    let mut i = x >> 8;
    let mut fr = x & 255;
    if i >= 4 {
        i = 3;
        fr = 256;
    }
    for j in 0..3 {
        f[j] = ((VOWEL_F[i as usize][j] as i32) << 4)
            + ((((VOWEL_F[(i + 1) as usize][j] as i32) - (VOWEL_F[i as usize][j] as i32)) * fr)
                >> 4);
        b[j] = ((VOWEL_B[i as usize][j] as i32) << 4)
            + ((((VOWEL_B[(i + 1) as usize][j] as i32) - (VOWEL_B[i as usize][j] as i32)) * fr)
                >> 4);
    }
}

#[derive(Clone, Copy, Default)]
struct Fres {
    a: i32,
    b: i32,
    c: i32,
}

/// Klatt resonator coefficients (Q30) for F, BW in Hz * 16. Tables assume FS=44100.
fn fres_coef(r: &mut Fres, f16: u32, bw16: u32) {
    let s = sine_i(f16.wrapping_mul(3044)); // sin(pi F / FS), Q15
    let x = (bw16 * 4781) as i32; // pi BW / FS, Q30
    let x2 = (((x as i64) * (x as i64)) >> 30) as i32;
    let x3 = (((x2 as i64) * (x as i64)) >> 30) as i32;
    let x4 = (((x3 as i64) * (x as i64)) >> 30) as i32;
    let e = (1 << 30) - x + (x2 >> 1)
        - ((((x3 as i64) * 178_956_971) >> 30) as i32)
        + ((((x4 as i64) * 44_739_243) >> 30) as i32);
    let cs = (1 << 30) - 2 * s * s;
    r.b = ((((e as i64) * (cs as i64)) >> 29) as i32);
    r.c = -((((e as i64) * (e as i64)) >> 30) as i32);
    r.a = (1 << 30) - r.b - r.c;
}

pub fn formant_note_on(
    v: &mut FormantVoiceState,
    formant_nz: &mut i32,
    velocity: u8,
    from_silence: bool,
) {
    // Advance shared breath LFSR for this note's random vowel.
    let mut nz = *formant_nz;
    nz ^= nz << 13;
    nz ^= ((nz as u32) >> 17) as i32;
    nz ^= nz << 5;
    *formant_nz = nz;
    v.s7 = (((nz as u32) >> 25) << 25) as i32;
    v.velocity = velocity;
    if from_silence {
        v.ph = 0;
        v.y7 = 0;
        v.y8 = 0;
        v.y = [0; 6];
        v.lp = 0;
    }
}

pub fn formant_render_block(
    v: &mut FormantVoiceState,
    formant_nz: &mut i32,
    params: &[u8; 8],
    note: f32,
    sample_rate: f32,
    amp: f32,
    out: &mut [f32],
) {
    if amp <= 1e-6 {
        return;
    }
    let velocity = v.velocity;
    let host_sr = sample_rate.max(8000.0).round() as u32;
    let note_u = note.round().clamp(0.0, 127.0) as u32;
    let pitch_cur = (note * 16.0).round() as i32;
    let inc = pitch_inc_host(note_u * 16, host_sr);

    // TALK morph progress
    let mut k = 0i32;
    if params[2] != 0 {
        let mut g = ((v.s7 as u32) & FMT_TALK_MASK) + ENV_LIN[(params[2] & 127) as usize];
        if g > (1 << 24) {
            g = 1 << 24;
        }
        v.s7 = ((v.s7 as u32) & !FMT_TALK_MASK | g) as i32;
        k = (g >> 9) as i32;
        k = (k * (65536 - k)) >> 15;
    }

    let mut fa = [0i32; 3];
    let mut ba = [0i32; 3];
    let mut fb = [0i32; 3];
    let mut bb = [0i32; 3];
    {
        let rv = (((v.s7 as u32) >> 25) << 8) as i32;
        let mut v0 = (params[0] as i32) << 8;
        let mut v1 = (params[1] as i32) << 8;
        v0 += ((rv - v0) * params[7] as i32 * 258) >> 15;
        v1 += ((rv - v1) * params[7] as i32 * 258) >> 15;
        // m->cutoff omitted (0) — PiDI has no separate FLT mod here
        vowel_at(v0, &mut fa, &mut ba);
        vowel_at(v1, &mut fb, &mut bb);
    }

    // SHIFT: Clipper SHIFT is F_SEMI -12..12 stored as raw; PiDI packs 0..127 with 64=0.
    let shift_semi = params[3] as i32 - 64;
    let ratio = fmt_ratio(shift_semi * 16 + ((FMT_FOLOW * (pitch_cur - 60 * 16) * 516) >> 16));
    let bws = fmt_ratio((64 - params[6] as i32) * 4);
    // F0 in Hz*16: Clipper ((inc * 705600) >> 32) at FS=44100. Scale for host.
    let f0 = if host_sr == 0 {
        0
    } else {
        // f_hz*16 = inc * sr / 2^32 * 16 = (inc * sr) >> 28
        (((inc as u64) * (host_sr as u64)) >> 28) as u32
    };

    for j in 0..3 {
        let mut f = fa[j] + (((fb[j] - fa[j]) * k) >> 15);
        let mut b = ba[j] + (((bb[j] - ba[j]) * k) >> 15);
        f = (((f as i64) * (ratio as i64)) >> 16) as i32;
        b = ((((((b as i64) * (ratio as i64)) >> 16) as i64) * (bws as i64)) >> 16) as i32;
        if j == 0 && (f as u32) < f0 + (f0 >> 4) && f > 0 {
            b = (((b as i64) * ((f0 + (f0 >> 4)) as i64)) / (f as i64)) as i32;
            f = (f0 + (f0 >> 4)) as i32;
        }
        fa[j] = clamp_i32(f, 60 * 16, 7000 * 16);
        ba[j] = clamp_i32(b, 20 * 16, 1500 * 16);
    }

    let mut r1 = Fres::default();
    let mut r2 = Fres::default();
    let mut r3 = Fres::default();
    let mut r4 = Fres::default();
    fres_coef(&mut r1, fa[0] as u32, ba[0] as u32);
    fres_coef(&mut r2, fa[1] as u32, ba[1] as u32);
    fres_coef(&mut r3, fa[2] as u32, ba[2] as u32);
    fres_coef(
        &mut r4,
        clamp_i32(
            ((3300u64 * 16 * (ratio as u64)) >> 16) as i32,
            60 * 16,
            7000 * 16,
        ) as u32,
        clamp_i32(
            ((((250u64 * 16 * (ratio as u64)) >> 16) * (bws as u64)) >> 16) as i32,
            20 * 16,
            1500 * 16,
        ) as u32,
    );

    let buzz = clamp_i32(
        ((params[4] as i32) << 8) + (velocity as i32 - 96) * 40,
        0,
        127 << 8,
    );
    // Note: Clipper also adds m->shape - (64<<8); PiDI omits (0).
    let oq = 58982 - ((buzz * 284) >> 8);
    let tilt = 2500 + ((buzz * 109) >> 8);
    let te = (oq as u32) << 16;
    let tp = (te >> 8) * 166;
    let rp = (1u32 << 30) / ((tp >> 16) | 1);
    let rn = (1u32 << 30) / (((te - tp) >> 16) | 1);
    let gv = 32767 - params[5] as i32 * params[5] as i32 * 2;
    let gn = params[5] as i32 * 258;
    let mut og = 13000 - ((params[6] as i32 - 64) * 50);
    og = (((og as i64) * (fmt_ratio((60 * 16 - pitch_cur) / 4) as i64)) >> 16) as i32;
    let ogk = (og >> 2) * (4 + (buzz >> 10));

    let mut ph = v.ph;
    let mut y1 = v.y[0];
    let mut y2 = v.y[1];
    let mut y3 = v.y[2];
    let mut y4 = v.y[3];
    let mut y5 = v.y[4];
    let mut y6 = v.y[5];
    let mut y7 = v.y7;
    let mut y8 = v.y8;
    let mut lp = v.lp;
    let mut nst = *formant_nz;
    let amp_q = (amp * 32767.0).round().clamp(0.0, 32767.0) as i32;

    for sample in out.iter_mut() {
        let e = if ph < tp {
            (sine_i(((ph >> 16) * rp) << 1) * 17644) >> 15
        } else if ph < te {
            -sine_i(((ph - tp) >> 16) * rn)
        } else {
            0
        };
        let e = e + (blep(ph.wrapping_sub(te), inc) >> 1);
        lp += ((e - lp) * tilt) >> 14;
        let mut x = (lp * gv) >> 15;
        if gn != 0 {
            let nz = ((((noise32(&mut nst) >> 16) as i32) - 32768) * gn) >> 15;
            x += if ph < te { nz } else { nz >> 1 };
        }

        let mut a = ((((r1.a as i64) * ((x as i64) << 6)
            + (r1.b as i64) * (y1 as i64)
            + (r1.c as i64) * (y2 as i64)
            + (1 << 29))
            >> 30) as i32);
        y2 = y1;
        y1 = a;
        a = ((((r2.a as i64) * (a as i64)
            + (r2.b as i64) * (y3 as i64)
            + (r2.c as i64) * (y4 as i64)
            + (1 << 29))
            >> 30) as i32);
        y4 = y3;
        y3 = a;
        a = ((((r3.a as i64) * (a as i64)
            + (r3.b as i64) * (y5 as i64)
            + (r3.c as i64) * (y6 as i64)
            + (1 << 29))
            >> 30) as i32);
        y6 = y5;
        y5 = a;
        a = ((((r4.a as i64) * (a as i64)
            + (r4.b as i64) * (y7 as i64)
            + (r4.c as i64) * (y8 as i64)
            + (1 << 29))
            >> 30) as i32);
        y8 = y7;
        y7 = clamp_i32(a, -(1 << 28), 1 << 28);

        let mut s = clamp_i32(
            (((y7 as i64) * (og as i64) + ((y7 - y8) as i64) * (ogk as i64)) >> 21) as i32,
            -200_000,
            200_000,
        );
        let mut aa = if s < 0 { -s } else { s };
        if aa > 24000 {
            aa = 24000 + (softclip((aa - 24000) * 2) >> 1);
            s = if s < 0 { -aa } else { aa };
        }
        ph = ph.wrapping_add(inc);
        let o = mulq15(mulq15(s, amp_q), voice_fs()) << 1;
        *sample += q15_to_f32(o);
    }

    v.ph = ph;
    v.y7 = y7;
    v.y8 = y8;
    v.y = [y1, y2, y3, y4, y5, y6];
    v.lp = lp;
    *formant_nz = nst;
}

pub const FORMANT_PRESETS: &[(&str, [u8; 8])] = &[
    ("CHOIR AAH", [0, 0, 0, 64, 40, 22, 60, 0]),
    ("SOUL OOH", [110, 0, 0, 64, 30, 30, 55, 0]),
    ("TALKBOX", [32, 95, 60, 64, 100, 4, 75, 0]),
    ("WOW BASS", [95, 0, 68, 64, 100, 0, 80, 0]),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fmt_ratio_unity_at_zero() {
        assert_eq!(fmt_ratio(0), 65536);
    }

    #[test]
    fn fres_coef_dc_unity_ish() {
        let mut r = Fres::default();
        fres_coef(&mut r, 768 * 16, 90 * 16);
        // a + b + c should be near 1<<30 (unity at DC)
        let sum = r.a as i64 + r.b as i64 + r.c as i64;
        assert!((sum - (1 << 30)).abs() < 16, "sum={sum}");
    }

    #[test]
    fn vowel_at_a() {
        let mut f = [0; 3];
        let mut b = [0; 3];
        vowel_at(0, &mut f, &mut b);
        assert_eq!(f[0], 768 << 4);
        assert_eq!(b[0], 90 << 4);
    }
}
