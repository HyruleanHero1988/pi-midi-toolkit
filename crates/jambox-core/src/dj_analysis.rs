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
    let env_rate = sr / hop as f64;
    let env = onset_envelope(samples, hop, sr);
    if (env.len() as f64) < MIN_ANALYSIS_SEC * env_rate {
        return None;
    }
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

/// Band-energy smoothing before decimation to the hop rate.
const ENERGY_SMOOTH_HZ: f64 = 30.0;
const TEMPO_BAND_HZ: f64 = 15.0;
/// Onset strength (log-energy rise per hop, RMS after the tempo band) below
/// which there are no real attacks: white noise and sustained chords sit
/// near 0.006, sparse full mixes at 0.05 and up.
const MIN_ONSET_RMS: f64 = 0.02;
/// Shortest material worth analysing.
const MIN_ANALYSIS_SEC: f64 = 6.0;
/// Autocorrelation runs on at most this much of the middle of the track.
const ACF_WINDOW_SEC: f64 = 180.0;
/// Below this normalized comb score the track has no usable pulse.
const MIN_PULSE: f64 = 0.04;

/// Onset strength per hop: positive log-energy rise summed over low (kick),
/// mid (snare, chords) and high (hats) bands, then detrended over ~1.5 s and
/// made zero-mean so steady loudness never reads as a tempo.
fn onset_envelope(samples: &[f32], hop: usize, sr: f64) -> Vec<f32> {
    onset_envelope_weighted(samples, hop, sr, [1.0, 0.8, 0.6])
}

const BANDS: usize = 3;

fn onset_envelope_weighted(
    samples: &[f32],
    hop: usize,
    sr: f64,
    weights: [f32; BANDS],
) -> Vec<f32> {
    let frames = samples.len() / 2;
    let hops = frames / hop;
    if hops < 2 {
        return Vec::new();
    }
    let a_low = (1.0 - (-TAU * 200.0 / sr).exp()) as f32;
    let a_mid = (1.0 - (-TAU * 2_000.0 / sr).exp()) as f32;
    // Squared band signals carry 2f tones (2 × 220 Hz from a sustained A3).
    // Plain per-hop averaging aliases those into slow fake pulses near
    // 2 Hz (~120 BPM); two smoothing poles well below the hop rate stop that.
    let a_env = (1.0 - (-TAU * ENERGY_SMOOTH_HZ / sr).exp()) as f32;
    let (mut lp_low, mut lp_mid) = (0.0f32, 0.0f32);
    let mut sm1 = [0.0f32; BANDS];
    let mut sm2 = [0.0f32; BANDS];
    let mut energy = vec![[0.0f32; BANDS]; hops];
    for (h, e) in energy.iter_mut().enumerate() {
        for frame in h * hop..(h + 1) * hop {
            let x = 0.5 * (samples[frame * 2] + samples[frame * 2 + 1]);
            lp_low += a_low * (x - lp_low);
            lp_mid += a_mid * (x - lp_mid);
            let bands = [lp_low, lp_mid - lp_low, x - lp_mid];
            for b in 0..BANDS {
                sm1[b] += a_env * (bands[b] * bands[b] - sm1[b]);
                sm2[b] += a_env * (sm1[b] - sm2[b]);
            }
        }
        *e = sm2;
    }
    let mut peak = [0.0f32; BANDS];
    for e in &energy {
        for b in 0..BANDS {
            peak[b] = peak[b].max(e[b]);
        }
    }
    let total_peak = peak.iter().fold(0.0f32, |m, v| m.max(*v));
    if total_peak < 1e-9 {
        return Vec::new();
    }
    let floor: [f32; BANDS] = std::array::from_fn(|b| (peak[b] * 1e-3).max(total_peak * 1e-6));
    let mut raw = vec![0.0f64; hops];
    for t in 1..hops {
        let mut v = 0.0f32;
        for b in 0..BANDS {
            let d = (energy[t][b] + floor[b]).ln() - (energy[t - 1][b] + floor[b]).ln();
            v += weights[b] * d.max(0.0);
        }
        raw[t] = v as f64;
    }
    let env_rate = sr / hop as f64;
    let half = ((0.75 * env_rate) as usize).max(2);
    let mut prefix = vec![0.0f64; hops + 1];
    for t in 0..hops {
        prefix[t + 1] = prefix[t] + raw[t];
    }
    let mut env: Vec<f32> = (0..hops)
        .map(|t| {
            let a = t.saturating_sub(half);
            let b = (t + half + 1).min(hops);
            (raw[t] - (prefix[b] - prefix[a]) / (b - a) as f64) as f32
        })
        .collect();
    let mean = env.iter().map(|v| *v as f64).sum::<f64>() / hops as f64;
    for v in &mut env {
        *v -= mean as f32;
    }
    env
}

/// Near-flat weighting for the tempo search: just enough to break exact ties.
fn search_prior(bpm: f64) -> f64 {
    let octaves = (bpm / 115.0).log2();
    (-0.5 * (octaves / 1.6).powi(2)).exp()
}

/// Octave choice between a tempo and its double / half. The beat comb leans
/// toward the slower reading (its lags reach bar-level repeats), by up to
/// ~1.13× when the faster one is right and by 1.2× or more when the slower
/// one is right. Favouring the faster reading by this factor per octave
/// splits those. Swung 16ths are genuinely ambiguous (140 vs 70, 174 vs 87).
const OCTAVE_UP_FAVOUR: f64 = 1.19;

/// Normalized autocorrelation (1.0 at lag 0) of the middle of `env`.
fn normalized_acf(env: &[f32], env_rate: f64, max_lag: usize) -> Option<Vec<f64>> {
    let window = ((ACF_WINDOW_SEC * env_rate) as usize).min(env.len());
    let start = (env.len() - window) / 2;
    let x = &env[start..start + window];
    if max_lag * 2 >= x.len() {
        return None;
    }
    let mean = x.iter().map(|v| *v as f64).sum::<f64>() / x.len() as f64;
    let x: Vec<f64> = x.iter().map(|v| *v as f64 - mean).collect();
    let zero = x.iter().map(|v| v * v).sum::<f64>() / x.len() as f64;
    if zero <= 1e-18 {
        return None;
    }
    Some(
        (0..=max_lag)
            .map(|lag| {
                let n = x.len() - lag;
                let acc: f64 = x[..n].iter().zip(&x[lag..]).map(|(a, b)| a * b).sum();
                acc / n as f64 / zero
            })
            .collect(),
    )
}

fn acf_at(acf: &[f64], lag: f64) -> f64 {
    let i = lag.floor() as usize;
    if i + 1 >= acf.len() {
        return 0.0;
    }
    let f = lag - i as f64;
    acf[i] * (1.0 - f) + acf[i + 1] * f
}

/// Beat comb: a tempo scores the mean autocorrelation at 1–4 beat lags. Beat
/// lags are immune to swing and syncopation (those move off-beats, not beats).
fn comb_score(acf: &[f64], env_rate: f64, bpm: f64) -> f64 {
    let lag = 60.0 * env_rate / bpm;
    (1..=4).map(|k| acf_at(acf, k as f64 * lag)).sum::<f64>() / 4.0
}

/// Zero-phase low-pass of the onset envelope for the tempo search. Beating
/// between chord tones (tens of Hz) is real amplitude ripple; left in, the
/// comb finds whichever tempo lines up with it. Beat lags need only < ~8 Hz.
fn tempo_band(env: &[f32], env_rate: f64) -> Vec<f32> {
    let a = (1.0 - (-TAU * TEMPO_BAND_HZ / env_rate).exp()) as f32;
    let mut out = env.to_vec();
    for _ in 0..2 {
        let mut y = 0.0f32;
        for v in out.iter_mut() {
            y += a * (*v - y);
            *v = y;
        }
        let mut y = 0.0f32;
        for v in out.iter_mut().rev() {
            y += a * (*v - y);
            *v = y;
        }
    }
    out
}

fn coarse_bpm(env: &[f32], env_rate: f64) -> Option<f64> {
    let max_lag = (4.0 * 60.0 * env_rate / DJ_BPM_MIN).ceil() as usize + 2;
    let band = tempo_band(env, env_rate);
    let rms = (band.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / band.len() as f64).sqrt();
    if rms < MIN_ONSET_RMS {
        return None;
    }
    let acf = normalized_acf(&band, env_rate, max_lag)?;
    let mut best = None;
    let mut best_score = f64::MIN;
    let mut bpm = DJ_BPM_MIN;
    while bpm <= DJ_BPM_MAX {
        let s = comb_score(&acf, env_rate, bpm) * search_prior(bpm);
        if s > best_score {
            best_score = s;
            best = Some(bpm);
        }
        bpm += 0.1;
    }
    let found = best?;
    if comb_score(&acf, env_rate, found) < MIN_PULSE {
        return None;
    }
    let pick = [found, found * 2.0, found / 2.0]
        .into_iter()
        .filter(|b| (DJ_BPM_MIN..=DJ_BPM_MAX).contains(b))
        .map(|b| {
            let favour = OCTAVE_UP_FAVOUR.powf((b / found).log2());
            (comb_score(&acf, env_rate, b) * favour, b)
        })
        .fold((f64::MIN, found), |a, c| if c.0 > a.0 { c } else { a });
    Some(pick.1)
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
    for (span, step) in [(0.6, 0.02), (0.03, 0.002), (0.003, 0.0002)] {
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
                let s =
                    (env * ((TAU * 2_000.0 * t).sin() * 0.3 + (TAU * 60.0 * t).sin() * 0.6)) as f32;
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

    fn lcg(seed: &mut u64) -> f32 {
        *seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((*seed >> 33) as f32 / (1u64 << 31) as f32) * 2.0 - 1.0
    }

    /// Kick pattern (16th-note steps per bar of 4 beats), snare on 2 and 4,
    /// 16th hats with `swing` (fraction of a 16th the off-16ths are late),
    /// a bass line, a sustained two-note pad (`pad` 0..1), and a noise floor.
    /// `breakdown` silences the drums for that many seconds mid-track.
    pub(crate) fn mix(
        bpm: f64,
        seconds: f64,
        sr: u32,
        kicks: &[usize],
        swing: f64,
        pad: f32,
        breakdown: f64,
    ) -> Vec<f32> {
        let frames = (seconds * sr as f64) as usize;
        let mut out = vec![0.0f32; frames * 2];
        let beat = 60.0 * sr as f64 / bpm;
        let step = beat / 4.0;
        let quiet = {
            let mid = frames as f64 / 2.0;
            let half = breakdown * sr as f64 / 2.0;
            (mid - half) as usize..(mid + half) as usize
        };
        let mut seed = 7u64;
        for s in 0..(frames as f64 / step) as usize {
            let pos = s % 16;
            let late = if s % 2 == 1 { swing * step } else { 0.0 };
            let at = (s as f64 * step + late) as usize;
            if quiet.contains(&at) {
                continue;
            }
            let kick = kicks.contains(&pos);
            let snare = pos == 4 || pos == 12;
            for i in 0..(0.25 * sr as f64) as usize {
                let idx = at + i;
                if idx >= frames {
                    break;
                }
                let t = i as f64 / sr as f64;
                let mut v = 0.0f32;
                if kick {
                    let f = 50.0 + 90.0 * (-t * 30.0).exp();
                    v += ((TAU * f * t).sin() * (-t * 9.0).exp()) as f32 * 0.8;
                }
                if snare && t < 0.15 {
                    v += lcg(&mut seed) * (-t * 25.0).exp() as f32 * 0.4;
                }
                if t < 0.04 {
                    v += lcg(&mut seed) * (-t * 90.0).exp() as f32 * 0.15;
                }
                out[idx * 2] += v;
                out[idx * 2 + 1] += v;
            }
        }
        for i in 0..frames {
            let t = i as f64 / sr as f64;
            let bass = [55.0, 65.4, 49.0, 73.4][(i as f64 / (2.0 * beat)) as usize % 4];
            let mut v = (TAU * bass * t).sin() as f32 * 0.25;
            v += pad * ((TAU * 220.0 * t).sin() + (TAU * 277.2 * t).sin()) as f32 * 0.1;
            v += lcg(&mut seed) * 0.02;
            out[i * 2] += v;
            out[i * 2 + 1] += v * 0.9;
        }
        let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        for v in &mut out {
            *v /= peak * 1.1;
        }
        out
    }

    const FOUR_ON_FLOOR: &[usize] = &[0, 4, 8, 12];
    const SYNCOPATED: &[usize] = &[0, 3, 6, 10];
    const HIP_HOP: &[usize] = &[0, 7, 10];
    const HALF_TIME: &[usize] = &[0, 11];

    #[test]
    fn detects_full_mixes_within_a_bpm() {
        for bpm in [90.0, 100.0, 107.0, 120.0, 128.0, 140.0, 174.0] {
            for (name, kicks, swing) in [
                ("four on the floor", FOUR_ON_FLOOR, 0.0),
                ("syncopated", SYNCOPATED, 0.0),
                ("swung hip-hop", HIP_HOP, 0.33),
                ("half-time", HALF_TIME, 0.2),
            ] {
                if bpm >= 140.0 && swing > 0.3 {
                    continue; // octave-ambiguous; see `octave_stays_in_range`
                }
                let pcm = mix(bpm, 60.0, 48_000, kicks, swing, 1.0, 0.0);
                let got = detect_beat_grid(&pcm, 48_000).map(|g| g.bpm);
                assert!(
                    got.is_some_and(|b| (b - bpm).abs() <= 1.0),
                    "{bpm} {name}: detected {got:?}"
                );
            }
        }
    }

    /// Ray's tracks: Cracker Island (~120) and Silent Running (~107) both
    /// read 125 before the energy envelope stopped aliasing sustained tones.
    #[test]
    fn detects_107_and_120_through_pads_and_a_breakdown() {
        for bpm in [107.0, 120.0] {
            for sr in [48_000, 44_100] {
                for kicks in [FOUR_ON_FLOOR, SYNCOPATED] {
                    let pcm = mix(bpm, 90.0, sr, kicks, 0.1, 1.0, 20.0);
                    let grid = detect_beat_grid(&pcm, sr).expect("grid");
                    assert!(
                        (grid.bpm - bpm).abs() <= 1.0,
                        "{bpm} at {sr} Hz {kicks:?}: detected {:.2}",
                        grid.bpm
                    );
                }
            }
        }
    }

    #[test]
    fn octave_stays_in_range() {
        for bpm in [90.0, 140.0, 174.0] {
            for (kicks, swing) in [(FOUR_ON_FLOOR, 0.0), (HIP_HOP, 0.33), (HALF_TIME, 0.2)] {
                let pcm = mix(bpm, 60.0, 48_000, kicks, swing, 1.0, 0.0);
                let got = detect_beat_grid(&pcm, 48_000).expect("grid").bpm;
                assert!((DJ_BPM_MIN..=DJ_BPM_MAX).contains(&got), "{bpm}: {got}");
                let octave = (got / bpm).log2();
                assert!(
                    (octave - octave.round()).abs() < 0.02,
                    "{bpm}: {got} is not an octave of the tempo"
                );
                // Swung 16ths at 140+ are the same material as straight
                // 32nds at half tempo, so either octave is a fair reading.
                if !(bpm >= 140.0 && swing > 0.3) {
                    assert!(
                        (got - bpm).abs() <= 1.0,
                        "{bpm} {kicks:?}: octave error {got}"
                    );
                }
            }
        }
    }

    #[test]
    fn no_pulse_means_no_grid() {
        let mut seed = 3u64;
        let noise: Vec<f32> = (0..48_000 * 2 * 30).map(|_| lcg(&mut seed) * 0.3).collect();
        assert!(detect_beat_grid(&noise, 48_000).is_none(), "white noise");
        // A3 + C#4 + A2: squared, these carry 440 / 554 / 220 Hz energy
        // ripples that per-hop averaging used to alias into a ~122 BPM pulse.
        let pad: Vec<f32> = (0..48_000 * 30)
            .flat_map(|i| {
                let t = i as f64 / 48_000.0;
                let v = ((TAU * 220.0 * t).sin()
                    + (TAU * 277.2 * t).sin()
                    + (TAU * 110.0 * t).sin()) as f32
                    * 0.2
                    + lcg(&mut seed) * 0.01;
                [v, v]
            })
            .collect();
        assert_eq!(
            detect_beat_grid(&pad, 48_000).map(|g| g.bpm),
            None,
            "a sustained chord has no tempo"
        );
        let short = tests_click(4.0);
        assert!(detect_beat_grid(&short, 48_000).is_none(), "too short");
    }

    fn tests_click(seconds: f64) -> Vec<f32> {
        click_track(128.0, seconds, 0.0, 48_000)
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
