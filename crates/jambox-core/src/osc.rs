//! Band-limited discontinuity helpers (PolyBLEP). No allocation; Pi-safe.

/// Polynomial BLEP residual for a discontinuity at phase 0 / wrap.
#[inline]
pub fn poly_blep(phase: f32, inc: f32) -> f32 {
    if !(inc > 0.0) || !inc.is_finite() {
        return 0.0;
    }
    if phase < inc {
        let t = phase / inc;
        return t + t - t * t - 1.0;
    }
    if phase > 1.0 - inc {
        let t = (phase - 1.0) / inc;
        return t * t + t + t + 1.0;
    }
    0.0
}

/// Naive saw plus PolyBLEP at the rising edge (phase 0..1).
#[inline]
pub fn saw_polyblep(phase: f32, inc: f32) -> f32 {
    let p = phase - phase.floor();
    let naive = 2.0 * p - 1.0;
    naive - poly_blep(p, inc)
}

/// Bipolar pulse; `width` is high-time fraction (0..1).
#[inline]
pub fn pulse_polyblep(phase: f32, inc: f32, width: f32) -> f32 {
    let p = phase - phase.floor();
    let w = width.clamp(0.02, 0.98);
    let naive = if p < w { 1.0 } else { -1.0 };
    naive + poly_blep(p, inc) - poly_blep((p - w + 1.0) % 1.0, inc)
}


/// BR-style 62/38 saw+pulse blend, band-limited.
#[inline]
pub fn br_saw_pulse_mix(phase: f32, inc: f32, pwm: f32) -> f32 {
    let saw = saw_polyblep(phase, inc);
    let pulse = pulse_polyblep(phase, inc, pwm);
    saw * 0.52 + pulse * 0.48
}

/// One-pole slew when wavetable phase increment skips many samples (high notes).
#[inline]
pub fn wavetable_alias_smooth(
    sample: f32,
    table_phase_inc: f64,
    sample_rate: f32,
    state: &mut f32,
) -> f32 {
    const WT_SIZE: f64 = 2048.0;
    let inc_norm = (table_phase_inc / WT_SIZE) as f32;
    if inc_norm <= 0.09 {
        return sample;
    }
    let t = ((inc_norm - 0.09) / 0.22).clamp(0.0, 1.0);
    let fc = 11_000.0 - t * 6_800.0;
    let sr = sample_rate.max(8_000.0);
    let a = 1.0 - (-std::f32::consts::TAU * fc / sr).exp();
    *state += a * (sample - *state);
    *state
}

/// Single-frequency Goertzel magnitude (test + diagnostics).
pub fn goertzel_mag(samples: &[f32], sample_rate: f32, freq_hz: f32) -> f32 {
    let n = samples.len();
    if n < 8 || !(freq_hz > 0.0) {
        return 0.0;
    }
    let omega = 2.0 * std::f32::consts::PI * freq_hz / sample_rate;
    let coeff = 2.0 * omega.cos();
    let mut s0;
    let mut s1 = 0.0f32;
    let mut s2 = 0.0f32;
    for &x in samples {
        s0 = x + coeff * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    let real = s1 - s2 * omega.cos();
    let imag = s2 * omega.sin();
    (real * real + imag * imag).sqrt() / n as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polyblep_reduces_high_alias_vs_naive_saw() {
        let sr = 48_000.0f32;
        let freq = 440.0f32;
        let inc = freq / sr;
        let n = 4096usize;
        let mut naive = vec![0.0f32; n];
        let mut blep = vec![0.0f32; n];
        let mut phase = 0.0f32;
        for i in 0..n {
            naive[i] = 2.0 * phase - 1.0;
            blep[i] = saw_polyblep(phase, inc);
            phase += inc;
            if phase >= 1.0 {
                phase -= 1.0;
            }
        }
        let alias_naive = goertzel_mag(&naive, sr, 12_000.0);
        let alias_blep = goertzel_mag(&blep, sr, 12_000.0);
        let fund_blep = goertzel_mag(&blep, sr, freq).max(1e-9);
        assert!(
            alias_blep < alias_naive * 0.55,
            "blep alias {alias_blep} should beat naive {alias_naive}"
        );
        assert!(
            alias_blep / fund_blep < 0.08,
            "alias/fund ratio {}",
            alias_blep / fund_blep
        );
    }
}