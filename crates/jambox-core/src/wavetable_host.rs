//! Host-side wavetable directory scan + WAV load (not for the audio callback).
//!
//! Built-ins (`sine` / `square` / `saw` / `triangle`) are always first in a
//! [`WaveBank::with_builtins`] bank; `*.wav` stems are merged in sorted path order,
//! skipping files that would override those names.

use std::path::{Path, PathBuf};

use hound::{SampleFormat, WavReader};

use crate::WaveBank;

/// Stems reserved for built-in morph tables (indices 0..4).
pub const BUILTIN_WAV_STEMS: &[&str] = &["sine", "square", "saw", "triangle"];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WavDirLoadReport {
    pub added: usize,
    pub dir_unreadable: bool,
    pub skipped: Vec<(PathBuf, String)>,
}

pub fn sorted_wav_paths(dir: &Path) -> Option<Vec<PathBuf>> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut paths: Vec<_> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .and_then(|s| s.to_str())
                .map(|s| s.eq_ignore_ascii_case("wav"))
                == Some(true)
        })
        .collect();
    paths.sort();
    Some(paths)
}

pub fn wav_stem_lower(path: &Path) -> Option<String> {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())?
        .to_ascii_lowercase();
    if stem.is_empty() { None } else { Some(stem) }
}

pub fn is_builtin_stem(stem: &str) -> bool {
    BUILTIN_WAV_STEMS.contains(&stem)
}

pub fn append_catalog_stems(dir: &Path, names: &mut Vec<String>) {
    let Some(paths) = sorted_wav_paths(dir) else { return };
    for path in paths {
        let Some(stem) = wav_stem_lower(&path) else { continue };
        if is_builtin_stem(&stem) { continue }
        if names.iter().any(|n| n == &stem) { continue }
        names.push(stem);
    }
}

pub fn load_wav_dir(dir: &Path, bank: &mut WaveBank) -> WavDirLoadReport {
    let Some(paths) = sorted_wav_paths(dir) else {
        return WavDirLoadReport { dir_unreadable: true, ..Default::default() };
    };
    let mut report = WavDirLoadReport::default();
    for path in paths {
        let Some(stem) = wav_stem_lower(&path) else { continue };
        if is_builtin_stem(&stem) { continue }
        match load_mono_cycle(&path) {
            Ok(samples) => {
                bank.insert(&stem, &samples);
                report.added += 1;
            }
            Err(err) => report.skipped.push((path, err)),
        }
    }
    report
}

pub fn load_mono_cycle(path: &Path) -> Result<Vec<f32>, String> {
    let mut reader = WavReader::open(path).map_err(|e| e.to_string())?;
    let spec = reader.spec();
    let channels = spec.channels.max(1) as usize;
    let mut mono = Vec::new();
    match spec.sample_format {
        SampleFormat::Float => {
            for (i, sample) in reader.samples::<f32>().enumerate() {
                let v = sample.map_err(|e| e.to_string())?;
                if i % channels == 0 { mono.push(v); }
            }
        }
        SampleFormat::Int => {
            let max = match spec.bits_per_sample {
                8 => 128.0,
                16 => 32768.0,
                24 => 8388608.0,
                32 => 2147483648.0,
                n => (1u32 << (n.saturating_sub(1).min(31))) as f32,
            };
            for (i, sample) in reader.samples::<i32>().enumerate() {
                let v = sample.map_err(|e| e.to_string())? as f32 / max;
                if i % channels == 0 { mono.push(v); }
            }
        }
    }
    if mono.is_empty() { return Err("empty wav".into()); }
    Ok(mono)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hound::{SampleFormat, WavSpec, WavWriter};
    use std::f32::consts::TAU;

    #[test]
    fn loads_dir_skips_builtin_override_files() {
        let dir = tempfile_dir();
        write_sine_wav(&dir.join("warmpad.wav"));
        write_sine_wav(&dir.join("sine.wav"));
        let mut bank = WaveBank::with_builtins();
        let report = load_wav_dir(&dir, &mut bank);
        assert!(!report.dir_unreadable);
        assert_eq!(report.added, 1);
        assert!(bank.index_of("warmpad").is_some());
        assert_eq!(bank.index_of("sine"), Some(0));
    }

    fn tempfile_dir() -> PathBuf {
        let path = std::env::temp_dir().join(format!("jambox-core-waves-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn write_sine_wav(path: &Path) {
        let spec = WavSpec { channels: 1, sample_rate: 44100, bits_per_sample: 16, sample_format: SampleFormat::Int };
        let mut writer = WavWriter::create(path, spec).unwrap();
        for i in 0..64 {
            let s = ((i as f32 / 64.0) * TAU).sin();
            writer.write_sample((s * 16000.0) as i16).unwrap();
        }
        writer.finalize().unwrap();
    }
}
