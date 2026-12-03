use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::decode::{decode_to_pcm, DecodedTrack, ENGINE_SAMPLE_RATE};

/// ~115 MB per 5-minute stereo float track @ 48 kHz.
pub const DECK_TRACK_BYTES_HINT: usize = 115 * 1024 * 1024;
/// Default cap: hold two full deck tracks plus headroom on 8 GB Pi.
pub const DEFAULT_RAM_CAP_BYTES: usize = DECK_TRACK_BYTES_HINT * 2 + 32 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct LoadedTrack {
    pub path: PathBuf,
    pub decoded: Arc<DecodedTrack>,
    pub bytes: usize,
}

/// In-memory cache of fully decoded tracks for DJ / scrubbing.
#[derive(Debug)]
pub struct TrackRamLoader {
    cap_bytes: usize,
    used_bytes: usize,
    tracks: HashMap<PathBuf, LoadedTrack>,
}

impl TrackRamLoader {
    pub fn new(cap_bytes: usize) -> Self {
        Self {
            cap_bytes: cap_bytes.max(DECK_TRACK_BYTES_HINT / 4),
            used_bytes: 0,
            tracks: HashMap::new(),
        }
    }

    pub fn with_default_cap() -> Self {
        Self::new(DEFAULT_RAM_CAP_BYTES)
    }

    pub fn cap_bytes(&self) -> usize {
        self.cap_bytes
    }

    pub fn used_bytes(&self) -> usize {
        self.used_bytes
    }

    pub fn contains(&self, path: &Path) -> bool {
        self.tracks.contains_key(path)
    }

    pub fn get(&self, path: &Path) -> Option<&LoadedTrack> {
        self.tracks.get(path)
    }

    /// Decode and retain until evicted or [`unload`].
    pub fn load(&mut self, path: &Path) -> Result<Arc<DecodedTrack>, String> {
        if let Some(t) = self.tracks.get(path) {
            return Ok(Arc::clone(&t.decoded));
        }
        let decoded = decode_to_pcm(path, ENGINE_SAMPLE_RATE)?;
        let bytes = decoded.samples.len() * std::mem::size_of::<f32>();
        self.evict_until_fits(bytes)?;
        let arc = Arc::new(decoded);
        let entry = LoadedTrack {
            path: path.to_path_buf(),
            decoded: Arc::clone(&arc),
            bytes,
        };
        self.used_bytes += bytes;
        self.tracks.insert(path.to_path_buf(), entry);
        Ok(arc)
    }

    pub fn unload(&mut self, path: &Path) {
        if let Some(t) = self.tracks.remove(path) {
            self.used_bytes = self.used_bytes.saturating_sub(t.bytes);
        }
    }

    pub fn clear(&mut self) {
        self.tracks.clear();
        self.used_bytes = 0;
    }

    fn evict_until_fits(&mut self, need: usize) -> Result<(), String> {
        while self.used_bytes + need > self.cap_bytes && !self.tracks.is_empty() {
            let key = self
                .tracks
                .keys()
                .next()
                .cloned()
                .expect("non-empty");
            self.unload(&key);
        }
        if self.used_bytes + need > self.cap_bytes {
            return Err(format!(
                "track needs {need} bytes but cap is {} with {} used",
                self.cap_bytes, self.used_bytes
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn tiny_wav(dir: &std::path::Path, name: &str) -> PathBuf {
        let path = dir.join(name);
        let sample_rate: u32 = 8000;
        let num_samples: u32 = 400;
        let data_bytes = num_samples * 2;
        let mut w = Vec::new();
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&sample_rate.to_le_bytes());
        w.extend_from_slice(&(sample_rate * 2).to_le_bytes());
        w.extend_from_slice(&2u16.to_le_bytes());
        w.extend_from_slice(&16u16.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&data_bytes.to_le_bytes());
        w.extend(std::iter::repeat(0u8).take(data_bytes as usize));
        std::fs::write(&path, w).unwrap();
        path
    }

    #[test]
    fn loader_respects_cap() {
        let dir = crate::test_util::test_temp_dir("loader");
        let a = tiny_wav(&dir, "a.wav");
        let b = tiny_wav(&dir, "b.wav");
        let mut loader = TrackRamLoader::new(50_000);
        assert!(loader.load(&a).is_ok());
        let used = loader.used_bytes();
        assert!(used > 0);
        // Second file may evict the first within cap.
        assert!(loader.load(&b).is_ok());
        assert!(loader.used_bytes() <= loader.cap_bytes());
    }
}