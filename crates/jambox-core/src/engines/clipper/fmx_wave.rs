/* SPDX-License-Identifier: GPL-3.0-only
 * Ported from Clipper FM-1 eng_fmx.c `fmx_wave` (GPL-3.0-only)
 * Copyright (C) 2026 3dSam (Clipper)
 */

#![allow(dead_code)]

use super::fmx_tables::{FMX_TN, FMX_WAVE};
use super::q15::sine_i;

pub const FXW_SINE: u32 = 0;
pub const FXW_TRI: u32 = 1;
pub const FXW_SAW: u32 = 2;
pub const FXW_SQR: u32 = 3;
pub const FXW_HALF: u32 = 4;
pub const FXW_ABS: u32 = 5;
pub const FXW_QUART: u32 = 6;
pub const FXW_PULSE: u32 = 7;
pub const FXW_SIN8: u32 = 8;
pub const FXW_NOISE: u32 = 9;
pub const FXW_SAW8: u32 = 10;
pub const FXW_SQR8: u32 = 11;
pub const FXW_PULS8: u32 = 12;

#[inline]
pub fn fmx_wave(w: u32, ph: u32, hi: bool, rnd: &mut u32) -> i32 {
    let t = match w {
        FXW_SINE => return sine_i(ph),
        FXW_NOISE => {
            *rnd = rnd.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            return (*rnd >> 16) as i32 - 32768;
        }
        FXW_SAW => {
            if hi {
                &FMX_WAVE[FXW_SAW8 as usize]
            } else {
                &FMX_WAVE[FXW_SAW as usize]
            }
        }
        FXW_SQR => {
            if hi {
                &FMX_WAVE[FXW_SQR8 as usize]
            } else {
                &FMX_WAVE[FXW_SQR as usize]
            }
        }
        FXW_PULSE => {
            if hi {
                &FMX_WAVE[FXW_PULS8 as usize]
            } else {
                &FMX_WAVE[FXW_PULSE as usize]
            }
        }
        _ => &FMX_WAVE[(w as usize).min(FMX_WAVE.len() - 1)],
    };
    let i = (ph >> 22) as usize;
    let a = t[i] as i32;
    let b = t[(i + 1) & (FMX_TN - 1)] as i32;
    a + (((b - a) * ((ph >> 7) & 0x7FFF) as i32) >> 15)
}
