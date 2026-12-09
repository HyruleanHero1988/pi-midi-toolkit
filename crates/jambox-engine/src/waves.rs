//! Load the kiosk wavetable directory into a `WaveBank` (host thread, allocates).
//!
//! Built-ins (sine/square/saw/triangle) stay first so morph indices match the
//! Python UI when a file tries to override those names.

use std::path::Path;

use jambox_core::{load_wav_dir, WaveBank};
use tracing::{info, warn};

/// Merge every `*.wav` in `dir` into `bank`. Returns how many files were added.
pub fn load_dir(dir: &Path, bank: &mut WaveBank) -> usize {
    let report = load_wav_dir(dir, bank);
    if report.dir_unreadable {
        warn!(path = %dir.display(), "waves: directory unreadable");
        return 0;
    }
    for (path, err) in &report.skipped {
        warn!(%err, file = %path.display(), "waves: skip");
    }
    info!(dir = %dir.display(), added = report.added, total = bank.len(), "waves: bank ready");
    report.added
}

#[cfg(test)]
mod tests {
    use super::*;
    use hound::{SampleFormat, WavSpec, WavWriter};
    use std::f32::consts::TAU;

    #[test]
    fn loads_a_mono_cycle_and_skips_builtins() {
        let dir = tempfile_dir();
        write_sine_wav(&dir.join("warmpad.wav"));
        write_sine_wav(&dir.join("sine.wav"));
        let mut bank = WaveBank::with_builtins();
        let added = load_dir(&dir, &mut bank);
        assert_eq!(added, 1);
        assert!(bank.index_of("warmpad").is_some());
        assert_eq!(bank.index_of("sine"), Some(0));
    }

    fn tempfile_dir() -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("jambox-waves-{}", std::process::id()));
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
