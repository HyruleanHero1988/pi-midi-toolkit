/* SPDX-License-Identifier: GPL-3.0-only
 * Ported from Clipper FM-1 eng_drawbar.c (GPL-3.0-only)
 * Copyright (C) 2026 Leo Kuroshita (@kurogedelic), Hügelton Instruments
 *
 * Tonewheel-style additive organ: nine sine partials, registration +
 * SUB/BODY/TOP, percussion, key click, drive, cheap dual-rotor rotary.
 * Fixed-point Q15/Q32 math matches eng_drawbar.c (Clipper 0.3).
 */

#![allow(dead_code)]

use super::q15::{mulq15, noise32, pitch_inc_host, q15_to_f32, sine_i, softclip, voice_fs, CLIPPER_CTL};
use super::tables::{CLIPPER_FS, SINE};

const DRW_NP: usize = 9;
const DRW_FOLD: u32 = 584_366_000;
const DRW_XOVER: u32 = 77_915_000;

/// drawbar level 0..8 → Q15, ~3 dB per step (`DRW_LV` in eng_drawbar.c).
pub const DRW_LV: [i32; 9] = [0, 2920, 4125, 5827, 8231, 11627, 16423, 23198, 32767];

/// 16 registrations: 16′ 5⅓′ 8′ 4′ 2⅔′ 2′ 1⅗′ 1⅓′ 1′ (digits 0..8).
pub static DRW_REG: [[u8; DRW_NP]; 16] = [
    [0, 0, 8, 0, 0, 0, 0, 0, 0], // FLUTE
    [0, 0, 8, 4, 0, 0, 0, 0, 0], // MELLO
    [8, 0, 0, 8, 0, 0, 0, 0, 0], // HOLLW
    [8, 3, 8, 0, 0, 0, 0, 0, 0], // SMOOT
    [8, 8, 8, 0, 0, 0, 0, 0, 0], // 3BAR
    [8, 8, 8, 8, 0, 0, 0, 0, 0], // BLUES
    [8, 8, 8, 6, 0, 0, 0, 0, 6], // GOSPL
    [8, 8, 8, 0, 0, 0, 8, 8, 8], // ROCK
    [8, 0, 0, 0, 0, 0, 8, 8, 8], // TOPS
    [0, 0, 8, 0, 8, 0, 8, 0, 0], // CLARI
    [0, 0, 8, 7, 6, 5, 4, 3, 2], // REED
    [0, 0, 6, 8, 7, 6, 5, 4, 0], // STRNG
    [0, 0, 4, 4, 3, 2, 0, 0, 0], // CHAPL
    [0, 0, 8, 8, 8, 8, 0, 0, 0], // BRITE
    [8, 5, 8, 0, 0, 0, 0, 0, 0], // BASS
    [8, 8, 8, 8, 8, 8, 8, 8, 8], // FULL
];

static DRW_FOLD_LIM: [u32; DRW_NP] = [
    DRW_FOLD * 2,
    DRW_FOLD / 3 * 2,
    DRW_FOLD,
    DRW_FOLD / 2,
    DRW_FOLD / 3,
    DRW_FOLD / 4,
    DRW_FOLD / 5,
    DRW_FOLD / 6,
    DRW_FOLD / 8,
];

static DRW_ROT_SPD: [[i32; 3]; 2] = [
    [0, 2_493_165, 20_880_261], // high: OFF, SLOW 0.8 Hz, FAST 6.7 Hz
    [0, 2_181_519, 18_075_450], // low: OFF, SLOW 0.7 Hz, FAST 5.8 Hz
];

/// Partial frequency / note frequency (`drw_ratio` in eng_drawbar.c).
#[inline]
pub fn drw_ratio(k: u32, x: u32) -> u32 {
    match k {
        0 => x >> 1,
        1 => x.wrapping_add(x >> 1),
        2 => x,
        3 => x << 1,
        4 => x.wrapping_mul(3),
        5 => x << 2,
        6 => x.wrapping_mul(5),
        7 => x.wrapping_mul(6),
        _ => x << 3,
    }
}

#[inline]
fn sine_lut(ph: u32) -> i32 {
    SINE[(ph >> 22) as usize] as i32
}

#[inline]
fn param_signed8(p: u8) -> i32 {
    ((p as i32) - 64).clamp(-8, 8)
}

fn drw_level(params: &[u8; 8], k: usize) -> i32 {
    let reg = (params[0] as usize) & 15;
    let mut d = DRW_REG[reg][k] as i32;
    d += if k < 2 {
        param_signed8(params[1])
    } else if k < 4 {
        param_signed8(params[2])
    } else {
        param_signed8(params[3])
    };
    d.clamp(0, 8)
}

/// Per-part state (`drw_trk_t`); one instance per ClipperSynth / part.
#[derive(Clone, Copy)]
pub struct DrawbarTrkState {
    pub g: [i32; DRW_NP],
    pub pk: i32,
    pub plev: i32,
    pub pdec: u32,
    pub clk: i32,
    pub dg: i32,
    pub dcomp: i32,
    pub rph: [u32; 2],
    pub rsp: [i32; 2],
    pub rwet: i32,
    pub am: [i32; 2],
    pub fm: [i32; 2],
}

impl Default for DrawbarTrkState {
    fn default() -> Self {
        Self {
            g: [0; DRW_NP],
            pk: DRW_NP as i32,
            plev: 0,
            pdec: 65535,
            clk: 0,
            dg: 0,
            dcomp: 0,
            rph: [0; 2],
            rsp: [0; 2],
            rwet: 0,
            am: [32767; 2],
            fm: [0; 2],
        }
    }
}

/// Per-voice state (`drw_vc_t`).
#[derive(Clone, Copy)]
pub struct DrawbarVoiceState {
    pub ph: [u32; DRW_NP],
    pub gp: [i32; DRW_NP],
    pub perc: i32,
    pub clk: i32,
    pub nz: i32,
    pub hp: i32,
    pub gate: bool,
    pub init: bool,
}

impl Default for DrawbarVoiceState {
    fn default() -> Self {
        Self {
            ph: [0; DRW_NP],
            gp: [0; DRW_NP],
            perc: 0,
            clk: 0,
            nz: 0x1357_9BDF,
            hp: 0,
            gate: false,
            init: false,
        }
    }
}

#[inline]
fn block_time_scale(n: usize, host_sr: u32) -> (u64, u64) {
    let num = (n as u64) * CLIPPER_FS as u64;
    let den = CLIPPER_CTL as u64 * host_sr.max(1) as u64;
    (num, den)
}

/// Once per block: bar gains, percussion, click, drive, rotors (`drawbar_block`).
pub fn drawbar_block(trk: &mut DrawbarTrkState, params: &[u8; 8], sample_rate: f32, n: usize) {
    let host_sr = sample_rate.max(8000.0).round() as u32;
    let (bs_num, bs_den) = block_time_scale(n, host_sr);

    let perc = (params[4] as usize) % 7;
    let rot = (params[7] as usize) % 3;
    let mut s = 0i32;
    let mut lv = [0i32; DRW_NP];
    for k in 0..DRW_NP {
        let level = if perc != 0 && k == DRW_NP - 1 {
            0
        } else {
            drw_level(params, k)
        };
        lv[k] = DRW_LV[level as usize];
        s += lv[k];
    }
    let mut norm = ((2u64 * 39_322 * 32_768) / (s as u64 + 49_152)) as u32;
    if matches!(perc, 1 | 2 | 5 | 6) {
        norm = ((norm as u64 * 23_170) >> 15) as u32;
    }
    for k in 0..DRW_NP {
        trk.g[k] = (((lv[k] as u32 as u64) * norm as u64) >> 15) as i32;
    }
    trk.pk = if perc == 0 {
        DRW_NP as i32
    } else {
        (3 + ((perc - 1) & 1)) as i32
    };
    trk.plev = if matches!(perc, 3 | 4) { 12_000 } else { 24_000 };
    trk.pdec = if perc >= 5 { 65_457 } else { 65_219 };
    trk.clk = params[5] as i32 * 180;
    if params[6] > 0 {
        trk.dg = 256 + params[6] as i32 * 6;
        trk.dcomp = (6 * 256 * 256) / (512 + trk.dg);
    } else {
        trk.dg = 0;
        trk.dcomp = 0;
    }

    for k in 0..2usize {
        // Clipper slews in CTL units; scale only the phase advance for host SR / block length.
        let tgt = DRW_ROT_SPD[k][rot];
        let shift = if k != 0 { 11 } else { 9 };
        trk.rsp[k] += (tgt - trk.rsp[k]) >> shift;
        let sp = trk.rsp[k];
        let ph_inc = ((sp as i64 * bs_num as i64) / bs_den as i64) as u32;
        trk.rph[k] = trk.rph[k].wrapping_add(ph_inc);
        let sn = sine_i(trk.rph[k]);
        let c = sine_i(trk.rph[k].wrapping_add(0x4000_0000));
        let dep = if k != 0 { 7000 } else { 13_000 };
        trk.am[k] = 32767 - mulq15(dep, (32767 - c) >> 1);
        trk.fm[k] = ((sn as i64 * (sp >> if k != 0 { 17 } else { 16 }) as i64) >> 15) as i32;
    }
    trk.rwet += ((if rot != 0 { 32767 } else { 0 }) - trk.rwet) >> 5;
    for k in 0..2 {
        trk.am[k] = 32767 - mulq15(trk.rwet, 32767 - trk.am[k]);
        trk.fm[k] = mulq15(trk.fm[k], trk.rwet);
    }
}

/// Note on: free-running tonewheels, single-trigger percussion (`drawbar_note_on`).
pub fn drawbar_note_on(v: &mut DrawbarVoiceState, voice_idx: usize, other_held: bool) {
    if !v.init {
        for k in 0..DRW_NP {
            v.ph[k] = ((k as u32).wrapping_mul(0x9E37_79B9))
                ^ ((voice_idx as u32).wrapping_mul(0x7F4A_7C15));
        }
        v.nz = 0x1357_9BDFi32.wrapping_add(voice_idx as i32);
        v.init = true;
    }
    v.perc = if other_held { 0 } else { 32767 };
    v.clk = 32767;
    v.hp = 0;
    v.gate = true;
}

/// Release edge: half-level click burst (matches `V->clk = 16384` in render).
pub fn drawbar_note_off_click(v: &mut DrawbarVoiceState) {
    if v.gate {
        v.gate = false;
        v.clk = 16384;
    }
}

/// Optional sync when the voice gate drops during render (firmware `v->gate`).
pub fn drawbar_sync_gate(v: &mut DrawbarVoiceState, voice_gate: bool) {
    if v.gate && !voice_gate {
        v.gate = false;
        v.clk = 16384;
    }
}

pub fn drawbar_render_block(
    v: &mut DrawbarVoiceState,
    trk: &DrawbarTrkState,
    note: f32,
    sample_rate: f32,
    amp: f32,
    acc: &mut [i32],
    out: &mut [f32],
) {
    if amp <= 1e-6 {
        return;
    }
    let host_sr = sample_rate.max(8000.0).round() as u32;
    let note_u = note.round().clamp(0.0, 127.0) as u32;
    let x = pitch_inc_host(note_u * 16, host_sr);
    // eng_drawbar.c: if (n > CTL) n = CTL; host path chunks to CTL in ClipperSynth.
    let n = out.len().min(acc.len()).min(CLIPPER_CTL as usize);
    let amp_q = (amp * 32767.0).round().clamp(0.0, 32767.0) as i32;

    acc[..n].fill(0);
    let perc1 = ((v.perc as u32 as u64 * trk.pdec as u64) >> 16) as i32;

    for k in 0..DRW_NP {
        let mut x = x;
        let mut ph = v.ph[k];
        let mut g1 = trk.g[k];
        let g0 = v.gp[k];
        if k as i32 == trk.pk {
            g1 += mulq15(trk.plev, perc1);
        }
        while x > DRW_FOLD_LIM[k] {
            x >>= 1;
        }
        let inc0 = drw_ratio(k as u32, x);
        let r = if inc0 < DRW_XOVER { 1 } else { 0 };
        g1 = mulq15(g1, trk.am[r]);
        let inc_fm = ((inc0 >> 16) as i32).wrapping_mul(trk.fm[r]) as u32;
        let inc = inc0.wrapping_add(inc_fm);
        v.gp[k] = g1;
        if g0 == 0 && g1 == 0 {
            v.ph[k] = ph.wrapping_add(inc.wrapping_mul(n as u32));
            continue;
        }
        if g0 == g1 {
            for i in 0..n {
                ph = ph.wrapping_add(inc);
                acc[i] = acc[i].wrapping_add(((sine_lut(ph) as i64 * g1 as i64) >> 15) as i32);
            }
        } else {
            // Gain ramp over CTL (=32): gq steps by (g1-g0) from g0<<5 → g1<<5.
            let mut gq = g0 << 5;
            let dg = g1 - g0;
            for i in 0..n {
                ph = ph.wrapping_add(inc);
                gq = gq.wrapping_add(dg);
                acc[i] = acc[i].wrapping_add(((sine_lut(ph) as i64 * (gq >> 5) as i64) >> 15) as i32);
            }
        }
        v.ph[k] = ph;
    }
    v.perc = perc1;

    let mut clk0 = mulq15(v.clk, trk.clk);
    if clk0 > 16 {
        let mut nst = v.nz;
        let mut hp = v.hp;
        v.clk = (v.clk * 3) >> 2;
        let clk1 = mulq15(v.clk, trk.clk);
        let dc = clk1 - clk0;
        clk0 <<= 5;
        for i in 0..n {
            let z = (noise32(&mut nst) >> 17) as i32 - 16384;
            let y = z - hp;
            hp += y >> 3;
            clk0 += dc;
            acc[i] = acc[i].wrapping_add(((y as i64 * (clk0 >> 5) as i64) >> 15) as i32);
        }
        v.nz = nst;
        v.hp = hp;
    }

    if trk.dg != 0 {
        let dg = trk.dg;
        let dcomp = trk.dcomp;
        for i in 0..n {
            let driven = softclip(((acc[i] as i64 * dg as i64) >> 9) as i32);
            acc[i] = ((driven as i64 * dcomp as i64) >> 8) as i32;
        }
    }

    for (i, sample) in out.iter_mut().enumerate() {
        let o = mulq15(mulq15(acc[i] >> 1, amp_q), voice_fs()) << 1;
        *sample += q15_to_f32(o);
    }
}

pub const DRAWBAR_PRESETS: &[(&str, [u8; 8])] = &[
    ("SOUL ORGAN", [3, 64, 64, 64, 0, 25, 10, 1]),
    ("GOSPEL", [6, 64, 64, 64, 1, 60, 40, 2]),
    ("JAZZ ORGAN", [4, 64, 64, 64, 2, 50, 8, 1]),
    ("DIRTY B3", [5, 64, 64, 64, 0, 60, 90, 2]),
    ("HOUSE ORGN", [13, 66, 64, 65, 1, 80, 22, 0]),
    ("ROCK ORGAN", [7, 64, 64, 64, 0, 50, 80, 2]),
    ("CHAPEL", [12, 64, 64, 64, 0, 10, 0, 1]),
    ("REGGAE ORG", [2, 64, 64, 64, 0, 60, 10, 0]),
    ("JAZZ PERC", [4, 64, 64, 64, 2, 40, 10, 1]),
    ("FULL ORGAN", [15, 64, 64, 64, 0, 40, 30, 2]),
    ("SOFT FLUTE", [0, 64, 64, 64, 0, 10, 0, 1]),
    ("BLUES ORGN", [5, 64, 64, 64, 1, 60, 50, 1]),
    ("STRING ORG", [11, 64, 64, 64, 0, 20, 0, 1]),
    ("REED ORGAN", [10, 64, 64, 64, 0, 20, 20, 0]),
];

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::q15::pitch_inc;

    #[test]
    fn drw_lv_top_is_full_scale() {
        assert_eq!(DRW_LV[8], 32767);
    }

    #[test]
    fn drw_ratio_fundamental() {
        let x = pitch_inc(60 * 16);
        assert_eq!(drw_ratio(0, x), x >> 1);
        assert_eq!(drw_ratio(1, x), x + (x >> 1));
        assert_eq!(drw_ratio(2, x), x);
        assert_eq!(drw_ratio(3, x), x << 1);
        assert_eq!(drw_ratio(4, x), x * 3);
        assert_eq!(drw_ratio(8, x), x << 3);
    }

    #[test]
    fn drw_level_full_registration() {
        let params = [15, 64, 64, 64, 0, 0, 0, 0];
        for k in 0..DRW_NP {
            assert_eq!(drw_level(&params, k), 8, "bar {k}");
        }
    }

    #[test]
    fn drawbar_block_norm_full_bars() {
        let mut trk = DrawbarTrkState::default();
        let params = [15, 64, 64, 64, 0, 40, 0, 1];
        drawbar_block(&mut trk, &params, 44100.0, CLIPPER_CTL as usize);
        assert_eq!(trk.pk, DRW_NP as i32);
        assert!(trk.g[0] > 0 && trk.g[8] > 0);
        assert_eq!(trk.clk, 40 * 180);
    }
}