//! Wavetable name catalog + scope bank for the native morph picker.
//!
//! Indices must match jambox-engine's `WaveBank` load order: built-ins first,
//! then sorted `*.wav` stems from the waves dirs (skipping builtin overrides).

use std::path::PathBuf;

use jambox_core::{append_catalog_stems, load_wav_dir, BUILTIN_WAV_STEMS, WaveBank};

pub fn waves_dirs_from_env() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(p) = std::env::var("JAMBOX_WAVETABLES") {
        dirs.push(PathBuf::from(p));
    }
    let user = crate::paths::user_wavetables_dir();
    if !dirs.iter().any(|d| d == &user) {
        dirs.push(user);
    }
    let mut factory_candidates = Vec::new();
    if let Ok(repo) = std::env::var("PIDI_REPO_ROOT") {
        factory_candidates.push(PathBuf::from(repo).join("apps/pidi/wavetables"));
    }
    factory_candidates.push(PathBuf::from("apps/pidi/wavetables"));
    factory_candidates.push(PathBuf::from("wavetables"));
    for p in factory_candidates {
        if p.is_dir() && !dirs.iter().any(|d| d == &p) {
            dirs.push(p);
        }
    }
    dirs
}

pub fn list_wave_names(dirs: &[PathBuf]) -> Vec<String> {
    let mut names: Vec<String> = BUILTIN_WAV_STEMS.iter().map(|s| (*s).to_string()).collect();
    for dir in dirs {
        append_catalog_stems(dir, &mut names);
    }
    names
}

/// Scope / SAVE-AS bank: builtins + every wavetable file the picker lists.
pub fn load_wave_bank(dirs: &[PathBuf]) -> WaveBank {
    let mut bank = WaveBank::with_builtins();
    for dir in dirs {
        let _ = load_wav_dir(dir, &mut bank);
    }
    bank
}

pub fn short_label(name: &str) -> String {
    let upper = name.to_ascii_uppercase();
    if upper.len() <= 10 {
        upper
    } else {
        format!("{}…", &upper[..9])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hound::{SampleFormat, WavSpec, WavWriter};
    use std::f32::consts::TAU;
    use std::path::Path;

    #[test]
    fn builtins_lead_the_catalog() {
        let names = list_wave_names(&[]);
        assert_eq!(&names[..4], &["sine", "square", "saw", "triangle"]);
    }

    #[test]
    fn loaded_bank_keeps_file_voices_for_scope_indices() {
        let dir = tempfile_dir();
        write_sine_wav(&dir.join("warmpad.wav"));
        write_pulse_wav(&dir.join("narrow.wav"));
        let names = list_wave_names(&[dir.clone()]);
        let mut bank = load_wave_bank(&[dir]);
        assert!(names.len() >= 6, "catalog should list file voices");
        assert_eq!(bank.len(), names.len());
        let warm = bank.index_of("warmpad").expect("warmpad");
        let narrow = bank.index_of("narrow").expect("narrow");
        assert!(warm >= 4 && narrow >= 4);
        bank.set_morph_pair(warm, narrow);
        bank.set_morph(0.0);
        bank.rebuild_morph();
        let (a, b, _) = bank.morph_pair();
        assert_eq!((a, b), (warm, narrow), "scope must not clamp into builtins");
        assert!((bank.morph_table()[128] - bank.table(warm)[128]).abs() < 1e-5);
        bank.set_morph(1.0);
        bank.rebuild_morph();
        assert!((bank.morph_table()[128] - bank.table(narrow)[128]).abs() < 1e-5);
    }

    fn tempfile_dir() -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "pidi-waves-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn write_sine_wav(path: &Path) {
        write_cycle(path, |i, n| ((i as f32 / n as f32) * TAU).sin());
    }

    fn write_pulse_wav(path: &Path) {
        write_cycle(path, |i, n| if i * 4 < n { 0.8 } else { -0.8 });
    }

    fn write_cycle(path: &Path, sample: impl Fn(usize, usize) -> f32) {
        let spec = WavSpec {
            channels: 1,
            sample_rate: 44100,
            bits_per_sample: 16,
            sample_format: SampleFormat::Int,
        };
        let mut writer = WavWriter::create(path, spec).unwrap();
        let n = 64;
        for i in 0..n {
            writer
                .write_sample((sample(i, n) * 16000.0) as i16)
                .unwrap();
        }
        writer.finalize().unwrap();
    }
}
