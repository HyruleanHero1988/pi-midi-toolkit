/* SPDX-License-Identifier: GPL-3.0-only
 * Ported from Clipper FM-1 eng_wave.c (GPL-3.0-only)
 * Copyright (C) 2026 3dSam (Clipper)
 *
 * Wavetable morph from factory spectra (felucca_wavetables.h / gen_wavetables.py).
 * Band-limited mipmaps + Hermite readout; dual osc + sub + SVF/drive.
 */

#![allow(dead_code)]

use super::q15::{
    clamp_i32, fm_model_clamp, fmod_coef, fmod_tick, mulq15, osc_sine, pitch_inc_host, q15_to_f32,
    softclip, tsvf_lp_q, voice_fs, CLIPPER_CTL, FM_SVF,
};
use super::synth::WaveVoiceState;
use super::tables::SINE;
use super::wave_tables::{WT_NF, WT_NFACTORY, WT_NH, WT_SPEC};

const WT_LEVELS: usize = 7;
const WT_PTS: usize = 1024 + 512 + 256 + 128 + 64 + 32 + 16;
static WT_OFF: [usize; WT_LEVELS] = [0, 1024, 1536, 1792, 1920, 1984, 2016];

/// sin(pi/2 * i/256) Q30 — FFT twiddles (`WT_QSIN` in eng_wave.c).
static WT_QSIN: [i32; 257] = [
0,6588356,13176464,19764076,26350943,32936819,39521455,46104602,52686014,59265442,65842639,72417357,78989349,85558366,92124163,98686491,105245103,111799753,118350194,124896179,131437462,137973796,144504935,151030634,157550647,164064728,170572633,177074115,183568930,190056834,196537583,203010932,209476638,215934457,222384147,228825464,235258165,241682010,248096755,254502159,260897982,267283981,273659918,280025552,286380643,292724951,299058239,305380268,311690799,317989595,324276419,330551034,336813204,343062693,349299266,355522689,361732726,367929144,374111709,380280190,386434353,392573967,398698801,404808624,410903207,416982319,423045732,429093217,435124548,441139496,447137835,453119340,459083786,465030947,470960600,476872522,482766489,488642281,494499676,500338453,506158392,511959275,517740883,523502998,529245404,534967884,540670223,546352205,552013618,557654248,563273883,568872310,574449320,580004702,585538248,591049748,596538995,602005783,607449906,612871159,618269338,623644239,628995660,634323400,639627258,644907034,650162530,655393548,660599890,665781362,670937767,676068911,681174602,686254647,691308855,696337036,701339000,706314559,711263525,716185713,721080937,725949013,730789757,735602987,740388522,745146182,749875788,754577161,759250125,763894504,768510122,773096806,777654384,782182683,786681534,791150767,795590213,799999706,804379079,808728167,813046808,817334838,821592095,825818421,830013654,834177638,838310216,842411232,846480531,850517961,854523370,858496606,862437520,866345964,870221790,874064853,877875009,881652112,885396022,889106597,892783698,896427186,900036924,903612776,907154608,910662286,914135678,917574653,920979082,924348837,927683790,930983817,934248793,937478595,940673101,943832191,946955747,950043650,953095785,956112036,959092290,962036435,964944360,967815955,970651112,973449725,976211688,978936898,981625251,984276646,986890984,989468165,992008094,994510675,996975812,999403415,1001793390,1004145648,1006460100,1008736660,1010975242,1013175761,1015338134,1017462281,1019548121,1021595575,1023604567,1025575020,1027506862,1029400018,1031254418,1033069992,1034846671,1036584389,1038283080,1039942680,1041563127,1043144360,1044686319,1046188946,1047652185,1049075980,1050460278,1051805027,1053110176,1054375676,1055601479,1056787540,1057933813,1059040255,1060106826,1061133483,1062120190,1063066909,1063973603,1064840240,1065666786,1066453210,1067199483,1067905576,1068571464,1069197120,1069782521,1070327646,1070832474,1071296985,1071721163,1072104991,1072448455,1072751542,1073014240,1073236540,1073418433,1073559913,1073660973,1073721611,1073741824
];

struct WaveBank {
    mip: [[i16; WT_PTS]; WT_NF],
    have: i16,
}

impl WaveBank {
    fn new() -> Self {
        Self {
            mip: [[0; WT_PTS]; WT_NF],
            have: -1,
        }
    }
}

thread_local! {
    static BANK: std::cell::RefCell<WaveBank> = std::cell::RefCell::new(WaveBank::new());
}

fn wt_sin30(mut i: u32) -> i32 {
    i &= 1023;
    if i < 256 {
        WT_QSIN[i as usize]
    } else if i < 512 {
        WT_QSIN[(512 - i) as usize]
    } else if i < 768 {
        -WT_QSIN[(i - 512) as usize]
    } else {
        -WT_QSIN[(1024 - i) as usize]
    }
}

fn wt_ifft(n: usize, fr: &mut [i32], fi: &mut [i32]) {
    let mut bits = 0u32;
    while (1usize << bits) < n {
        bits += 1;
    }
    for i in 0..n {
        let mut r = 0u32;
        let mut x = i as u32;
        for _ in 0..bits {
            r = (r << 1) | (x & 1);
            x >>= 1;
        }
        let r = r as usize;
        if r > i {
            fr.swap(i, r);
            fi.swap(i, r);
        }
    }
    let mut len = 2usize;
    while len <= n {
        let half = len >> 1;
        let step = 1024 / len as u32;
        let mut i = 0usize;
        while i < n {
            for j in 0..half {
                let wc = wt_sin30(j as u32 * step + 256);
                let ws = wt_sin30(j as u32 * step);
                let ar = fr[i + j];
                let ai = fi[i + j];
                let br = fr[i + j + half];
                let bi = fi[i + j + half];
                let tr = (((br as i64 * wc as i64 - bi as i64 * ws as i64) + (1 << 29)) >> 30) as i32;
                let ti = (((br as i64 * ws as i64 + bi as i64 * wc as i64) + (1 << 29)) >> 30) as i32;
                fr[i + j + half] = ar - tr;
                fi[i + j + half] = ai - ti;
                fr[i + j] = ar + tr;
                fi[i + j] = ai + ti;
            }
            i += len;
        }
        len <<= 1;
    }
}

fn wt_build_frame(mip: &mut [[i16; WT_PTS]; WT_NF], table: usize, f: usize) {
    let sp = &WT_SPEC[table % WT_NFACTORY][f];
    let mut fr = [0i32; 1024];
    let mut fi = [0i32; 1024];
    for l in 0..WT_LEVELS {
        let n = 1024usize >> l;
        let hmax = 128usize >> l;
        let h0 = (hmax * 3) / 5;
        let off = WT_OFF[l];
        fr[..n].fill(0);
        fi[..n].fill(0);
        for h in 0..hmax {
            let tap = if h + 1 <= h0 {
                32767
            } else {
                let idx = (256u32
                    .wrapping_add(((h + 1 - h0) as u32).wrapping_mul(512) / (hmax + 1 - h0) as u32))
                    & 1023;
                (32767 + SINE[idx as usize] as i32) >> 1
            };
            let a = ((sp[h][0] as i64 * tap as i64) >> 8) as i32;
            let b = ((sp[h][1] as i64 * tap as i64) >> 8) as i32;
            fr[h + 1] = a;
            fi[h + 1] = -b;
            fr[n - h - 1] = a;
            fi[n - h - 1] = b;
        }
        wt_ifft(n, &mut fr, &mut fi);
        for i in 0..n {
            mip[f][off + i] = clamp_i32((fr[i] + 128) >> 8, -32767, 32767) as i16;
        }
    }
}

fn ensure_table(table: usize) {
    let table = table % WT_NFACTORY;
    BANK.with(|b| {
        let mut bank = b.borrow_mut();
        if bank.have == table as i16 {
            return;
        }
        for f in 0..WT_NF {
            wt_build_frame(&mut bank.mip, table, f);
        }
        bank.have = table as i16;
    });
}

fn wt_level(inc: u32) -> u32 {
    let r = if inc != 0 {
        1_932_735_283u32 / inc
    } else {
        1000
    };
    let mut l = 0u32;
    while l < (WT_LEVELS as u32 - 1) && (128u32 >> l) > r {
        l += 1;
    }
    l
}

fn wave_osc(
    mip: &[[i16; WT_PTS]; WT_NF],
    acc: &mut [i32],
    php: &mut u32,
    inc: u32,
    pos: &[i32],
    g: i32,
    n: usize,
) {
    let l = wt_level(inc) as usize;
    let nn = 1024usize >> l;
    let sh = 22u32 + l as u32;
    let off = WT_OFF[l];
    let mask = (nn - 1) as u32;
    let mut ph = *php;
    for i in 0..n {
        let pq = pos[i];
        let fi = (pq >> 8) as usize;
        let fr = pq & 255;
        let k = ph >> sh;
        let t = ((ph >> (sh - 15)) & 0x7FFF) as i32;
        let a = &mip[fi.min(WT_NF - 1)][off..];
        let b = &mip[(fi + 1).min(WT_NF - 1)][off..];
        let k0 = (k.wrapping_sub(1)) & mask;
        let k1 = k & mask;
        let k2 = (k + 1) & mask;
        let k3 = (k + 2) & mask;
        let lerp = |ka: u32| {
            let aa = a[ka as usize] as i32;
            let bb = b[ka as usize] as i32;
            aa + (((bb - aa) * fr) >> 8)
        };
        let x0 = lerp(k0);
        let x1 = lerp(k1);
        let x2 = lerp(k2);
        let x3 = lerp(k3);
        let c1 = (x2 - x0) >> 1;
        let c2 = x0 - ((5 * x1) >> 1) + 2 * x2 - (x3 >> 1);
        let c3 = ((x3 - x0) >> 1) + ((3 * (x1 - x2)) >> 1);
        let mut y = (((((c3 as i64 * t as i64) >> 15) + c2 as i64) * t as i64) >> 15) + c1 as i64;
        y = x1 as i64 + ((y * t as i64) >> 15);
        acc[i] += mulq15(y as i32, g);
        ph = ph.wrapping_add(inc);
    }
    *php = ph;
}

pub fn wave_note_on(v: &mut WaveVoiceState, from_silence: bool) {
    if from_silence {
        v.ph[0] = 0;
        v.ph[1] = 0x5555_5555;
        v.ph[2] = 0;
        v.ic1 = 0;
        v.ic2 = 0;
        v.ladder = [0; 4];
        v.pos = -1;
    }
}

pub fn wave_spread(v: &mut WaveVoiceState, r: u32, dtn_cents: i32) {
    v.ph[0] = v.ph[0].wrapping_add(r);
    v.ph[1] = v.ph[1]
        .wrapping_add(r)
        .wrapping_add((((r as u64) * (dtn_cents as u32 * 38) as u64) >> 16) as u32);
    v.ph[2] = v.ph[2].wrapping_add(r >> 1);
}

pub fn wave_render_block(
    v: &mut WaveVoiceState,
    params: &[u8; 8],
    note: f32,
    sample_rate: f32,
    amp: f32,
    out: &mut [f32],
) {
    wave_render_block_model(v, params, note, sample_rate, amp, FM_SVF, out);
}

/// Same as [`wave_render_block`] with Clipper `P_FMODEL` (`FM_*`).
pub fn wave_render_block_model(
    v: &mut WaveVoiceState,
    params: &[u8; 8],
    note: f32,
    sample_rate: f32,
    amp: f32,
    filter_model: i32,
    out: &mut [f32],
) {
    if amp <= 1e-6 {
        return;
    }
    let host_sr = sample_rate.max(8000.0).round() as u32;
    let n = out.len().min(CLIPPER_CTL as usize);
    let table = (params[0] as usize) % WT_NFACTORY;
    ensure_table(table);

    let pitch16 = (note.round() as i32 * 16).clamp(0, 2047);
    let inc1 = pitch_inc_host(pitch16 as u32, host_sr);
    let det = params[2] as i32;
    let sub = params[3] as i32 * 258;
    let drive = 32768 + params[6] as i32 * 768;
    let dw = params[6] as i32 * 258;
    let drv = params[6] as i32;
    let cut = clamp_i32(
        ((params[4] as i32) << 8) + ((params[7] as i32) * (pitch16 - 60 * 16) >> 4),
        0,
        127 << 8,
    );
    let p1 = clamp_i32((params[1] as i32) << 8, 0, 127 << 8) * (WT_NF as i32 - 1) / 127;
    let p0 = if v.pos < 0 || v.pos > ((WT_NF as i32 - 1) << 8) {
        p1
    } else {
        v.pos
    };

    let mut acc = [0i32; CLIPPER_CTL as usize];
    let mut pos = [0i32; CLIPPER_CTL as usize];
    for i in 0..n {
        pos[i] = p0 + (((p1 - p0) * i as i32) >> 5); // CTL_LOG2 = 5
    }
    let g_main = if det != 0 { 16384 } else { 32767 };
    BANK.with(|b| {
        let bank = b.borrow();
        wave_osc(&bank.mip, &mut acc, &mut v.ph[0], inc1, &pos, g_main, n);
        if det != 0 {
            let inc2 = inc1.wrapping_add((((inc1 as u64) * (det as u32 * 38) as u64) >> 16) as u32);
            wave_osc(&bank.mip, &mut acc, &mut v.ph[1], inc2, &pos, 16384, n);
        } else {
            v.ph[1] = v.ph[1].wrapping_add(inc1.wrapping_mul(n as u32));
        }
    });
    if sub != 0 {
        let mut ph = v.ph[2];
        let si = inc1 >> 1;
        for i in 0..n {
            acc[i] += mulq15(osc_sine(ph), sub) >> 1;
            ph = ph.wrapping_add(si);
        }
        v.ph[2] = ph;
    } else {
        v.ph[2] = v.ph[2].wrapping_add((inc1 >> 1).wrapping_mul(n as u32));
    }

    let model = fm_model_clamp(filter_model);
    let fm = fmod_coef(model, cut, params[5] as i32);
    let amp_q = (amp * 32767.0).round().clamp(0.0, 32767.0) as i32;
    let mut sv = [v.ic1, v.ic2];
    let mut ls = v.ladder;
    for i in 0..n {
        let mut s = acc[i];
        if drv != 0 {
            s += mulq15(
                softclip((((s >> 2) as i64 * (drive >> 2) as i64) >> 11) as i32) - s,
                dw,
            );
        }
        let mut y = if model == FM_SVF {
            let (s0, s1) = sv.split_at_mut(1);
            tsvf_lp_q(&fm.sv, s >> 1, &mut s0[0], &mut s1[0])
        } else {
            fmod_tick(&fm, s, &mut sv, &mut ls)
        };
        let mut a = if y < 0 { -y } else { y };
        if a > 16000 {
            a = 16000 + (softclip((a - 16000) * 2) >> 1);
            y = if y < 0 { -a } else { a };
        }
        s = y << 1;
        let o = mulq15(mulq15(s, amp_q), voice_fs()) << 1;
        out[i] += q15_to_f32(o);
    }
    v.ic1 = sv[0];
    v.ic2 = sv[1];
    v.ladder = ls;
    v.pos = p1;
}

pub const WAVE_PRESETS: &[(&str, [u8; 8])] = &[
    ("WT BASIC", [0, 40, 0, 0, 110, 10, 0, 64]),
    ("WT SWEEP", [11, 10, 8, 40, 122, 20, 0, 64]),
    ("PPG PAD", [11, 30, 10, 30, 118, 10, 0, 40]),
    ("VOCAL WT", [4, 0, 6, 0, 110, 10, 0, 64]),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wt_spec_basic_sine_peak() {
        // Frame 0 of BASIC is mostly fundamental sine ~29490
        assert_eq!(WT_SPEC[0][0][0][1], 29490);
    }

    #[test]
    fn wt_level_high_pitch_uses_fewer_harmonics() {
        let inc = pitch_inc_host(100 * 16, 44100);
        assert!(wt_level(inc) > 0);
    }

    #[test]
    fn ensure_table_builds() {
        ensure_table(0);
        BANK.with(|b| assert_eq!(b.borrow().have, 0));
    }

    #[test]
    fn wave_all_fmod_models_nonzero() {
        use super::super::q15::{FM_BP, FM_DIODE, FM_HP, FM_MOOG, FM_MS20, FM_NOTCH, FM_SEM, FM_SVF};
        for model in [FM_SVF, FM_MOOG, FM_MS20, FM_DIODE, FM_SEM, FM_NOTCH, FM_BP, FM_HP] {
            let mut v = WaveVoiceState::default();
            wave_note_on(&mut v, true);
            let mut out = [0.0f32; 32];
            wave_render_block_model(
                &mut v,
                &[0, 40, 0, 0, 110, 40, 0, 64],
                60.0,
                44100.0,
                1.0,
                model,
                &mut out,
            );
            assert!(out.iter().any(|s| s.abs() > 1e-6), "model {model} silent");
        }
    }
}
