/* SPDX-License-Identifier: GPL-3.0-only
 * Ported from Clipper FM-1 eng_fm6.c (GPL-3.0-only) wrapping msfa fm6_core.c
 * (Apache-2.0) via `clipper-fm6-sys`. Vendored FM6_FACTORY + gen_tables.py msfa tables.
 * Copyright (C) 2026 3dSam (Clipper); PiDI glue © PiDI
 *
 * EDIT: ALG/FB/MLVL/MRAT/MEG/VMOD/DTUN/PTCH. Defaults TINE EP.
 */

#![allow(dead_code)]

use clipper_fm6_sys::{
    factory_packed, lfo_delay_ramp, lfo_key, lfo_reset, lfo_sample, note_compute_block, note_init,
    note_key, spread, unpack, FM6_CTL, FM6_LFO_SIZE, FM6_NFACTORY, FM6_PATCH_SIZE,
};

use super::q15::{clamp_i32, q15_to_f32, soft_knee, voice_fs, CLIPPER_CTL};
use super::synth::Fm6VoiceState;

/// Per-part FM6 state (patch + shared LFO), Clipper `fm6_eff` / `fm6_lfo`.
pub struct Fm6PartState {
    pub patch: [u8; FM6_PATCH_SIZE],
    pub lfo: [u8; FM6_LFO_SIZE],
    pub slot: u8,
    pub lfo_v: i32,
    pub lfo_d: i32,
}

impl Default for Fm6PartState {
    fn default() -> Self {
        let mut s = Self {
            patch: [0; FM6_PATCH_SIZE],
            lfo: [0; FM6_LFO_SIZE],
            slot: 0xFF,
            lfo_v: 1 << 23,
            lfo_d: 1 << 24,
        };
        load_slot(&mut s, 0);
        s
    }
}

fn load_slot(part: &mut Fm6PartState, slot: u8) {
    let i = (slot as usize) % FM6_NFACTORY;
    let packed = factory_packed(i as u32);
    unpack(&packed, &mut part.patch);
    lfo_reset(&mut part.lfo, &part.patch);
    part.slot = slot;
}

fn apply_macros(part: &mut Fm6PartState, params: &[u8; 8]) {
    let slot = params[7];
    if part.slot != slot {
        load_slot(part, slot);
    }
    if params[0] > 0 {
        part.patch[134] = (params[0] - 1).min(31);
    }
    let fb = clamp_i32(part.patch[135] as i32 + (params[1] as i32 / 18), 0, 7);
    part.patch[135] = fb as u8;
}

pub fn fm6_block(part: &mut Fm6PartState, params: &[u8; 8]) {
    apply_macros(part, params);
    part.lfo_v = lfo_sample(&mut part.lfo);
    part.lfo_d = lfo_delay_ramp(&mut part.lfo);
}

pub fn fm6_note_on(
    part: &mut Fm6PartState,
    v: &mut Fm6VoiceState,
    params: &[u8; 8],
    note: u8,
    velocity: u8,
    from_silence: bool,
) {
    apply_macros(part, params);
    note_init(
        &mut v.note,
        &part.patch,
        note as i32,
        velocity as i32,
        from_silence,
    );
    if from_silence {
        lfo_key(&mut part.lfo);
    }
    v.midi = note;
    v.live = true;
}

pub fn fm6_spread(v: &mut Fm6VoiceState, part: &Fm6PartState, r: u32, pitch16: i32) {
    let trnsp = part.patch[144] as i32;
    spread(&mut v.note, r, pitch16, 0, trnsp);
}

pub fn fm6_render_block(
    part: &Fm6PartState,
    v: &mut Fm6VoiceState,
    params: &[u8; 8],
    note: f32,
    sample_rate: f32,
    amp: f32,
    gate: bool,
    out: &mut [f32],
) {
    if amp <= 1e-6 || !v.live || out.is_empty() {
        return;
    }
    let _ = sample_rate;
    let mut pitch16 = (note.round().clamp(0.0, 127.0) as i32) * 16;
    let trnsp = part.patch[144] as i32;
    pitch16 += (trnsp - 24) * 16;

    let mlvl = (params[2] as i32 - 64) * 24;
    let mrat = (params[3] as i32 - 64) * 16;
    let meg = (params[4] as i32 - 64) * 16;
    let vmod = (params[5] as i32 - 64) * 16;
    let dtun = params[6] as i32;
    let mut dt = [0i32; 6];
    for k in 0..6 {
        dt[k] = mrat * (k as i32 - 2) + meg + vmod / 2;
        if dtun != 0 {
            dt[k] += ((dtun - 64) * (k as i32 - 2)) << 10;
        }
    }
    let modlvl = (mlvl + vmod) << 16;
    let alg = part.patch[134] as u32;
    let fb = part.patch[135] as i32;

    if !gate {
        note_key(&mut v.note, &part.patch, false);
    }

    let mut off = 0usize;
    while off < out.len() {
        let n = (out.len() - off).min(CLIPPER_CTL as usize).min(FM6_CTL);
        let mut bus = [0i32; FM6_CTL];
        let ok = note_compute_block(
            &mut v.note,
            &part.patch,
            &mut bus,
            part.lfo_v,
            part.lfo_d,
            pitch16,
            0,
            alg,
            fb,
            &dt,
            modlvl,
        );
        if !ok {
            off += n;
            continue;
        }
        let k = voice_fs();
        let a0 = ((amp * k as f32) as i32).saturating_mul(2) / 5;
        for i in 0..n {
            let mut x = bus[i] - v.dc;
            v.dc += x >> 10;
            x = soft_knee(((x as i64 * a0 as i64) >> 26) as i32, 24000);
            out[off + i] += q15_to_f32(x.saturating_mul(2));
        }
        off += n;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fm6_tine_renders_nonzero() {
        let mut part = Fm6PartState::default();
        let mut v = Fm6VoiceState::default();
        let params = [0u8, 0, 64, 64, 64, 64, 0, 0];
        fm6_note_on(&mut part, &mut v, &params, 60, 100, true);
        fm6_block(&mut part, &params);
        let mut out = [0.0f32; 256];
        fm6_render_block(&part, &mut v, &params, 60.0, 44_100.0, 1.0, true, &mut out);
        let peak = out.iter().map(|x| x.abs()).fold(0.0f32, f32::max);
        assert!(peak > 1e-5, "FM6 peak {peak}");
    }
}
