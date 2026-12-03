//! Offline track analysis for DJ decks: tempo, beat grid, and waveform overview.
//!
//! Runs on the loader thread after decode, never on the audio thread. The
//! detector builds an onset envelope (log-energy rise, kick-weighted), picks
//! the beat period by autocorrelation with a tempo prior, then refines the
//! tempo and reads the beat phase from the envelope's Fourier component at the
//! beat frequency.

use std::f64::consts::TAU;

/// Columns in the deck waveform overview sent to the UI.
pub const DJ_OVERVIEW_BINS: usize = 480;
/// Detection range. 176 keeps drum & bass at full tempo while hip-hop at 90
/// is not doubled to 180.
pub const DJ_BPM_MIN: f64 = 70.0;
pub const DJ_BPM_MAX: f64 = 176.0;

/// Envelope hop in frames at 48 kHz (scaled for other rates).
const HOP_48K: usize = 128;
/// Envelope frame `t` holds the energy rise into hop `t`; measured on click
/// tracks, the attack lands this many hops before that frame's start.
const ONSET_BIAS_HOPS: f64 = -0.6;

/// Beat grid in track frames.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BeatGrid {
    pub bpm: f64,
    /// Frame of a beat line, normalized into `[0, period)`.
    pub first_beat: f64,
    pub sample_rate: f64,
}

impl BeatGrid {
    pub fn period(&self) -> f64 {
        60.0 * self.sample_rate / self.bpm.max(1.0)
    }

    /// Beats since `first_beat` (fractional, may be negative before it).
    pub fn beat_at(&self, frame: f64) -> f64 {
        (frame - self.first_beat) / self.period()
    }

    pub fn frame_of_beat(&self, beat: f64) -> f64 {
        self.first_beat + beat * self.period()
    }
}

/// Peak-per-column overview of interleaved stereo PCM, 0..255.
pub fn overview(samples: &[f32], bins: usize) -> Vec<u8> {
    let frames = samples.len() / 2;
    let mut out = vec![0u8; bins];
    if frames == 0 || bins == 0 {
        return out;
    }
    for (bin, slot) in out.iter_mut().enumerate() {
        let a = bin * frames / bins;
        let b = ((bin + 1) * frames / bins).max(a + 1).min(frames);
        let mut peak = 0.0f32;
        for frame in a..b {
            let l = samples[frame * 2].abs();
            let r = samples[frame * 2 + 1].abs();
            peak = peak.max(l.max(r));
        }
        *slot = (peak.min(1.0) * 255.0).round() as u8;
    }
    out
}

/// Detect tempo and beat phase of interleaved stereo PCM. `None` for silence
/// or material without a usable pulse.
pub fn detect_beat_grid(samples: &[f32], sample_rate: u32) -> Option<BeatGrid> {
    let sr = sample_rate.max(8_000) as f64;
    let hop = ((HOP_48K as f64 * sr / 48_000.0).round() as usize).max(16);
    let env = onset_envelope(samples, hop, sr);
    if env.len() < 64 {
        return None;
    }
    let env_rate = sr / hop as f64;
    let coarse = coarse_bpm(&env, env_rate)?;
    let (bpm, phase) = refine(&env, env_rate, coarse);
    let period = 60.0 * sr / bpm;
    let mut first = phase * hop as f64 + ONSET_BIAS_HOPS * hop as f64;
    first = first.rem_euclid(period);
    Some(BeatGrid {
        bpm,
        first_beat: first,
        sample_rate: sr,
    })
}

fn onset_envelope(samples: &[f32], hop: usize, sr: f64) -> Vec<f32> {
    let frames = samples.len() / 2;
    let hops = frames / hop;
    if hops < 2 {
        return Vec::new();
    }
    let lp_coef = (1.0 - (-TAU * 150.0 / sr).exp()) as f32;
    let mut lp = 0.0f32;
    let mut low = Vec::with_capacity(hops);
    let mut full = Vec::with_capacity(hops);
    for h in 0..hops {
        let mut e_low = 0.0f32;
        let mut e_full = 0.0f32;
        for frame in h * hop..(h + 1) * hop {
            let x = 0.5 * (samples[frame * 2] + samples[frame * 2 + 1]);
            lp += lp_coef * (x - lp);
            e_low += lp * lp;
            e_full += x * x;
        }
        low.push(e_low / hop as f32);
        full.push(e_full / hop as f32);
    }
    let peak_energy = full.iter().fold(0.0f32, |m, v| m.max(*v));
    if peak_energy < 1e-9 {
        return Vec::new();
    }
    let floor = peak_energy * 1e-6;
    let mut raw = vec![0.0f32; hops];
    for t in 1..hops {
        let dl = (low[t] + floor).ln() - (low[t - 1] + floor).ln();
        let df = (full[t] + floor).ln() - (full[t - 1] + floor).ln();
        raw[t] = dl.max(0.0) + 0.5 * df.max(0.0);
    }
    // Remove the local mean (~0.25 s) so sustained loudness changes don't read as pulses.
    let env_rate = sr / hop as f64;
    let half = ((0.125 * env_rate) as usize).max(2);
    let mut prefix = vec![0.0f64; hops + 1];
    for t in 0..hops {
        prefix[t + 1] = prefix[t] + raw[t] as f64;
    }
    let mut env = vec![0.0f32; hops];
    for t in 0..hops {
        let a = t.saturating_sub(half);
        let b = (t + half + 1).min(hops);
        let mean = (prefix[b] - prefix[a]) / (b - a) as f64;
        env[t] = (raw[t] as f64 - mean).max(0.0) as f32;
    }
    env
}

fn tempo_prior(bpm: f64) -> f64 {
    let octaves = (bpm / 128.0).log2();
    (-0.5 * (octaves / 0.9).powi(2)).exp()
}

fn autocorr(env: &[f32], lag: usize) -> f64 {
    if lag >= env.len() {
        return 0.0;
    }
    let n = env.len() - lag;
    let mut acc = 0.0f64;
    for t in 0..n {
        acc += env[t] as f64 * env[t + lag] as f64;
    }
    acc / n as f64
}

fn coarse_bpm(env: &[f32], env_rate: f64) -> Option<f64> {
    let lag_min = (60.0 * env_rate / DJ_BPM_MAX).floor().max(2.0) as usize;
    let lag_max = (60.0 * env_rate / DJ_BPM_MIN).ceil() as usize;
    if lag_max * 4 >= env.len() {
        return None;
    }
    let energy = autocorr(env, 0);
    if energy <= 0.0 {
        return None;
    }
    let mut scores = vec![0.0f64; lag_max + 2];
    for lag in lag_min.saturating_sub(1)..=lag_max + 1 {
        // Bars repeat beats: reinforce with 2× and 4× lags.
        scores[lag] =
            autocorr(env, lag) + 0.5 * autocorr(env, lag * 2) + 0.25 * autocorr(env, lag * 4);
    }
    let mut best = None;
    let mut best_score = 0.0;
    for lag in lag_min..=lag_max {
        let bpm = 60.0 * env_rate / lag as f64;
        let s = scores[lag] * tempo_prior(bpm);
        if s > best_score {
            best_score = s;
            best = Some(lag);
        }
    }
    let lag = best?;
    if scores[lag] < energy * 0.02 {
        return None;
    }
    let (a, b, c) = (scores[lag - 1], scores[lag], scores[lag + 1]);
    let denom = a - 2.0 * b + c;
    let offset = if denom.abs() > 1e-12 {
        (0.5 * (a - c) / denom).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    Some(60.0 * env_rate / (lag as f64 + offset))
}

/// Magnitude and phase (in envelope frames) of the beat-frequency component.
fn beat_component(env: &[f32], env_rate: f64, bpm: f64) -> (f64, f64) {
    let w = TAU * bpm / 60.0 / env_rate;
    let (step_re, step_im) = (w.cos(), -w.sin());
    let (mut re, mut im) = (1.0f64, 0.0f64);
    let (mut acc_re, mut acc_im) = (0.0f64, 0.0f64);
    for (t, v) in env.iter().enumerate() {
        let v = *v as f64;
        acc_re += v * re;
        acc_im += v * im;
        let nr = re * step_re - im * step_im;
        let ni = re * step_im + im * step_re;
        re = nr;
        im = ni;
        if t & 1023 == 1023 {
            let mag = (re * re + im * im).sqrt();
            re /= mag;
            im /= mag;
        }
    }
    let mag = (acc_re * acc_re + acc_im * acc_im).sqrt();
    // Pulses at t0 + k·period sum to a phasor at −w·t0.
    let arg = acc_im.atan2(acc_re).rem_euclid(TAU);
    let period = TAU / w;
    let phase = (-arg).rem_euclid(TAU) / w;
    (mag, phase.rem_euclid(period))
}

fn refine(env: &[f32], env_rate: f64, coarse: f64) -> (f64, f64) {
    let mut best = coarse;
    let mut best_mag = beat_component(env, env_rate, coarse).0;
    for (span, step) in [(2.0, 0.05), (0.06, 0.004), (0.006, 0.0005)] {
        let centre = best;
        let steps = (span / step) as i32;
        for i in -steps..=steps {
            let bpm = centre + i as f64 * step;
            if !(DJ_BPM_MIN * 0.95..=DJ_BPM_MAX * 1.05).contains(&bpm) {
                continue;
            }
            let mag = beat_component(env, env_rate, bpm).0;
            if mag > best_mag {
                best_mag = mag;
                best = bpm;
            }
        }
    }
    // Most dance music sits on whole BPM; snap when it costs almost nothing.
    let rounded = best.round();
    if (best - rounded).abs() < 0.04 {
        let mag = beat_component(env, env_rate, rounded).0;
        if mag >= best_mag * 0.97 {
            best = rounded;
        }
    }
    let (_, phase) = beat_component(env, env_rate, best);
    (best, phase)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Interleaved stereo click track: 4 ms decaying 2 kHz burst on each beat,
    /// with an accented low thump, starting at `offset_sec`.
    pub(crate) fn click_track(bpm: f64, seconds: f64, offset_sec: f64, sr: u32) -> Vec<f32> {
        let frames = (seconds * sr as f64) as usize;
        let mut out = vec![0.0f32; frames * 2];
        let period = 60.0 * sr as f64 / bpm;
        let click_len = (0.03 * sr as f64) as usize;
        let mut beat = 0usize;
        loop {
            let start = (offset_sec * sr as f64 + beat as f64 * period).round() as usize;
            if start >= frames {
                break;
            }
            for i in 0..click_len.min(frames - start) {
                let t = i as f64 / sr as f64;
                let env = (-t * 120.0).exp();
                let s = (env * ((TAU * 2_000.0 * t).sin() * 0.3 + (TAU * 60.0 * t).sin() * 0.6))
                    as f32;
                out[(start + i) * 2] += s;
                out[(start + i) * 2 + 1] += s;
            }
            beat += 1;
        }
        out
    }

    fn phase_error_ms(grid: &BeatGrid, bpm: f64, offset_sec: f64) -> f64 {
        let period = 60.0 / bpm;
        let found = grid.first_beat / grid.sample_rate;
        let d = (found - offset_sec).rem_euclid(period);
        d.min(period - d) * 1000.0
    }

    #[test]
    fn detects_tempo_and_phase_of_click_tracks() {
        for (bpm, offset) in [
            (90.0, 0.21),
            (100.0, 0.0),
            (120.0, 0.37),
            (124.0, 0.05),
            (128.0, 0.13),
            (140.0, 0.29),
            (174.0, 0.11),
        ] {
            let pcm = click_track(bpm, 40.0, offset, 48_000);
            let grid = detect_beat_grid(&pcm, 48_000).expect("grid");
            assert!(
                (grid.bpm - bpm).abs() < 0.05,
                "{bpm}: detected {:.3}",
                grid.bpm
            );
            let err = phase_error_ms(&grid, bpm, offset);
            assert!(err < 1.5, "{bpm}: phase off by {err:.2} ms");
        }
    }

    #[test]
    fn detects_fractional_tempo_without_snapping() {
        let pcm = click_track(123.4, 60.0, 0.1, 48_000);
        let grid = detect_beat_grid(&pcm, 48_000).expect("grid");
        assert!((grid.bpm - 123.4).abs() < 0.03, "{:.3}", grid.bpm);
    }

    #[test]
    fn works_at_44k1() {
        let pcm = click_track(128.0, 30.0, 0.2, 44_100);
        let grid = detect_beat_grid(&pcm, 44_100).expect("grid");
        assert!((grid.bpm - 128.0).abs() < 0.05, "{:.3}", grid.bpm);
        assert!(phase_error_ms(&grid, 128.0, 0.2) < 1.5);
    }

    #[test]
    fn silence_has_no_grid() {
        let pcm = vec![0.0f32; 48_000 * 2 * 10];
        assert!(detect_beat_grid(&pcm, 48_000).is_none());
    }

    #[test]
    fn overview_tracks_peaks() {
        let mut pcm = vec![0.0f32; 1000 * 2];
        pcm[1500] = -0.5;
        let ov = overview(&pcm, 10);
        assert_eq!(ov.len(), 10);
        assert_eq!(ov[7], 128);
        assert_eq!(ov[0], 0);
    }
}
