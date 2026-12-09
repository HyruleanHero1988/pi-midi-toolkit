//! Lock-free plumbing between the audio thread and everything else.
//!
//! Behringer KICK lesson: UI and MIDI changes cross into the audio callback only
//! through SPSC rings (`rtrb`) / atomics — never mutexes.
//!
//! Rules this module exists to enforce:
//!
//! * The audio thread never locks, allocates, frees, or does I/O.
//! * Clips are allocated on the control thread and *freed* there too — the audio
//!   thread only swaps a pointer and hands the old one back through `garbage`.
//! * MIDI out is queued, not written, from the callback; a sender thread does the
//!   syscall.
//! * Continuous XY uses [`LatestMailbox`], not the reliable command ring.
//!
//! # Audio-callback audit (locks / alloc / log)
//!
//! | Path | Mechanism | Notes |
//! |------|-----------|-------|
//! | UI commands / socket MIDI | `ControlSide.commands` → `rtrb` | Single producer: IPC thread |
//! | Hardware MIDI | `MidiInSide.commands` → `rtrb` | Producer fan-in: midir ports share a Mutex **off** the audio thread |
//! | Clip / DJ / preview swaps | dedicated `rtrb` rings | Heap lives on control; audio swaps pointers |
//! | Touch XY moves | [`LatestMailbox`] atomics | Reliable edges still use the command ring |
//! | Status / xruns | `rtrb` status | Dropped when full (lossy OK) |
//! | Mic capture | [`crate::capture::CaptureRing`] atomics | Separate input callback writes; output drains |
//! | Scope tap | atomics | Control thread builds the picture |
//! | Device name strings on [`crate::audio::AudioHealth`] | `Mutex<String>` | Supervisor / Settings only — **never** from the callback |
//!
//! Soft-RT clocks (`Instant` / `now_ms`) in the callback are intentional for
//! xrun and stall detection (vdso `clock_gettime` on Linux).

use std::sync::Arc;

use jambox_core::{Clip, Command, DjTrack, EngineStatus, LaunchMode};
use midi_core::MidiEvent;
use rtrb::{Consumer, Producer, RingBuffer};

use crate::mailbox::LatestMailbox;

/// Commands queued between two audio blocks.
const COMMAND_CAPACITY: usize = 1024;
/// Clip swaps in flight.
const CLIP_CAPACITY: usize = 64;
/// Library / deck PCM previews.
const PREVIEW_CAPACITY: usize = 4;
/// DJ deck swaps in flight, and replaced tracks coming back to be freed.
const DJ_TRACK_CAPACITY: usize = 8;
/// Status snapshots (the reader keeps the newest).
const STATUS_CAPACITY: usize = 8;
/// MIDI events waiting for the sender thread.
const MIDI_OUT_CAPACITY: usize = 1024;

/// A clip handed to the audio thread, or `None` to clear the slot.
/// PCM handed to the audio thread for Library preview playback.
#[derive(Debug, Clone)]
pub enum PreviewUpdate {
    Play(Arc<Vec<f32>>),
    Stop,
}

/// A decoded DJ track for one deck, or `None` to eject. Freed off the audio
/// thread: the replaced track comes back through `dj_garbage`.
pub struct DjTrackSwap {
    pub deck: u8,
    pub track: Option<Arc<DjTrack>>,
    pub id: u32,
}

pub struct ClipUpdate {
    pub slot: u8,
    pub clip: Option<Box<Clip>>,
    pub mode: Option<LaunchMode>,
    /// Baked brightness for this take. `None` leaves the slot's tone alone
    /// (clear still resets to open).
    pub tone: Option<f32>,
    /// Morph + voice FX snapshot. `None` leaves the slot's voice alone.
    pub voice: Option<jambox_core::ClipVoice>,
}

/// Musical snapshot plus the host callback counters (not DSP state).
#[derive(Debug, Clone, Copy, Default)]
pub struct StatusPacket {
    pub engine: EngineStatus,
    pub callback_frames: u32,
    pub callback_micros: u32,
    pub callback_peak_micros: u32,
    pub xruns: u64,
}

/// Producer half held by the control (IPC) thread.
pub struct ControlSide {
    pub commands: Producer<Command>,
    pub clips: Producer<ClipUpdate>,
    pub previews: Producer<PreviewUpdate>,
    pub dj_tracks: Producer<DjTrackSwap>,
    pub status: Consumer<StatusPacket>,
    pub garbage: Consumer<Box<Clip>>,
    pub dj_garbage: Consumer<Arc<DjTrack>>,
    pub latest: Arc<LatestMailbox>,
}

impl ControlSide {
    /// Queue a command. Returns false when the ring is full (UI is spamming).
    pub fn send(&mut self, command: Command) -> bool {
        self.commands.push(command).is_ok()
    }

    pub fn send_clip(&mut self, update: ClipUpdate) -> bool {
        self.clips.push(update).is_ok()
    }

    pub fn send_preview(&mut self, update: PreviewUpdate) -> bool {
        self.previews.push(update).is_ok()
    }

    pub fn send_dj_track(&mut self, swap: DjTrackSwap) -> bool {
        self.dj_tracks.push(swap).is_ok()
    }

    /// Newest status the audio thread published, if any.
    pub fn latest_status(&mut self) -> Option<StatusPacket> {
        let mut latest = None;
        while let Ok(status) = self.status.pop() {
            latest = Some(status);
        }
        latest
    }

    /// Drop clips the audio thread replaced. Frees happen here, not in audio.
    pub fn collect_garbage(&mut self) {
        while self.garbage.pop().is_ok() {}
        while self.dj_garbage.pop().is_ok() {}
    }
}

/// Producer half held by the hardware MIDI input path.
///
/// `rtrb::Producer` is single-producer, so multiple midir port callbacks share
/// this behind a `Mutex` in `midi::spawn_input`. That lock is never taken from
/// the audio callback. UI / socket MIDI uses [`ControlSide`] instead.
pub struct MidiInSide {
    pub commands: Producer<Command>,
}

impl MidiInSide {
    pub fn send(&mut self, command: Command) -> bool {
        self.commands.push(command).is_ok()
    }
}

/// Consumer half held by the MIDI output thread.
pub struct MidiOutSide {
    pub events: Consumer<MidiEvent>,
}

/// Everything the audio callback owns.
pub struct AudioSide {
    pub control_commands: Consumer<Command>,
    pub midi_commands: Consumer<Command>,
    pub clips: Consumer<ClipUpdate>,
    pub previews: Consumer<PreviewUpdate>,
    pub dj_tracks: Consumer<DjTrackSwap>,
    pub status: Producer<StatusPacket>,
    pub garbage: Producer<Box<Clip>>,
    pub dj_garbage: Producer<Arc<DjTrack>>,
    pub midi_out: Producer<MidiEvent>,
    pub latest: Arc<LatestMailbox>,
}

/// Build every ring and split it into thread-owned halves.
pub fn channel() -> (ControlSide, MidiInSide, MidiOutSide, AudioSide) {
    let (control_tx, control_rx) = RingBuffer::<Command>::new(COMMAND_CAPACITY);
    let (midi_tx, midi_rx) = RingBuffer::<Command>::new(COMMAND_CAPACITY);
    let (clip_tx, clip_rx) = RingBuffer::<ClipUpdate>::new(CLIP_CAPACITY);
    let (preview_tx, preview_rx) = RingBuffer::<PreviewUpdate>::new(PREVIEW_CAPACITY);
    let (dj_track_tx, dj_track_rx) = RingBuffer::<DjTrackSwap>::new(DJ_TRACK_CAPACITY);
    let (dj_garbage_tx, dj_garbage_rx) = RingBuffer::<Arc<DjTrack>>::new(DJ_TRACK_CAPACITY);
    let (status_tx, status_rx) = RingBuffer::<StatusPacket>::new(STATUS_CAPACITY);
    let (garbage_tx, garbage_rx) = RingBuffer::<Box<Clip>>::new(CLIP_CAPACITY);
    let (midi_out_tx, midi_out_rx) = RingBuffer::<MidiEvent>::new(MIDI_OUT_CAPACITY);
    let latest = Arc::new(LatestMailbox::new());

    (
        ControlSide {
            commands: control_tx,
            clips: clip_tx,
            previews: preview_tx,
            dj_tracks: dj_track_tx,
            status: status_rx,
            garbage: garbage_rx,
            dj_garbage: dj_garbage_rx,
            latest: Arc::clone(&latest),
        },
        MidiInSide { commands: midi_tx },
        MidiOutSide {
            events: midi_out_rx,
        },
        AudioSide {
            control_commands: control_rx,
            midi_commands: midi_rx,
            clips: clip_rx,
            previews: preview_rx,
            dj_tracks: dj_track_rx,
            status: status_tx,
            garbage: garbage_tx,
            dj_garbage: dj_garbage_tx,
            midi_out: midi_out_tx,
            latest,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use jambox_core::{ClipEvent, ClipEventKind};

    #[test]
    fn commands_cross_the_ring_in_order() {
        let (mut control, _midi_in, _midi_out, mut audio) = channel();
        assert!(control.send(Command::AllNotesOff));
        assert!(control.send(Command::Panic));
        assert_eq!(audio.control_commands.pop().unwrap(), Command::AllNotesOff);
        assert_eq!(audio.control_commands.pop().unwrap(), Command::Panic);
        assert!(audio.control_commands.pop().is_err());
    }

    #[test]
    fn ui_and_hardware_midi_use_separate_spsc_rings() {
        let (mut control, mut midi_in, _midi_out, mut audio) = channel();
        assert!(control.send(Command::AllNotesOff));
        assert!(midi_in.send(Command::Panic));
        // Audio drains hardware MIDI before UI so a played note is never behind
        // a knob move — see `audio::drain`.
        assert_eq!(audio.midi_commands.pop().unwrap(), Command::Panic);
        assert_eq!(audio.control_commands.pop().unwrap(), Command::AllNotesOff);
    }

    #[test]
    fn midi_and_control_use_separate_rings() {
        let (mut control, mut midi_in, _midi_out, mut audio) = channel();
        control.send(Command::Panic);
        midi_in.send(Command::AllNotesOff);
        assert_eq!(audio.control_commands.pop().unwrap(), Command::Panic);
        assert_eq!(audio.midi_commands.pop().unwrap(), Command::AllNotesOff);
    }

    #[test]
    fn a_full_ring_reports_instead_of_blocking() {
        let (mut control, _midi_in, _midi_out, _audio) = channel();
        let mut accepted = 0;
        for _ in 0..(COMMAND_CAPACITY + 64) {
            if control.send(Command::Panic) {
                accepted += 1;
            }
        }
        assert!(accepted <= COMMAND_CAPACITY);
        assert!(!control.send(Command::Panic), "full ring must refuse");
    }

    #[test]
    fn replaced_clips_are_freed_on_the_control_thread() {
        let (mut control, _midi_in, _midi_out, mut audio) = channel();
        let clip = Box::new(Clip::new(
            vec![ClipEvent {
                tick: 0,
                kind: ClipEventKind::NoteOn {
                    channel: 0,
                    note: 60,
                    velocity: 100,
                },
            }],
            960,
        ));
        control.send_clip(ClipUpdate {
            slot: 0,
            clip: Some(clip),
            mode: None,
            tone: None,
            voice: None,
        });
        let update = audio.clips.pop().unwrap();
        audio.garbage.push(update.clip.unwrap()).unwrap();
        control.collect_garbage();
    }

    #[test]
    fn replaced_dj_tracks_come_back_to_the_control_thread() {
        let (mut control, _midi_in, _midi_out, mut audio) = channel();
        let track = Arc::new(DjTrack::with_grid(vec![0.0; 64], 48_000, None));
        assert!(control.send_dj_track(DjTrackSwap {
            deck: 0,
            track: Some(Arc::clone(&track)),
            id: 1,
        }));
        let swap = audio.dj_tracks.pop().unwrap();
        audio.dj_garbage.push(swap.track.unwrap()).unwrap();
        assert_eq!(Arc::strong_count(&track), 2);
        control.collect_garbage();
        assert_eq!(Arc::strong_count(&track), 1);
    }

    #[test]
    fn status_reader_keeps_only_the_newest() {
        let (mut control, _midi_in, _midi_out, mut audio) = channel();
        for position in 0..3u64 {
            audio
                .status
                .push(StatusPacket {
                    engine: EngineStatus {
                        position,
                        ..Default::default()
                    },
                    ..Default::default()
                })
                .unwrap();
        }
        assert_eq!(control.latest_status().unwrap().engine.position, 2);
        assert!(control.latest_status().is_none());
    }
}
