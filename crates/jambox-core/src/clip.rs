//! Phrase clips on a sample-accurate clock.
//!
//! Clip events are stored in musical ticks and resolved to an **absolute frame**
//! every block. Nothing here reads a wall clock, so a busy UI thread cannot make a
//! loop late: the worst a stalled UI can do is delay a *launch request*, never the
//! timing of notes already playing.

use crate::fx::FxParams;
use crate::transport::{Quantize, Transport, PPQ};

/// Delay odd sixteenth-note ticks by `amount` percent of one sixteenth.
///
/// `0` leaves timing unchanged. `100` pushes each off-16th all the way to the
/// next even sixteenth (full shuffle). Even sixteenths never move.
pub fn swing_tick(tick: u32, amount: u8) -> u32 {
    if amount == 0 {
        return tick;
    }
    let sixteenth = PPQ / 4;
    if sixteenth == 0 {
        return tick;
    }
    let cell = tick / sixteenth;
    if cell % 2 == 1 {
        let delay = (sixteenth as u64 * amount as u64) / 100;
        tick.saturating_add(delay as u32)
    } else {
        tick
    }
}

/// Phrase pads 0..15, SEQ clip on [`SEQ_CLIP_SLOT`], then SEQ mix buses.
pub const MAX_CLIPS: usize = 19;
/// Dedicated engine slot so SEQ does not overwrite phrase pad B8.
/// This slot holds the looping clip. MIX routes its notes by family:
/// keys stay here, drums use [`SEQ_DRUM_MIX_SLOT`], Kaoss uses [`SEQ_KAOSS_MIX_SLOT`].
pub const SEQ_CLIP_SLOT: u8 = 16;
/// Gain-only bus for SEQ / song drum hits (channel 10).
pub const SEQ_DRUM_MIX_SLOT: u8 = 17;
/// Gain-only bus for SEQ Kaoss gesture playback.
pub const SEQ_KAOSS_MIX_SLOT: u8 = 18;
/// Notes one clip may hold open at once (for clean stop / note-off flush).
const MAX_SLOT_NOTES: usize = 24;
/// Kaoss contacts one clip may hold open (matches `MAX_TOUCH_VOICES`).
const MAX_SLOT_TOUCHES: usize = 5;
/// Most releases [`Sequencer::release_held`] can emit for one slot.
pub const MAX_SLOT_RELEASES: usize = MAX_SLOT_NOTES + MAX_SLOT_TOUCHES;

/// What a clip event does. Kept `Copy` so scheduling never allocates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipEventKind {
    NoteOn { channel: u8, note: u8, velocity: u8 },
    NoteOff { channel: u8, note: u8 },
    /// Replay a Kaoss contact through the touch mapper (not a MIDI note).
    TouchDown { owner: u8, x: u16, y: u16, mode: u8 },
    TouchMove { owner: u8, x: u16, y: u16 },
    TouchUp { owner: u8 },
}

/// One recorded event at a musical offset from the clip start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipEvent {
    pub tick: u32,
    pub kind: ClipEventKind,
}

/// A recorded phrase. Events must be sorted by tick.
#[derive(Debug, Clone, Default)]
pub struct Clip {
    events: Vec<ClipEvent>,
    length_ticks: u32,
}

impl Clip {
    /// Build a clip, sorting events and clamping the loop length to the content.
    pub fn new(mut events: Vec<ClipEvent>, length_ticks: u32) -> Self {
        events.sort_by_key(|e| e.tick);
        let last = events.last().map(|e| e.tick).unwrap_or(0);
        Self {
            events,
            length_ticks: length_ticks.max(last).max(1),
        }
    }

    pub fn events(&self) -> &[ClipEvent] {
        &self.events
    }

    pub fn length_ticks(&self) -> u32 {
        self.length_ticks
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }
}

/// One-shot plays to the end; loop repeats until stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchMode {
    OneShot,
    Loop,
}

/// Voice + insert FX captured when a take was written.
///
/// Locked clips play this snapshot and ignore live morph, voice FX, and FM.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipVoice {
    pub locked: bool,
    /// Melody events in this clip use the FM engine, not the wavetable path.
    pub fm: bool,
    pub morph_a: u16,
    pub morph_b: u16,
    pub morph: f32,
    pub tone: f32,
    pub drive: f32,
    pub delay_mix: f32,
    pub reverb_mix: f32,
    pub flanger_mix: f32,
    pub chorus_mix: f32,
    pub phaser_mix: f32,
    /// DRIFT slider (0..1, center 0.5) captured with the take.
    /// `None` follows the live slider (older pads).
    pub release_drift: Option<f32>,
}

impl Default for ClipVoice {
    fn default() -> Self {
        Self {
            locked: false,
            fm: false,
            morph_a: 0,
            morph_b: 1,
            morph: 0.5,
            tone: 1.0,
            drive: 0.0,
            delay_mix: 0.0,
            reverb_mix: 0.0,
            flanger_mix: 0.0,
            chorus_mix: 0.0,
            phaser_mix: 0.0,
            release_drift: None,
        }
    }
}

impl ClipVoice {
    pub fn from_tone(tone: f32) -> Self {
        Self {
            tone: tone.clamp(0.0, 1.0),
            ..Self::default()
        }
    }

    pub fn fx_params(self) -> FxParams {
        let mut params = FxParams::default();
        params.drive = self.drive.clamp(0.0, 1.0);
        params.delay_mix = self.delay_mix.clamp(0.0, 1.0);
        params.reverb_mix = self.reverb_mix.clamp(0.0, 1.0);
        params.flanger_mix = self.flanger_mix.clamp(0.0, 1.0);
        params.chorus_mix = self.chorus_mix.clamp(0.0, 1.0);
        params.phaser_mix = self.phaser_mix.clamp(0.0, 1.0);
        params
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SlotState {
    Idle,
    /// Waiting for a quantize boundary.
    Queued {
        at: u64,
    },
    Playing {
        origin: u64,
        next_index: usize,
    },
    /// Playing but will stop at a boundary.
    Stopping {
        origin: u64,
        next_index: usize,
        at: u64,
    },
}

/// A phrase pad: the clip plus its playback state.
pub struct ClipSlot {
    clip: Option<Box<Clip>>,
    state: SlotState,
    mode: LaunchMode,
    /// Morph / tone / voice FX captured with the take.
    voice: ClipVoice,
    held: [(u8, u8); MAX_SLOT_NOTES],
    held_len: usize,
    held_touch: [u8; MAX_SLOT_TOUCHES],
    held_touch_len: usize,
}

impl Default for ClipSlot {
    fn default() -> Self {
        Self {
            clip: None,
            state: SlotState::Idle,
            mode: LaunchMode::Loop,
            voice: ClipVoice::default(),
            held: [(0, 0); MAX_SLOT_NOTES],
            held_len: 0,
            held_touch: [0; MAX_SLOT_TOUCHES],
            held_touch_len: 0,
        }
    }
}

impl ClipSlot {
    pub fn set_clip(&mut self, clip: Option<Clip>) {
        self.clip = clip.map(Box::new);
        self.state = SlotState::Idle;
        self.held_len = 0;
        self.held_touch_len = 0;
    }

    /// Swap a pre-boxed clip. The audio thread must use this so the previous
    /// allocation is returned, not dropped, inside the callback.
    pub fn swap_boxed(&mut self, clip: Option<Box<Clip>>) -> Option<Box<Clip>> {
        let previous = self.clip.take();
        self.clip = clip;
        self.state = SlotState::Idle;
        self.held_len = 0;
        self.held_touch_len = 0;
        previous
    }

    /// Move the clip out so its allocation can be freed off the audio thread.
    pub fn take_clip(&mut self) -> Option<Clip> {
        self.state = SlotState::Idle;
        self.held_len = 0;
        self.held_touch_len = 0;
        self.clip.take().map(|b| *b)
    }

    pub fn clip(&self) -> Option<&Clip> {
        self.clip.as_deref()
    }

    pub fn mode(&self) -> LaunchMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: LaunchMode) {
        self.mode = mode;
    }

    /// Release drift this pad plays with. Only a LOCKED pad pins its recorded
    /// drift; a FOLLOW pad tracks the live DRIFT slider like live keys do.
    pub fn playback_drift(&self) -> Option<f32> {
        if self.voice.locked {
            self.voice.release_drift
        } else {
            None
        }
    }

    pub fn playback_tone(&self) -> f32 {
        self.voice.tone
    }

    pub fn set_playback_tone(&mut self, tone: f32) {
        self.voice.tone = tone.clamp(0.0, 1.0);
    }

    pub fn voice(&self) -> ClipVoice {
        self.voice
    }

    pub fn set_voice(&mut self, voice: ClipVoice) {
        self.voice = ClipVoice {
            morph: voice.morph.clamp(0.0, 1.0),
            tone: voice.tone.clamp(0.0, 1.0),
            drive: voice.drive.clamp(0.0, 1.0),
            delay_mix: voice.delay_mix.clamp(0.0, 1.0),
            reverb_mix: voice.reverb_mix.clamp(0.0, 1.0),
            flanger_mix: voice.flanger_mix.clamp(0.0, 1.0),
            release_drift: voice.release_drift.map(|v| v.clamp(0.0, 1.0)),
            ..voice
        };
    }

    pub fn is_active(&self) -> bool {
        !matches!(self.state, SlotState::Idle)
    }

    pub fn is_playing(&self) -> bool {
        matches!(
            self.state,
            SlotState::Playing { .. } | SlotState::Stopping { .. }
        )
    }

    fn track_note(&mut self, kind: ClipEventKind) {
        match kind {
            ClipEventKind::NoteOn { channel, note, .. } => {
                if self.held_len < MAX_SLOT_NOTES
                    && !self.held[..self.held_len].contains(&(channel, note))
                {
                    self.held[self.held_len] = (channel, note);
                    self.held_len += 1;
                }
            }
            ClipEventKind::NoteOff { channel, note } => {
                if let Some(pos) = self.held[..self.held_len]
                    .iter()
                    .position(|h| *h == (channel, note))
                {
                    self.held.swap(pos, self.held_len - 1);
                    self.held_len -= 1;
                }
            }
            ClipEventKind::TouchDown { owner, .. } => {
                if self.held_touch_len < MAX_SLOT_TOUCHES
                    && !self.held_touch[..self.held_touch_len].contains(&owner)
                {
                    self.held_touch[self.held_touch_len] = owner;
                    self.held_touch_len += 1;
                }
            }
            ClipEventKind::TouchMove { .. } => {}
            ClipEventKind::TouchUp { owner } => {
                if let Some(pos) = self.held_touch[..self.held_touch_len]
                    .iter()
                    .position(|h| *h == owner)
                {
                    self.held_touch.swap(pos, self.held_touch_len - 1);
                    self.held_touch_len -= 1;
                }
            }
        }
    }
}

/// An event resolved to a frame inside the current block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeqEvent {
    /// Frame offset within the block being rendered.
    pub frame: u32,
    pub slot: usize,
    pub kind: ClipEventKind,
}

/// Loop boundary inside the current block (for the SEQ cue click).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeqLoopCue {
    pub slot: usize,
    pub frame: u32,
    /// True on downbeat of each loop pass; reserved for subdivided clicks.
    pub accent: bool,
}

/// The phrase-pad grid.
pub struct Sequencer {
    slots: Vec<ClipSlot>,
    /// Phrase/SEQ playback swing 0..100. Does not change launch/stop QNT.
    swing: u8,
}

impl Default for Sequencer {
    fn default() -> Self {
        Self::new()
    }
}

impl Sequencer {
    pub fn new() -> Self {
        Self {
            slots: (0..MAX_CLIPS).map(|_| ClipSlot::default()).collect(),
            swing: 0,
        }
    }

    pub fn swing(&self) -> u8 {
        self.swing
    }

    pub fn set_swing(&mut self, amount: u8) {
        self.swing = amount.min(100);
    }

    pub fn slot(&self, index: usize) -> Option<&ClipSlot> {
        self.slots.get(index)
    }

    pub fn slot_mut(&mut self, index: usize) -> Option<&mut ClipSlot> {
        self.slots.get_mut(index)
    }

    pub fn playing_count(&self) -> usize {
        self.slots.iter().filter(|s| s.is_active()).count()
    }

    /// Queue a launch on the next `quantize` boundary at or after `now`.
    ///
    /// Because the grid is anchored at frame 0, two pads launched anywhere inside
    /// the same bar start together — the UI's timing does not leak into the music.
    pub fn launch(&mut self, index: usize, now: u64, quantize: Quantize, transport: &Transport) {
        let at = transport.next_boundary(now, quantize);
        if let Some(slot) = self.slots.get_mut(index) {
            if slot.clip.as_ref().map(|c| c.is_empty()).unwrap_or(true) {
                return;
            }
            slot.state = SlotState::Queued { at };
        }
    }

    /// Queue a stop. Held notes are flushed when the stop actually happens.
    pub fn stop(&mut self, index: usize, now: u64, quantize: Quantize, transport: &Transport) {
        let at = transport.next_boundary(now, quantize);
        if let Some(slot) = self.slots.get_mut(index) {
            slot.state = match slot.state {
                SlotState::Playing { origin, next_index } => SlotState::Stopping {
                    origin,
                    next_index,
                    at,
                },
                SlotState::Queued { .. } => SlotState::Idle,
                other => other,
            };
        }
    }

    /// Stop everything immediately; caller should flush the returned note-offs.
    pub fn stop_all(&mut self, out: &mut [SeqEvent]) -> usize {
        let mut n = 0;
        for index in 0..self.slots.len() {
            n += self.flush_held(index, 0, &mut out[n..]);
            self.slots[index].state = SlotState::Idle;
        }
        n
    }

    /// Note-offs / touch-ups for everything `index` still holds open. Call before
    /// replacing or dropping a playing clip, or its notes ring forever.
    pub fn release_held(&mut self, index: usize, out: &mut [SeqEvent]) -> usize {
        if index >= self.slots.len() {
            return 0;
        }
        self.flush_held(index, 0, out)
    }

    fn flush_held(&mut self, index: usize, frame: u32, out: &mut [SeqEvent]) -> usize {
        let slot = &mut self.slots[index];
        let mut n = 0;
        for i in 0..slot.held_len {
            if n >= out.len() {
                break;
            }
            let (channel, note) = slot.held[i];
            out[n] = SeqEvent {
                frame,
                slot: index,
                kind: ClipEventKind::NoteOff { channel, note },
            };
            n += 1;
        }
        slot.held_len = 0;
        for i in 0..slot.held_touch_len {
            if n >= out.len() {
                break;
            }
            out[n] = SeqEvent {
                frame,
                slot: index,
                kind: ClipEventKind::TouchUp {
                    owner: slot.held_touch[i],
                },
            };
            n += 1;
        }
        slot.held_touch_len = 0;
        n
    }

    /// Resolve every clip event landing in `[block_start, block_start + frames)`.
    ///
    /// Returns the number of events written to `out`, sorted by frame.
    pub fn collect(
        &mut self,
        transport: &Transport,
        block_start: u64,
        frames: u32,
        out: &mut [SeqEvent],
        mut loop_cues: Option<&mut [SeqLoopCue]>,
    ) -> (usize, usize) {
        let block_end = block_start + frames as u64;
        let spt = transport.samples_per_tick();
        let mut n = 0;
        let mut cue_len = 0usize;

        for index in 0..self.slots.len() {
            if n >= out.len() {
                break;
            }
            // Promote a queued launch once its boundary is inside this block.
            if let SlotState::Queued { at } = self.slots[index].state {
                if at < block_end {
                    self.slots[index].state = SlotState::Playing {
                        origin: at,
                        next_index: 0,
                    };
                    if let Some(cues) = loop_cues.as_deref_mut() {
                        if cue_len < cues.len() {
                            let frame = at
                                .saturating_sub(block_start)
                                .min(frames.saturating_sub(1) as u64) as u32;
                            cues[cue_len] = SeqLoopCue {
                                slot: index,
                                frame,
                                accent: true,
                            };
                            cue_len += 1;
                        }
                    }
                } else {
                    continue;
                }
            }

            let (origin, mut next_index, stop_at) = match self.slots[index].state {
                SlotState::Playing { origin, next_index } => (origin, next_index, None),
                SlotState::Stopping {
                    origin,
                    next_index,
                    at,
                } => (origin, next_index, Some(at)),
                _ => continue,
            };

            let length_ticks = match self.slots[index].clip.as_ref() {
                Some(clip) if !clip.is_empty() => clip.length_ticks() as u64,
                _ => {
                    self.slots[index].state = SlotState::Idle;
                    continue;
                }
            };
            let loop_len = (length_ticks as f64 * spt).round().max(1.0) as u64;
            let mode = self.slots[index].mode;

            let mut origin = origin;
            let mut finished = false;

            loop {
                if n >= out.len() {
                    break;
                }
                let event_count = self.slots[index]
                    .clip
                    .as_ref()
                    .map(|c| c.events().len())
                    .unwrap_or(0);

                if next_index >= event_count {
                    if mode == LaunchMode::Loop && stop_at.is_none() {
                        origin += loop_len;
                        if let Some(cues) = loop_cues.as_deref_mut() {
                            if cue_len < cues.len() {
                                let frame = origin
                                    .saturating_sub(block_start)
                                    .min(frames.saturating_sub(1) as u64) as u32;
                                cues[cue_len] = SeqLoopCue {
                                    slot: index,
                                    frame,
                                    accent: true,
                                };
                                cue_len += 1;
                            }
                        }
                        next_index = 0;
                        continue;
                    }
                    // One-shot (or stopping) reached the end.
                    let end = origin + loop_len;
                    if end < block_end {
                        let frame = end.saturating_sub(block_start) as u32;
                        n += self.flush_held(index, frame.min(frames), &mut out[n..]);
                        finished = true;
                    }
                    break;
                }

                let event = self.slots[index]
                    .clip
                    .as_ref()
                    .map(|c| c.events()[next_index])
                    .expect("clip present");
                let tick = swing_tick(event.tick, self.swing);
                let event_frame = origin + (tick as f64 * spt).round() as u64;

                if let Some(at) = stop_at {
                    if event_frame >= at {
                        let frame = at.saturating_sub(block_start).min(frames as u64) as u32;
                        if at < block_end {
                            n += self.flush_held(index, frame, &mut out[n..]);
                            finished = true;
                        }
                        break;
                    }
                }

                if event_frame >= block_end {
                    break;
                }

                let frame = event_frame.saturating_sub(block_start) as u32;
                out[n] = SeqEvent {
                    frame: frame.min(frames.saturating_sub(1)),
                    slot: index,
                    kind: event.kind,
                };
                self.slots[index].track_note(event.kind);
                n += 1;
                next_index += 1;
            }

            self.slots[index].state = if finished {
                SlotState::Idle
            } else {
                match stop_at {
                    Some(at) => SlotState::Stopping {
                        origin,
                        next_index,
                        at,
                    },
                    None => SlotState::Playing { origin, next_index },
                }
            };
        }

        out[..n].sort_by_key(|e| e.frame);
        (n, cue_len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::PPQ;

    fn transport() -> Transport {
        let mut t = Transport::new(48_000.0);
        t.set_bpm(120.0);
        t
    }

    /// Four on the floor: a kick on each beat of one bar.
    fn four_on_the_floor() -> Clip {
        let events = (0..4)
            .map(|beat| ClipEvent {
                tick: beat * PPQ,
                kind: ClipEventKind::NoteOn {
                    channel: 9,
                    note: 36,
                    velocity: 100,
                },
            })
            .collect();
        Clip::new(events, PPQ * 4)
    }

    /// Render `total` frames in `block` sized chunks, returning absolute event frames.
    fn run(seq: &mut Sequencer, t: &Transport, total: u64, block: u32) -> Vec<u64> {
        let mut out = [SeqEvent {
            frame: 0,
            slot: 0,
            kind: ClipEventKind::NoteOff {
                channel: 0,
                note: 0,
            },
        }; 64];
        let mut hits = Vec::new();
        let mut pos = 0u64;
        while pos < total {
            let frames = block.min((total - pos) as u32);
            let (n, _) = seq.collect(t, pos, frames, &mut out, None);
            for ev in &out[..n] {
                if matches!(ev.kind, ClipEventKind::NoteOn { .. }) {
                    hits.push(pos + ev.frame as u64);
                }
            }
            pos += frames as u64;
        }
        hits
    }

    #[test]
    fn swing_zero_matches_straight_timing() {
        let t = transport();
        let sixteenth = PPQ / 4;
        let clip = Clip::new(
            vec![
                ClipEvent {
                    tick: 0,
                    kind: ClipEventKind::NoteOn {
                        channel: 0,
                        note: 60,
                        velocity: 100,
                    },
                },
                ClipEvent {
                    tick: sixteenth,
                    kind: ClipEventKind::NoteOn {
                        channel: 0,
                        note: 61,
                        velocity: 100,
                    },
                },
                ClipEvent {
                    tick: sixteenth * 2,
                    kind: ClipEventKind::NoteOn {
                        channel: 0,
                        note: 62,
                        velocity: 100,
                    },
                },
            ],
            PPQ,
        );
        let mut straight = Sequencer::new();
        straight.slot_mut(0).unwrap().set_clip(Some(clip.clone()));
        straight.slot_mut(0).unwrap().set_mode(LaunchMode::OneShot);
        straight.launch(0, 0, Quantize::Off, &t);
        let mut swung = Sequencer::new();
        swung.set_swing(0);
        swung.slot_mut(0).unwrap().set_clip(Some(clip));
        swung.slot_mut(0).unwrap().set_mode(LaunchMode::OneShot);
        swung.launch(0, 0, Quantize::Off, &t);
        let spt = t.samples_per_tick();
        let end = (PPQ as f64 * spt).round() as u64;
        assert_eq!(run(&mut straight, &t, end, 128), run(&mut swung, &t, end, 128));
    }

    #[test]
    fn swing_delays_odd_sixteenths_only() {
        let t = transport();
        let sixteenth = PPQ / 4;
        let clip = Clip::new(
            vec![
                ClipEvent {
                    tick: 0,
                    kind: ClipEventKind::NoteOn {
                        channel: 0,
                        note: 60,
                        velocity: 100,
                    },
                },
                ClipEvent {
                    tick: sixteenth,
                    kind: ClipEventKind::NoteOn {
                        channel: 0,
                        note: 61,
                        velocity: 100,
                    },
                },
                ClipEvent {
                    tick: sixteenth * 2,
                    kind: ClipEventKind::NoteOn {
                        channel: 0,
                        note: 62,
                        velocity: 100,
                    },
                },
            ],
            PPQ,
        );
        let mut seq = Sequencer::new();
        seq.set_swing(50);
        seq.slot_mut(0).unwrap().set_clip(Some(clip));
        seq.slot_mut(0).unwrap().set_mode(LaunchMode::OneShot);
        seq.launch(0, 0, Quantize::Off, &t);
        let spt = t.samples_per_tick();
        let end = (PPQ as f64 * spt).round() as u64;
        let hits = run(&mut seq, &t, end, 64);
        let delay = (sixteenth as f64 * 0.5 * spt).round() as u64;
        assert_eq!(hits.len(), 3);
        assert_eq!(hits[0], 0);
        assert_eq!(hits[1], (sixteenth as f64 * spt).round() as u64 + delay);
        assert_eq!(hits[2], (sixteenth as f64 * 2.0 * spt).round() as u64);
    }

    #[test]
    fn swing_tick_helper_leaves_even_cells_alone() {
        let sixteenth = PPQ / 4;
        assert_eq!(swing_tick(0, 75), 0);
        assert_eq!(swing_tick(sixteenth, 0), sixteenth);
        assert_eq!(swing_tick(sixteenth, 100), sixteenth * 2);
        assert_eq!(swing_tick(sixteenth * 2, 100), sixteenth * 2);
        assert_eq!(swing_tick(sixteenth + 10, 50), sixteenth + 10 + sixteenth / 2);
    }

    #[test]
    fn events_land_on_exact_frames_regardless_of_block_size() {
        let t = transport();
        let beat = t.samples_per_beat() as u64; // 24_000
        let expected: Vec<u64> = (0..4).map(|i| i * beat).collect();

        // A ragged block size is the interesting case: nothing may snap to it.
        for block in [64u32, 128, 37, 512, 1000] {
            let mut seq = Sequencer::new();
            seq.slot_mut(0).unwrap().set_clip(Some(four_on_the_floor()));
            seq.launch(0, 0, Quantize::Off, &t);
            let hits = run(&mut seq, &t, beat * 4, block);
            assert_eq!(hits, expected, "block size {block} shifted the beat");
        }
    }

    #[test]
    fn loop_does_not_drift_over_many_cycles() {
        let t = transport();
        let beat = t.samples_per_beat() as u64;
        let bar = beat * 4;
        let mut seq = Sequencer::new();
        seq.slot_mut(0).unwrap().set_clip(Some(four_on_the_floor()));
        seq.slot_mut(0).unwrap().set_mode(LaunchMode::Loop);
        seq.launch(0, 0, Quantize::Off, &t);

        let cycles = 32u64;
        let hits = run(&mut seq, &t, bar * cycles, 128);
        assert_eq!(hits.len() as u64, 4 * cycles);
        // The last downbeat must be exactly on the grid — no accumulated error.
        assert_eq!(*hits.last().unwrap(), bar * (cycles - 1) + beat * 3);
    }

    /// Kick on 1, snare on 3, and a hat one tick before the loop end.
    fn drum_take() -> Clip {
        let hit = |tick: u32, note: u8| ClipEvent {
            tick,
            kind: ClipEventKind::NoteOn {
                channel: 9,
                note,
                velocity: 100,
            },
        };
        Clip::new(
            vec![
                hit(0, 36),
                hit(PPQ * 2, 38),
                hit(PPQ * 4 - 1, 42),
            ],
            PPQ * 4,
        )
    }

    #[test]
    fn looped_drum_take_plays_each_hit_once_per_pass_under_every_quantize() {
        let t = transport();
        let bar = t.samples_per_beat() as u64 * 4;
        for q in [Quantize::Off, Quantize::Beat, Quantize::Bar] {
            let mut seq = Sequencer::new();
            seq.slot_mut(0).unwrap().set_clip(Some(drum_take()));
            seq.launch(0, 777, q, &t);
            let start = t.next_boundary(777, q);
            let passes = 4u64;
            let hits = run(&mut seq, &t, start + bar * passes, 128);
            assert_eq!(
                hits.len() as u64,
                3 * passes,
                "{q:?}: no extra or missing hits over {passes} passes, got {hits:?}"
            );
            let pass_start = |n: u64| start + bar * n;
            for n in 0..passes {
                let in_pass = hits
                    .iter()
                    .filter(|h| **h >= pass_start(n) && **h < pass_start(n + 1))
                    .count();
                assert_eq!(in_pass, 3, "{q:?}: pass {n} has exactly its three hits");
            }
            assert_eq!(hits[0], start, "{q:?}: first hit lands on the launch grid");
        }
    }

    #[test]
    fn one_shot_stops_after_its_length() {
        let t = transport();
        let beat = t.samples_per_beat() as u64;
        let mut seq = Sequencer::new();
        seq.slot_mut(0).unwrap().set_clip(Some(four_on_the_floor()));
        seq.slot_mut(0).unwrap().set_mode(LaunchMode::OneShot);
        seq.launch(0, 0, Quantize::Off, &t);

        let hits = run(&mut seq, &t, beat * 12, 128);
        assert_eq!(hits.len(), 4);
        assert!(!seq.slot(0).unwrap().is_active());
    }

    #[test]
    fn quantized_launch_waits_for_the_bar() {
        let t = transport();
        let beat = t.samples_per_beat() as u64;
        let bar = beat * 4;
        let mut seq = Sequencer::new();
        seq.slot_mut(0).unwrap().set_clip(Some(four_on_the_floor()));
        // Ask mid-bar, as a human would.
        seq.launch(0, beat + 977, Quantize::Bar, &t);

        let hits = run(&mut seq, &t, bar * 2, 128);
        assert_eq!(hits.first().copied(), Some(bar));
    }

    #[test]
    fn two_pads_launched_apart_still_start_together() {
        let t = transport();
        let beat = t.samples_per_beat() as u64;
        let bar = beat * 4;
        let mut seq = Sequencer::new();
        seq.slot_mut(0).unwrap().set_clip(Some(four_on_the_floor()));
        seq.slot_mut(1).unwrap().set_clip(Some(four_on_the_floor()));
        seq.launch(0, 10, Quantize::Bar, &t);
        seq.launch(1, beat * 2 + 13, Quantize::Bar, &t);

        let mut out = [SeqEvent {
            frame: 0,
            slot: 0,
            kind: ClipEventKind::NoteOff {
                channel: 0,
                note: 0,
            },
        }; 64];
        let mut first: [Option<u64>; 2] = [None, None];
        let mut pos = 0u64;
        while pos < bar * 2 {
            let (n, _) = seq.collect(&t, pos, 128, &mut out, None);
            for ev in &out[..n] {
                if matches!(ev.kind, ClipEventKind::NoteOn { .. }) && first[ev.slot].is_none() {
                    first[ev.slot] = Some(pos + ev.frame as u64);
                }
            }
            pos += 128;
        }
        assert_eq!(first[0], Some(bar));
        assert_eq!(first[0], first[1], "same bar grid → same start frame");
    }

    #[test]
    fn stopping_flushes_held_notes() {
        let t = transport();
        let beat = t.samples_per_beat() as u64;
        let clip = Clip::new(
            vec![
                ClipEvent {
                    tick: 0,
                    kind: ClipEventKind::NoteOn {
                        channel: 0,
                        note: 60,
                        velocity: 100,
                    },
                },
                ClipEvent {
                    tick: PPQ * 8,
                    kind: ClipEventKind::NoteOff {
                        channel: 0,
                        note: 60,
                    },
                },
            ],
            PPQ * 8,
        );
        let mut seq = Sequencer::new();
        seq.slot_mut(0).unwrap().set_clip(Some(clip));
        seq.launch(0, 0, Quantize::Off, &t);

        let mut out = [SeqEvent {
            frame: 0,
            slot: 0,
            kind: ClipEventKind::NoteOff {
                channel: 0,
                note: 0,
            },
        }; 64];
        let _ = seq.collect(&t, 0, 128, &mut out, None);
        seq.stop(0, 200, Quantize::Off, &t);

        let mut offs = 0;
        let mut pos = 128u64;
        while pos < beat * 2 {
            let (n, _) = seq.collect(&t, pos, 128, &mut out, None);
            offs += out[..n]
                .iter()
                .filter(|e| matches!(e.kind, ClipEventKind::NoteOff { .. }))
                .count();
            pos += 128;
        }
        assert_eq!(offs, 1, "the held note must be released on stop");
        assert!(!seq.slot(0).unwrap().is_active());
    }

    #[test]
    fn tempo_change_rescales_the_grid() {
        let mut t = transport();
        let mut seq = Sequencer::new();
        seq.slot_mut(0).unwrap().set_clip(Some(four_on_the_floor()));
        seq.launch(0, 0, Quantize::Off, &t);

        let mut out = [SeqEvent {
            frame: 0,
            slot: 0,
            kind: ClipEventKind::NoteOff {
                channel: 0,
                note: 0,
            },
        }; 64];
        // Consume the downbeat, then double the tempo.
        let _ = seq.collect(&t, 0, 128, &mut out, None);
        t.set_bpm(240.0);
        let fast_beat = t.samples_per_beat() as u64; // 12_000

        let mut hits = Vec::new();
        let mut pos = 128u64;
        while pos < fast_beat * 4 {
            let (n, _) = seq.collect(&t, pos, 128, &mut out, None);
            for ev in &out[..n] {
                if matches!(ev.kind, ClipEventKind::NoteOn { .. }) {
                    hits.push(pos + ev.frame as u64);
                }
            }
            pos += 128;
        }
        assert_eq!(hits.first().copied(), Some(fast_beat));
    }

    #[test]
    fn empty_clip_never_launches() {
        let t = transport();
        let mut seq = Sequencer::new();
        seq.slot_mut(0)
            .unwrap()
            .set_clip(Some(Clip::new(vec![], 0)));
        seq.launch(0, 0, Quantize::Off, &t);
        assert!(!seq.slot(0).unwrap().is_active());
    }

    #[test]
    fn boxed_clip_swap_returns_the_previous_allocation() {
        let mut slot = ClipSlot::default();
        let first = Box::new(four_on_the_floor());
        let second = Box::new(four_on_the_floor());
        assert!(slot.swap_boxed(Some(first)).is_none());
        let previous = slot.swap_boxed(Some(second)).expect("first clip");
        assert!(!previous.is_empty());
        let cleared = slot.swap_boxed(None).expect("second clip");
        assert!(!cleared.is_empty());
        assert!(slot.clip().is_none());
    }

    #[test]
    fn seq_lives_past_the_sixteen_phrase_pads() {
        assert_eq!(MAX_CLIPS, 19);
        assert_eq!(SEQ_CLIP_SLOT as usize, 16);
        assert_eq!(SEQ_DRUM_MIX_SLOT as usize, 17);
        assert_eq!(SEQ_KAOSS_MIX_SLOT as usize, 18);
        let seq = Sequencer::new();
        assert!(seq.slot(15).is_some());
        assert!(seq.slot(SEQ_CLIP_SLOT as usize).is_some());
        assert!(seq.slot(MAX_CLIPS).is_none());
    }
}
