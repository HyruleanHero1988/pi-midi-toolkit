//! DJ deck and shared library browser.

use super::{
    clean_fm_patch_name, Finger, FmUndo, KaossFxReleaseTail, KaossFxSpring, NativeModel,
};
use crate::arp::ArpUi;
use crate::chords::{self, ChordSpec, Overlay as ChordsOverlay, QualityRow, PALETTE_SLOTS};
use crate::client::Outbox;
use crate::font::FontStyle;
use crate::host::{self, HostTask};
use crate::kaoss_ui::{self, KaossPicker, KaossProgramFilter, KAOSS_PROGRAMS};
use crate::layout::{Hit, Layout, Rect, Surface, NAV_H, SCREEN_H};
use crate::mode::UiMode;
use crate::phrases::{self, PhrasePad};
use crate::presets::{self, PresetSnapshot};
use crate::screensaver;
use crate::scroll::{self, ScrollCoast, ScrollEnd, ScrollGesture, ScrollKind, ScrollPhase, TOUCH_SCROLL_THRESH_PX};
use crate::seq::{SeqAction, SeqModel, SEQ_CLIP_SLOT, SEQ_DRUM_MIX_SLOT, SEQ_KAOSS_MIX_SLOT};
use crate::session::{self, ClipQuantize, OutMode, SessionState};
use crate::song_viz::{self, VizNote};
use crate::songs::{self, SONG_CLIP_SLOT};
use crate::voice_bake;
use crate::waves;
use jambox_core::{drum_model_for_note, hw_repeat_owner, kaoss_scale, note_at_x, scale_notes, stick_note_x, tempo_fx_delay_unit, tempo_fx_flanger_rate_unit, tempo_fx_grid_label, tempo_fx_tone_lfo_unit, velocity_at_y, DrumKit, DrumMacros, DrumModel, DRUM_MODEL_COUNT, DRUM_PREVIEW_SAMPLES, DRUM_PREVIEW_SR};
use jambox_protocol::{AudioDevicesReply, MidiNotice, MidiPortsReply, RepeatDivision, RepeatPhase, StatusReply, TouchPhase, WireClipEvent, WireClipVoice};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};


impl NativeModel {
    pub fn ensure_library_loaded(&mut self) {
        self.ensure_library_loaded_with(None);
    }
    pub fn ensure_library_loaded_with(&mut self, outbox: Option<&mut Outbox>) {
        let presets_dir = presets::presets_dir_from_env();
        self.preset_occupied = presets::list_occupied(&presets_dir);
        let songs_dir = songs::songs_dir_from_env();
        self.set_song_files(songs::list_songs(&songs_dir));
        if self.wave_names.len() <= 4 {
            self.wave_names = waves::list_wave_names(&waves::waves_dirs_from_env());
        }
        if self.wave_bank.is_none() {
            // Full catalog bank (builtins + wav dirs) so scope A/B indices match the picker.
            let mut bank = waves::load_wave_bank(&waves::waves_dirs_from_env());
            // Prefer bank order (skips files that failed to decode).
            if bank.len() > self.wave_names.len() || self.wave_names.len() <= 4 {
                self.wave_names = bank.names().to_vec();
            }
            let max = bank.len().saturating_sub(1);
            bank.set_morph_pair(
                (self.morph_a as usize).min(max),
                (self.morph_b as usize).min(max),
            );
            bank.set_morph(self.synth_params[0]);
            bank.rebuild_morph();
            self.wave_bank = Some(bank);
        }
        if !self.session_loaded {
            if let Some(outbox) = outbox {
                self.session_loaded = true;
                if let Some(s) = session::load(&session::session_path_from_env()) {
                    self.apply_session(&s, outbox);
                }
            }
        }
        self.panel_backlight.ensure_lit();
    }
    fn apply_dj_midi(&mut self, notice: &MidiNotice, outbox: &mut Outbox) -> bool {
        if self.mode != UiMode::Dj {
            return false;
        }
        let kind = notice.kind.to_ascii_lowercase();
        let profile = self.profile_for_notice(notice);
        let pad_channel = midi_core::is_wire_pad_channel(notice.channel);
        if kind.contains("note") {
            if !pad_channel {
                return false;
            }
            let on = (kind == "note_on" || kind == "noteon") && notice.velocity.unwrap_or(0) > 0;
            if on {
                if let Some(index) = notice.note.and_then(|n| profile.punch_index_for_pad(n)) {
                    self.dj.flash_pad(index);
                    if self.dj.picker.is_some() {
                        if let Some(action) = crate::dj::BrowseAction::for_cell(index) {
                            self.dj_browse(action, outbox);
                        }
                    }
                    self.mark_dirty();
                }
            }
            return true;
        }
        if kind.contains("pressure") {
            return pad_channel;
        }
        if kind == "control_change" || kind == "cc" {
            if !profile.knobs_on_channel(notice.channel) {
                return false;
            }
            let Some(knob) = notice.control.and_then(|cc| profile.knob_index(cc)) else {
                return false;
            };
            if knob == 0 && self.dj.picker.is_some() {
                let raw = notice.value.unwrap_or(0).min(127) as u8;
                let steps = self.browser_knob.steps(profile.knob_encoding, raw);
                self.browser_step(steps, outbox);
            }
            return true;
        }
        false
    }
    fn poll_dj_load(&mut self, now: Instant) {
        if let Some(deck) = self.dj.due_load(now, Self::SLIDER_DOUBLE_TAP) {
            if self.dj.picker.is_none() {
                self.open_dj_picker(deck);
                self.mark_dirty();
            }
        }
    }
    pub(crate) fn open_dj_picker_for_test(&mut self, deck: u8) {
        self.dj.open_picker(deck);
        self.browser_knob.reset();
    }
    fn open_dj_picker(&mut self, deck: u8) {
        self.library.rescan();
        self.dj.open_picker(deck);
        self.browser_knob.reset();
        self.status_line = if self.library.entries.is_empty() {
            format!("no tracks in {}", self.library.browse_dir.display())
        } else {
            format!(
                "load deck {}: {} tracks",
                crate::dj::deck_letter(deck as usize),
                self.library.entries.len()
            )
        };
        self.mark_dirty();
    }
    fn load_dj_selection(&mut self, outbox: &mut Outbox) {
        let Some(deck) = self.dj.picker else {
            return;
        };
        let index = self.library.selected;
        let Some(entry) = self.library.entries.get(index) else {
            self.status_line = "no track to load".into();
            return;
        };
        let title = self.library.row_label(index);
        outbox.dj_load(deck, &entry.path, &title);
        self.status_line = format!("deck {} ← {}", crate::dj::deck_letter(deck as usize), title);
        self.close_dj_picker(outbox);
    }
    fn close_dj_picker(&mut self, outbox: &mut Outbox) {
        if self.library.previewing() {
            self.library.stop_preview(outbox);
        }
        self.dj.close_picker();
        self.browser_hold = None;
        self.mark_dirty();
    }
    fn dj_browse(&mut self, action: crate::dj::BrowseAction, outbox: &mut Outbox) {
        use crate::dj::BrowseAction as A;
        match action {
            A::Load => self.load_dj_selection(outbox),
            A::Preview => {
                if self.library.previewing() {
                    self.library.stop_preview(outbox);
                } else {
                    self.library.preview_selected(outbox);
                }
                self.status_line = self.library.status_line.clone();
            }
            A::Sort => {
                self.library.cycle_sort();
                self.status_line = self.library.status_line.clone();
            }
            A::Cancel => {
                self.close_dj_picker(outbox);
                self.status_line = "load cancelled".into();
            }
            A::PageUp => self.browser_page(-1, outbox),
            A::Up => self.browser_step(-1, outbox),
            A::Down => self.browser_step(1, outbox),
            A::PageDown => self.browser_page(1, outbox),
        }
    }
    pub fn browser_layout(&self) -> Option<crate::browser::BrowserLayout> {
        match self.mode {
            UiMode::Library => Some(self.layout.library_browser()),
            UiMode::Dj if self.dj.picker.is_some() => Some(self.layout.dj_browser()),
            UiMode::Songs if !self.song_viz_open => Some(self.layout.song_browser()),
            _ => None,
        }
    }
    pub fn browser_cursor(&self) -> (usize, usize) {
        if self.mode == UiMode::Songs {
            (self.song_files.len(), self.song_selected)
        } else {
            (self.library.entries.len(), self.library.selected)
        }
    }
    fn browser_select(&mut self, idx: usize, outbox: &mut Outbox) {
        let (len, selected) = self.browser_cursor();
        if idx >= len || idx == selected {
            return;
        }
        if self.mode == UiMode::Songs {
            self.select_song(idx, outbox);
        } else {
            self.library.select_index(idx);
            self.status_line = self.library.status_line.clone();
        }
    }
    fn browser_step(&mut self, delta: isize, outbox: &mut Outbox) {
        if delta == 0 {
            return;
        }
        let (len, selected) = self.browser_cursor();
        self.browser_select(crate::browser::step(selected, delta, len), outbox);
    }
    fn browser_page(&mut self, pages: isize, outbox: &mut Outbox) {
        let Some(browser) = self.browser_layout() else {
            return;
        };
        let (len, selected) = self.browser_cursor();
        let next = crate::browser::page_step(selected, pages, browser.rows(), len);
        self.browser_select(next, outbox);
    }
    fn on_browser_hit(
        &mut self,
        hit: crate::browser::BrowserHit,
        slot: usize,
        id: i32,
        gesture: u32,
        px: i32,
        py: i32,
        outbox: &mut Outbox,
    ) {
        use crate::browser::{BrowserHit, HoldRepeat};
        match hit {
            BrowserHit::Up | BrowserHit::Down => {
                let dir = if hit == BrowserHit::Up { -1 } else { 1 };
                self.tap_ui(slot, id, gesture, px, py);
                self.fingers[slot].surface = Surface::BrowserHold;
                self.browser_hold = Some((slot, HoldRepeat::start(dir, Instant::now())));
                self.browser_step(dir, outbox);
            }
            BrowserHit::BarButton => {
                self.tap_ui(slot, id, gesture, px, py);
                if let Some(deck) = self.dj.picker {
                    let deck = 1 - deck.min(1);
                    self.dj.picker = Some(deck);
                    self.status_line =
                        format!("load to deck {}", crate::dj::deck_letter(deck as usize));
                }
            }
            BrowserHit::Row(row) => {
                self.tap_ui(slot, id, gesture, px, py);
                let Some(browser) = self.browser_layout() else {
                    return;
                };
                let (len, selected) = self.browser_cursor();
                let Some(idx) = crate::browser::index_for_row(selected, row, browser.rows(), len)
                else {
                    return;
                };
                if self.mode == UiMode::Dj && idx == selected {
                    self.load_dj_selection(outbox);
                } else {
                    self.browser_select(idx, outbox);
                }
            }
        }
    }
    fn tick_browser_hold(&mut self, outbox: &mut Outbox) {
        let Some((slot, mut hold)) = self.browser_hold else {
            return;
        };
        let held = self.fingers[slot].active && self.fingers[slot].surface == Surface::BrowserHold;
        if !held || self.browser_layout().is_none() {
            self.browser_hold = None;
            return;
        }
        if hold.due(Instant::now()) {
            self.browser_page(hold.dir, outbox);
        }
        self.browser_hold = Some((slot, hold));
    }
    fn apply_dj_slider(&mut self, index: usize, px: i32, outbox: &mut Outbox) {
        let track = self.layout.dj_slider(index);
        if matches!(
            jambox_core::DJ_KNOB_PARAMS.get(index),
            Some(jambox_core::DjParam::Tempo(_))
        ) {
            self.dj
                .drag_tempo(&self.status.dj, index, px, track.w, outbox);
            self.mark_dirty();
            return;
        }
        let mut t = ((px - track.x) as f32 / track.w.max(1) as f32).clamp(0.0, 1.0);
        if jambox_core::DJ_KNOB_PARAMS.get(index) == Some(&jambox_core::DjParam::Crossfader) {
            t = jambox_core::xfade_from_knob(t);
        }
        self.dj.set_slider(index, t, outbox);
        self.mark_dirty();
    }
    pub fn fire_library_button(&mut self, index: usize, outbox: &mut Outbox) {
        if index < self.library_btn_flash.len() {
            self.library_btn_flash[index] = 14;
        }
        self.library.apply_button(index, outbox);
        self.status_line = self.library.status_line.clone();
        self.mark_dirty();
    }
}
