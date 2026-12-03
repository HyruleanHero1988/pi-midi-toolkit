//! Headless 3D SPACE audit — memory only, no WAV files.

use std::f32::consts::TAU;
use std::io::Write;

use crate::space::{SpaceParams, SpaceSpatializer, SPACE_SLIDER_LABELS};

const SR: f32 = 48_000.0;
const SETTLE: usize = 2_048;
const HOLD: usize = 24_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpaceAuditVerdict {
    Pass,
    Weak,
    Fail,
}

#[derive(Debug, Clone)]
pub struct SpaceAuditRow {
    pub scene: &'static str,
    pub metric: String,
    pub value: f32,
    pub need: f32,
    pub verdict: SpaceAuditVerdict,
}

fn azim_unit(deg: f32) -> f32 {
    deg / 360.0 + 0.5
}

fn elev_unit(deg: f32) -> f32 {
    deg / 180.0 + 0.5
}

fn noise(n: usize) -> Vec<f32> {
    let mut s = 0xA5A5_5A5Au32;
    (0..n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            (s as f32 / u32::MAX as f32) * 2.0 - 1.0
        })
        .collect()
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn impulse(n: usize, at: usize) -> Vec<f32> {
    let mut x = vec![0.0; n];
    if at < n {
        x[at] = 1.0;
    }
    x
}

fn onset(x: &[f32]) -> usize {
    let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    x.iter()
        .position(|v| v.abs() > 1e-3 * peak)
        .unwrap_or(0)
}

fn render(params: SpaceParams, input: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let mut s = SpaceSpatializer::new(SR);
    s.set_params(params);
    s.set_enabled(true);
    let mut l = input.to_vec();
    let mut r = input.to_vec();
    for (cl, cr) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
        s.process_stereo(cl, cr);
    }
    (l, r)
}

fn body_slice<'a>(l: &'a [f32], r: &'a [f32]) -> (&'a [f32], &'a [f32]) {
    let n = l.len().min(r.len());
    let start = SETTLE.min(n.saturating_sub(HOLD));
    let end = (start + HOLD).min(n);
    (&l[start..end], &r[start..end])
}

fn ild_db(l: &[f32], r: &[f32]) -> f32 {
    20.0 * (rms(r) / rms(l).max(1e-12)).log10()
}

fn lr_ratio(l: &[f32], r: &[f32]) -> f32 {
    rms(r) / rms(l).max(1e-12)
}

fn mag_at(h: &[f32], hz: f32) -> f32 {
    let w = TAU * hz / SR;
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (n, &v) in h.iter().enumerate() {
        let a = (w * n as f32) as f64;
        re += v as f64 * a.cos();
        im -= v as f64 * a.sin();
    }
    (re * re + im * im).sqrt() as f32
}

fn hf_energy(h: &[f32]) -> f32 {
    let mut e = 0.0;
    let mut f = 4_000.0;
    while f <= 12_000.0 {
        e += mag_at(h, f).powi(2);
        f += 200.0;
    }
    e.sqrt()
}

fn stereo_corr(l: &[f32], r: &[f32]) -> f32 {
    let num: f32 = l.iter().zip(r).map(|(a, b)| a * b).sum();
    let den = (l.iter().map(|v| v * v).sum::<f32>() * r.iter().map(|v| v * v).sum::<f32>()).sqrt();
    num / den.max(1e-12)
}

fn stereo_width(l: &[f32], r: &[f32]) -> f32 {
    let mut side = 0.0;
    let mut mid = 0.0;
    for (a, b) in l.iter().zip(r) {
        let m = (a + b) * 0.5;
        let s = (a - b) * 0.5;
        mid += m.abs();
        side += s.abs();
    }
    side / mid.max(1e-8)
}

fn dry_base() -> SpaceParams {
    SpaceParams {
        room: 0.35,
        spread: 0.0,
        doppler: 0.0,
        ..SpaceParams::default()
    }
}

fn verdict_pass(value: f32, need: f32, higher_is_better: bool) -> SpaceAuditVerdict {
    let ok = if higher_is_better {
        value >= need
    } else {
        value <= need
    };
    let weak = if higher_is_better {
        value >= need * 0.55
    } else {
        value <= need / 0.55
    };
    if ok {
        SpaceAuditVerdict::Pass
    } else if weak {
        SpaceAuditVerdict::Weak
    } else {
        SpaceAuditVerdict::Fail
    }
}

fn verdict_symmetric(value: f32, max_abs: f32) -> SpaceAuditVerdict {
    let a = value.abs();
    if a <= max_abs {
        SpaceAuditVerdict::Pass
    } else if a <= max_abs * 1.8 {
        SpaceAuditVerdict::Weak
    } else {
        SpaceAuditVerdict::Fail
    }
}

pub fn audit_rows() -> Vec<SpaceAuditRow> {
    let x = noise(SETTLE + HOLD + 4_096);
    let mut rows = Vec::new();

    for (label, azim, want_right) in [
        ("AZIM hard right", azim_unit(90.0), true),
        ("AZIM hard left", azim_unit(-90.0), false),
    ] {
        for &dist in &[0.0, 0.12, 0.35, 0.65, 1.0] {
            let mut p = dry_base();
            p.azim = azim;
            p.dist = dist;
            let (l, r) = render(p, &x);
            let (lb, rb) = body_slice(&l, &r);
            let ild = ild_db(lb, rb);
            let need = 4.0;
            let verdict = if want_right {
                verdict_pass(ild, need, true)
            } else {
                verdict_pass(-ild, need, true)
            };
            rows.push(SpaceAuditRow {
                scene: label,
                metric: format!("ILD dist {dist:.2}"),
                value: ild,
                need: if want_right { need } else { -need },
                verdict,
            });
            let imp = impulse(SETTLE + HOLD, SETTLE);
            let (il, ir) = render(
                SpaceParams {
                    dist,
                    azim,
                    room: 0.0,
                    ..dry_base()
                },
                &imp,
            );
            let gap = onset(&il[SETTLE..]) as f32 - onset(&ir[SETTLE..]) as f32;
            let lag_ms = gap / SR * 1e3;
            let need_ms = if want_right { 0.15 } else { -0.15 };
            rows.push(SpaceAuditRow {
                scene: label,
                metric: format!("ITD dist {dist:.2}"),
                value: lag_ms,
                need: need_ms,
                verdict: if want_right {
                    verdict_pass(lag_ms, need_ms, true)
                } else {
                    verdict_pass(-lag_ms, -need_ms, true)
                },
            });
        }
    }

    let mut p = dry_base();
    p.azim = 0.5;
    p.dist = 0.35;
    let (l, r) = render(p, &x);
    let (lb, rb) = body_slice(&l, &r);
    let ild = ild_db(lb, rb);
    rows.push(SpaceAuditRow {
        scene: "AZIM center",
        metric: "ILD balance".into(),
        value: ild,
        need: 0.8,
        verdict: verdict_symmetric(ild, 0.8),
    });
    let ratio = lr_ratio(lb, rb);
    rows.push(SpaceAuditRow {
        scene: "AZIM center",
        metric: "L/R ratio".into(),
        value: ratio,
        need: 1.0,
        verdict: verdict_symmetric(ratio - 1.0, 0.12),
    });

    let mut p_down = dry_base();
    p_down.elev = elev_unit(-40.0);
    let mut p_up = dry_base();
    p_up.elev = elev_unit(40.0);
    let (ld, rd) = render(p_down, &x);
    let (lu, ru) = render(p_up, &x);
    let (ldb, _) = body_slice(&ld, &rd);
    let (lub, _) = body_slice(&lu, &ru);
    let hf_span = 20.0 * (hf_energy(lub) / hf_energy(ldb).max(1e-12)).log10();
    rows.push(SpaceAuditRow {
        scene: "ELEV spectral",
        metric: "HF up vs down".into(),
        value: hf_span,
        need: 4.0,
        verdict: verdict_pass(hf_span, 4.0, true),
    });

    let mut narrow = dry_base();
    narrow.spread = 0.0;
    let mut wide = dry_base();
    wide.spread = 1.0;
    let (ln, rn) = render(narrow, &x);
    let (lw, rw) = render(wide, &x);
    let (lnb, rnb) = body_slice(&ln, &rn);
    let (lwb, rwb) = body_slice(&lw, &rw);
    let corr_n = stereo_corr(lnb, rnb);
    let corr_w = stereo_corr(lwb, rwb);
    let decorr = corr_n - corr_w;
    rows.push(SpaceAuditRow {
        scene: "SPREAD",
        metric: "decorrelation".into(),
        value: decorr,
        need: 0.35,
        verdict: verdict_pass(decorr, 0.35, true),
    });
    let width_n = stereo_width(lnb, rnb);
    let width_w = stereo_width(lwb, rwb);
    rows.push(SpaceAuditRow {
        scene: "SPREAD",
        metric: "width delta".into(),
        value: width_w - width_n,
        need: 0.15,
        verdict: verdict_pass(width_w - width_n, 0.15, true),
    });

    rows
}

fn verdict_str(v: SpaceAuditVerdict) -> &'static str {
    match v {
        SpaceAuditVerdict::Pass => "PASS",
        SpaceAuditVerdict::Weak => "WEAK",
        SpaceAuditVerdict::Fail => "FAIL",
    }
}

/// Print audit table; returns exit code (0 = all PASS, 1 = any WEAK/FAIL).
pub fn run_space_audit(mut out: impl Write) -> i32 {
    let rows = audit_rows();
    let _ = writeln!(
        out,
        "3D SPACE audit ({} Hz, white noise, room {:.2})",
        SR as u32,
        SpaceParams::default().room
    );
    let _ = writeln!(
        out,
        "{:<18} {:<16} {:>8} {:>8} {:>6}",
        "scene", "metric", "value", "need", "ok"
    );
    for r in &rows {
        let _ = writeln!(
            out,
            "{:<18} {:<16} {:>8.3} {:>8.3} {:>6}",
            r.scene,
            r.metric,
            r.value,
            r.need,
            verdict_str(r.verdict)
        );
    }
    let bad = rows
        .iter()
        .filter(|r| r.verdict != SpaceAuditVerdict::Pass)
        .count();
    let _ = writeln!(out, "--- {}/{} PASS", rows.len() - bad, rows.len());
    let _ = writeln!(
        out,
        "sliders: {}",
        SPACE_SLIDER_LABELS.join(", ")
    );
    if bad == 0 { 0 } else { 1 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "manual: cargo test space_audit_print_table -- --nocapture --ignored"]
    fn space_audit_print_table() {
        let _ = run_space_audit(std::io::stderr());
    }

    #[test]
    fn space_audit_all_sliders_pass() {
        let rows = audit_rows();
        let bad: Vec<_> = rows
            .iter()
            .filter(|r| r.verdict != SpaceAuditVerdict::Pass)
            .collect();
        assert!(
            bad.is_empty(),
            "SPACE audit failures: {:?}",
            bad.iter()
                .map(|r| format!("{} {} val={:.3} need={:.3}", r.scene, r.metric, r.value, r.need))
                .collect::<Vec<_>>()
        );
    }
}