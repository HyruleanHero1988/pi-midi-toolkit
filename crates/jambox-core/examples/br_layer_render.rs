//! Offline BR render of the `--gesture layer` timeline (see deploy/br_cs80_play.py).
//! Usage: cargo run -p jambox-core --example br_layer_render -- <out_dir> [preset] [idx=unit,...]

use jambox_core::BrSynth;
use jambox_core::VoiceContext;
use std::{env, fs::File, io::Write, path::PathBuf};

const SR: f32 = 44_100.0;
const BLOCK: usize = 256;

fn write_wav(path: &PathBuf, l: &[f32], r: &[f32]) {
    let mut f = File::create(path).expect("create wav");
    let data_bytes = (l.len() * 4) as u32;
    let mut h = Vec::new();
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    h.extend_from_slice(b"WAVEfmt ");
    h.extend_from_slice(&16u32.to_le_bytes());
    h.extend_from_slice(&1u16.to_le_bytes());
    h.extend_from_slice(&2u16.to_le_bytes());
    h.extend_from_slice(&(SR as u32).to_le_bytes());
    h.extend_from_slice(&(SR as u32 * 4).to_le_bytes());
    h.extend_from_slice(&4u16.to_le_bytes());
    h.extend_from_slice(&16u16.to_le_bytes());
    h.extend_from_slice(b"data");
    h.extend_from_slice(&data_bytes.to_le_bytes());
    f.write_all(&h).unwrap();
    for (a, b) in l.iter().zip(r) {
        for s in [a, b] {
            let v = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
            f.write_all(&v.to_le_bytes()).unwrap();
        }
    }
}

fn ctx() -> VoiceContext {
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
        clip_gains: [1.0; jambox_core::MAX_CLIPS],
        live_tone: 1.0,
        tone_lfo_amount: 0.0,
        tone_lfo_rate_hz: 1.0,
        tone_lfo_phase: 0.0,
        stereo_width: 0.0,
        morph: 0.5,
    }
}

fn main() {
    let mut args = env::args().skip(1);
    let dir = PathBuf::from(args.next().unwrap_or_else(|| ".".into()));
    let preset: usize = args.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let overrides = args.next().unwrap_or_default();
    std::fs::create_dir_all(&dir).ok();

    let mut br = BrSynth::new(SR);
    br.set_preset(preset);
    br.set_param(7, 0.75);
    for item in overrides.split(',').filter(|s| !s.is_empty()) {
        let (i, u) = item.split_once('=').expect("idx=unit");
        br.set_param(i.parse().unwrap(), u.parse().unwrap());
    }

    // (time_s, note, on)
    let mut events: Vec<(f32, u8, bool)> = Vec::new();
    let mut t = 0.5f32;
    for (notes, hold, gap) in [
        (&[48u8][..], 3.0f32, 0.5f32),
        (&[55][..], 3.0, 0.5),
        (&[48, 55][..], 4.0, 0.5),
        (&[48, 52, 55][..], 5.0, 2.0),
    ] {
        for &n in notes {
            events.push((t, n, true));
        }
        t += hold;
        for &n in notes {
            events.push((t, n, false));
        }
        t += gap;
    }
    let total = ((t + 0.5) * SR) as usize;
    let mut out_l = vec![0.0f32; total];
    let mut out_r = vec![0.0f32; total];
    let c = ctx();
    let mut ev = 0;
    let mut pos = 0;
    while pos < total {
        while ev < events.len() && (events[ev].0 * SR) as usize <= pos {
            let (_, n, on) = events[ev];
            if on {
                br.note_on(0, n, 100);
            } else {
                br.note_off_latched(0, n, 0.0);
            }
            ev += 1;
        }
        let n = BLOCK.min(total - pos);
        br.render_split_stereo(&mut out_l[pos..pos + n], &mut out_r[pos..pos + n], c);
        pos += n;
    }
    let tag = if overrides.is_empty() {
        String::new()
    } else {
        format!("-{}", overrides.replace([',', '='], "_"))
    };
    let path = dir.join(format!("offline-p{preset}{tag}.wav"));
    write_wav(&path, &out_l, &out_r);
    println!("wrote {}", path.display());
}
