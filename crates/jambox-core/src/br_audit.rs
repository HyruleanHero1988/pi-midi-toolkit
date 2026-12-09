//! Headless BR slider audibility sweep — memory only, no WAV files.

use std::io::Write;

use crate::br::{
    br_ui_param_index, BrPatch, BrSynth, BR_PARAM_COUNT, BR_PITCH_CENTER_UNIT, BR_SLIDER_LABELS,
    BR_SLIDERS_PER_PAGE,
};
use crate::voice::VoiceContext;

const SR: f32 = 48_000.0;
const RENDER_SEC: f32 = 0.18;
const NOTE: u8 = 62;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditVerdict {
    Pass,
    Weak,
    Dead,
}

#[derive(Debug, Clone)]
pub struct AuditRow {
    pub param: usize,
    pub name: &'static str,
    pub metric: &'static str,
    pub delta: f32,
    pub pass_min: f32,
    pub verdict: AuditVerdict,
}

fn test_ctx() -> VoiceContext {
    VoiceContext {
        sample_rate: SR,
        pitch_mul: 1.0,
        wheel_mul: 1.0,
        release_drift_semis: 0.0,
        attack_drift_semis: 0.0,
        decay_drift_semis: 0.0,
        sustain_drift_semis: 0.0,
        bend_slew_dt: 0.0,
        attack_sec: 0.01,
        decay_sec: 0.2,
        sustain_level: 1.0,
        release_sec: 0.5,
        live_gain: 1.0,
        clip_gains: [1.0; crate::clip::MAX_CLIPS],
        live_tone: 1.0,
        tone_lfo_amount: 0.0,
        tone_lfo_rate_hz: 1.0,
        tone_lfo_phase: 0.0,
        stereo_width: 0.0,
        morph: 0.5,
    }
}

fn param_name(index: usize) -> &'static str {
    for page in 0..3 {
        for slider in 0..BR_SLIDERS_PER_PAGE {
            if br_ui_param_index(page, slider) == Some(index) {
                return BR_SLIDER_LABELS[page][slider];
            }
        }
    }
    "?"
}

fn neutral_patch() -> BrPatch {
    let mut p = BrPatch::from_preset(0);
    p.level = 0.72;
    p.filter = 0.22;
    p.release_pitch = BR_PITCH_CENTER_UNIT;
    p.lp_res = 0.2;
    p.filter_env = 0.0;
    p.filter_atk = 0.0;
    p.amp_atk = 0.0;
    p.amp_rel = 0.0;
    p.pitch_env = 0.5;
    p.brilliance = 0.0;
    p.drive = 0.0;
    p.chorus = 0.0;
    p.comp = 0.0;
    p.reverb = 0.0;
    p.reverb_damp = 0.5;
    p.detune = 0.35;
    p.pwm = 0.5;
    p.unison = 0.75;
    p.spread = 0.4;
    p.width = 0.5;
    p.sub = 0.0;
    p.stack = 0.0;
    p
}

fn apply_baseline(br: &mut BrSynth, param: usize) {
    let p = neutral_patch();
    for i in 0..BR_PARAM_COUNT {
        br.set_param(i, p.param(i));
    }
    match param {
        0 | 3 => br.set_param(2, 1.0),
        1 => br.set_param(1, 0.85),
        4 => {
            br.set_param(2, 0.85);
            br.set_param(0, 0.4);
        }
        8 => {
            br.set_param(9, 0.45);
            br.set_param(11, 0.0);
        }
        9 => br.set_param(8, 0.2),
        10 => {
            br.set_param(14, 0.42);
            br.set_param(15, BR_PITCH_CENTER_UNIT);
            br.set_param(13, 0.0);
        }
        11 => {
            br.set_param(8, 0.18);
            br.set_param(12, 0.55);
        }
        12 => {
            br.set_param(8, 0.12);
            br.set_param(9, 0.62);
            br.set_param(11, 0.9);
            br.set_param(13, 0.0);
            br.set_param(14, 0.05);
        }
        13 => br.set_param(13, 0.05),
        14 => {
            br.set_param(13, 0.4);
            br.set_param(14, 0.1);
        }
        15 => {
            br.set_param(13, 0.0);
            br.set_param(14, 0.15);
            br.set_param(8, 0.45);
        }
        16 => br.set_param(16, 0.35),
        17 => br.set_param(17, 0.55),
        19 => {
            br.set_param(17, 0.72);
            br.set_param(19, 0.75);
        }
        20 => br.set_param(20, 0.55),
        21 => {
            br.set_param(7, 0.65);
            br.set_param(17, 0.08);
            br.set_param(20, 1.0);
            br.set_param(14, 0.12);
            br.set_param(18, 0.0);
            br.set_param(19, 0.0);
        }
        _ => {}
    }
}

fn render_stereo(param: usize, unit: f32) -> (Vec<f32>, Vec<f32>) {
    let mut br = BrSynth::new(SR);
    apply_baseline(&mut br, param);
    br.set_param(param, unit);
    let ctx = test_ctx();
    let sec = if param == 21 { 1.05 } else { RENDER_SEC };
    let n = (SR * sec) as usize;
    let mut l = vec![0.0f32; n];
    let mut r = vec![0.0f32; n];
    if param == 10 || param == 14 || param == 21 {
        br.note_on(0, NOTE, 110);
        let hold = if param == 21 {
            n / 5
        } else if param == 10 {
            n / 4
        } else {
            n / 2
        };
        br.render_split_stereo(&mut l[..hold], &mut r[..hold], ctx);
        br.note_off_latched(0, NOTE, 0.0);
        br.render_split_stereo(&mut l[hold..], &mut r[hold..], ctx);
    } else {
        br.note_on(0, NOTE, 110);
        br.render_split_stereo(&mut l, &mut r, ctx);
    }
    (l, r)
}

fn rms_stereo(l: &[f32], r: &[f32]) -> f32 {
    let n = l.len().min(r.len()).max(1);
    let mut s = 0.0f32;
    for i in 0..n {
        s += l[i] * l[i] + r[i] * r[i];
    }
    (s / (2.0 * n as f32)).sqrt()
}

fn stereo_width(l: &[f32], r: &[f32]) -> f32 {
    let n = l.len().min(r.len()).max(1);
    let mut side = 0.0f32;
    let mut mid = 0.0f32;
    let start = n / 4;
    for i in start..n {
        let m = (l[i] + r[i]) * 0.5;
        let s = (l[i] - r[i]) * 0.5;
        mid += m.abs();
        side += s.abs();
    }
    side / mid.max(1e-8)
}

fn goertzel_mag(buf: &[f32], hz: f32, band: f32) -> f32 {
    let w = std::f32::consts::TAU * hz / SR;
    let c = 2.0 * w.cos();
    let (mut s1, mut s2) = (0.0f32, 0.0f32);
    for &v in buf {
        let s0 = v + c * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    (s1 * s1 + s2 * s2 - c * s1 * s2).max(0.0).sqrt()
}

fn verb_bright_tilt(mono: &[f32]) -> f32 {
    let start = mono.len() * 2 / 3;
    let tail = &mono[start..];
    let e_lo = goertzel_mag(tail, 700.0, 180.0);
    let e_hi = goertzel_mag(tail, 3_800.0, 900.0);
    e_hi / e_lo.max(1e-9)
}

fn attack_high(mono: &[f32]) -> f32 {
    let end = ((SR * 0.07) as usize).min(mono.len());
    goertzel_mag(&mono[..end], 2_800.0, 500.0)
}

fn band_energy(buf: &[f32], hz: f32, band: f32) -> f32 {
    let start = buf.len() / 4;
    let _ = band;
    goertzel_mag(&buf[start..], hz, band)
}

fn spectral_centroid_approx(mono: &[f32]) -> f32 {
    let start = mono.len() / 4;
    let body = &mono[start..];
    let bins = [
        (120.0, 60.0f32),
        (350.0, 80.0),
        (900.0, 120.0),
        (2_200.0, 200.0),
        (5_500.0, 400.0),
    ];
    let mut num = 0.0f32;
    let mut den = 0.0f32;
    for (hz, bw) in bins {
        let e = goertzel_mag(body, hz, bw);
        num += hz * e;
        den += e;
    }
    num / den.max(1e-8)
}

fn crest(buf: &[f32]) -> f32 {
    let rms = (buf.iter().map(|v| v * v).sum::<f32>() / buf.len().max(1) as f32).sqrt();
    let peak = buf.iter().map(|v| v.abs()).fold(0.0f32, f32::max);
    peak / rms.max(1e-8)
}

fn mono_sum(l: &[f32], r: &[f32]) -> Vec<f32> {
    l.iter().zip(r.iter()).map(|(a, b)| (a + b) * 0.5).collect()
}

fn sweep_metric(param: usize, metric: Metric) -> f32 {
    let mut vals = [0.0f32; 3];
    for (i, &u) in [0.0, 0.5, 1.0].iter().enumerate() {
        let (l, r) = render_stereo(param, u);
        let m = mono_sum(&l, &r);
        let tail_start = if param == 21 {
            m.len() * 2 / 3
        } else {
            m.len() / 4
        };
        let measure = &m[tail_start..];
        vals[i] = match metric {
            Metric::Rms => rms_stereo(&l, &r),
            Metric::StereoWidth => stereo_width(&l, &r),
            Metric::Centroid => spectral_centroid_approx(measure),
            Metric::HighBand => band_energy(measure, 4_500.0, 800.0),
            Metric::LowBand => band_energy(measure, 140.0, 70.0),
            Metric::Crest => crest(measure),
            Metric::AttackHigh => attack_high(&m),
            Metric::VerbTilt => verb_bright_tilt(&m),
            Metric::RmsFx => {
                let tail = measure;
                (tail.iter().map(|v| v * v).sum::<f32>() / tail.len().max(1) as f32).sqrt()
            }
        };
    }
    let span = vals.iter().fold(0.0f32, |a, &v| a.max(v)) - vals.iter().fold(f32::INFINITY, |a, &v| a.min(v));
    let base = vals[1].max(1e-8);
    if matches!(
        metric,
        Metric::Centroid | Metric::HighBand | Metric::LowBand | Metric::AttackHigh | Metric::VerbTilt
    ) {
        span / base
    } else if matches!(metric, Metric::Rms | Metric::RmsFx) {
        let rel = (vals[2] - vals[0]).abs() / base;
        rel.max(span / base * 0.35)
    } else {
        span / base
    }
}

#[derive(Clone, Copy)]
enum Metric {
    Rms,
    StereoWidth,
    Centroid,
    HighBand,
    LowBand,
    Crest,
    AttackHigh,
    VerbTilt,
    RmsFx,
}

struct Spec {
    param: usize,
    metric: Metric,
    pass_min: f32,
}

fn specs() -> &'static [Spec] {
    &[
        Spec { param: 0, metric: Metric::HighBand, pass_min: 0.12 },
        Spec { param: 1, metric: Metric::Centroid, pass_min: 0.06 },
        Spec { param: 2, metric: Metric::HighBand, pass_min: 0.08 },
        Spec { param: 3, metric: Metric::HighBand, pass_min: 0.07 },
        Spec { param: 4, metric: Metric::StereoWidth, pass_min: 0.18 },
        Spec { param: 5, metric: Metric::LowBand, pass_min: 0.25 },
        Spec { param: 6, metric: Metric::HighBand, pass_min: 0.12 },
        Spec { param: 7, metric: Metric::Rms, pass_min: 0.22 },
        Spec { param: 8, metric: Metric::Centroid, pass_min: 0.35 },
        Spec { param: 9, metric: Metric::HighBand, pass_min: 0.18 },
        Spec { param: 10, metric: Metric::Centroid, pass_min: 0.05 },
        Spec { param: 11, metric: Metric::AttackHigh, pass_min: 0.24 },
        Spec { param: 12, metric: Metric::HighBand, pass_min: 0.14 },
        Spec { param: 13, metric: Metric::AttackHigh, pass_min: 0.25 },
        Spec { param: 14, metric: Metric::RmsFx, pass_min: 0.25 },
        Spec { param: 15, metric: Metric::Centroid, pass_min: 0.03 },
        Spec { param: 16, metric: Metric::HighBand, pass_min: 0.20 },
        Spec { param: 17, metric: Metric::Crest, pass_min: 0.12 },
        Spec { param: 18, metric: Metric::StereoWidth, pass_min: 0.10 },
        Spec { param: 19, metric: Metric::Rms, pass_min: 0.08 },
        Spec { param: 20, metric: Metric::RmsFx, pass_min: 0.30 },
        Spec { param: 21, metric: Metric::VerbTilt, pass_min: 0.12 },
    ]
}

fn verdict(delta: f32, pass_min: f32) -> AuditVerdict {
    if delta >= pass_min {
        AuditVerdict::Pass
    } else if delta >= pass_min * 0.45 {
        AuditVerdict::Weak
    } else {
        AuditVerdict::Dead
    }
}

pub fn audit_rows() -> Vec<AuditRow> {
    specs()
        .iter()
        .map(|s| {
            let delta = sweep_metric(s.param, s.metric);
            AuditRow {
                param: s.param,
                name: param_name(s.param),
                metric: metric_label(s.metric),
                delta,
                pass_min: s.pass_min,
                verdict: verdict(delta, s.pass_min),
            }
        })
        .collect()
}

fn metric_label(m: Metric) -> &'static str {
    match m {
        Metric::Rms => "rms",
        Metric::StereoWidth => "stereo",
        Metric::Centroid => "centroid",
        Metric::HighBand => "high",
        Metric::LowBand => "low",
        Metric::Crest => "crest",
        Metric::AttackHigh => "atk_hi",
        Metric::VerbTilt => "verb_tilt",
        Metric::RmsFx => "wet_rms",
    }
}

fn verdict_str(v: AuditVerdict) -> &'static str {
    match v {
        AuditVerdict::Pass => "PASS",
        AuditVerdict::Weak => "WEAK",
        AuditVerdict::Dead => "DEAD",
    }
}

/// Print audit table; returns exit code (0 = all PASS, 1 = any WEAK/DEAD).
pub fn run_br_audit(mut out: impl Write) -> i32 {
    let rows = audit_rows();
    let _ = writeln!(out, "BR slider audit ({} s hold, note {}, no WAV)", RENDER_SEC, NOTE);
    let _ = writeln!(
        out,
        "{:<6} {:<10} {:<10} {:>8} {:>8} {:>6}",
        "param", "name", "metric", "delta", "need", "ok"
    );
    for r in &rows {
        let _ = writeln!(
            out,
            "{:<6} {:<10} {:<10} {:>8.4} {:>8.3} {:>6}",
            r.param,
            r.name,
            r.metric,
            r.delta,
            r.pass_min,
            verdict_str(r.verdict)
        );
    }
    let bad = rows
        .iter()
        .filter(|r| r.verdict != AuditVerdict::Pass)
        .count();
    let _ = writeln!(out, "--- {}/{} PASS", rows.len() - bad, rows.len());
    if bad == 0 { 0 } else { 1 }
}

/// True when OSC page sliders need UNISON up for audibility (DETUNE/SPREAD).
pub fn br_slider_needs_unison(page: usize, slider: usize) -> bool {
    page == 0 && (slider == 0 || slider == 3)
}

pub fn br_unison_gate_open(unison_unit: f32) -> bool {
    unison_unit > 0.18
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "manual: cargo test br_audit_print_table -- --nocapture --ignored"]
    fn br_audit_print_table() {
        let _ = run_br_audit(std::io::stderr());
    }

    #[test]
    fn br_audit_all_sliders_pass() {
        let rows = audit_rows();
        let weak: Vec<_> = rows
            .iter()
            .filter(|r| r.verdict != AuditVerdict::Pass)
            .collect();
        assert!(
            weak.is_empty(),
            "BR audit failures: {:?}",
            weak.iter()
                .map(|r| format!("{} {} Δ={:.4}", r.name, r.metric, r.delta))
                .collect::<Vec<_>>()
        );
    }
}