//! Lock-free master bounce: audio callback fills a ring; a writer thread drains
//! it to a 16-bit stereo WAV. The UI never touches the filesystem from RT.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use hound::{SampleFormat, WavSpec, WavWriter};
use pidi_tracks::{available_bytes, check_space, CopyOptions, COPY_RESERVE_BYTES};

/// Interleaved stereo floats. Power of two for a cheap mask.
/// ≈5.5 s at 48 kHz — enough for the writer to catch disk hiccups.
const RING: usize = 1 << 19; // 524_288 floats
const RING_MASK: u64 = (RING as u64) - 1;
/// Default cap: 30 minutes of stereo frames.
pub const DEFAULT_MAX_SECS: f32 = 30.0 * 60.0;
/// Refuse to start if less than this free after the copy reserve.
const MIN_FREE_START: u64 = 32 * 1024 * 1024;
const PART_SUFFIX: &str = ".pidi-part";
const DRAIN_CHUNK: usize = 2048;
const SPACE_CHECK_EVERY_FRAMES: u64 = 48_000; // ~1 s @ 48 kHz

/// Shared between the audio callback (producer) and the WAV writer (consumer).
pub struct RecordTap {
    samples: Box<[AtomicU32]>,
    write: AtomicU64,
    read: AtomicU64,
    active: AtomicBool,
    sample_rate: AtomicU32,
    /// Stereo frames accepted by the audio callback while active.
    frames_pushed: AtomicU64,
    /// Stereo frames the writer has flushed to disk.
    frames_written: AtomicU64,
    max_frames: AtomicU64,
    overflow: AtomicBool,
}

impl RecordTap {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            samples: (0..RING).map(|_| AtomicU32::new(0)).collect(),
            write: AtomicU64::new(0),
            read: AtomicU64::new(0),
            active: AtomicBool::new(false),
            sample_rate: AtomicU32::new(48_000),
            frames_pushed: AtomicU64::new(0),
            frames_written: AtomicU64::new(0),
            max_frames: AtomicU64::new((DEFAULT_MAX_SECS * 48_000.0) as u64),
            overflow: AtomicBool::new(false),
        })
    }

    pub fn prepare(&self, sample_rate: u32, max_secs: f32) {
        let rate = sample_rate.max(1);
        self.sample_rate.store(rate, Ordering::Relaxed);
        let max = ((max_secs.max(0.01) * rate as f32) as u64).max(1);
        self.max_frames.store(max, Ordering::Relaxed);
        self.write.store(0, Ordering::Release);
        self.read.store(0, Ordering::Release);
        self.frames_pushed.store(0, Ordering::Relaxed);
        self.frames_written.store(0, Ordering::Relaxed);
        self.overflow.store(false, Ordering::Relaxed);
    }

    pub fn set_active(&self, on: bool) {
        self.active.store(on, Ordering::Release);
    }

    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }

    pub fn overflowed(&self) -> bool {
        self.overflow.load(Ordering::Acquire)
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate.load(Ordering::Relaxed).max(1)
    }

    pub fn frames_written(&self) -> u64 {
        self.frames_written.load(Ordering::Relaxed)
    }

    pub fn frames_pushed(&self) -> u64 {
        self.frames_pushed.load(Ordering::Relaxed)
    }

    pub fn max_frames(&self) -> u64 {
        self.max_frames.load(Ordering::Relaxed)
    }

    pub fn elapsed_secs(&self) -> f32 {
        self.frames_written() as f32 / self.sample_rate() as f32
    }

    pub fn hit_max_length(&self) -> bool {
        self.frames_pushed() >= self.max_frames()
    }

    /// Audio thread. Drop-in next to the scope tap on the post-master stereo bus.
    pub fn push_channels(&self, left: &[f32], right: &[f32]) {
        if !self.active.load(Ordering::Relaxed) {
            return;
        }
        let n = left.len().min(right.len());
        if n == 0 {
            return;
        }
        let max = self.max_frames.load(Ordering::Relaxed);
        let pushed = self.frames_pushed.load(Ordering::Relaxed);
        if pushed >= max {
            self.active.store(false, Ordering::Release);
            return;
        }
        let take = n.min((max - pushed) as usize);
        let mut w = self.write.load(Ordering::Relaxed);
        let r = self.read.load(Ordering::Acquire);
        let free = RING as u64 - w.wrapping_sub(r);
        if free < (take as u64) * 2 {
            self.overflow.store(true, Ordering::Release);
            self.active.store(false, Ordering::Release);
            return;
        }
        for i in 0..take {
            let li = (w & RING_MASK) as usize;
            let ri = ((w + 1) & RING_MASK) as usize;
            self.samples[li].store(left[i].to_bits(), Ordering::Relaxed);
            self.samples[ri].store(right[i].to_bits(), Ordering::Relaxed);
            w = w.wrapping_add(2);
        }
        self.write.store(w, Ordering::Release);
        self.frames_pushed
            .fetch_add(take as u64, Ordering::Relaxed);
        if pushed + take as u64 >= max {
            self.active.store(false, Ordering::Release);
        }
    }

    /// Writer thread. Copies up to `out.len()` stereo frames; returns how many.
    pub fn drain(&self, out: &mut [(f32, f32)]) -> usize {
        let w = self.write.load(Ordering::Acquire);
        let mut r = self.read.load(Ordering::Relaxed);
        let available = (w.wrapping_sub(r) / 2) as usize;
        let n = available.min(out.len());
        for slot in out.iter_mut().take(n) {
            let li = (r & RING_MASK) as usize;
            let ri = ((r + 1) & RING_MASK) as usize;
            let l = f32::from_bits(self.samples[li].load(Ordering::Relaxed));
            let rr = f32::from_bits(self.samples[ri].load(Ordering::Relaxed));
            *slot = (l, rr);
            r = r.wrapping_add(2);
        }
        if n > 0 {
            self.read.store(r, Ordering::Release);
            self.frames_written
                .fetch_add(n as u64, Ordering::Relaxed);
        }
        n
    }

    fn pending_frames(&self) -> u64 {
        let w = self.write.load(Ordering::Acquire);
        let r = self.read.load(Ordering::Relaxed);
        w.wrapping_sub(r) / 2
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordOutcome {
    Ok { path: PathBuf, frames: u64 },
    DiskFull { path: PathBuf, frames: u64 },
    Overflow { path: PathBuf, frames: u64 },
    MaxLength { path: PathBuf, frames: u64 },
    Err(String),
}

/// Control-thread owner: starts/stops the WAV writer against a shared tap.
pub struct RecordControl {
    tap: Arc<RecordTap>,
    join: Option<JoinHandle<RecordOutcome>>,
    last_outcome: Option<RecordOutcome>,
}

impl RecordControl {
    pub fn new(tap: Arc<RecordTap>) -> Self {
        Self {
            tap,
            join: None,
            last_outcome: None,
        }
    }

    /// True while the audio callback is still accepting, or the writer is finishing.
    pub fn busy(&self) -> bool {
        self.tap.is_active() || self.join.is_some()
    }

    pub fn elapsed_secs(&self) -> f32 {
        self.tap.elapsed_secs()
    }

    pub fn take_outcome(&mut self) -> Option<RecordOutcome> {
        self.poll();
        self.last_outcome.take()
    }

    pub fn poll(&mut self) {
        let finished = self.join.as_ref().is_some_and(|h| h.is_finished());
        if !finished {
            return;
        }
        if let Some(handle) = self.join.take() {
            match handle.join() {
                Ok(outcome) => self.last_outcome = Some(outcome),
                Err(_) => {
                    self.last_outcome = Some(RecordOutcome::Err("record writer panicked".into()))
                }
            }
        }
    }

    pub fn start(
        &mut self,
        path: PathBuf,
        sample_rate: u32,
        max_secs: f32,
    ) -> Result<(), String> {
        self.poll();
        if self.busy() {
            return Err("already recording".into());
        }
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let _ = std::fs::create_dir_all(&parent);
        if let Err(e) = check_space(MIN_FREE_START, &parent, &CopyOptions::default()) {
            return Err(format!(
                "NO SPACE: needs {} MB free, {} MB available",
                e.needed.div_ceil(1024 * 1024),
                e.available / (1024 * 1024)
            ));
        }
        self.tap.prepare(sample_rate.max(1), max_secs);
        let tap = Arc::clone(&self.tap);
        self.last_outcome = None;
        let handle = std::thread::Builder::new()
            .name("pidi-record".into())
            .spawn(move || write_loop(tap, path))
            .map_err(|e| format!("could not start recorder: {e}"))?;
        self.join = Some(handle);
        self.tap.set_active(true);
        Ok(())
    }

    pub fn stop(&mut self) {
        self.tap.set_active(false);
    }
}

fn part_path(dest: &Path) -> PathBuf {
    let mut s = dest.as_os_str().to_os_string();
    s.push(PART_SUFFIX);
    PathBuf::from(s)
}

fn quantize(sample: f32) -> i16 {
    (sample.clamp(-1.0, 1.0) * 32767.0) as i16
}

fn write_loop(tap: Arc<RecordTap>, dest: PathBuf) -> RecordOutcome {
    let part = part_path(&dest);
    let _ = std::fs::remove_file(&part);
    let rate = tap.sample_rate();
    let spec = WavSpec {
        channels: 2,
        sample_rate: rate,
        bits_per_sample: 16,
        sample_format: SampleFormat::Int,
    };
    let mut writer = match WavWriter::create(&part, spec) {
        Ok(w) => w,
        Err(e) => {
            tap.set_active(false);
            return RecordOutcome::Err(e.to_string());
        }
    };
    let mut buf = vec![(0.0f32, 0.0f32); DRAIN_CHUNK];
    let mut last_space_at = 0u64;
    let parent = dest.parent().unwrap_or_else(|| Path::new("."));
    let mut stop_kind = StopKind::User;

    loop {
        let n = tap.drain(&mut buf);
        if n > 0 {
            for &(l, r) in &buf[..n] {
                if writer.write_sample(quantize(l)).is_err()
                    || writer.write_sample(quantize(r)).is_err()
                {
                    let _ = writer.finalize();
                    let _ = std::fs::remove_file(&part);
                    tap.set_active(false);
                    return RecordOutcome::DiskFull {
                        path: dest,
                        frames: tap.frames_written(),
                    };
                }
            }
            let written = tap.frames_written();
            if written.saturating_sub(last_space_at) >= SPACE_CHECK_EVERY_FRAMES {
                last_space_at = written;
                if let Some(free) = available_bytes(parent) {
                    if free.saturating_sub(COPY_RESERVE_BYTES) < 1024 * 1024 {
                        tap.set_active(false);
                        stop_kind = StopKind::Disk;
                    }
                }
            }
        } else if !tap.is_active() && tap.pending_frames() == 0 {
            break;
        } else {
            if tap.overflowed() {
                stop_kind = StopKind::Overflow;
            } else if !tap.is_active() && tap.hit_max_length() {
                stop_kind = StopKind::Max;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    if let Err(e) = writer.finalize() {
        let _ = std::fs::remove_file(&part);
        return RecordOutcome::Err(e.to_string());
    }
    if let Err(e) = std::fs::rename(&part, &dest) {
        let _ = std::fs::remove_file(&part);
        return RecordOutcome::Err(e.to_string());
    }
    let frames = tap.frames_written();
    match stop_kind {
        StopKind::User => RecordOutcome::Ok {
            path: dest,
            frames,
        },
        StopKind::Disk => RecordOutcome::DiskFull {
            path: dest,
            frames,
        },
        StopKind::Overflow => RecordOutcome::Overflow {
            path: dest,
            frames,
        },
        StopKind::Max => RecordOutcome::MaxLength {
            path: dest,
            frames,
        },
    }
}

#[derive(Clone, Copy)]
enum StopKind {
    User,
    Disk,
    Overflow,
    Max,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn push_drain_preserves_stereo() {
        let tap = RecordTap::new();
        tap.prepare(48_000, 60.0);
        tap.set_active(true);
        let left = vec![0.5f32; 128];
        let right = vec![-0.25f32; 128];
        tap.push_channels(&left, &right);
        let mut out = [(0.0f32, 0.0f32); 256];
        let n = tap.drain(&mut out);
        assert_eq!(n, 128);
        for i in 0..n {
            assert!((out[i].0 - 0.5).abs() < 1e-6);
            assert!((out[i].1 + 0.25).abs() < 1e-6);
        }
    }

    #[test]
    fn inactive_push_is_a_no_op() {
        let tap = RecordTap::new();
        tap.prepare(48_000, 60.0);
        tap.push_channels(&[1.0], &[1.0]);
        let mut out = [(0.0f32, 0.0f32); 8];
        assert_eq!(tap.drain(&mut out), 0);
    }

    #[test]
    fn writer_makes_a_stereo_wav() {
        let root = std::env::temp_dir().join(format!(
            "pidi-rec-{}",
            Instant::now().elapsed().as_nanos()
                ^ std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("rec-test.wav");
        let tap = RecordTap::new();
        let mut ctrl = RecordControl::new(Arc::clone(&tap));
        ctrl.start(path.clone(), 48_000, 5.0).unwrap();
        let left: Vec<f32> = (0..4800).map(|i| (i as f32 / 4800.0) * 0.5).collect();
        let right: Vec<f32> = (0..4800).map(|i| -(i as f32 / 4800.0) * 0.5).collect();
        for chunk in left.chunks(256).zip(right.chunks(256)) {
            tap.push_channels(chunk.0, chunk.1);
        }
        ctrl.stop();
        let t0 = Instant::now();
        let outcome = loop {
            if let Some(o) = ctrl.take_outcome() {
                break o;
            }
            assert!(t0.elapsed() < Duration::from_secs(5), "writer stuck");
            std::thread::sleep(Duration::from_millis(5));
        };
        match outcome {
            RecordOutcome::Ok { path: p, frames } => {
                assert_eq!(p, path);
                assert!(frames >= 4800, "frames {frames}");
            }
            other => panic!("unexpected {other:?}"),
        }
        let reader = hound::WavReader::open(&path).unwrap();
        assert_eq!(reader.spec().channels, 2);
        assert_eq!(reader.spec().sample_rate, 48_000);
        assert_eq!(reader.spec().bits_per_sample, 16);
        let samples: Vec<i16> = reader.into_samples::<i16>().map(|s| s.unwrap()).collect();
        assert!(samples.len() >= 4800 * 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn max_length_stops_the_tap() {
        let tap = RecordTap::new();
        tap.prepare(48_000, 0.01); // ~480 frames
        tap.set_active(true);
        let block = vec![0.1f32; 256];
        for _ in 0..8 {
            tap.push_channels(&block, &block);
        }
        assert!(!tap.is_active());
        assert!(tap.frames_pushed() <= 480 + 256);
    }
}
