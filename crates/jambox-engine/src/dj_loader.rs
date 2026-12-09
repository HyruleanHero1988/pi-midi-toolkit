//! DJ deck loading: decode + beat analysis on a worker thread, then a pointer
//! swap into the audio thread. Nothing here runs in the callback.
//!
//! Decks hold their own decoded RAM copy, so this bypasses `TrackRamLoader`
//! (that would keep every track twice). Loading the same file on both decks
//! shares one buffer.

use std::path::Path;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};

use jambox_core::{DjTrack, DJ_DECKS, DJ_SAMPLER_SLOTS, DJ_SAMPLE_MAX_SECS};
use jambox_protocol::{DjDeckInfo, DjInfoReply, DjSampleSlotInfo};
use tracing::{info, warn};

use crate::audio::AudioHealth;
use crate::bus::{ControlSide, DjSampleSwap, DjTrackSwap};

/// Longest track a deck will hold (≈ 330 MB of stereo f32 at 48 kHz).
pub const DJ_MAX_SECS: f32 = 15.0 * 60.0;

struct Job {
    deck: usize,
    path: String,
    seq: u64,
}

struct SampleJob {
    slot: usize,
    path: String,
    seq: u64,
}

/// Control-thread view of both decks + Bank B sampler. Lives in the IPC status cache.
#[derive(Default)]
pub struct DjState {
    jobs: Option<Sender<Job>>,
    sample_jobs: Option<Sender<SampleJob>>,
    gen: u32,
    decks: [DjDeckInfo; DJ_DECKS],
    seq: [u64; DJ_DECKS],
    tracks: [Option<Arc<DjTrack>>; DJ_DECKS],
    next_id: u32,
    samples: [DjSampleSlotInfo; DJ_SAMPLER_SLOTS],
    sample_seq: [u64; DJ_SAMPLER_SLOTS],
    sample_pcm: [Option<Arc<Vec<f32>>>; DJ_SAMPLER_SLOTS],
}

impl DjState {
    pub fn gen(&self) -> u32 {
        self.gen
    }

    pub fn info(&self) -> DjInfoReply {
        DjInfoReply {
            gen: self.gen,
            decks: self.decks.to_vec(),
            samples: self.samples.to_vec(),
        }
    }

    /// Queue a load (or eject on an empty path). Returns an error for the UI.
    pub fn request(
        &mut self,
        control: &mut ControlSide,
        deck: usize,
        path: String,
        title: String,
    ) -> Result<(), String> {
        let deck = deck.min(DJ_DECKS - 1);
        self.seq[deck] += 1;
        self.gen = self.gen.wrapping_add(1);
        if path.is_empty() {
            self.decks[deck] = DjDeckInfo::default();
            let _old = self.tracks[deck].take();
            return self.swap(control, deck, None);
        }
        let Some(jobs) = &self.jobs else {
            return Err("dj loader is not running".into());
        };
        self.decks[deck] = DjDeckInfo {
            path: path.clone(),
            title,
            loading: true,
            ..DjDeckInfo::default()
        };
        jobs.send(Job {
            deck,
            path,
            seq: self.seq[deck],
        })
        .map_err(|_| "dj loader stopped".to_string())
    }

    fn swap(
        &mut self,
        control: &mut ControlSide,
        deck: usize,
        track: Option<Arc<DjTrack>>,
    ) -> Result<(), String> {
        self.next_id = self.next_id.wrapping_add(1);
        if control.send_dj_track(DjTrackSwap {
            deck: deck as u8,
            track,
            id: self.next_id,
        }) {
            Ok(())
        } else {
            Err("dj track ring full".into())
        }
    }

    fn shared_copy(&self, deck: usize, path: &str) -> Option<Arc<DjTrack>> {
        (0..DJ_DECKS)
            .filter(|d| *d != deck && self.decks[*d].path == path && !self.decks[*d].loading)
            .find_map(|d| self.tracks[d].clone())
    }

    /// Queue a Bank B sample load (or eject on an empty path).
    pub fn request_sample(
        &mut self,
        control: &mut ControlSide,
        slot: usize,
        path: String,
        title: String,
    ) -> Result<(), String> {
        let slot = slot.min(DJ_SAMPLER_SLOTS - 1);
        self.sample_seq[slot] += 1;
        self.gen = self.gen.wrapping_add(1);
        if path.is_empty() {
            self.samples[slot] = DjSampleSlotInfo::default();
            let _old = self.sample_pcm[slot].take();
            return self.swap_sample(control, slot, None);
        }
        let Some(jobs) = &self.sample_jobs else {
            return Err("dj sample loader is not running".into());
        };
        self.samples[slot] = DjSampleSlotInfo {
            path: path.clone(),
            title,
            loading: true,
            ..DjSampleSlotInfo::default()
        };
        jobs.send(SampleJob {
            slot,
            path,
            seq: self.sample_seq[slot],
        })
        .map_err(|_| "dj sample loader stopped".to_string())
    }

    fn swap_sample(
        &mut self,
        control: &mut ControlSide,
        slot: usize,
        pcm: Option<Arc<Vec<f32>>>,
    ) -> Result<(), String> {
        if control.send_dj_sample(DjSampleSwap {
            slot: slot as u8,
            pcm,
        }) {
            Ok(())
        } else {
            Err("dj sample ring full".into())
        }
    }

    fn shared_sample(&self, slot: usize, path: &str) -> Option<Arc<Vec<f32>>> {
        (0..DJ_SAMPLER_SLOTS)
            .filter(|s| *s != slot && self.samples[*s].path == path && !self.samples[*s].loading)
            .find_map(|s| self.sample_pcm[s].clone())
    }

    fn finish_sample(
        &mut self,
        control: &mut ControlSide,
        job: &SampleJob,
        result: Result<Arc<Vec<f32>>, String>,
    ) -> Option<Arc<Vec<f32>>> {
        if self.sample_seq[job.slot] != job.seq {
            return None;
        }
        self.gen = self.gen.wrapping_add(1);
        let info = &mut self.samples[job.slot];
        info.loading = false;
        let pcm = match result {
            Ok(pcm) => pcm,
            Err(message) => {
                warn!(slot = job.slot, path = %job.path, %message, "dj: sample load failed");
                info.error = message;
                return None;
            }
        };
        info!(
            slot = job.slot,
            path = %job.path,
            frames = pcm.len() / 2,
            "dj: sample loaded"
        );
        if let Err(message) = self.swap_sample(control, job.slot, Some(Arc::clone(&pcm))) {
            self.samples[job.slot].error = message;
            return Some(pcm);
        }
        self.sample_pcm[job.slot].replace(pcm)
    }

    /// Finish a job. Returns the track this deck dropped so the caller can free
    /// it after releasing the lock.
    fn finish(
        &mut self,
        control: &mut ControlSide,
        job: &Job,
        result: Result<Arc<DjTrack>, String>,
    ) -> Option<Arc<DjTrack>> {
        if self.seq[job.deck] != job.seq {
            return None;
        }
        self.gen = self.gen.wrapping_add(1);
        let info = &mut self.decks[job.deck];
        info.loading = false;
        let track = match result {
            Ok(track) => track,
            Err(message) => {
                warn!(deck = job.deck, path = %job.path, %message, "dj: load failed");
                info.error = message;
                return None;
            }
        };
        info.bpm = track.grid.map(|g| g.bpm as f32).unwrap_or(0.0);
        info.duration_sec = track.duration_secs() as f32;
        info.overview = track.overview.clone();
        info!(
            deck = job.deck,
            path = %job.path,
            bpm = info.bpm,
            secs = info.duration_sec,
            "dj: deck loaded"
        );
        if let Err(message) = self.swap(control, job.deck, Some(Arc::clone(&track))) {
            self.decks[job.deck].error = message;
            return Some(track);
        }
        self.tracks[job.deck].replace(track)
    }
}

/// Start the deck and sampler workers. They share the control mutex only to
/// publish results.
pub fn spawn<C: Send + 'static>(
    shared: Arc<Mutex<(ControlSide, C)>>,
    state: impl Fn(&mut C) -> &mut DjState + Send + Sync + 'static,
    health: Arc<AudioHealth>,
) {
    let state = Arc::new(state);
    let (tx, rx) = mpsc::channel::<Job>();
    let (sample_tx, sample_rx) = mpsc::channel::<SampleJob>();
    {
        let mut guard = shared.lock().unwrap_or_else(|p| p.into_inner());
        let dj = state(&mut guard.1);
        dj.jobs = Some(tx);
        dj.sample_jobs = Some(sample_tx);
    }
    let deck_shared = Arc::clone(&shared);
    let deck_state = Arc::clone(&state);
    let deck_health = Arc::clone(&health);
    let spawned = std::thread::Builder::new()
        .name("dj-loader".into())
        .spawn(move || {
            while let Ok(mut job) = rx.recv() {
                // Only the newest request per deck matters.
                while let Ok(next) = rx.try_recv() {
                    if next.deck == job.deck {
                        job = next;
                    } else {
                        run_job(&deck_shared, deck_state.as_ref(), &deck_health, job);
                        job = next;
                    }
                }
                run_job(&deck_shared, deck_state.as_ref(), &deck_health, job);
            }
        });
    if let Err(err) = spawned {
        warn!(%err, "dj: loader thread failed to start");
    }

    let sample_shared = Arc::clone(&shared);
    let sample_state = Arc::clone(&state);
    let sample_health = Arc::clone(&health);
    let spawned = std::thread::Builder::new()
        .name("dj-sample-loader".into())
        .spawn(move || {
            while let Ok(mut job) = sample_rx.recv() {
                while let Ok(next) = sample_rx.try_recv() {
                    if next.slot == job.slot {
                        job = next;
                    } else {
                        run_sample_job(&sample_shared, sample_state.as_ref(), &sample_health, job);
                        job = next;
                    }
                }
                run_sample_job(&sample_shared, sample_state.as_ref(), &sample_health, job);
            }
        });
    if let Err(err) = spawned {
        warn!(%err, "dj: sample loader thread failed to start");
    }
}

fn run_job<C>(
    shared: &Mutex<(ControlSide, C)>,
    state: &impl Fn(&mut C) -> &mut DjState,
    health: &AudioHealth,
    job: Job,
) {
    let reused = {
        let mut guard = shared.lock().unwrap_or_else(|p| p.into_inner());
        let dj = state(&mut guard.1);
        if dj.seq[job.deck] != job.seq {
            return;
        }
        dj.shared_copy(job.deck, &job.path)
    };
    let result = match reused {
        Some(track) => Ok(track),
        None => load(&job.path, health),
    };
    let dropped = {
        let mut guard = shared.lock().unwrap_or_else(|p| p.into_inner());
        let (control, cache) = &mut *guard;
        state(cache).finish(control, &job, result)
    };
    drop(dropped);
}

fn load(path: &str, health: &AudioHealth) -> Result<Arc<DjTrack>, String> {
    // Decode at the DAC rate so playback needs no resampling at unity tempo.
    let rate = match health.output_sample_rate() {
        0 => pidi_tracks::ENGINE_SAMPLE_RATE,
        r => r,
    };
    let started = std::time::Instant::now();
    let decoded = pidi_tracks::decode_to_pcm_limited(Path::new(path), rate, Some(DJ_MAX_SECS))?;
    if decoded.samples.len() < 2 {
        return Err("track is empty".into());
    }
    let decode_ms = started.elapsed().as_millis();
    let track = DjTrack::new(decoded.samples, 2, decoded.sample_rate);
    info!(
        decode_ms,
        analyze_ms = started.elapsed().as_millis() - decode_ms,
        "dj: decoded"
    );
    Ok(Arc::new(track))
}

fn run_sample_job<C>(
    shared: &Mutex<(ControlSide, C)>,
    state: &impl Fn(&mut C) -> &mut DjState,
    health: &AudioHealth,
    job: SampleJob,
) {
    let reused = {
        let mut guard = shared.lock().unwrap_or_else(|p| p.into_inner());
        let dj = state(&mut guard.1);
        if dj.sample_seq[job.slot] != job.seq {
            return;
        }
        dj.shared_sample(job.slot, &job.path)
    };
    let result = match reused {
        Some(pcm) => Ok(pcm),
        None => load_sample(&job.path, health),
    };
    let rate = match health.output_sample_rate() {
        0 => pidi_tracks::ENGINE_SAMPLE_RATE,
        r => r,
    };
    let dropped = {
        let mut guard = shared.lock().unwrap_or_else(|p| p.into_inner());
        let (control, cache) = &mut *guard;
        let dj = state(cache);
        if let Ok(ref pcm) = result {
            if dj.sample_seq[job.slot] == job.seq {
                dj.samples[job.slot].duration_sec =
                    (pcm.len() as f32 / 2.0) / rate.max(1) as f32;
            }
        }
        dj.finish_sample(control, &job, result)
    };
    drop(dropped);
}

fn load_sample(path: &str, health: &AudioHealth) -> Result<Arc<Vec<f32>>, String> {
    let rate = match health.output_sample_rate() {
        0 => pidi_tracks::ENGINE_SAMPLE_RATE,
        r => r,
    };
    let started = std::time::Instant::now();
    let decoded =
        pidi_tracks::decode_to_pcm_limited(Path::new(path), rate, Some(DJ_SAMPLE_MAX_SECS))?;
    if decoded.samples.len() < 2 {
        return Err("sample is empty".into());
    }
    info!(
        decode_ms = started.elapsed().as_millis(),
        frames = decoded.samples.len() / 2,
        "dj: sample decoded"
    );
    Ok(Arc::new(decoded.samples))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus;

    fn track() -> Arc<DjTrack> {
        Arc::new(DjTrack::with_grid(vec![0.1; 4800], 48_000, None))
    }

    #[test]
    fn a_finished_load_swaps_into_audio_and_bumps_info() {
        let (mut control, _midi_in, _midi_out, mut audio) = bus::channel();
        let (tx, _rx) = mpsc::channel();
        let mut dj = DjState {
            jobs: Some(tx),
            ..DjState::default()
        };
        dj.request(&mut control, 1, "/music/a.mp3".into(), "A".into())
            .unwrap();
        assert!(dj.info().decks[1].loading);
        let gen = dj.gen();
        let job = Job {
            deck: 1,
            path: "/music/a.mp3".into(),
            seq: dj.seq[1],
        };
        assert!(dj.finish(&mut control, &job, Ok(track())).is_none());
        let info = dj.info();
        assert!(info.gen != gen && !info.decks[1].loading);
        assert_eq!(info.decks[1].title, "A");
        assert_eq!(info.decks[1].overview.len(), jambox_core::DJ_OVERVIEW_BINS);
        let swap = audio.dj_tracks.pop().unwrap();
        assert_eq!(swap.deck, 1);
        assert!(swap.track.is_some());
    }

    #[test]
    fn a_stale_load_is_discarded() {
        let (mut control, _midi_in, _midi_out, mut audio) = bus::channel();
        let (tx, _rx) = mpsc::channel();
        let mut dj = DjState {
            jobs: Some(tx),
            ..DjState::default()
        };
        dj.request(&mut control, 0, "/a.mp3".into(), String::new())
            .unwrap();
        let stale = Job {
            deck: 0,
            path: "/a.mp3".into(),
            seq: dj.seq[0],
        };
        dj.request(&mut control, 0, "/b.mp3".into(), String::new())
            .unwrap();
        dj.finish(&mut control, &stale, Ok(track()));
        assert!(audio.dj_tracks.pop().is_err());
        assert!(dj.info().decks[0].loading);
    }

    #[test]
    fn the_same_file_on_both_decks_shares_one_buffer() {
        let (mut control, _midi_in, _midi_out, _audio) = bus::channel();
        let (tx, _rx) = mpsc::channel();
        let mut dj = DjState {
            jobs: Some(tx),
            ..DjState::default()
        };
        dj.request(&mut control, 0, "/a.mp3".into(), String::new())
            .unwrap();
        let job = Job {
            deck: 0,
            path: "/a.mp3".into(),
            seq: dj.seq[0],
        };
        let t = track();
        dj.finish(&mut control, &job, Ok(Arc::clone(&t)));
        dj.request(&mut control, 1, "/a.mp3".into(), String::new())
            .unwrap();
        let shared = dj.shared_copy(1, "/a.mp3").unwrap();
        assert!(Arc::ptr_eq(&shared, &t));
    }

    #[test]
    fn an_empty_path_ejects() {
        let (mut control, _midi_in, _midi_out, mut audio) = bus::channel();
        let mut dj = DjState::default();
        dj.request(&mut control, 0, String::new(), String::new())
            .unwrap();
        let swap = audio.dj_tracks.pop().unwrap();
        assert!(swap.track.is_none());
    }

    /// Kicks at `bpm` over a sustained chord, analysed through `DjTrack::new`
    /// exactly like a decoded file.
    fn analysed(bpm: f64) -> Arc<DjTrack> {
        use std::f64::consts::TAU;
        let sr = 48_000usize;
        let frames = sr * 30;
        let period = 60.0 * sr as f64 / bpm;
        let mut pcm = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let t = i as f64 / sr as f64;
            let since = (i as f64 % period) / sr as f64;
            let kick = (TAU * 60.0 * since).sin() * (-since * 12.0).exp() * 0.6;
            let chord = ((TAU * 220.0 * t).sin() + (TAU * 277.2 * t).sin()) * 0.1;
            let v = (kick + chord) as f32;
            pcm.push(v);
            pcm.push(v);
        }
        Arc::new(DjTrack::new(pcm, 2, sr as u32))
    }

    #[test]
    fn each_deck_reports_its_own_analysed_bpm() {
        let (mut control, _midi_in, _midi_out, _audio) = bus::channel();
        let (tx, _rx) = mpsc::channel();
        let mut dj = DjState {
            jobs: Some(tx),
            ..DjState::default()
        };
        for (deck, bpm) in [(0usize, 120.0), (1, 107.0)] {
            let path = format!("/music/{deck}.mp3");
            dj.request(&mut control, deck, path.clone(), String::new())
                .unwrap();
            assert_eq!(dj.info().decks[deck].bpm, 0.0, "no number before analysis");
            let job = Job {
                deck,
                path,
                seq: dj.seq[deck],
            };
            dj.finish(&mut control, &job, Ok(analysed(bpm)));
        }
        let info = dj.info();
        assert!(
            (info.decks[0].bpm - 120.0).abs() <= 1.0,
            "{}",
            info.decks[0].bpm
        );
        assert!(
            (info.decks[1].bpm - 107.0).abs() <= 1.0,
            "{}",
            info.decks[1].bpm
        );
    }

    #[test]
    fn a_failed_load_reports_the_error() {
        let (mut control, _midi_in, _midi_out, _audio) = bus::channel();
        let (tx, _rx) = mpsc::channel();
        let mut dj = DjState {
            jobs: Some(tx),
            ..DjState::default()
        };
        dj.request(&mut control, 0, "/a.mp3".into(), String::new())
            .unwrap();
        let job = Job {
            deck: 0,
            path: "/a.mp3".into(),
            seq: dj.seq[0],
        };
        dj.finish(&mut control, &job, Err("bad file".into()));
        let info = dj.info();
        assert_eq!(info.decks[0].error, "bad file");
        assert!(!info.decks[0].loading);
    }
}
