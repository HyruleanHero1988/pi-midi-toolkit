//! DJ page: touch remote for the engine's two decks plus the track picker.
//!
//! Audio, beat analysis, and MPK pad/knob routing all live in jambox-engine
//! (`knob_map "dj"`); this side only sends requests and draws status.

use std::time::{Duration, Instant};

use jambox_core::{
    dj_grid_cell, loop_label, DjButton, DjParam, DjSampleMode, DJ_DEFAULT_SAMPLER, DJ_KNOB_PARAMS,
    DJ_LOOP_EXP_MAX, DJ_SAMPLER_SLOTS,
};
use jambox_protocol::{DjDeckStatusReply, DjInfoReply, DjStatusReply};

use crate::client::Outbox;

/// Shortest loop the length chip offers; shorter ones come from HALVE.
pub const DJ_CHIP_EXP_MIN: i8 = -2;
/// A touched slider shows the finger's value this long before status takes over.
const SLIDER_HOLD: Duration = Duration::from_millis(300);
const PAD_FLASH_FRAMES: u8 = 10;

/// What the shared library picker is loading into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DjPickerTarget {
    Deck(u8),
    Sample(u8),
}

#[derive(Debug, Default)]
pub struct DjUi {
    /// Target the picker is loading, if open. The picker browses
    /// `LibraryState::entries` with `LibraryState::selected` as its cursor.
    pub picker: Option<DjPickerTarget>,
    pub info: DjInfoReply,
    info_requested: Option<u32>,
    pub pad_flash: [u8; 8],
    /// Screen Bank A pads held down right now.
    pub pad_held: [bool; 8],
    pub sample_flash: [u8; DJ_SAMPLER_SLOTS],
    pub sample_held: [bool; DJ_SAMPLER_SLOTS],
    /// Paths / titles / modes for Bank B slots (session + load requests).
    pub sample_path: [String; DJ_SAMPLER_SLOTS],
    pub sample_title: [String; DJ_SAMPLER_SLOTS],
    pub sample_mode: [DjSampleMode; DJ_SAMPLER_SLOTS],
    sampler_level_local: Option<(f32, Instant)>,
    pub slider_tap: Option<(usize, Instant)>,
    slider_local: [Option<(f32, Instant)>; 8],
    /// Chip taps not yet reflected in status (rapid taps keep stepping).
    loop_base_local: [Option<(i8, Instant)>; 2],
    /// Waveform drag in progress: deck and target (0..1 of the track).
    pub scrub: Option<(u8, f32)>,
    /// Seek just sent; drawn as the playhead until status catches up.
    seek_local: [Option<(f32, Instant)>; 2],
    /// First LOAD tap, waiting to see whether a second one makes it a restart.
    load_tap: Option<(u8, Instant)>,
    /// TEMPO slider under a finger: slider index and the last x sent.
    tempo_drag: Option<(usize, i32)>,
}

/// What a LOAD tap did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadTap {
    /// First tap on a loaded deck: the picker opens once the double-tap window passes.
    Pending,
    /// Second tap inside the window: back to the start, no picker.
    Restart,
    /// Empty deck: nothing to restart, so the picker opens right away.
    OpenNow,
}

/// What a pad does while LOAD SONG is open (the deck pads come back on close).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowseAction {
    /// Load the selected track into the target deck and close.
    Load,
    /// Preview the selected track through the cue path; again to stop.
    Preview,
    /// Cycle the sort (name / artist / title / length …).
    Sort,
    Cancel,
    PageUp,
    Up,
    Down,
    PageDown,
}

/// By grid cell: 0–3 are the top row (MPK pads 5–8), 4–7 the bottom row
/// (pads 1–4), so pad 1 is LOAD.
pub const BROWSE_PADS: [BrowseAction; 8] = [
    BrowseAction::PageUp,
    BrowseAction::Up,
    BrowseAction::Down,
    BrowseAction::PageDown,
    BrowseAction::Load,
    BrowseAction::Preview,
    BrowseAction::Sort,
    BrowseAction::Cancel,
];

impl BrowseAction {
    pub fn for_cell(index: usize) -> Option<Self> {
        BROWSE_PADS.get(index).copied()
    }

    pub fn label(self, deck: usize, previewing: bool) -> String {
        match self {
            BrowseAction::Load => format!("LOAD {}", deck_letter(deck)),
            BrowseAction::Preview if previewing => "STOP".into(),
            BrowseAction::Preview => "PREVIEW".into(),
            BrowseAction::Sort => "SORT".into(),
            BrowseAction::Cancel => "CANCEL".into(),
            BrowseAction::PageUp => "PAGE UP".into(),
            BrowseAction::Up => "UP".into(),
            BrowseAction::Down => "DOWN".into(),
            BrowseAction::PageDown => "PAGE DOWN".into(),
        }
    }
}

pub fn deck_letter(deck: usize) -> char {
    if deck == 0 {
        'A'
    } else {
        'B'
    }
}

pub fn deck_color(deck: usize) -> u32 {
    if deck == 0 {
        0x458588
    } else {
        0xd65d0e
    }
}

/// `m:ss`, clamped to non-negative.
pub fn clock(sec: f32) -> String {
    let total = sec.max(0.0) as u32;
    format!("{}:{:02}", total / 60, total % 60)
}

pub fn slider_value(status: &DjStatusReply, index: usize) -> f32 {
    match DJ_KNOB_PARAMS[index.min(7)] {
        DjParam::Crossfader => status.crossfader,
        DjParam::Master => status.master,
        DjParam::Sampler => status.sampler.level,
        DjParam::Level(d) => status.decks[d as usize].level,
        DjParam::Filter(d) => status.decks[d as usize].filter,
        // From the % so a SYNC value past the range is not pinned to 0..1.
        DjParam::Tempo(d) => {
            jambox_core::tempo_unit(1.0 + status.decks[d as usize].tempo_pct as f64 / 100.0) as f32
        }
    }
}

pub fn tempo_slider_index(deck: usize) -> Option<usize> {
    DJ_KNOB_PARAMS
        .iter()
        .position(|p| *p == DjParam::Tempo(deck as u8))
}

/// Short label with the live value, in knob order.
pub fn slider_label(index: usize, value: f32) -> String {
    match DJ_KNOB_PARAMS[index.min(7)] {
        DjParam::Crossfader => "XFADE".to_string(),
        DjParam::Master => format!("MASTER {:.0}%", value * 100.0),
        DjParam::Sampler => format!("SAMPLER {:.0}%", value * 100.0),
        DjParam::Level(d) => format!("{} LEVEL {:.0}", deck_letter(d as usize), value * 100.0),
        DjParam::Filter(d) => {
            let letter = deck_letter(d as usize);
            let off = (value - 0.5).abs() < 0.03;
            if off {
                format!("{letter} FILTER")
            } else if value < 0.5 {
                format!("{letter} LP {:.0}", (0.5 - value) * 200.0)
            } else {
                format!("{letter} HP {:.0}", (value - 0.5) * 200.0)
            }
        }
        DjParam::Tempo(d) => format!(
            "{} TEMPO {:+.1}%",
            deck_letter(d as usize),
            (jambox_core::tempo_ratio_unclamped(value as f64) - 1.0) * 100.0
        ),
    }
}

/// Pad label: CUE / SYNC turn into HALVE / DOUBLE while that deck loops.
pub fn pad_label(deck: &DjDeckStatusReply, deck_index: usize, button: DjButton) -> String {
    let letter = deck_letter(deck_index);
    let looping = deck.loop_active;
    match button {
        DjButton::Play if deck.playing => format!("{letter} PAUSE"),
        DjButton::Play => format!("{letter} PLAY"),
        DjButton::Cue if looping => format!("{letter} HALVE"),
        DjButton::Cue => format!("{letter} CUE"),
        DjButton::Sync if looping => format!("{letter} DOUBLE"),
        DjButton::Sync => format!("{letter} SYNC"),
        DjButton::Loop if deck.loop_capturing => format!("{letter} CAPTURE"),
        DjButton::Loop => format!("{letter} LOOP {}", loop_length_label(deck)),
    }
}

/// `1/8`, `4`, … for beat loops; a held capture shows its free length in beats.
pub fn loop_length_label(deck: &DjDeckStatusReply) -> String {
    if deck.loop_active && deck.loop_captured {
        let b = deck.loop_beats.max(0.0);
        if b >= 10.0 {
            format!("{b:.1}")
        } else {
            format!("{b:.2}")
        }
    } else {
        loop_label(deck.loop_exp).to_string()
    }
}

impl DjUi {
    pub fn set_info(&mut self, info: DjInfoReply) {
        self.info = info;
    }

    pub fn deck_info(&self, deck: usize) -> Option<&jambox_protocol::DjDeckInfo> {
        self.info.decks.get(deck)
    }

    /// Per frame on the DJ page: refetch titles/overviews when the engine's
    /// generation moves, and fade pad flashes.
    pub fn tick(&mut self, status: &DjStatusReply, outbox: &mut Outbox) {
        if status.info_gen != self.info.gen && self.info_requested != Some(status.info_gen) {
            self.info_requested = Some(status.info_gen);
            outbox.dj_info();
        }
        for flash in &mut self.pad_flash {
            *flash = flash.saturating_sub(1);
        }
        for flash in &mut self.sample_flash {
            *flash = flash.saturating_sub(1);
        }
        // Pull titles the loader finished into local slot labels.
        for (i, info) in self.info.samples.iter().enumerate().take(DJ_SAMPLER_SLOTS) {
            if !info.title.is_empty() {
                self.sample_title[i] = info.title.clone();
            }
            if !info.path.is_empty() {
                self.sample_path[i] = info.path.clone();
            }
            if let Some(mode) = DjSampleMode::parse(&info.mode) {
                self.sample_mode[i] = mode;
            }
        }
    }

    pub fn flash_pad(&mut self, index: usize) {
        if let Some(f) = self.pad_flash.get_mut(index) {
            *f = PAD_FLASH_FRAMES;
        }
    }

    pub fn flash_sample(&mut self, index: usize) {
        if let Some(f) = self.sample_flash.get_mut(index) {
            *f = PAD_FLASH_FRAMES;
        }
    }

    pub fn pad(&mut self, index: usize, down: bool, outbox: &mut Outbox) {
        let Some((deck, button)) = dj_grid_cell(index) else {
            return;
        };
        self.pad_held[index] = down;
        if down {
            self.flash_pad(index);
        }
        outbox.dj_pad(deck, button, down);
    }

    pub fn sample_pad(&mut self, index: usize, down: bool, outbox: &mut Outbox) {
        let index = index.min(DJ_SAMPLER_SLOTS - 1);
        self.sample_held[index] = down;
        if down {
            self.flash_sample(index);
        }
        outbox.dj_sample_pad(index as u8, down);
    }

    pub fn set_sample_mode(&mut self, index: usize, mode: DjSampleMode, outbox: &mut Outbox) {
        let index = index.min(DJ_SAMPLER_SLOTS - 1);
        self.sample_mode[index] = mode;
        outbox.dj_sample_mode(index as u8, mode);
    }

    pub fn cycle_sample_mode(&mut self, index: usize, outbox: &mut Outbox) -> DjSampleMode {
        let index = index.min(DJ_SAMPLER_SLOTS - 1);
        let next = match self.sample_mode[index] {
            DjSampleMode::OneShot => DjSampleMode::Gate,
            DjSampleMode::Gate => DjSampleMode::Loop,
            DjSampleMode::Loop => DjSampleMode::OneShot,
        };
        self.set_sample_mode(index, next, outbox);
        next
    }

    pub fn set_sampler_level(&mut self, value: f32, outbox: &mut Outbox) {
        let value = value.clamp(0.0, 1.0);
        self.sampler_level_local = Some((value, Instant::now()));
        outbox.dj_param(DjParam::Sampler, value);
    }

    pub fn shown_sampler_level(&self, status: &DjStatusReply) -> f32 {
        match self.sampler_level_local {
            Some((value, at)) if at.elapsed() < SLIDER_HOLD => value,
            _ => status.sampler.level,
        }
    }

    pub fn sample_label(&self, index: usize) -> String {
        let index = index.min(DJ_SAMPLER_SLOTS - 1);
        let mode = match self.sample_mode[index] {
            DjSampleMode::OneShot => "1",
            DjSampleMode::Gate => "G",
            DjSampleMode::Loop => "L",
        };
        if self.sample_title[index].is_empty() {
            format!("S{} ·", index + 1)
        } else {
            let t = &self.sample_title[index];
            let short = if t.chars().count() > 8 {
                format!("{}…", t.chars().take(7).collect::<String>())
            } else {
                t.clone()
            };
            format!("{mode} {short}")
        }
    }

    pub fn set_slider(&mut self, index: usize, value: f32, outbox: &mut Outbox) {
        let value = value.clamp(0.0, 1.0);
        let Some(param) = DJ_KNOB_PARAMS.get(index).copied() else {
            return;
        };
        self.slider_local[index] = Some((value, Instant::now()));
        outbox.dj_param(param, value);
    }

    /// TEMPO touch is relative like the knob: touching sends nothing, and a
    /// drag moves the value from where it is (e.g. the SYNC result).
    pub fn start_tempo_drag(&mut self, index: usize, px: i32) {
        self.tempo_drag = Some((index, px));
    }

    pub fn drag_tempo(
        &mut self,
        status: &DjStatusReply,
        index: usize,
        px: i32,
        width: i32,
        outbox: &mut Outbox,
    ) {
        let Some(DjParam::Tempo(deck)) = DJ_KNOB_PARAMS.get(index).copied() else {
            return;
        };
        let last = match self.tempo_drag {
            Some((i, last)) if i == index => last,
            _ => px,
        };
        self.tempo_drag = Some((index, px));
        let delta = (px - last) as f32 / width.max(1) as f32;
        if delta == 0.0 {
            return;
        }
        let from = self.shown_slider(status, index);
        let to = (from + delta).clamp(from.min(0.0), from.max(1.0));
        self.slider_local[index] = Some((to, Instant::now()));
        outbox.dj_tempo_nudge(deck, delta);
    }

    pub fn reset_slider(&mut self, index: usize, outbox: &mut Outbox) {
        if let Some(param) = DJ_KNOB_PARAMS.get(index) {
            self.set_slider(index, param.default_value(), outbox);
        }
    }

    pub fn shown_slider(&self, status: &DjStatusReply, index: usize) -> f32 {
        match self.slider_local.get(index).copied().flatten() {
            Some((value, at)) if at.elapsed() < SLIDER_HOLD => value,
            _ => slider_value(status, index),
        }
    }

    /// Length the next loop starts at (`2^exp` beats).
    pub fn loop_base(&self, status: &DjStatusReply, deck: usize) -> i8 {
        let deck = deck.min(1);
        match self.loop_base_local[deck] {
            Some((exp, at)) if at.elapsed() < SLIDER_HOLD => exp,
            _ => status.decks[deck].loop_exp,
        }
    }

    /// Length chip: 1/4 → 1/2 → 1 → 2 → 4 → 8 → 1/4. Applies to the next loop.
    pub fn cycle_loop_base(
        &mut self,
        status: &DjStatusReply,
        deck: usize,
        outbox: &mut Outbox,
    ) -> i8 {
        let deck = deck.min(1);
        let current = self.loop_base(status, deck);
        let next = if current >= DJ_LOOP_EXP_MAX {
            DJ_CHIP_EXP_MIN
        } else {
            (current + 1).max(DJ_CHIP_EXP_MIN)
        };
        self.loop_base_local[deck] = Some((next, Instant::now()));
        outbox.dj_loop_len(deck as u8, next);
        next
    }

    /// `loaded`: the deck has a track. `window`: the slider double-tap window.
    pub fn tap_load(
        &mut self,
        deck: u8,
        loaded: bool,
        now: Instant,
        window: Duration,
        outbox: &mut Outbox,
    ) -> LoadTap {
        let deck = deck.min(1);
        if !loaded {
            self.load_tap = None;
            return LoadTap::OpenNow;
        }
        match self.load_tap.take() {
            Some((prev, at)) if prev == deck && now.duration_since(at) <= window => {
                self.seek(deck, 0.0, outbox);
                LoadTap::Restart
            }
            _ => {
                self.load_tap = Some((deck, now));
                LoadTap::Pending
            }
        }
    }

    /// Deck whose single LOAD tap has outlived the double-tap window.
    pub fn due_load(&mut self, now: Instant, window: Duration) -> Option<u8> {
        match self.load_tap {
            Some((deck, at)) if now.duration_since(at) > window => {
                self.load_tap = None;
                Some(deck)
            }
            _ => None,
        }
    }

    pub fn cancel_load_tap(&mut self) {
        self.load_tap = None;
    }

    pub fn load_pending(&self, deck: usize) -> bool {
        matches!(self.load_tap, Some((d, _)) if d as usize == deck)
    }

    pub fn seek(&mut self, deck: u8, pos: f32, outbox: &mut Outbox) {
        let deck = deck.min(1);
        let pos = pos.clamp(0.0, 1.0);
        self.seek_local[deck as usize] = Some((pos, Instant::now()));
        outbox.dj_seek(deck, pos);
    }

    /// Waveform drag: the needle follows the finger; the deck only jumps on
    /// release, so the audio gets one crossfaded seek instead of a stream.
    pub fn scrub_to(&mut self, deck: u8, pos: f32) {
        self.scrub = Some((deck.min(1), pos.clamp(0.0, 1.0)));
    }

    pub fn finish_scrub(&mut self, outbox: &mut Outbox) {
        if let Some((deck, pos)) = self.scrub.take() {
            self.seek(deck, pos, outbox);
        }
    }

    /// Drag target while scrubbing this deck.
    pub fn scrub_target(&self, deck: usize) -> Option<f32> {
        self.scrub
            .filter(|(d, _)| *d as usize == deck)
            .map(|(_, pos)| pos)
    }

    /// Playhead (0..1) to draw: a fresh seek wins over status for a moment.
    pub fn shown_position(&self, status: &DjStatusReply, deck: usize) -> f32 {
        let deck = deck.min(1);
        match self.seek_local[deck] {
            Some((pos, at)) if at.elapsed() < SLIDER_HOLD => pos,
            _ => {
                let d = &status.decks[deck];
                if d.duration_sec > 0.0 {
                    (d.position_sec / d.duration_sec).clamp(0.0, 1.0)
                } else {
                    0.0
                }
            }
        }
    }

    pub fn open_picker(&mut self, deck: u8) {
        self.load_tap = None;
        self.picker = Some(DjPickerTarget::Deck(deck.min(1)));
    }

    pub fn open_sample_picker(&mut self, slot: u8) {
        self.load_tap = None;
        self.picker = Some(DjPickerTarget::Sample(slot.min(DJ_SAMPLER_SLOTS as u8 - 1)));
    }

    pub fn close_picker(&mut self) {
        self.picker = None;
    }

    pub fn picker_deck(&self) -> Option<u8> {
        match self.picker {
            Some(DjPickerTarget::Deck(d)) => Some(d),
            _ => None,
        }
    }

    pub fn picker_sample(&self) -> Option<u8> {
        match self.picker {
            Some(DjPickerTarget::Sample(s)) => Some(s),
            _ => None,
        }
    }
}

pub fn sample_mode_default() -> DjSampleMode {
    DjSampleMode::OneShot
}

pub fn default_sampler_level() -> f32 {
    DJ_DEFAULT_SAMPLER
}

#[cfg(test)]
mod tests {
    use super::*;
    use jambox_protocol::Request;

    #[test]
    fn info_is_fetched_once_per_generation() {
        let mut ui = DjUi::default();
        let mut outbox = Outbox::new();
        let mut status = DjStatusReply::default();
        ui.tick(&status, &mut outbox);
        assert!(outbox.take().is_empty(), "nothing loaded yet");
        status.info_gen = 3;
        ui.tick(&status, &mut outbox);
        ui.tick(&status, &mut outbox);
        let sent = outbox.take();
        assert_eq!(
            sent.iter().filter(|r| matches!(r, Request::DjInfo)).count(),
            1
        );
        ui.set_info(DjInfoReply {
            gen: 3,
            decks: Vec::new(),
            samples: Vec::new(),
        });
        ui.tick(&status, &mut outbox);
        assert!(outbox.take().is_empty());
    }

    #[test]
    fn screen_pads_mirror_the_mpk() {
        let mut ui = DjUi::default();
        let mut outbox = Outbox::new();
        ui.pad(0, true, &mut outbox);
        ui.pad(7, false, &mut outbox);
        let sent = outbox.take();
        assert!(matches!(
            &sent[0],
            Request::DjPad { deck: 0, button, down: true } if button == "play"
        ));
        assert!(matches!(
            &sent[1],
            Request::DjPad { deck: 1, button, down: false } if button == "loop"
        ));
    }

    #[test]
    fn sliders_send_knob_order_params() {
        let mut ui = DjUi::default();
        let mut outbox = Outbox::new();
        for index in 0..8 {
            ui.set_slider(index, 0.25, &mut outbox);
        }
        let names: Vec<(String, u8)> = outbox
            .take()
            .into_iter()
            .filter_map(|r| match r {
                Request::DjParam { param, deck, .. } => Some((param, deck)),
                _ => None,
            })
            .collect();
        let want = [
            ("xfade", 0),
            ("level", 0),
            ("filter", 0),
            ("tempo", 0),
            ("master", 0),
            ("level", 1),
            ("filter", 1),
            ("tempo", 1),
        ];
        assert_eq!(names.len(), 8);
        for ((name, deck), (wn, wd)) in names.iter().zip(want) {
            assert_eq!((name.as_str(), *deck), (wn, wd));
        }
        assert_eq!(ui.shown_slider(&DjStatusReply::default(), 3), 0.25);
    }

    #[test]
    fn loop_chip_cycles_quarter_to_eight_beats() {
        let mut ui = DjUi::default();
        let mut outbox = Outbox::new();
        let mut status = DjStatusReply::default();
        status.decks[0].loop_exp = jambox_core::DJ_LOOP_EXP_DEFAULT;
        let mut seen = Vec::new();
        for _ in 0..6 {
            seen.push(loop_label(ui.cycle_loop_base(&status, 0, &mut outbox)));
        }
        assert_eq!(seen, ["8", "1/4", "1/2", "1", "2", "4"]);
        let sent = outbox.take();
        assert!(matches!(
            sent.last(),
            Some(Request::DjLoopLen { deck: 0, exp: 2 })
        ));
    }

    #[test]
    fn pads_relabel_while_looping() {
        let mut deck = DjDeckStatusReply {
            loop_exp: -3,
            ..Default::default()
        };
        assert_eq!(pad_label(&deck, 0, DjButton::Cue), "A CUE");
        deck.loop_active = true;
        assert_eq!(pad_label(&deck, 0, DjButton::Cue), "A HALVE");
        assert_eq!(pad_label(&deck, 0, DjButton::Sync), "A DOUBLE");
        assert_eq!(pad_label(&deck, 0, DjButton::Loop), "A LOOP 1/8");
        deck.loop_captured = true;
        deck.loop_beats = 3.271;
        assert_eq!(pad_label(&deck, 1, DjButton::Loop), "B LOOP 3.27");
        deck.loop_beats = 12.04;
        assert_eq!(pad_label(&deck, 1, DjButton::Loop), "B LOOP 12.0");
        deck.loop_active = false;
        deck.loop_captured = false;
        deck.loop_capturing = true;
        assert_eq!(pad_label(&deck, 1, DjButton::Loop), "B CAPTURE");
        assert_eq!(pad_label(&deck, 1, DjButton::Cue), "B CUE");
    }

    #[test]
    fn browse_pads_put_load_on_pad_one() {
        // Pad 1 (note 36) is grid cell 4, pad 5 (note 40) is cell 0.
        assert_eq!(BrowseAction::for_cell(4), Some(BrowseAction::Load));
        assert_eq!(BrowseAction::for_cell(5), Some(BrowseAction::Preview));
        assert_eq!(BrowseAction::for_cell(6), Some(BrowseAction::Sort));
        assert_eq!(BrowseAction::for_cell(7), Some(BrowseAction::Cancel));
        assert_eq!(BrowseAction::for_cell(0), Some(BrowseAction::PageUp));
        assert_eq!(BrowseAction::for_cell(3), Some(BrowseAction::PageDown));
        assert_eq!(BrowseAction::Load.label(1, false), "LOAD B");
        assert_eq!(BrowseAction::Preview.label(0, true), "STOP");
    }
}
