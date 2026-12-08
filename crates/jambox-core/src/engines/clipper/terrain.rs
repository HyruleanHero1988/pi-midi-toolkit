/* SPDX-License-Identifier: GPL-3.0-only
 * Ported from Clipper FM-1 eng_terrain.c (GPL-3.0-only)
 * Copyright (C) 2026 3dSam (Clipper)
 *
 * Wave-terrain: elliptical orbit over Clipper terrain_tables.h surfaces.
 */

#![allow(dead_code)]

use super::q15::{
    clamp_i32, mulq15, osc_sine, pitch_inc_host, q15_to_f32, soft_knee, tsvf_coef_q_sr, tsvf_lp_q,
    voice_fs, CLIPPER_CTL,
};
use super::synth::TerrainVoiceState;
use super::terrain_tables::{TERRAIN, TER_COUNT, TER_N};

#[inline]
fn ter_at(t: &[i16; TER_N * TER_N], x: u32, y: u32) -> i32 {
    let xi = (x >> 27) as usize;
    let yi = (y >> 27) as usize;
    let xj = (xi + 1) & 31;
    let yj = ((yi + 1) & 31) << 5;
    let fx = ((x >> 12) & 32767) as i32;
    let fy = ((y >> 12) & 32767) as i32;
    let a = t[(yi << 5) + xi] as i32;
    let b = t[(yi << 5) + xj] as i32;
    let c = t[yj + xi] as i32;
    let d = t[yj + xj] as i32;
    let ab = a + mulq15(b - a, fx);
    let cd = c + mulq15(d - c, fx);
    ab + mulq15(cd - ab, fy)
}

pub fn terrain_note_on(v: &mut TerrainVoiceState, note: u8, from_silence: bool) {
    if from_silence {
        v.ph[0] = 0;
        v.ph[1] = (note as u32).wrapping_mul(0x9E37_79B9);
        v.ic1 = 0;
        v.ic2 = 0;
        v.dc = 0;
    }
}

pub fn terrain_spread(v: &mut TerrainVoiceState, r: u32) {
    // Clipper default unison_spread: ph[0] += r
    v.ph[0] = v.ph[0].wrapping_add(r);
}

pub fn terrain_render_block(
    v: &mut TerrainVoiceState,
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
    let amp_q = (amp * 32767.0).round().clamp(0.0, 32767.0) as i32;

    let t_idx = (params[0] as usize) % TER_COUNT;
    let surface = &TERRAIN[t_idx];
    let mut r = params[1] as i32 * 129; // shape omitted (matrix mid)
    let orb = params[4] as i32;
    let mut cx = (params[2] as u32) << 25;
    let mut cy = (params[3] as u32) << 25;
    let over = pitch16 - 84 * 16;
    let mut ph = v.ph[0];
    let mut drift_ph = v.ph[1];
    let mut ic1 = v.ic1;
    let mut ic2 = v.ic2;
    let mut dc = v.dc;

    if params[5] != 0 {
        let dinc = (params[5] as u32) * (params[5] as u32) * 6 + 2400;
        // Clipper advances drift by dinc*n once per block before the sample loop.
        drift_ph = drift_ph.wrapping_add(dinc.wrapping_mul(n as u32));
        cx = cx.wrapping_add((osc_sine(drift_ph) * 16384) as u32);
        cy = cy.wrapping_add((osc_sine(drift_ph.wrapping_add(0x4000_0000)) * 16384) as u32);
    }

    r = clamp_i32(r, 0, 16383);
    if over > 0 {
        let oc = (over as u32) / 192;
        let ro = if oc >= 15 { 0u32 } else { (r as u32) >> oc };
        r = (ro - ro * ((over as u32) % 192) / 384) as i32;
    }
    let (ry, a8) = if orb <= 64 {
        (r * orb >> 6, 0)
    } else {
        (r, (orb - 64) * 4)
    };

    let cut = clamp_i32(
        ((params[6] as i32) << 8) + ((pitch16 - 60 * 16) << 3),
        0,
        127 << 8,
    );
    let coef = tsvf_coef_q_sr(cut, params[7] as i32, sample_rate);

    for i in 0..n {
        let mut sy = osc_sine(ph);
        if a8 != 0 {
            sy += ((osc_sine(ph << 1) - sy) * a8) >> 8;
        }
        let y = ter_at(
            surface,
            cx.wrapping_add(((osc_sine(ph.wrapping_add(0x4000_0000)) * r) as u32) << 1),
            cy.wrapping_add(((sy * ry) as u32) << 1),
        );
        dc += y - (dc >> 8);
        let mut x = tsvf_lp_q(&coef, (y - (dc >> 8)) * 3 >> 2, &mut ic1, &mut ic2);
        if x > 16000 || x < -16000 {
            x = soft_knee(x, 16000);
        }
        let o = mulq15(mulq15(x << 1, amp_q), voice_fs()) << 1;
        out[i] += q15_to_f32(o);
        ph = ph.wrapping_add(inc);
    }

    v.ph[0] = ph;
    v.ph[1] = drift_ph;
    v.ic1 = ic1;
    v.ic2 = ic2;
    v.dc = dc;
}

pub const TERRAIN_PRESETS: &[(&str, [u8; 8])] = &[
    ("TERRAIN", [0, 50, 0, 0, 64, 20, 110, 0]),
    ("RIPPLE PAD", [1, 70, 20, 40, 64, 30, 100, 10]),
    ("CRYSTAL", [2, 60, 10, 30, 64, 10, 120, 0]),
    ("BUMPY BASS", [3, 70, 0, 0, 40, 0, 84, 20]),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terrain_tables_vendored() {
        assert_eq!(TER_COUNT, 8);
        assert_eq!(TERRAIN[0].len(), 1024);
        // WAVES peak is 30000 at center of first quadrant (row 8 col 8)
        assert_eq!(TERRAIN[0][8 * 32 + 8], 30000);
    }

    #[test]
    fn ter_at_center_cell() {
        // Exact grid point should return table value (no interp)
        let t = &TERRAIN[0];
        let x = 8u32 << 27;
        let y = 8u32 << 27;
        assert_eq!(ter_at(t, x, y), 30000);
    }
}
