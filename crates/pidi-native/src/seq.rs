//! Overdub sequencer — behavioral parity with `apps/pidi/pidi/sequencer.py`.
//!
//! Backbone locks loop length; later takes become a pending layer (KEEP/DROP).
//! Flattened layers tile across the cycle. Playback is uploaded as one looping
//! clip so jambox-engine owns musical time.
//!
//! ## Wrap rule (PiDI SEQ)
//!
//! A single recorded take never folds onto its own start. WRAP overdubs map
//! hits into the locked backbone length (`t % cycle`); EXTEND grows the loop
//! and tiles the backbone across every new cycle alongside the new notes.

use jambox_core::{drum_model_for_note, DrumModel, DRUM_CHANNEL, DRUM_MODEL_COUNT};
use jambox_protocol::WireClipEvent;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::phrases::{seconds_to_ticks, PPQ};

/// What SEQ REC / overdub capture writes into the take.
/// Playback of already-recorded layers is unaffected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum SeqRecordSource {
    Drums,
    Voice,
    #[default]
    Both,
}

impl SeqRecordSource {
    pub const ALL: [Self; 3] = [Self::Drums, Self::Voice, Self::Both];

    pub fn label(self) -> &'static str {
        match self {
            Self::Drums => "DRUMS",
            Self::Voice => "VOICE",
            Self::Both => "BOTH",
        }
    }

    pub fn status_line(self) -> &'static str {
        match self {
            Self::Drums => "REC captures drums only",
            Self::Voice => "REC captures voice only",
            Self::Both => "REC captures drums + voice",
        }
    }

    pub fn color(self) -> u32 {
        match self {
            Self::Drums => 0xd79921,
            Self::Voice => 0x458588,
            Self::Both => 0x689d6a,
        }
    }

    pub fn allows_channel(self, channel: u8) -> bool {
        match self {
            Self::Both => true,
            Self::Drums => channel == DRUM_CHANNEL,
            Self::Voice => channel != DRUM_CHANNEL,
        }
    }

    pub fn allows_gesture(self) -> bool {
        matches!(self, Self::Both | Self::Voice)
    }
}

/// Sixteenth steps across one backbone loop (one bar at the recorded length).
pub const BACKBONE_GRID_STEPS: usize = 16;
pub const BACKBONE_GRID_MAX_ROWS: usize = DRUM_MODEL_COUNT;

/// Screen 4×4 pad order (factory MPK row-swap — same as DRUMS).
const BACKBONE_GRID_ROWS: [DrumModel; BACKBONE_GRID_MAX_ROWS] = [
    DrumModel::HatOpen,
    DrumModel::TomLo,
    DrumModel::TomMid,
    DrumModel::Rim,
    DrumModel::Kick,
    DrumModel::Rimshot,
    DrumModel::Clap,
    DrumModel::HatClosed,
    DrumModel::TomHi,
    DrumModel::Cowbell,
    DrumModel::Clave,
    DrumModel::Ride,
    DrumModel::KickTight,
    DrumModel::Snare,
    DrumModel::Shaker,
    DrumModel::HatPedal,
];

/// Pad row → the MIDI note backbone events use (profile-aware for live controllers).
pub fn backbone_grid_midi_for_row(row: usize, profile: &midi_core::ControllerProfile) -> u8 {
    let pad = row.min(BACKBONE_GRID_MAX_ROWS.saturating_sub(1));
    profile.note_for_phrase_cell(pad)
}

pub fn backbone_grid_row_drum_model(row: usize) -> DrumModel {
    BACKBONE_GRID_ROWS[row.min(BACKBONE_GRID_MAX_ROWS.saturating_sub(1))]
}

/// SEQ / songs share the clip slot after the 16 phrase pads.
pub use jambox_core::{SEQ_CLIP_SLOT, SEQ_DRUM_MIX_SLOT, SEQ_KAOSS_MIX_SLOT};
pub const MAX_CYCLES: usize = 8;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeqState {
    Empty,
    RecBackbone,
    Stopped,
    Playing,
    Overdub,
    Review,
}

#[derive(Debug, Clone)]
pub struct RecEvent {
    pub t: f64,
    pub on: bool,
    pub channel: u8,
    pub note: u8,
    pub velocity: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GesturePhase {
    Down,
    Move,
    Up,
}

/// Recorded Kaoss XY. Playback goes through the engine touch mapper.
#[derive(Debug, Clone, Copy)]
pub struct RecGesture {
    pub t: f64,
    pub phase: GesturePhase,
    pub owner: u8,
    pub x: f32,
    pub y: f32,
    /// 0 = Y is tone, 1 = Y is pitch bend.
    pub mode: u8,
}

#[derive(Debug, Clone, Default)]
struct SeqLayer {
    events: Vec<RecEvent>,
    gestures: Vec<RecGesture>,
    span: usize,
    label: String,
}

impl SeqLayer {
    fn is_empty(&self) -> bool {
        self.events.is_empty() && self.gestures.is_empty()
    }
}

#[derive(Debug, Clone, Default)]
struct Sequence {
    cycle_len: f64,
    cycles: usize,
    layers: Vec<SeqLayer>,
    pending: Option<SeqLayer>,
}

impl Sequence {
    fn is_empty(&self) -> bool {
        self.cycle_len <= 0.0 || self.layers.is_empty()
    }

    fn total_len(&self) -> f64 {
        if self.cycle_len <= 0.0 {
            0.0
        } else {
            self.cycle_len * self.effective_cycles() as f64
        }
    }

    fn max_span(&self) -> usize {
        let mut spans: Vec<usize> = self.layers.iter().map(|l| l.span.max(1)).collect();
        if let Some(p) = &self.pending {
            spans.push(p.span.max(1));
        }
        spans.into_iter().max().unwrap_or(1)
    }

    /// Loop length in cycles, including a pending EXTEND take so REVIEW
    /// already tiles the backbone before KEEP commits `self.cycles`.
    fn effective_cycles(&self) -> usize {
        self.cycles.max(self.max_span()).clamp(1, MAX_CYCLES)
    }

    fn set_backbone(&mut self, events: Vec<RecEvent>, gestures: Vec<RecGesture>, length: f64) {
        self.cycle_len = length.max(0.0);
        self.cycles = 1;
        self.layers = vec![SeqLayer {
            events,
            gestures,
            span: 1,
            label: "backbone".into(),
        }];
        self.pending = None;
    }

    /// Lock loop length to a whole number of bars at `bpm` so 16-step
    /// normalize and clip ticks stay on the transport grid (not a free
    /// wall-clock residue from STOP lag / off-grid first hits).
    fn snap_cycle_len_to_bars(&mut self, bpm: f32) {
        let bar = 60.0 / f64::from(bpm.max(1.0)) * 4.0;
        if self.cycle_len <= 0.0 || bar <= 0.0 {
            return;
        }
        let raw_bars = self.cycle_len / bar;
        // `trim_loop_take` trail can land a few ms past the true bar line (e.g.
        // 2.04s for a one-bar groove). Ceil used to promote that to two bars and
        // left a full bar of silence before the loop wrapped.
        const TRAIL_BAR_FRAC: f64 = 0.12;
        let fract = raw_bars - raw_bars.floor();
        let bars = if fract < TRAIL_BAR_FRAC {
            raw_bars.floor()
        } else {
            raw_bars.ceil()
        }
        .clamp(1.0, MAX_CYCLES as f64);
        self.cycle_len = bars * bar;
    }

    fn keep_pending(&mut self) -> bool {
        let Some(mut layer) = self.pending.take() else {
            return false;
        };
        if layer.is_empty() {
            return false;
        }
        let span = layer.span.clamp(1, MAX_CYCLES);
        if span > self.cycles {
            self.cycles = span;
        }
        layer.span = span;
        layer.label = format!("layer {}", self.layers.len());
        self.layers.push(layer);
        true
    }

    fn drop_pending(&mut self) -> bool {
        let had = self
            .pending
            .as_ref()
            .map(|p| !p.is_empty())
            .unwrap_or(false);
        self.pending = None;
        had
    }

    fn undo_layer(&mut self) -> bool {
        if self.layers.len() <= 1 {
            return false;
        }
        self.layers.pop();
        self.cycles = self.cycles.min(self.max_span()).max(1);
        true
    }

    fn set_cycles(&mut self, want: usize) -> bool {
        let want = want.clamp(1, MAX_CYCLES);
        if self.cycle_len <= 0.0 || want < self.max_span() || want == self.cycles {
            return false;
        }
        self.cycles = want;
        true
    }

    fn clear(&mut self) {
        *self = Self::default();
    }

    fn flatten(&self, include_pending: bool) -> Vec<RecEvent> {
        if self.cycle_len <= 0.0 {
            return Vec::new();
        }
        let cycles = self.effective_cycles();
        let mut out = Vec::new();
        for layer in &self.layers {
            out.extend(tile_layer(layer, self.cycle_len, cycles));
        }
        if include_pending {
            if let Some(p) = &self.pending {
                out.extend(tile_layer(p, self.cycle_len, cycles));
            }
        }
        out.sort_by(|a, b| match a.t.partial_cmp(&b.t) {
            Some(ord) => ord.then_with(|| a.on.cmp(&b.on)),
            None => std::cmp::Ordering::Equal,
        });
        out
    }

    fn flatten_gestures(&self, include_pending: bool) -> Vec<RecGesture> {
        if self.cycle_len <= 0.0 {
            return Vec::new();
        }
        let cycles = self.effective_cycles();
        let mut out = Vec::new();
        for layer in &self.layers {
            out.extend(tile_gestures(layer, self.cycle_len, cycles));
        }
        if include_pending {
            if let Some(p) = &self.pending {
                out.extend(tile_gestures(p, self.cycle_len, cycles));
            }
        }
        out.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap_or(std::cmp::Ordering::Equal));
        out
    }

    fn to_wire(&self, bpm: f32, include_pending: bool) -> (Vec<WireClipEvent>, u32) {
        let events = self.flatten(include_pending);
        let gestures = self.flatten_gestures(include_pending);
        let length_ticks = seconds_to_ticks(self.total_len(), bpm).max(PPQ);
        let mut wire: Vec<WireClipEvent> = events
            .iter()
            .map(|e| WireClipEvent::midi(
                seconds_to_ticks(e.t, bpm),
                e.on,
                e.channel,
                e.note,
                e.velocity,
            ))
            .collect();
        for g in gestures {
            let phase = match g.phase {
                GesturePhase::Down => "down",
                GesturePhase::Move => "move",
                GesturePhase::Up => "up",
            };
            wire.push(WireClipEvent::gesture(
                seconds_to_ticks(g.t, bpm),
                phase,
                g.owner,
                g.x,
                g.y,
                g.mode,
            ));
        }
        wire.sort_by_key(|e| e.tick);
        (wire, length_ticks)
    }

    fn normalize_backbone_drums(&mut self, bpm: f32) {
        let Some(layer) = self.layers.first_mut() else {
            return;
        };
        if self.cycle_len <= 0.0 {
            return;
        }
        collapse_drum_repeat_bursts(&mut layer.events, bpm);
        let step_dt = self.cycle_len / BACKBONE_GRID_STEPS as f64;
        let mut cells: HashMap<(u8, u8, usize), u8> = HashMap::new();
        let mut keep: Vec<RecEvent> = Vec::new();
        for ev in &layer.events {
            if ev.channel == DRUM_CHANNEL {
                if ev.on {
                    let step = quantize_step(ev.t, step_dt, self.cycle_len);
                    let key = (ev.channel, ev.note, step);
                    cells
                        .entry(key)
                        .and_modify(|v| *v = (*v).max(ev.velocity))
                        .or_insert(ev.velocity.max(1));
                }
            } else {
                keep.push(ev.clone());
            }
        }
        let mut drums: Vec<RecEvent> = Vec::new();
        for ((channel, note, step), velocity) in cells {
            let t = step as f64 * step_dt;
            drums.push(RecEvent {
                t,
                on: true,
                channel,
                note,
                velocity,
            });
            drums.push(RecEvent {
                t: (t + 0.02).min(self.cycle_len),
                on: false,
                channel,
                note,
                velocity: 0,
            });
        }
        drums.sort_by(event_order);
        keep.extend(drums);
        keep.sort_by(event_order);
        layer.events = keep;
    }

    fn backbone_grid_cell_on(&self, step: usize, row: usize, _midi: u8) -> bool {
        let Some(layer) = self.layers.first() else {
            return false;
        };
        if self.cycle_len <= 0.0 || step >= BACKBONE_GRID_STEPS {
            return false;
        }
        let step_dt = self.cycle_len / BACKBONE_GRID_STEPS as f64;
        layer.events.iter().any(|e| {
            backbone_event_on_row_step(e, step, row, step_dt, self.cycle_len)
        })
    }

    fn toggle_backbone_grid_cell(&mut self, step: usize, row: usize, midi: u8) -> bool {
        if self.cycle_len <= 0.0 || step >= BACKBONE_GRID_STEPS {
            return false;
        }
        let cycle_len = self.cycle_len;
        let step_dt = cycle_len / BACKBONE_GRID_STEPS as f64;
        let t_hit = step as f64 * step_dt;
        let Some(layer) = self.layers.first_mut() else {
            return false;
        };
        let on_now = layer.events.iter().any(|e| {
            backbone_event_on_row_step(e, step, row, step_dt, cycle_len)
        });
        if on_now {
            layer.events.retain(|e| {
                !backbone_event_matches_row_step(e, row, step, step_dt, cycle_len)
            });
        } else {
            layer.events.push(RecEvent {
                t: t_hit,
                on: true,
                channel: DRUM_CHANNEL,
                note: midi,
                velocity: 110,
            });
            layer.events.push(RecEvent {
                t: (t_hit + 0.02).min(self.cycle_len),
                on: false,
                channel: DRUM_CHANNEL,
                note: midi,
                velocity: 0,
            });
            layer.events.sort_by(event_order);
        }
        true
    }

    fn layer_line(&self) -> String {
        let mut parts = Vec::new();
        for (i, layer) in self.layers.iter().enumerate() {
            let name = if layer.label.is_empty() {
                format!("L{i}")
            } else {
                layer.label.clone()
            };
            let g = if layer.gestures.is_empty() {
                String::new()
            } else {
                format!("+{}g", layer.gestures.len())
            };
            parts.push(format!("{name}:{}ev{g}×{}", layer.events.len(), layer.span));
        }
        if let Some(p) = &self.pending {
            if !p.events.is_empty() {
                parts.push(format!("[pending {}ev]", p.events.len()));
            }
        }
        if parts.is_empty() {
            "no layers".into()
        } else {
            parts.join(" · ")
        }
    }
}

/// Sub-16th machine-gun floods (held note-repeat chatter inside one grid cell)
/// collapse to a single onset. Musical 8ths / 16ths stay separate — the
/// same-step HashMap in [`Sequence::normalize_backbone_drums`] still merges
/// hits that quantize onto one 16th. An older 1/8×1.05 threshold ate every
/// closed-hat 8th on a live MIDI inject fidelity run (score 56%).
fn collapse_drum_repeat_bursts(events: &mut Vec<RecEvent>, bpm: f32) {
    // Closer than a 32nd (16th/2) + jitter → same burst. Exact 16ths (~0.125s
    // at 120 BPM) and wider gaps survive.
    let burst_gap = (60.0 / bpm as f64 / 8.0) * 1.05;
    let mut per_note: HashMap<(u8, u8), Vec<(f64, u8)>> = HashMap::new();
    for ev in events.iter() {
        if ev.on && ev.channel == DRUM_CHANNEL {
            per_note
                .entry((ev.channel, ev.note))
                .or_default()
                .push((ev.t, ev.velocity));
        }
    }
    let mut kept: Vec<RecEvent> = Vec::new();
    for ((channel, note), mut ons) in per_note {
        ons.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        let mut prev_on = f64::NEG_INFINITY;
        for (t, velocity) in ons {
            if prev_on < 0.0 || t - prev_on >= burst_gap {
                kept.push(RecEvent {
                    t,
                    on: true,
                    channel,
                    note,
                    velocity,
                });
            }
            prev_on = t;
        }
    }
    let mut other: Vec<RecEvent> = events
        .iter()
        .filter(|e| e.channel != DRUM_CHANNEL)
        .cloned()
        .collect();
    for on in &kept {
        other.push(on.clone());
        other.push(RecEvent {
            t: on.t + 0.02,
            on: false,
            channel: on.channel,
            note: on.note,
            velocity: 0,
        });
    }
    other.sort_by(event_order);
    *events = other;
}

fn backbone_event_on_row_step(
    e: &RecEvent,
    step: usize,
    row: usize,
    step_dt: f64,
    cycle_len: f64,
) -> bool {
    e.on
        && e.channel == DRUM_CHANNEL
        && drum_model_for_note(e.note) == backbone_grid_row_drum_model(row)
        && quantize_step(e.t, step_dt, cycle_len) == step
}

fn backbone_event_matches_row_step(
    e: &RecEvent,
    row: usize,
    step: usize,
    step_dt: f64,
    cycle_len: f64,
) -> bool {
    e.channel == DRUM_CHANNEL
        && drum_model_for_note(e.note) == backbone_grid_row_drum_model(row)
        && quantize_step(e.t, step_dt, cycle_len) == step
}

/// Bucket a timestamp into a backbone grid step. Uses floor so late hits inside
/// step 15 stay on step 15; only the loop wrap (t ≥ cycle_len) folds to step 0.
fn quantize_step(t: f64, step_dt: f64, cycle_len: f64) -> usize {
    if step_dt <= 0.0 {
        return 0;
    }
    if cycle_len > 0.0 && t >= cycle_len - 1e-6 {
        return 0;
    }
    let step = (t / step_dt).floor() as isize;
    step.clamp(0, BACKBONE_GRID_STEPS as isize - 1) as usize
}

fn event_order(a: &RecEvent, b: &RecEvent) -> std::cmp::Ordering {
    a.t.partial_cmp(&b.t)
        .unwrap_or(std::cmp::Ordering::Equal)
        .then_with(|| match (a.on, b.on) {
            (false, true) => std::cmp::Ordering::Less,
            (true, false) => std::cmp::Ordering::Greater,
            _ => a.channel.cmp(&b.channel).then(a.note.cmp(&b.note)),
        })
}

fn tile_layer(layer: &SeqLayer, cycle_len: f64, cycles: usize) -> Vec<RecEvent> {
    if cycle_len <= 0.0 || cycles == 0 || layer.events.is_empty() {
        return Vec::new();
    }
    let span = layer.span.clamp(1, cycles);
    let repeats = (cycles / span).max(1);
    let period = span as f64 * cycle_len;
    let mut out = Vec::new();
    for rep in 0..repeats {
        let offset = rep as f64 * period;
        for ev in &layer.events {
            if ev.t >= period - 1e-9 && rep + 1 < repeats {
                continue;
            }
            out.push(RecEvent {
                t: ev.t + offset,
                on: ev.on,
                channel: ev.channel,
                note: ev.note,
                velocity: ev.velocity,
            });
        }
    }
    out
}

fn tile_gestures(layer: &SeqLayer, cycle_len: f64, cycles: usize) -> Vec<RecGesture> {
    if cycle_len <= 0.0 || cycles == 0 || layer.gestures.is_empty() {
        return Vec::new();
    }
    let span = layer.span.clamp(1, cycles);
    let repeats = (cycles / span).max(1);
    let period = span as f64 * cycle_len;
    let mut out = Vec::new();
    for rep in 0..repeats {
        let offset = rep as f64 * period;
        for g in &layer.gestures {
            if g.t >= period - 1e-9 && rep + 1 < repeats {
                continue;
            }
            out.push(RecGesture {
                t: g.t + offset,
                ..*g
            });
        }
    }
    out
}

fn cycles_for_take(take_len: f64, cycle_len: f64) -> usize {
    if cycle_len <= 0.0 {
        return 1;
    }
    let needed = ((take_len - 1e-3) / cycle_len).ceil() as usize;
    needed.clamp(1, MAX_CYCLES)
}

#[derive(Debug)]
pub enum SeqAction {
    None,
    Upload {
        events: Vec<WireClipEvent>,
        length_ticks: u32,
        launch: bool,
        /// Start the loop now, ignoring the QNT grid. Overdub timestamps are
        /// measured from the REC press, so the loop must restart on that press;
        /// a bar-quantized launch would play it up to a bar late and every
        /// recorded hit would land that far from where it was played.
        immediate: bool,
        /// True when this upload ends a REC pass with new melody content.
        voice_commit: bool,
    },
    Stop,
    Clear,
    /// Sync the engine-side sine loop click (not part of the clip).
    CueBeep(bool),
}

#[derive(Debug, Clone)]
pub struct SeqModel {
    pub state: SeqState,
    pub bpm: f32,
    pub status: String,
    pub layer_line: String,
    pub extend_mode: bool,
    /// Engine sine click at each loop start (playback only; not in clips).
    pub cue_beep: bool,
    /// Filter for the live REC / overdub capture path (not playback).
    pub record_source: SeqRecordSource,
    /// Brightness captured on the backbone take. Later overdubs don't rewrite it.
    pub baked_tone: Option<f32>,
    /// FM vs wavetable for melody notes in the loop clip (captured on REC commit).
    pub baked_fm: Option<bool>,
    /// FM voice for the overdub in REVIEW; applied on KEEP, cleared on DROP.
    staged_voice_fm: Option<bool>,
    sequence: Sequence,
    take: Vec<RecEvent>,
    take_gestures: Vec<RecGesture>,
    take_started: Option<std::time::Instant>,
    last_gesture_t: f64,
}

impl Default for SeqModel {
    fn default() -> Self {
        Self::new()
    }
}

impl SeqModel {
    pub fn new() -> Self {
        Self {
            state: SeqState::Empty,
            bpm: 120.0,
            status: "REC a backbone groove, then overdub layers".into(),
            layer_line: "no layers".into(),
            extend_mode: false,
            cue_beep: false,
            record_source: SeqRecordSource::Both,
            baked_tone: None,
            baked_fm: None,
            staged_voice_fm: None,
            sequence: Sequence::default(),
            take: Vec::new(),
            take_gestures: Vec::new(),
            take_started: None,
            last_gesture_t: -1.0,
        }
    }

    pub fn is_recording(&self) -> bool {
        matches!(self.state, SeqState::RecBackbone | SeqState::Overdub)
    }

    pub fn rec_origin(&self) -> Option<std::time::Instant> {
        self.take_started
    }

    #[cfg(test)]
    pub fn recorded_on_notes(&self) -> Vec<u8> {
        self.take.iter().filter(|e| e.on).map(|e| e.note).collect()
    }

    #[cfg(test)]
    pub fn seed_playing_backbone(&mut self, events: Vec<RecEvent>, length: f64) {
        self.sequence.set_backbone(events, Vec::new(), length);
        self.state = SeqState::Playing;
        self.refresh_lines();
    }

    #[cfg(test)]
    pub fn recorded_on_times(&self) -> Vec<f64> {
        self.take.iter().filter(|e| e.on).map(|e| e.t).collect()
    }

    #[cfg(test)]
    pub fn recorded_gesture_count(&self) -> usize {
        self.take_gestures.len()
    }

    pub fn is_playing(&self) -> bool {
        matches!(
            self.state,
            SeqState::Playing | SeqState::Overdub | SeqState::Review
        )
    }

    pub fn has_pending(&self) -> bool {
        self.sequence
            .pending
            .as_ref()
            .map(|p| !p.is_empty())
            .unwrap_or(false)
            || self.state == SeqState::Overdub
    }

    pub fn layer_count(&self) -> usize {
        self.sequence.layers.len()
    }

    pub fn stage_voice_fm(&mut self, fm: bool) {
        self.staged_voice_fm = Some(fm);
    }

    /// FM engine for SEQ clip melody playback (staged overdub or baked take).
    pub fn clip_melody_fm(&self) -> bool {
        self.staged_voice_fm
            .or(self.baked_fm)
            .unwrap_or(false)
    }

    pub fn wire_has_melody_keys(events: &[WireClipEvent]) -> bool {
        use jambox_core::DRUM_CHANNEL;
        events
            .iter()
            .any(|e| e.touch.is_none() && e.channel != DRUM_CHANNEL)
    }

    /// Flattened clip for SEQ → PAD / song export. Pending layers included.
    pub fn snapshot(&self) -> Option<(Vec<WireClipEvent>, u32, f64)> {
        if self.sequence.is_empty() {
            return None;
        }
        let (events, length_ticks) = self.sequence.to_wire(self.bpm, true);
        if events.is_empty() || length_ticks == 0 {
            return None;
        }
        Some((events, length_ticks, self.sequence.total_len()))
    }

    fn playback_wire(&self, include_pending: bool) -> (Vec<WireClipEvent>, u32) {
        self.sequence.to_wire(self.bpm, include_pending)
    }

    pub fn rec_label(&self) -> (&'static str, u32) {
        match self.state {
            SeqState::RecBackbone => ("STOP REC", 0xcc241d),
            SeqState::Overdub => ("STOP OVB", 0xcc241d),
            SeqState::Empty => ("REC BACKBONE", 0x9d0006),
            _ => ("REC OVERDUB", 0x9d0006),
        }
    }

    /// Top-chrome REC: dark red whenever a take can start, bright red while hot.
    /// Playing/Stopped stay armed — gray here reads as "disabled" and hides overdub.
    pub fn chrome_rec_label(&self) -> (&'static str, u32) {
        match self.state {
            SeqState::RecBackbone | SeqState::Overdub => ("STOP", 0xcc241d),
            SeqState::Review => ("REC", 0xd79921),
            SeqState::Empty | SeqState::Playing | SeqState::Stopped => ("REC", 0x9d0006),
        }
    }

    pub fn play_label(&self) -> (&'static str, u32) {
        if self.is_playing() && self.state != SeqState::Overdub {
            ("STOP", 0xd79921)
        } else if self.state == SeqState::Empty {
            ("PLAY", 0x3c3836)
        } else {
            ("PLAY", 0x689d6a)
        }
    }

    pub fn push_note(&mut self, on: bool, channel: u8, note: u8, velocity: u8) {
        let Some(started) = self.take_started else {
            return;
        };
        self.push_note_at(on, channel, note, velocity, started.elapsed().as_secs_f64());
    }

    pub fn push_note_at(&mut self, on: bool, channel: u8, note: u8, velocity: u8, t: f64) {
        if !self.is_recording() {
            return;
        }
        if self.take_started.is_none() {
            return;
        }
        let channel = channel & 0x0f;
        if !self.record_source.allows_channel(channel) {
            return;
        }
        self.take.push(RecEvent {
            t: t.max(0.0),
            on,
            channel,
            note: note & 0x7f,
            velocity: if on { velocity.max(1).min(127) } else { 0 },
        });
        self.refresh_lines();
    }

    pub fn push_gesture(&mut self, phase: GesturePhase, owner: u8, x: f32, y: f32, mode: u8) {
        let Some(started) = self.take_started else {
            return;
        };
        if !self.is_recording() {
            return;
        }
        if !self.record_source.allows_gesture() {
            return;
        }
        let t = started.elapsed().as_secs_f64();
        if phase == GesturePhase::Move && t - self.last_gesture_t < 0.016 {
            let dx = x - self.take_gestures.last().map(|g| g.x).unwrap_or(x);
            let dy = y - self.take_gestures.last().map(|g| g.y).unwrap_or(y);
            if dx.abs() + dy.abs() < 0.012 {
                return;
            }
        }
        self.last_gesture_t = t;
        self.take_gestures.push(RecGesture {
            t: t.max(0.0),
            phase,
            owner,
            x: x.clamp(0.0, 1.0),
            y: y.clamp(0.0, 1.0),
            mode,
        });
        self.refresh_lines();
    }

    pub fn toggle_record(&mut self) -> SeqAction {
        match self.state {
            SeqState::RecBackbone => self.finish_backbone(),
            SeqState::Overdub => self.finish_overdub(),
            SeqState::Empty => self.start_backbone(),
            SeqState::Stopped | SeqState::Playing | SeqState::Review => self.start_overdub(),
        }
    }

    fn start_backbone(&mut self) -> SeqAction {
        self.take.clear();
        self.take_gestures.clear();
        self.last_gesture_t = -1.0;
        self.take_started = Some(std::time::Instant::now());
        self.state = SeqState::RecBackbone;
        self.refresh_lines();
        SeqAction::Stop
    }

    fn finish_backbone(&mut self) -> SeqAction {
        let wall = self
            .take_started
            .map(|t| t.elapsed().as_secs_f64())
            .unwrap_or(0.0);
        let last = self
            .take
            .iter()
            .map(|e| e.t)
            .chain(self.take_gestures.iter().map(|g| g.t))
            .fold(0.0_f64, f64::max);
        self.take_started = None;
        let raw_g = std::mem::take(&mut self.take_gestures);
        let (trimmed, gestures, length) =
            trim_take_with_gestures(&self.take, &raw_g, Some(wall.max(last)));
        self.take.clear();
        if (trimmed.is_empty() && gestures.is_empty()) || length <= 0.0 {
            self.state = SeqState::Empty;
            self.status = "empty take — try again".into();
            self.refresh_lines();
            return SeqAction::None;
        }
        let trimmed = close_open_notes(trimmed, length);
        let gestures = close_open_gestures(gestures, length);
        self.sequence.set_backbone(trimmed, gestures, length);
        // Wall-clock take length is rarely an exact bar; snap before the
        // 16-step drum normalize so note-repeat 1/4·1/2 lands on transport BPM.
        self.sequence.snap_cycle_len_to_bars(self.bpm);
        self.sequence.normalize_backbone_drums(self.bpm);
        self.state = SeqState::Playing;
        self.refresh_lines();
        let (events, length_ticks) = self.playback_wire(false);
        SeqAction::Upload {
            events,
            length_ticks,
            launch: true,
            immediate: false,
            voice_commit: true,
        }
    }

    fn start_overdub(&mut self) -> SeqAction {
        if self.sequence.is_empty() {
            return self.start_backbone();
        }
        if self.sequence.pending.is_some() {
            let _ = self.sequence.keep_pending();
        }
        self.take.clear();
        self.take_gestures.clear();
        self.last_gesture_t = -1.0;
        self.take_started = Some(std::time::Instant::now());
        self.sequence.pending = Some(SeqLayer {
            events: Vec::new(),
            gestures: Vec::new(),
            span: self.sequence.cycles.max(1),
            label: "pending".into(),
        });
        self.state = SeqState::Overdub;
        self.refresh_lines();
        let (events, length_ticks) = self.playback_wire(false);
        SeqAction::Upload {
            events,
            length_ticks,
            launch: true,
            immediate: true,
            voice_commit: false,
        }
    }

    pub fn finish_overdub(&mut self) -> SeqAction {
        self.take_started = None;
        let raw = std::mem::take(&mut self.take);
        let raw_g = std::mem::take(&mut self.take_gestures);
        if raw.is_empty() && raw_g.is_empty() {
            self.sequence.pending = None;
            self.state = SeqState::Playing;
            self.status = "empty overdub — dropped".into();
            self.refresh_lines();
            return SeqAction::None;
        }
        // Overdub is timed from take start ≈ loop restart (engine relaunches on
        // arm). Do NOT auto-trim — that would slam the first hit to t=0 and
        // destroy in-loop placement (Tk records phase, never trims overdubs).
        let span = if self.extend_mode {
            let take_len = raw
                .iter()
                .map(|e| e.t)
                .chain(raw_g.iter().map(|g| g.t))
                .fold(0.0_f64, f64::max)
                + 1e-3;
            cycles_for_take(take_len, self.sequence.cycle_len)
        } else {
            1
        };
        let span_secs = if self.extend_mode {
            span as f64 * self.sequence.cycle_len
        } else {
            self.sequence.cycle_len.max(0.05)
        };
        let closed = close_open_notes(raw, span_secs);
        let closed_g = close_open_gestures(raw_g, span_secs);
        // WRAP: fold into the locked backbone length. EXTEND: keep absolute
        // times and grow span — never fold a take onto its own start.
        let wrap = |t: f64| {
            if self.extend_mode {
                t
            } else {
                let c = self.sequence.cycle_len.max(1e-6);
                let mut w = t % c;
                // Exact cycle boundaries would modulo to the downbeat — keep
                // them just inside the end of this cycle so one take does not
                // also fire on its own start.
                if w < 1e-9 && t > 1e-9 {
                    w = (c - 1e-6).max(0.0);
                }
                w
            }
        };
        let events = closed
            .into_iter()
            .map(|mut e| {
                e.t = wrap(e.t);
                e
            })
            .collect();
        let gestures = closed_g
            .into_iter()
            .map(|mut g| {
                g.t = wrap(g.t);
                g
            })
            .collect();
        self.sequence.pending = Some(SeqLayer {
            events,
            gestures,
            span,
            label: "pending".into(),
        });
        // Grow the committed cycle count as soon as EXTEND review starts so
        // length nudges / undo see the longer loop even before KEEP.
        if span > self.sequence.cycles {
            self.sequence.cycles = span;
        }
        self.state = SeqState::Review;
        self.refresh_lines();
        let (wire, length_ticks) = self.playback_wire(true);
        SeqAction::Upload {
            events: wire,
            length_ticks,
            launch: true,
            immediate: false,
            voice_commit: true,
        }
    }

    pub fn keep(&mut self) -> SeqAction {
        if self.state == SeqState::Overdub {
            let _ = self.finish_overdub();
        }
        if !self.sequence.keep_pending() {
            self.status = "nothing to KEEP".into();
            return SeqAction::None;
        }
        if let Some(fm) = self.staged_voice_fm.take() {
            self.baked_fm = Some(fm);
        }
        self.state = SeqState::Playing;
        self.refresh_lines();
        let (events, length_ticks) = self.playback_wire(false);
        SeqAction::Upload {
            events,
            length_ticks,
            launch: true,
            immediate: false,
            voice_commit: false,
        }
    }

    pub fn drop(&mut self) -> SeqAction {
        if self.state == SeqState::Overdub {
            self.take_started = None;
            self.take.clear();
        }
        let had = self.sequence.drop_pending();
        self.staged_voice_fm = None;
        self.state = if self.sequence.is_empty() {
            SeqState::Empty
        } else {
            SeqState::Playing
        };
        self.status = if had {
            "overdub dropped".into()
        } else {
            "nothing to DROP".into()
        };
        self.refresh_lines();
        if self.sequence.is_empty() {
            SeqAction::Clear
        } else {
            let (events, length_ticks) = self.playback_wire(false);
            SeqAction::Upload {
                events,
                length_ticks,
                launch: true,
                immediate: false,
                voice_commit: false,
            }
        }
    }

    pub fn undo(&mut self) -> SeqAction {
        if !self.sequence.undo_layer() {
            self.status = "can't UNDO backbone — CLEAR instead".into();
            return SeqAction::None;
        }
        self.state = SeqState::Playing;
        self.refresh_lines();
        let (events, length_ticks) = self.playback_wire(false);
        SeqAction::Upload {
            events,
            length_ticks,
            launch: true,
            immediate: false,
            voice_commit: false,
        }
    }

    pub fn toggle_play(&mut self) -> SeqAction {
        if self.sequence.is_empty() {
            self.status = "nothing to play — REC a backbone first".into();
            return SeqAction::None;
        }
        if self.is_playing() && self.state != SeqState::Overdub {
            self.state = SeqState::Stopped;
            self.refresh_lines();
            return SeqAction::Stop;
        }
        if self.state == SeqState::Overdub {
            return SeqAction::None;
        }
        self.state = SeqState::Playing;
        self.refresh_lines();
        let (events, length_ticks) = self.playback_wire(self.has_pending());
        SeqAction::Upload {
            events,
            length_ticks,
            launch: true,
            immediate: false,
            voice_commit: false,
        }
    }

    pub fn stop_all(&mut self) -> SeqAction {
        if self.is_recording() {
            self.take_started = None;
            self.take.clear();
            self.take_gestures.clear();
        }
        self.state = if self.sequence.is_empty() {
            SeqState::Empty
        } else {
            SeqState::Stopped
        };
        self.refresh_lines();
        SeqAction::Stop
    }

    pub fn clear(&mut self) -> SeqAction {
        self.sequence.clear();
        self.take.clear();
        self.take_gestures.clear();
        self.take_started = None;
        self.baked_tone = None;
        self.baked_fm = None;
        self.staged_voice_fm = None;
        self.state = SeqState::Empty;
        self.refresh_lines();
        SeqAction::Clear
    }

    pub fn double_len(&mut self) -> SeqAction {
        if !self.sequence.set_cycles(self.sequence.cycles.saturating_mul(2)) {
            self.status = "can't LEN x2".into();
            return SeqAction::None;
        }
        self.refresh_lines();
        let (events, length_ticks) = self.playback_wire(false);
        SeqAction::Upload {
            events,
            length_ticks,
            launch: self.is_playing(),
            immediate: false,
            voice_commit: false,
        }
    }

    pub fn halve_len(&mut self) -> SeqAction {
        if !self.sequence.set_cycles(self.sequence.cycles / 2) {
            self.status = "can't LEN /2".into();
            return SeqAction::None;
        }
        self.refresh_lines();
        let (events, length_ticks) = self.playback_wire(false);
        SeqAction::Upload {
            events,
            length_ticks,
            launch: self.is_playing(),
            immediate: false,
            voice_commit: false,
        }
    }

    pub fn toggle_extend(&mut self) {
        self.extend_mode = !self.extend_mode;
        self.status = if self.extend_mode {
            "EXTEND grows loop · backbone tiles".into()
        } else {
            "WRAP folds into backbone length".into()
        };
    }

    pub fn toggle_cue_beep(&mut self) -> SeqAction {
        self.cue_beep = !self.cue_beep;
        self.status = if self.cue_beep {
            "BEEP on — sine marks loop start".into()
        } else {
            "BEEP off".into()
        };
        SeqAction::CueBeep(self.cue_beep)
    }

    pub fn nudge_bpm(&mut self, delta: f32) {
        self.bpm = (self.bpm + delta).clamp(40.0, 240.0);
        self.status = format!("tempo {:.0}", self.bpm);
    }

    pub fn has_backbone(&self) -> bool {
        !self.sequence.is_empty()
    }

    /// Backbone exists and grid editing is allowed (not while REC / REVIEW).
    pub fn backbone_grid_allowed(&self) -> bool {
        if !self.has_backbone() || self.is_recording() {
            return false;
        }
        matches!(self.state, SeqState::Playing | SeqState::Stopped)
    }

    pub fn backbone_grid_row_models(&self) -> &'static [DrumModel] {
        &BACKBONE_GRID_ROWS
    }

    pub fn backbone_grid_cell_on(
        &self,
        step: usize,
        row: usize,
        profile: &midi_core::ControllerProfile,
    ) -> bool {
        let midi = backbone_grid_midi_for_row(row, profile);
        self.sequence.backbone_grid_cell_on(step, row, midi)
    }

    /// Toggle one sixteenth cell on the backbone drum grid; re-uploads the clip.
    /// Caller must be on the SeqGrid page (`UiMode::SeqGrid`).
    pub fn toggle_backbone_grid_cell(
        &mut self,
        step: usize,
        row: usize,
        profile: &midi_core::ControllerProfile,
    ) -> SeqAction {
        if !self.backbone_grid_allowed() {
            self.status = "GRID needs a locked backbone".into();
            return SeqAction::None;
        }
        if step >= BACKBONE_GRID_STEPS || row >= BACKBONE_GRID_MAX_ROWS {
            return SeqAction::None;
        }
        let midi = backbone_grid_midi_for_row(row, profile);
        let voice = drum_model_for_note(midi);
        let changed = self.sequence.toggle_backbone_grid_cell(step, row, midi);
        if !changed {
            return SeqAction::None;
        }
        self.status = format!(
            "grid · {} step {}",
            voice.name(),
            step + 1
        );
        let was_playing = self.state == SeqState::Playing;
        self.refresh_lines();
        let (events, length_ticks) = self.playback_wire(false);
        SeqAction::Upload {
            events,
            length_ticks,
            launch: was_playing,
            immediate: was_playing,
            voice_commit: false,
        }
    }

    fn refresh_lines(&mut self) {
        self.layer_line = self.sequence.layer_line();
        let span = format!(
            "{:.2}s x {} = {:.2}s",
            self.sequence.cycle_len,
            self.sequence.cycles,
            self.sequence.total_len()
        );
        self.status = match self.state {
            SeqState::Empty => "REC a backbone groove, then overdub layers".into(),
            SeqState::RecBackbone => "REC BACKBONE — play, then REC again to lock length".into(),
            SeqState::Overdub => {
                format!("OVERDUB over {span} — KEEP to flatten, DROP to abandon")
            }
            SeqState::Review => format!(
                "REVIEW — {} new · KEEP or DROP",
                self.sequence
                    .pending
                    .as_ref()
                    .map(|p| p.events.len())
                    .unwrap_or(0)
            ),
            SeqState::Playing => format!("playing {span}"),
            SeqState::Stopped => format!("stopped · {span}"),
        };
    }
}

fn trim_take_with_gestures(
    events: &[RecEvent],
    gestures: &[RecGesture],
    take_end: Option<f64>,
) -> (Vec<RecEvent>, Vec<RecGesture>, f64) {
    let (trimmed, length) = if events.is_empty() && !gestures.is_empty() {
        let dummy: Vec<RecEvent> = gestures
            .iter()
            .filter(|g| g.phase == GesturePhase::Down)
            .map(|g| RecEvent {
                t: g.t,
                on: true,
                channel: 0,
                note: 0,
                velocity: 1,
            })
            .collect();
        let (_, length) = trim_loop_take_ended(&dummy, 0.35, 0.05, 2.0, take_end);
        (Vec::new(), length)
    } else {
        trim_loop_take_ended(events, 0.35, 0.05, 2.0, take_end)
    };
    if length <= 0.0 {
        return (Vec::new(), Vec::new(), 0.0);
    }
    let t0 = events
        .iter()
        .filter(|e| e.on)
        .map(|e| e.t)
        .chain(
            gestures
                .iter()
                .filter(|g| g.phase == GesturePhase::Down)
                .map(|g| g.t),
        )
        .fold(f64::INFINITY, f64::min);
    let t0 = if t0.is_finite() { t0 } else { 0.0 };
    let shifted_g: Vec<RecGesture> = gestures
        .iter()
        .filter(|g| g.t >= t0 - 1e-6)
        .map(|g| RecGesture {
            t: (g.t - t0).max(0.0),
            ..*g
        })
        .filter(|g| g.t <= length + 1e-6)
        .collect();
    (trimmed, shifted_g, length)
}

/// Trim leading/trailing dead space from a free-timing take (Tk `trim_loop_take`).
///
/// - Shift so the first note-on starts at t=0.
/// - Trailing silence after the last note-on is capped to the largest inter-onset
///   gap (so a slow finger on STOP does not inflate the loop).
/// - Note-offs after the last hit are kept; trail is measured from ons.
/// - Notes still held at STOP are content: pass `take_end` so a held chord is
///   not crushed into a ~350 ms attack loop.
pub fn trim_loop_take(
    events: &[RecEvent],
    default_gap: f64,
    min_gap: f64,
    max_gap: f64,
) -> (Vec<RecEvent>, f64) {
    trim_loop_take_ended(events, default_gap, min_gap, max_gap, None)
}

pub fn trim_loop_take_ended(
    events: &[RecEvent],
    default_gap: f64,
    min_gap: f64,
    max_gap: f64,
    take_end: Option<f64>,
) -> (Vec<RecEvent>, f64) {
    if events.is_empty() {
        return (Vec::new(), 0.0);
    }
    let mut ons: Vec<f64> = events.iter().filter(|e| e.on).map(|e| e.t).collect();
    ons.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    if ons.is_empty() {
        let t0 = events.iter().map(|e| e.t).fold(f64::INFINITY, f64::min);
        let shifted: Vec<RecEvent> = events
            .iter()
            .map(|e| RecEvent {
                t: (e.t - t0).max(0.0),
                on: e.on,
                channel: e.channel,
                note: e.note,
                velocity: e.velocity,
            })
            .collect();
        let length = shifted.iter().map(|e| e.t).fold(0.0_f64, f64::max) + min_gap;
        return (shifted, length.max(min_gap));
    }

    let t0 = ons[0];
    let gaps: Vec<f64> = ons
        .windows(2)
        .map(|w| w[1] - w[0])
        .filter(|g| *g > 0.0)
        .collect();
    let trail = if gaps.is_empty() {
        default_gap.clamp(min_gap, max_gap)
    } else {
        gaps.into_iter()
            .fold(f64::NEG_INFINITY, f64::max)
            .clamp(min_gap, max_gap)
    };

    let last_on = *ons.last().unwrap();
    let last_ev = events.iter().map(|e| e.t).fold(f64::NEG_INFINITY, f64::max);
    let hanging = notes_still_held(events);
    let end_abs = if hanging {
        match take_end {
            Some(end) if end > t0 + min_gap => end.max(last_ev),
            _ => (last_on + trail).max(last_ev + 0.01),
        }
    } else {
        (last_on + trail).max(last_ev + 0.01)
    };
    let length = (end_abs - t0).max(min_gap);

    let mut shifted: Vec<RecEvent> = events
        .iter()
        .filter(|e| e.t >= t0 - 1e-6)
        .map(|e| RecEvent {
            t: (e.t - t0).max(0.0),
            on: e.on,
            channel: e.channel,
            note: e.note,
            velocity: e.velocity,
        })
        .filter(|e| e.t <= length + 1e-6)
        .collect();
    if shifted.is_empty() {
        return (Vec::new(), 0.0);
    }
    shifted.sort_by(|a, b| {
        a.t.partial_cmp(&b.t)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| match (a.on, b.on) {
                (false, true) => std::cmp::Ordering::Less,
                (true, false) => std::cmp::Ordering::Greater,
                _ => a.channel.cmp(&b.channel).then(a.note.cmp(&b.note)),
            })
    });
    (shifted, length)
}

fn notes_still_held(events: &[RecEvent]) -> bool {
    let mut held = std::collections::HashSet::<(u8, u8)>::new();
    for ev in events {
        let key = (ev.channel, ev.note);
        if ev.on {
            held.insert(key);
        } else {
            held.remove(&key);
        }
    }
    !held.is_empty()
}

/// Give every note-on a note-off inside `span` (a take can end mid-note).
pub fn close_open_notes(events: Vec<RecEvent>, span: f64) -> Vec<RecEvent> {
    if span <= 0.0 {
        return events;
    }
    let mut held: std::collections::HashMap<(u8, u8), f64> = std::collections::HashMap::new();
    for ev in &events {
        let key = (ev.channel, ev.note);
        if ev.on {
            held.insert(key, ev.t);
        } else {
            held.remove(&key);
        }
    }
    if held.is_empty() {
        return events;
    }
    let end = (span - 1e-3).max(0.0);
    let mut out = events;
    for ((channel, note), on_t) in held {
        out.push(RecEvent {
            t: (on_t + 1e-3).max(end),
            on: false,
            channel,
            note,
            velocity: 0,
        });
    }
    out.sort_by(|a, b| {
        a.t.partial_cmp(&b.t)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| match (a.on, b.on) {
                (false, true) => std::cmp::Ordering::Less,
                (true, false) => std::cmp::Ordering::Greater,
                _ => a.channel.cmp(&b.channel).then(a.note.cmp(&b.note)),
            })
    });
    out
}

fn close_open_gestures(mut gestures: Vec<RecGesture>, span: f64) -> Vec<RecGesture> {
    if span <= 0.0 {
        return gestures;
    }
    let mut open: std::collections::HashSet<u8> = std::collections::HashSet::new();
    for g in &gestures {
        match g.phase {
            GesturePhase::Down => {
                open.insert(g.owner);
            }
            GesturePhase::Up => {
                open.remove(&g.owner);
            }
            GesturePhase::Move => {}
        }
    }
    let end = (span - 1e-3).max(0.0);
    for owner in open {
        let mode = gestures
            .iter()
            .rev()
            .find(|g| g.owner == owner)
            .map(|g| g.mode)
            .unwrap_or(0);
        let (x, y) = gestures
            .iter()
            .rev()
            .find(|g| g.owner == owner)
            .map(|g| (g.x, g.y))
            .unwrap_or((0.5, 0.5));
        gestures.push(RecGesture {
            t: end,
            phase: GesturePhase::Up,
            owner,
            x,
            y,
            mode,
        });
    }
    gestures.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap_or(std::cmp::Ordering::Equal));
    gestures
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantize_step_wraps_loop_boundary_to_downbeat() {
        let cycle = 2.0;
        let step = cycle / BACKBONE_GRID_STEPS as f64; // one bar @ 120 → 16ths
        assert_eq!(quantize_step(0.0, step, cycle), 0);
        assert_eq!(quantize_step(0.5, step, cycle), 4); // quarter
        assert_eq!(quantize_step(2.0, step, cycle), 0); // bar boundary → downbeat
        // Late hit still in the last 16th cell must not fold to step 0.
        assert_eq!(quantize_step(2.0 - 1e-9, step, cycle), 15);
        let late_in_15 = 15.0 * step + step * 0.8;
        assert_eq!(quantize_step(late_in_15, step, cycle), 15);
    }

    #[test]
    fn snap_cycle_len_pads_to_whole_bars() {
        let mut seq = SeqModel::new();
        seq.bpm = 120.0;
        assert!(matches!(seq.toggle_record(), SeqAction::Stop));
        for t in [0.0_f64, 0.5, 1.0, 1.5] {
            seq.push_note_at(true, DRUM, 36, 100, t);
            seq.push_note_at(false, DRUM, 36, 0, t + 0.02);
        }
        // Stop a little after the last hit so trim length is not an exact bar.
        seq.take_started = Some(std::time::Instant::now() - std::time::Duration::from_millis(1800));
        match seq.toggle_record() {
            SeqAction::Upload { length_ticks, .. } => {
                assert_eq!(
                    length_ticks % (PPQ * 4),
                    0,
                    "expected whole bars, ticks={length_ticks}"
                );
            }
            other => panic!("expected upload, got {other:?}"),
        }
    }

    /// One-bar quarter groove; last hit may sit a few ms past the grid after live play.
    fn finish_one_bar_quarter_backbone(
        seq: &mut SeqModel,
        stop_after_ms: u64,
        last_hit_at: f64,
    ) -> u32 {
        seq.bpm = 120.0;
        assert!(matches!(seq.toggle_record(), SeqAction::Stop));
        for t in [0.0_f64, 0.5, 1.0] {
            seq.push_note_at(true, DRUM, 36, 100, t);
            seq.push_note_at(false, DRUM, 36, 0, t + 0.02);
        }
        seq.push_note_at(true, DRUM, 36, 100, last_hit_at);
        seq.push_note_at(false, DRUM, 36, 0, last_hit_at + 0.02);
        seq.take_started = Some(
            std::time::Instant::now() - std::time::Duration::from_millis(stop_after_ms),
        );
        match seq.toggle_record() {
            SeqAction::Upload { length_ticks, .. } => length_ticks,
            other => panic!("expected upload, got {other:?}"),
        }
    }

    #[test]
    fn backbone_locks_one_bar_when_stop_is_early_on_time_or_late() {
        let one_bar = PPQ * 4;
        let late_last = 1.52;
        for stop_ms in [700_u64, 1800, 3200] {
            let mut seq = SeqModel::new();
            let length_ticks = finish_one_bar_quarter_backbone(&mut seq, stop_ms, late_last);
            assert_eq!(
                length_ticks, one_bar,
                "stop after {stop_ms}ms must stay one bar, got {length_ticks} ticks (extra bar gap)"
            );
        }
    }

    #[test]
    fn backbone_trim_slack_does_not_promote_to_second_bar() {
        let events = vec![
            RecEvent {
                t: 0.0,
                on: true,
                channel: DRUM,
                note: 36,
                velocity: 100,
            },
            RecEvent {
                t: 0.02,
                on: false,
                channel: DRUM,
                note: 36,
                velocity: 0,
            },
            RecEvent {
                t: 0.5,
                on: true,
                channel: DRUM,
                note: 36,
                velocity: 100,
            },
            RecEvent {
                t: 0.52,
                on: false,
                channel: DRUM,
                note: 36,
                velocity: 0,
            },
            RecEvent {
                t: 1.0,
                on: true,
                channel: DRUM,
                note: 36,
                velocity: 100,
            },
            RecEvent {
                t: 1.02,
                on: false,
                channel: DRUM,
                note: 36,
                velocity: 0,
            },
            RecEvent {
                t: 1.52,
                on: true,
                channel: DRUM,
                note: 36,
                velocity: 100,
            },
            RecEvent {
                t: 1.54,
                on: false,
                channel: DRUM,
                note: 36,
                velocity: 0,
            },
        ];
        let (_, trimmed_len) = trim_loop_take(&events, 0.35, 0.05, 2.0);
        assert!(
            trimmed_len > 2.0 && trimmed_len < 2.1,
            "trail slack should barely clear one bar, got {trimmed_len}"
        );
        let mut seq = Sequence::default();
        seq.set_backbone(events.clone(), Vec::new(), trimmed_len);
        seq.snap_cycle_len_to_bars(120.0);
        let bar = 2.0;
        assert!(
            (seq.cycle_len - bar).abs() < 1e-6,
            "must not snap a ~2.04s take to two bars, got {}",
            seq.cycle_len
        );
    }

    #[test]
    fn collapse_strips_sub_sixteenth_chatter() {
        // Three hits inside one 16th cell (~0.125s at 120) must collapse.
        let mut ev = vec![
            RecEvent {
                t: 0.0,
                on: true,
                channel: DRUM,
                note: 36,
                velocity: 100,
            },
            RecEvent {
                t: 0.04,
                on: true,
                channel: DRUM,
                note: 36,
                velocity: 100,
            },
            RecEvent {
                t: 0.08,
                on: true,
                channel: DRUM,
                note: 36,
                velocity: 100,
            },
        ];
        collapse_drum_repeat_bursts(&mut ev, 120.0);
        let ons = ev.iter().filter(|e| e.on).count();
        assert_eq!(ons, 1);
    }

    #[test]
    fn collapse_keeps_eighth_hats() {
        let mut ev: Vec<RecEvent> = (0..8)
            .map(|i| RecEvent {
                t: i as f64 * 0.25,
                on: true,
                channel: DRUM,
                note: 42,
                velocity: 90,
            })
            .collect();
        collapse_drum_repeat_bursts(&mut ev, 120.0);
        let ons = ev.iter().filter(|e| e.on).count();
        assert_eq!(ons, 8, "musical 8ths must not be treated as a repeat burst");
    }

    #[test]
    fn backbone_quantize_keeps_eighth_spaced_drums() {
        let mut seq = SeqModel::new();
        seq.bpm = 120.0;
        assert!(matches!(seq.toggle_record(), SeqAction::Stop));
        for t in [0.0_f64, 0.25, 0.5, 0.75] {
            seq.push_note_at(true, DRUM, 42, 90, t);
            seq.push_note_at(false, DRUM, 42, 0, t + 0.02);
        }
        match seq.toggle_record() {
            SeqAction::Upload { events, .. } => {
                let hats = events.iter().filter(|e| e.on && e.note == 42).count();
                assert_eq!(
                    hats, 4,
                    "8th hats should land on four 16th cells, got {events:?}"
                );
            }
            other => panic!("expected upload, got {other:?}"),
        }
    }

    #[test]
    fn backbone_quantize_collapses_same_sixteenth_chatter() {
        let mut seq = SeqModel::new();
        seq.bpm = 120.0;
        assert!(matches!(seq.toggle_record(), SeqAction::Stop));
        // Three onsets inside the first 16th cell → one quantized kick.
        for t in [0.0_f64, 0.03, 0.06] {
            seq.push_note_at(true, DRUM, 36, 100, t);
            seq.push_note_at(false, DRUM, 36, 0, t + 0.01);
        }
        match seq.toggle_record() {
            SeqAction::Upload { events, .. } => {
                let kicks = events.iter().filter(|e| e.on && e.note == 36).count();
                assert_eq!(
                    kicks, 1,
                    "sub-16th chatter should collapse to one cell, got {events:?}"
                );
            }
            other => panic!("expected upload, got {other:?}"),
        }
    }

    #[test]
    fn backbone_grid_allowed_when_playing() {
        let seq = seeded_backbone();
        assert_eq!(seq.state, SeqState::Playing);
        assert!(seq.backbone_grid_allowed());
    }

    #[test]
    fn backbone_grid_toggle_after_stop() {
        let mut seq = seeded_backbone();
        seq.state = SeqState::Stopped;
        let profile = midi_core::ControllerProfile::generic();
        let snare_row = 13;
        assert!(!seq.backbone_grid_cell_on(4, snare_row, &profile));
        assert!(matches!(
            seq.toggle_backbone_grid_cell(4, snare_row, &profile),
            SeqAction::Upload {
                launch: false,
                immediate: false,
                ..
            }
        ));
        assert!(seq.backbone_grid_cell_on(4, snare_row, &profile));
        assert!(matches!(
            seq.toggle_backbone_grid_cell(4, snare_row, &profile),
            SeqAction::Upload {
                launch: false,
                immediate: false,
                ..
            }
        ));
        assert!(!seq.backbone_grid_cell_on(4, snare_row, &profile));
    }

    #[test]
    fn backbone_grid_toggle_while_playing_relaunches_clip() {
        let mut seq = seeded_backbone();
        assert_eq!(seq.state, SeqState::Playing);
        let profile = midi_core::ControllerProfile::generic();
        let snare_row = 13;
        assert!(matches!(
            seq.toggle_backbone_grid_cell(4, snare_row, &profile),
            SeqAction::Upload {
                launch: true,
                immediate: true,
                ..
            }
        ));
    }

    #[test]
    fn backbone_grid_kick_row_toggles_every_step() {
        let kick_row = BACKBONE_GRID_ROWS
            .iter()
            .position(|m| *m == DrumModel::Kick)
            .expect("kick row");
        let mut seq = seeded_backbone();
        seq.state = SeqState::Stopped;
        let profile = midi_core::ControllerProfile::generic();
        for step in 0..BACKBONE_GRID_STEPS {
            assert!(!seq.backbone_grid_cell_on(step, kick_row, &profile));
            assert!(matches!(
                seq.toggle_backbone_grid_cell(step, kick_row, &profile),
                SeqAction::Upload { .. }
            ));
            assert!(
                seq.backbone_grid_cell_on(step, kick_row, &profile),
                "kick step {step} should turn on"
            );
            assert!(matches!(
                seq.toggle_backbone_grid_cell(step, kick_row, &profile),
                SeqAction::Upload { .. }
            ));
            assert!(
                !seq.backbone_grid_cell_on(step, kick_row, &profile),
                "kick step {step} should turn off"
            );
        }
    }

    #[test]
    fn backbone_grid_toggle_off_late_kick_in_last_sixteenth() {
        let kick_row = BACKBONE_GRID_ROWS
            .iter()
            .position(|m| *m == DrumModel::Kick)
            .expect("kick row");
        let profile = midi_core::ControllerProfile::generic();
        let kick_note = profile.note_for_phrase_cell(kick_row);
        let cycle = 2.0;
        let step_dt = cycle / BACKBONE_GRID_STEPS as f64;
        let late_t = 15.0 * step_dt + step_dt * 0.85;
        let mut seq = SeqModel::new();
        seq.bpm = 120.0;
        seq.seed_playing_backbone(
            vec![RecEvent {
                t: late_t,
                on: true,
                channel: DRUM_CHANNEL,
                note: kick_note,
                velocity: 110,
            }],
            cycle,
        );
        seq.state = SeqState::Stopped;
        assert!(
            seq.backbone_grid_cell_on(15, kick_row, &profile),
            "late kick must light step 15"
        );
        assert!(matches!(
            seq.toggle_backbone_grid_cell(15, kick_row, &profile),
            SeqAction::Upload { .. }
        ));
        assert!(
            !seq.backbone_grid_cell_on(15, kick_row, &profile),
            "toggle off must clear late kick on step 15"
        );
    }

    #[test]
    fn kaoss_gesture_backbone_uploads_touch_events() {
        let mut seq = SeqModel::new();
        assert!(matches!(seq.toggle_record(), SeqAction::Stop));
        seq.push_gesture(GesturePhase::Down, 1, 0.2, 0.8, 0);
        std::thread::sleep(std::time::Duration::from_millis(40));
        seq.push_gesture(GesturePhase::Move, 1, 0.7, 0.3, 0);
        seq.push_gesture(GesturePhase::Up, 1, 0.7, 0.3, 0);
        match seq.toggle_record() {
            SeqAction::Upload { events, .. } => {
                assert!(
                    events.iter().any(|e| e.touch.as_deref() == Some("down")),
                    "backbone should carry a Kaoss down, got {events:?}"
                );
                assert!(events.iter().any(|e| e.touch.as_deref() == Some("up")));
            }
            other => panic!("expected upload, got {other:?}"),
        }
        assert_eq!(seq.state, SeqState::Playing);
        assert!(
            seq.backbone_grid_allowed(),
            "grid should be openable as soon as backbone is locked"
        );
    }

    #[test]
    fn backbone_then_overdub_keep() {
        let mut seq = SeqModel::new();
        assert!(matches!(seq.toggle_record(), SeqAction::Stop));
        seq.push_note(true, 9, 36, 100);
        std::thread::sleep(std::time::Duration::from_millis(40));
        seq.push_note(false, 9, 36, 0);
        assert!(matches!(seq.toggle_record(), SeqAction::Upload { .. }));
        assert_eq!(seq.state, SeqState::Playing);
        assert!(seq.backbone_grid_allowed());
        assert_eq!(
            seq.chrome_rec_label(),
            ("REC", 0x9d0006),
            "chrome REC must stay record-ready after the backbone, not gray"
        );

        assert!(matches!(seq.toggle_record(), SeqAction::Upload { .. }));
        assert_eq!(seq.state, SeqState::Overdub);
        seq.push_note(true, 9, 37, 100);
        std::thread::sleep(std::time::Duration::from_millis(20));
        seq.push_note(false, 9, 37, 0);
        let _ = seq.finish_overdub();
        assert!(seq.has_pending() || seq.state == SeqState::Review);
        assert!(matches!(seq.keep(), SeqAction::Upload { .. }));
        assert_eq!(seq.layer_count(), 2);
    }

    const DRUM: u8 = jambox_core::DRUM_CHANNEL;

    fn hit(t: f64, note: u8) -> [RecEvent; 2] {
        [
            RecEvent { t, on: true, channel: DRUM, note, velocity: 110 },
            RecEvent { t: t + 0.02, on: false, channel: DRUM, note, velocity: 0 },
        ]
    }

    /// A 2 s backbone (120 BPM: 1 s = 2 * PPQ ticks) with a kick on the downbeat.
    fn seeded_backbone() -> SeqModel {
        let mut seq = SeqModel::new();
        seq.bpm = 120.0;
        seq.seed_playing_backbone(hit(0.0, 36).to_vec(), 2.0);
        seq
    }

    fn on_ticks(events: &[WireClipEvent], note: u8) -> Vec<u32> {
        let mut ticks: Vec<u32> = events
            .iter()
            .filter(|e| e.on && e.note == note)
            .map(|e| e.tick)
            .collect();
        ticks.sort_unstable();
        ticks
    }

    fn expect_upload(action: SeqAction) -> (Vec<WireClipEvent>, u32, bool) {
        match action {
            SeqAction::Upload { events, length_ticks, immediate, .. } => {
                (events, length_ticks, immediate)
            }
            other => panic!("expected upload, got {other:?}"),
        }
    }

    #[test]
    fn overdub_arm_restarts_the_loop_now_not_on_the_qnt_grid() {
        let mut seq = seeded_backbone();
        let (_, _, immediate) = expect_upload(seq.toggle_record());
        assert!(
            immediate,
            "overdub times hits from the REC press; a bar-quantized relaunch would shift them"
        );
    }

    #[test]
    fn only_the_overdub_arm_ignores_the_launch_grid() {
        let mut seq = seeded_backbone();
        assert!(matches!(seq.toggle_record(), SeqAction::Upload { immediate: true, .. }));
        seq.push_note_at(true, DRUM, 38, 100, 0.5);
        seq.push_note_at(false, DRUM, 38, 0, 0.52);
        let (_, _, review_immediate) = expect_upload(seq.toggle_record());
        assert!(!review_immediate, "REVIEW playback still honours QNT");
        let (_, _, keep_immediate) = expect_upload(seq.keep());
        assert!(!keep_immediate, "KEEP still honours QNT");
        seq.state = SeqState::Stopped;
        let (_, _, play_immediate) = expect_upload(seq.toggle_play());
        assert!(!play_immediate, "PLAY still honours QNT");
    }

    #[test]
    fn overdub_plays_back_exactly_the_hits_that_were_recorded() {
        let mut seq = seeded_backbone();
        let _ = seq.toggle_record();
        // Snare at 0.5 s, hat just before the loop end, and one on the downbeat.
        for (t, note) in [(0.0, 42), (0.5, 38), (1.0, 38), (1.998, 46)] {
            for ev in hit(t, note) {
                seq.push_note_at(ev.on, ev.channel, ev.note, ev.velocity, ev.t);
            }
        }
        let (events, length_ticks, _) = expect_upload(seq.toggle_record());
        assert_eq!(length_ticks, 3840);
        assert_eq!(on_ticks(&events, 36), vec![0], "backbone kick untouched");
        assert_eq!(on_ticks(&events, 38), vec![960, 1920]);
        assert_eq!(on_ticks(&events, 42), vec![0]);
        assert_eq!(on_ticks(&events, 46), vec![3836]);
        let offs = events.iter().filter(|e| !e.on).count();
        let ons = events.iter().filter(|e| e.on).count();
        assert_eq!(ons, offs, "every hit has exactly one release");
        assert_eq!(ons, 5);
        let (events, _, _) = expect_upload(seq.keep());
        assert_eq!(events.iter().filter(|e| e.on).count(), 5, "KEEP adds nothing");
    }

    #[test]
    fn dropping_an_overdub_leaves_only_the_backbone_hits() {
        let mut seq = seeded_backbone();
        let _ = seq.toggle_record();
        for ev in hit(0.5, 38) {
            seq.push_note_at(ev.on, ev.channel, ev.note, ev.velocity, ev.t);
        }
        let _ = seq.toggle_record();
        let (events, _, _) = expect_upload(seq.drop());
        assert_eq!(on_ticks(&events, 36), vec![0]);
        assert!(on_ticks(&events, 38).is_empty(), "dropped pass must not linger");
    }

    #[test]
    fn a_second_overdub_pass_does_not_replay_the_first_take_twice() {
        let mut seq = seeded_backbone();
        let _ = seq.toggle_record();
        for ev in hit(0.5, 38) {
            seq.push_note_at(ev.on, ev.channel, ev.note, ev.velocity, ev.t);
        }
        let _ = seq.toggle_record();
        let _ = seq.keep();
        let _ = seq.toggle_record();
        for ev in hit(1.5, 42) {
            seq.push_note_at(ev.on, ev.channel, ev.note, ev.velocity, ev.t);
        }
        let _ = seq.toggle_record();
        let (events, _, _) = expect_upload(seq.keep());
        assert_eq!(on_ticks(&events, 38), vec![960]);
        assert_eq!(on_ticks(&events, 42), vec![2880]);
        assert_eq!(on_ticks(&events, 36), vec![0]);
    }

    #[test]
    fn extend_mode_take_plays_each_hit_once() {
        let mut seq = seeded_backbone();
        seq.toggle_extend();
        let _ = seq.toggle_record();
        for ev in hit(0.25, 38) {
            seq.push_note_at(ev.on, ev.channel, ev.note, ev.velocity, ev.t);
        }
        for ev in hit(2.5, 42) {
            seq.push_note_at(ev.on, ev.channel, ev.note, ev.velocity, ev.t);
        }
        let _ = seq.toggle_record();
        let (events, length_ticks, _) = expect_upload(seq.keep());
        assert_eq!(length_ticks, 7680, "two cycles");
        assert_eq!(on_ticks(&events, 42), vec![4800]);
        assert_eq!(
            on_ticks(&events, 38),
            vec![480],
            "a 2-cycle take plays once per 2-cycle pass, not once per cycle"
        );
        assert_eq!(
            on_ticks(&events, 36),
            vec![0, 3840],
            "EXTEND keeps the backbone tiling across the longer loop"
        );
    }

    #[test]
    fn extend_review_tiles_backbone_before_keep() {
        let mut seq = seeded_backbone();
        seq.toggle_extend();
        let _ = seq.toggle_record();
        for ev in hit(0.25, 38) {
            seq.push_note_at(ev.on, ev.channel, ev.note, ev.velocity, ev.t);
        }
        for ev in hit(2.5, 42) {
            seq.push_note_at(ev.on, ev.channel, ev.note, ev.velocity, ev.t);
        }
        let (events, length_ticks, _) = expect_upload(seq.toggle_record());
        assert_eq!(length_ticks, 7680, "REVIEW already spans two cycles");
        assert_eq!(on_ticks(&events, 36), vec![0, 3840]);
        assert_eq!(on_ticks(&events, 38), vec![480]);
        assert_eq!(on_ticks(&events, 42), vec![4800]);
    }

    #[test]
    fn wrap_mode_fold_does_not_also_fire_on_take_start() {
        let mut seq = seeded_backbone();
        assert!(!seq.extend_mode);
        let _ = seq.toggle_record();
        // Hit exactly one cycle after the take start — must stay at the end
        // of the backbone cycle, not also land on the downbeat.
        for ev in hit(2.0, 38) {
            seq.push_note_at(ev.on, ev.channel, ev.note, ev.velocity, ev.t);
        }
        let _ = seq.toggle_record();
        let (events, length_ticks, _) = expect_upload(seq.keep());
        assert_eq!(length_ticks, 3840, "WRAP keeps the original backbone length");
        assert_eq!(on_ticks(&events, 36), vec![0]);
        let snare = on_ticks(&events, 38);
        assert_eq!(snare.len(), 1, "one take → one hit, got {snare:?}");
        assert!(
            snare[0] > 3000,
            "cycle-boundary hit must not fold onto the downbeat, got {}",
            snare[0]
        );
    }

    #[test]
    fn undo_cannot_remove_backbone() {
        let mut seq = SeqModel::new();
        seq.sequence.set_backbone(
            vec![RecEvent {
                t: 0.0,
                on: true,
                channel: 9,
                note: 36,
                velocity: 100,
            }],
            Vec::new(),
            1.0,
        );
        seq.state = SeqState::Stopped;
        assert!(matches!(seq.undo(), SeqAction::None));
    }

    #[test]
    fn trim_drops_leading_silence_and_caps_trail() {
        let events = vec![
            RecEvent {
                t: 0.40,
                on: true,
                channel: 9,
                note: 36,
                velocity: 100,
            },
            RecEvent {
                t: 0.50,
                on: false,
                channel: 9,
                note: 36,
                velocity: 0,
            },
            RecEvent {
                t: 0.75,
                on: true,
                channel: 9,
                note: 38,
                velocity: 100,
            },
            RecEvent {
                t: 0.85,
                on: false,
                channel: 9,
                note: 38,
                velocity: 0,
            },
        ];
        let (trimmed, length) = trim_loop_take(&events, 0.35, 0.05, 2.0);
        assert!((trimmed[0].t).abs() < 1e-6, "first on at 0");
        // Inter-onset gap is 0.35s → trail 0.35; length ≈ 0.35 + 0.35 = 0.70
        assert!(
            length < 1.0,
            "trail capped by inter-onset gap, got {length}"
        );
        assert!(
            trimmed.iter().any(|e| e.note == 38 && e.on),
            "second hit kept"
        );
    }

    #[test]
    fn trim_keeps_hanging_note_off_past_trail() {
        let events = vec![
            RecEvent {
                t: 1.0,
                on: true,
                channel: 0,
                note: 60,
                velocity: 100,
            },
            RecEvent {
                t: 1.9,
                on: false,
                channel: 0,
                note: 60,
                velocity: 0,
            },
        ];
        let (trimmed, length) = trim_loop_take(&events, 0.35, 0.05, 2.0);
        assert!(
            length >= 0.89,
            "held note-off must extend past default trail, got {length}"
        );
        assert!(trimmed.iter().any(|e| !e.on && e.note == 60));
    }

    #[test]
    fn trim_single_hit_uses_default_gap() {
        let events = vec![
            RecEvent {
                t: 1.0,
                on: true,
                channel: 0,
                note: 60,
                velocity: 100,
            },
            RecEvent {
                t: 1.1,
                on: false,
                channel: 0,
                note: 60,
                velocity: 0,
            },
        ];
        let (trimmed, length) = trim_loop_take(&events, 0.35, 0.05, 2.0);
        assert!((trimmed[0].t).abs() < 1e-6);
        assert!(
            (length - 0.35).abs() < 0.05,
            "single-hit trail ≈ default, got {length}"
        );
    }

    #[test]
    fn trim_held_chord_keeps_take_length() {
        let events = vec![
            RecEvent {
                t: 0.20,
                on: true,
                channel: 0,
                note: 72,
                velocity: 110,
            },
            RecEvent {
                t: 0.20,
                on: true,
                channel: 0,
                note: 76,
                velocity: 110,
            },
            RecEvent {
                t: 0.21,
                on: true,
                channel: 0,
                note: 79,
                velocity: 110,
            },
        ];
        let crushed = trim_loop_take(&events, 0.35, 0.05, 2.0);
        assert!(
            crushed.1 < 0.5,
            "without take_end a held chord still caps to the default trail, got {}",
            crushed.1
        );
        let (trimmed, length) = trim_loop_take_ended(&events, 0.35, 0.05, 2.0, Some(3.2));
        assert!(
            (length - 3.0).abs() < 0.05,
            "held chord must keep the take, got {length}"
        );
        assert_eq!(trimmed.iter().filter(|e| e.on).count(), 3);
    }

    #[test]
    fn held_chord_backbone_keeps_the_take_length() {
        let mut seq = SeqModel::new();
        assert!(matches!(seq.toggle_record(), SeqAction::Stop));
        seq.push_note(true, 0, 72, 110);
        seq.push_note(true, 0, 76, 110);
        seq.push_note(true, 0, 79, 110);
        std::thread::sleep(std::time::Duration::from_millis(800));
        match seq.toggle_record() {
            SeqAction::Upload { length_ticks, .. } => {
                // 120 BPM, PPQ=480 → 0.8s is 768 ticks. The old trail cap was ~336.
                assert!(
                    length_ticks >= 600,
                    "held chord must not crush to a ~350ms scratch loop, got {length_ticks} ticks"
                );
            }
            other => panic!("expected upload, got {other:?}"),
        }
    }

    #[test]
    fn close_open_notes_adds_missing_offs() {
        let events = vec![RecEvent {
            t: 0.0,
            on: true,
            channel: 0,
            note: 60,
            velocity: 100,
        }];
        let closed = close_open_notes(events, 1.0);
        assert_eq!(closed.len(), 2);
        assert!(!closed[1].on);
        assert!((closed[1].t - 0.999).abs() < 0.01);
    }

    #[test]
    fn cue_beep_does_not_inject_clip_midi() {
        let mut seq = SeqModel::new();
        seq.sequence.set_backbone(
            vec![RecEvent {
                t: 0.0,
                on: true,
                channel: 9,
                note: 36,
                velocity: 100,
            }],
            Vec::new(),
            1.0,
        );
        seq.state = SeqState::Playing;
        match seq.toggle_cue_beep() {
            SeqAction::CueBeep(true) => {}
            other => panic!("expected CueBeep, got {other:?}"),
        }
        let (events, _) = seq.playback_wire(false);
        assert_eq!(
            events.iter().filter(|e| e.on).count(),
            1,
            "only the backbone kick should be in the wire clip"
        );
        let snap = seq.snapshot().expect("sequence should snapshot");
        assert_eq!(snap.0.len(), 1, "export must not add a beep note");
    }

    #[test]
    fn cue_beep_off_by_default() {
        let seq = SeqModel::new();
        assert!(!seq.cue_beep);
    }

    #[test]
    fn record_source_defaults_to_both() {
        let seq = SeqModel::new();
        assert_eq!(seq.record_source, SeqRecordSource::Both);
    }

    #[test]
    fn voice_only_skips_drum_hits_during_overdub() {
        let mut seq = seeded_backbone();
        seq.record_source = SeqRecordSource::Voice;
        assert!(matches!(seq.toggle_record(), SeqAction::Upload { immediate: true, .. }));
        seq.push_note_at(true, DRUM, 38, 100, 0.25);
        seq.push_note_at(false, DRUM, 38, 0, 0.27);
        seq.push_note_at(true, 0, 60, 100, 0.5);
        seq.push_note_at(false, 0, 60, 0, 0.7);
        assert_eq!(seq.recorded_on_notes(), vec![60]);
        let (events, _, _) = expect_upload(seq.toggle_record());
        assert!(
            events.iter().any(|e| e.on && e.note == 60 && e.channel != DRUM),
            "melody should land in the take"
        );
        assert!(
            !events.iter().any(|e| e.on && e.note == 38),
            "drum hits must not enter the take when SRC=VOICE"
        );
        // Playback of the prior backbone kick is still in the clip.
        assert!(
            events.iter().any(|e| e.on && e.note == 36 && e.channel == DRUM),
            "already-recorded drums must still play"
        );
    }

    #[test]
    fn drums_only_skips_melody_and_gestures() {
        let mut seq = seeded_backbone();
        seq.record_source = SeqRecordSource::Drums;
        assert!(matches!(seq.toggle_record(), SeqAction::Upload { immediate: true, .. }));
        seq.push_note_at(true, 0, 72, 110, 0.2);
        seq.push_note_at(false, 0, 72, 0, 0.4);
        seq.push_gesture(GesturePhase::Down, 1, 0.3, 0.5, 0);
        seq.push_note_at(true, DRUM, 37, 100, 0.5);
        seq.push_note_at(false, DRUM, 37, 0, 0.52);
        assert_eq!(seq.recorded_on_notes(), vec![37]);
        assert_eq!(seq.recorded_gesture_count(), 0);
    }

}
