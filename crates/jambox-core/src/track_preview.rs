//! Mono/stereo interleaved sample preview mixed on the master bus (Library mode).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

pub const PREVIEW_GAIN: f32 = 0.85;

#[derive(Default)]
pub struct TrackPreview {
    pcm: Option<Arc<Vec<f32>>>,
    position: AtomicUsize,
    playing: bool,
}

impl TrackPreview {
    pub fn stop(&mut self) {
        self.playing = false;
        self.position.store(0, Ordering::Relaxed);
    }

    pub fn load_and_play(&mut self, pcm: Arc<Vec<f32>>) {
        if pcm.is_empty() {
            self.stop();
            return;
        }
        self.pcm = Some(pcm);
        self.position.store(0, Ordering::Relaxed);
        self.playing = true;
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    /// Mix interleaved stereo floats into `out` (mono master buffer).
    pub fn mix(&mut self, out: &mut [f32]) {
        let Some(ref pcm) = self.pcm else {
            return;
        };
        if !self.playing {
            return;
        }
        let mut pos = self.position.load(Ordering::Relaxed);
        let len = pcm.len();
        if pos >= len {
            self.playing = false;
            return;
        }
        for sample in out.iter_mut() {
            if pos >= len {
                self.playing = false;
                break;
            }
            let l = pcm[pos];
            let r = pcm.get(pos + 1).copied().unwrap_or(l);
            *sample += (l + r) * 0.5 * PREVIEW_GAIN;
            pos += 2;
        }
        self.position.store(pos, Ordering::Relaxed);
    }
}