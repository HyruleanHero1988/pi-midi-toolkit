/* SPDX-License-Identifier: GPL-3.0-only
 * Ported from Clipper FM-1 eng_phys.c (GPL-3.0-only) wrapping DaisySP / Rings
 * physical models (MIT: phys_dsp.c / phys_symp.c) via `clipper-phys-sys`.
 * Copyright (C) 2026 Leo Kuroshita (@kurogedelic), Hügelton Instruments
 *
 * MODELS: MODAL / STRNG / MEMB / SYMP. Arena: 3 slots (2 for SYMP). Defaults BELL TREE.
 */

#![allow(dead_code)]

use clipper_phys_sys::{
    memb_block, modal_block, modal_reset, modal_run, modal_trig, px_m, string_block, string_excite,
    string_reset, string_run, string_trig, symp_block, symp_reset, symp_run, PX_MODAL_BLK_SIZE,
    PX_MODAL_SIZE, PX_NSYMP, PX_STRING_BLK_SIZE, PX_STRING_SIZE, PX_SYMP_SIZE,
};

use super::q15::{pitch_inc, pitch_inc_host, q15_to_f32, softclip, CLIPPER_CTL};
use super::synth::PhysVoiceState;

pub const PHYS_POLY: usize = 3;
pub const PHYS_SYMP_POLY: usize = 2;

const PM_MODAL: u8 = 0;
const PM_STRING: u8 = 1;
const PM_MEMB: u8 = 2;
const PM_SYMP: u8 = 3;
const PM_COUNT: u8 = 4;

const PHYS_GAIN: [i32; 4] = [56000, 48000, 135000, 36000];

const PHYS_CHORDS: [[i16; PX_NSYMP]; 7] = [
    [-1200, 1200, 2400],
    [700, 1200, 1900],
    [500, 1200, 1700],
    [400, 700, 1200],
    [300, 700, 1200],
    [200, 700, 1400],
    [400, 700, 1000],
];
const PHYS_DETUNE: [i8; PX_NSYMP] = [1, -1, 0];

/// Per-part PHYS arena (Clipper `eng_arena_of` / `phys_lay`).
pub struct PhysArena {
    /// Layout: 0 = none, 1 = small (3×string), 2 = SYMP (2×symp).
    pub lay: u8,
    pub slots: [[u8; PX_SYMP_SIZE]; PHYS_POLY],
    pub model: [u8; PHYS_POLY],
    modal_blk: [u8; PX_MODAL_BLK_SIZE],
    string_blk: [u8; PX_STRING_BLK_SIZE],
}

impl Default for PhysArena {
    fn default() -> Self {
        Self {
            lay: 0,
            slots: [[0; PX_SYMP_SIZE]; PHYS_POLY],
            model: [0xFF; PHYS_POLY],
            modal_blk: [0; PX_MODAL_BLK_SIZE],
            string_blk: [0; PX_STRING_BLK_SIZE],
        }
    }
}

fn phys_poly(model: u8) -> usize {
    if model % PM_COUNT == PM_SYMP {
        PHYS_SYMP_POLY
    } else {
        PHYS_POLY
    }
}

fn ensure_layout(arena: &mut PhysArena, model: u8) {
    let big = model % PM_COUNT == PM_SYMP;
    let want = if big { 2 } else { 1 };
    if arena.lay != want {
        for m in arena.model.iter_mut() {
            *m = 0xFF;
        }
        arena.lay = want;
    }
}

fn slot_len(arena: &PhysArena) -> usize {
    if arena.lay == 2 {
        PX_SYMP_SIZE
    } else {
        PX_STRING_SIZE.max(PX_MODAL_SIZE)
    }
}

fn phys_reset(arena: &mut PhysArena, idx: usize, md: u8, seed: u32) {
    let n = slot_len(arena);
    let buf = &mut arena.slots[idx][..n];
    match md % PM_COUNT {
        PM_STRING => string_reset(buf, seed),
        PM_SYMP => symp_reset(buf, seed),
        _ => modal_reset(buf, seed),
    }
    arena.model[idx] = md % PM_COUNT;
}

/// Clipper `phys_note_on`.
pub fn phys_note_on(
    arena: &mut PhysArena,
    v: &mut PhysVoiceState,
    params: &[u8; 8],
    voice_idx: usize,
    from_silence: bool,
    seed: u32,
) {
    let md = params[0] % PM_COUNT;
    ensure_layout(arena, md);
    let poly = phys_poly(md);
    if voice_idx >= poly {
        v.slot = 0xFF;
        return;
    }
    v.slot = voice_idx as u8;
    v.model = md;
    if from_silence || arena.model[voice_idx] != md {
        phys_reset(arena, voice_idx, md, seed | 1);
    }
    let n = slot_len(arena);
    let buf = &mut arena.slots[voice_idx][..n];
    match md {
        PM_STRING | PM_SYMP => string_trig(buf),
        _ => modal_trig(buf),
    }
}

/// Clipper 1.2 unison helper (PHYS has no oscillator phase; seed reserved).
pub fn phys_spread(_arena: &mut PhysArena, _v: &PhysVoiceState, _r: u32) {}

fn clamp_i32(v: i32, lo: i32, hi: i32) -> i32 {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

fn phys_symp_pitches(params: &[u8; 8], pitch16: i32, root: u8, f: &mut [u32; PX_NSYMP]) {
    let c = (params[1] as u32) >> 4;
    for k in 0..PX_NSYMP {
        let mut p16 = PHYS_DETUNE[k] as i32;
        p16 += if c < 7 {
            pitch16 + ((PHYS_CHORDS[c as usize][k] as i32 * 41) >> 8)
        } else {
            let extra = if k == 1 {
                7
            } else if k == 2 {
                12
            } else {
                0
            };
            (48 + root as i32 + extra) * 16
        };
        f[k] = pitch_inc(clamp_i32(p16, 0, 2047) as u32);
    }
}

/// Soft knee used by PHYS (`a > 24000`).
pub fn phys_soft_knee(s: i32) -> i32 {
    let a = if s < 0 { -s } else { s };
    if a <= 24000 {
        return s;
    }
    let a = 24000 + (softclip(clamp_i32(a - 24000, 0, 1 << 20) * 2) >> 1);
    if s < 0 {
        -a
    } else {
        a
    }
}

/// Clipper `phys_render` (CTL-chunked by caller).
pub fn phys_render_block(
    arena: &mut PhysArena,
    v: &mut PhysVoiceState,
    params: &[u8; 8],
    note: f32,
    velocity: u8,
    sample_rate: f32,
    amp: f32,
    root: u8,
    out: &mut [f32],
) {
    if amp <= 1e-6 || v.slot == 0xFF {
        return;
    }
    let idx = v.slot as usize;
    let md = params[0] % PM_COUNT;
    ensure_layout(arena, md);
    if idx >= phys_poly(md) {
        return;
    }
    if arena.model[idx] != md {
        phys_reset(arena, idx, md, 0xA5A5_5A5A);
    }

    let host_sr = sample_rate.max(8000.0).round() as u32;
    let note_u = note.round().clamp(0.0, 127.0) as u32;
    let pitch16 = (note_u as i32) * 16;
    let f0 = pitch_inc_host(note_u * 16, host_sr);

    let mut strc = params[1] as i32 * 516;
    let brit = clamp_i32(params[2] as i32 * 516, 0, 65536);
    let damp = params[3] as i32 * 516;
    let pos = params[4] as i32;
    let exc = params[7] as i32 * 258;
    let bow = params[6] as i32 * 206;
    let acc = clamp_i32(params[5] as i32 * velocity as i32 * 4, 0, 65536);
    let g = PHYS_GAIN[(md % PM_COUNT) as usize];

    let mut y = [0i32; CLIPPER_CTL as usize];
    let mut ax = [0i32; CLIPPER_CTL as usize];

    let mut off = 0usize;
    while off < out.len() {
        let n = (out.len() - off).min(CLIPPER_CTL as usize) as u32;
        let slen = slot_len(arena);
        match md {
            PM_MODAL => {
                modal_block(
                    &mut arena.modal_blk,
                    &mut arena.slots[idx][..slen],
                    f0,
                    strc,
                    brit,
                    damp,
                    acc,
                    pos * 129,
                    bow,
                );
                modal_run(
                    &arena.modal_blk,
                    &mut arena.slots[idx][..slen],
                    &mut y,
                    &mut ax,
                    n,
                );
            }
            PM_MEMB => {
                let harm = strc;
                let bend = params[6] as i32 * 6192;
                memb_block(
                    &mut arena.modal_blk,
                    &mut arena.slots[idx][..slen],
                    f0,
                    harm,
                    brit,
                    damp,
                    acc,
                    pos * 516,
                    bend,
                );
                modal_run(
                    &arena.modal_blk,
                    &mut arena.slots[idx][..slen],
                    &mut y,
                    &mut ax,
                    n,
                );
            }
            PM_STRING => {
                string_block(
                    &mut arena.string_blk,
                    &mut arena.slots[idx][..slen],
                    f0,
                    strc,
                    brit,
                    damp,
                    acc,
                    bow,
                    pos * 516,
                );
                string_excite(
                    &arena.string_blk,
                    &mut arena.slots[idx][..slen],
                    &mut ax,
                    n,
                );
                string_run(
                    &arena.string_blk,
                    &mut arena.slots[idx][..slen],
                    &ax,
                    &mut y,
                    n,
                );
            }
            _ => {
                strc = 16384 - params[6] as i32 * 129;
                let mut f = [0u32; PX_NSYMP];
                phys_symp_pitches(params, pitch16, root, &mut f);
                string_block(
                    &mut arena.string_blk,
                    &mut arena.slots[idx][..slen],
                    f0,
                    strc,
                    brit,
                    damp,
                    acc,
                    0,
                    0,
                );
                string_excite(
                    &arena.string_blk,
                    &mut arena.slots[idx][..slen],
                    &mut ax,
                    n,
                );
                string_run(
                    &arena.string_blk,
                    &mut arena.slots[idx][..slen],
                    &ax,
                    &mut y,
                    n,
                );
                symp_block(
                    &mut arena.slots[idx][..slen],
                    &f,
                    brit,
                    damp,
                    pos * 516,
                );
                // Clipper `px_symp_run` reads `in` then writes `out` (may alias in C).
                let yin = y;
                symp_run(
                    &mut arena.slots[idx][..slen],
                    &yin[..n as usize],
                    &mut y,
                    n,
                );
            }
        }

        for i in 0..n as usize {
            let mixed = px_m(y[i] + px_m(ax[i], exc, 15), g, 20);
            let s = phys_soft_knee(mixed);
            out[off + i] += q15_to_f32(s.saturating_mul(2)) * amp;
        }
        off += n as usize;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::q15::softclip;

    #[test]
    fn phys_soft_knee_golden() {
        assert_eq!(phys_soft_knee(0), 0);
        assert_eq!(phys_soft_knee(24000), 24000);
        assert_eq!(phys_soft_knee(-24000), -24000);
        let peak = 24000 + 10000;
        let expect = 24000 + (softclip(clamp_i32(peak - 24000, 0, 1 << 20) * 2) >> 1);
        assert_eq!(phys_soft_knee(peak), expect);
        assert_eq!(phys_soft_knee(-peak), -expect);
    }

    #[test]
    fn phys_px_m_matches_c() {
        assert_eq!(px_m(1 << 20, 1 << 20, 20), 1 << 20);
        assert_eq!(px_m(1000, 2000, 10), (1000i64 * 2000 >> 10) as i32);
    }

    #[test]
    fn phys_bell_tree_renders_nonzero() {
        let mut arena = PhysArena::default();
        let mut v = PhysVoiceState::default();
        let params = [0u8, 70, 100, 106, 12, 100, 0, 6];
        phys_note_on(&mut arena, &mut v, &params, 0, true, 0x1234_5678);
        let mut out = [0.0f32; 128];
        phys_render_block(
            &mut arena,
            &mut v,
            &params,
            60.0,
            100,
            44_100.0,
            1.0,
            0,
            &mut out,
        );
        let peak = out.iter().map(|x| x.abs()).fold(0.0f32, f32::max);
        assert!(peak > 1e-4, "BELL TREE peak {peak}");
    }
}
