//! MPK mini list navigation on **SONGS** and **LIBRARY** (wire pads ch10).
//!
//! - **Knobs** K1–K8 (`knob_ccs` order): right-column actions top → bottom —
//!   PLAY/PREVIEW, STOP, LOOP/SORT, DEL, BPM− (scroll up), BPM+ (scroll down),
//!   VIZ/LOAD RAM, SAVE SEQ/COPY.
//! - **Pads** Bank A (`punch_pad_notes`): select visible list row 0–7.
//! - **Pads** Bank B top row (`phrase_notes[8..12]`): scroll up, scroll down,
//!   parent (`..`), open/confirm folder.

use crate::client::Outbox;
use jambox_protocol::MidiNotice;
use crate::mode::UiMode;
use crate::model::NativeModel;
use midi_core::is_wire_pad_channel;

const KNOB_EDGE_LO: u8 = 36;
const KNOB_EDGE_HI: u8 = 92;

pub fn apply(model: &mut NativeModel, notice: &MidiNotice, outbox: &mut Outbox) -> bool {
    if model.mode != UiMode::Songs && model.mode != UiMode::Library {
        return false;
    }
    if model.mode == UiMode::Songs && model.song_viz_open {
        return false;
    }
    let kind = notice.kind.to_ascii_lowercase();
    if kind == "control_change" || kind == "cc" {
        return apply_knobs(model, notice, outbox);
    }
    if kind == "note_on" || kind == "noteon" {
        if notice.velocity.unwrap_or(0) == 0 {
            return is_list_pad(model, notice);
        }
        return apply_pads(model, notice, outbox);
    }
    if kind == "note_off" || kind == "noteoff" {
        return is_list_pad(model, notice);
    }
    false
}

fn apply_knobs(model: &mut NativeModel, notice: &MidiNotice, outbox: &mut Outbox) -> bool {
    let cc = notice.control.unwrap_or(255);
    if cc == 1 {
        return false;
    }
    let profile = model.profile_for_notice(notice);
    if !profile.knobs_on_channel(notice.channel) {
        return false;
    }
    let Some(index) = profile.knob_index(cc) else {
        return false;
    };
    let raw = notice.value.unwrap_or(0).min(127) as u8;
    let prev = model.song_knob_prev[index];
    model.song_knob_prev[index] = raw;
    let rising = prev < KNOB_EDGE_LO && raw >= KNOB_EDGE_HI;
    let falling = prev >= KNOB_EDGE_HI && raw <= KNOB_EDGE_LO;
    if rising || falling {
        model.song_knob_action(index, outbox);
        return true;
    }
    true
}

fn apply_pads(model: &mut NativeModel, notice: &MidiNotice, outbox: &mut Outbox) -> bool {
    if !is_list_pad(model, notice) {
        return false;
    }
    let note = notice.note.unwrap_or(255);
    let profile = model.profile_for_notice(notice);
    if let Some(row) = profile.punch_index_for_pad(note) {
        model.song_select_visible_row(row, outbox);
        return true;
    }
    if let Some(cell) = profile.phrase_cell_for_note(note) {
        return match cell {
            8 => {
                model.nudge_song_list_scroll(-1);
                true
            }
            9 => {
                model.nudge_song_list_scroll(1);
                true
            }
            10 => {
                model.song_list_parent(outbox);
                true
            }
            11 => {
                model.song_list_open_selection(outbox);
                true
            }
            12 => {
                model.song_control_out(outbox);
                true
            }
            _ => false,
        };
    }
    false
}

fn is_list_pad(model: &mut NativeModel, notice: &MidiNotice) -> bool {
    if !is_wire_pad_channel(notice.channel) {
        return false;
    }
    let note = notice.note.unwrap_or(255);
    let profile = model.profile_for_notice(notice);
    profile.punch_index_for_pad(note).is_some()
        || profile
            .phrase_cell_for_note(note)
            .is_some_and(|c| (8..=12).contains(&c))
}

impl NativeModel {
    pub(crate) fn song_knob_action(&mut self, index: usize, outbox: &mut Outbox) {
        match index {
            0 => self.song_control_play(outbox),
            1 => self.song_control_stop(outbox),
            2 => self.song_control_loop_sort(outbox),
            3 => self.song_control_delete(outbox),
            4 => self.song_control_bpm_down(outbox),
            5 => self.song_control_bpm_up(outbox),
            6 => self.song_control_viz_load(outbox),
            7 => self.song_control_save_copy(outbox),
            _ => {}
        }
        self.mark_dirty();
    }

    pub(crate) fn nudge_song_list_scroll(&mut self, delta: isize) {
        let count = self.song_list_item_count();
        let list = self.layout.song_list_scroll(count);
        let cur = self.song_list_scroll_offset();
        let next = list.clamp_scroll((cur as isize + delta).max(0) as usize);
        if self.mode == UiMode::Library {
            if next != self.library.scroll {
                self.library.scroll = next;
                self.mark_dirty();
            }
        } else if next != self.song_scroll {
            self.song_scroll = next;
            self.mark_dirty();
        }
    }

    pub(crate) fn song_select_visible_row(&mut self, row: usize, outbox: &mut Outbox) {
        if self.mode == UiMode::Library {
            self.library.select_row(row);
            self.status_line = self.library.status_line.clone();
        } else {
            let idx = self.song_scroll + row;
            if idx < self.song_files.len() {
                self.select_song(idx, outbox);
            }
        }
        self.mark_dirty();
    }

    pub(crate) fn song_list_parent(&mut self, outbox: &mut Outbox) {
        if self.mode == UiMode::Library {
            self.library.go_parent();
            self.status_line = self.library.status_line.clone();
        } else {
            let _ = outbox;
            self.song_scroll = 0;
            self.status_line = "list top".into();
        }
        self.mark_dirty();
    }

    pub(crate) fn song_list_open_selection(&mut self, outbox: &mut Outbox) {
        if self.mode == UiMode::Library {
            self.library.activate_selection();
            self.status_line = self.library.status_line.clone();
        } else {
            let _ = outbox;
            if self.song_selected < self.song_files.len() {
                self.status_line = self
                    .song_files
                    .get(self.song_selected)
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str())
                    .unwrap_or("song")
                    .into();
            }
        }
        self.mark_dirty();
    }

    fn song_list_item_count(&self) -> usize {
        if self.mode == UiMode::Library {
            self.library.entries.len()
        } else {
            self.song_files.len()
        }
    }

    fn song_list_scroll_offset(&self) -> usize {
        if self.mode == UiMode::Library {
            self.library.scroll
        } else {
            self.song_scroll
        }
    }

    fn song_control_play(&mut self, outbox: &mut Outbox) {
        if self.mode == UiMode::Library {
            self.library.preview_selected(outbox);
            self.status_line = self.library.status_line.clone();
        } else {
            self.play_selected_song(outbox);
        }
    }

    fn song_control_stop(&mut self, outbox: &mut Outbox) {
        if self.mode == UiMode::Library {
            self.library.stop_preview(outbox);
            self.status_line = self.library.status_line.clone();
        } else {
            outbox.clip_stop(crate::songs::SONG_CLIP_SLOT, "off");
            self.stop_song_clock();
            self.status_line = "song stop".into();
        }
    }

    fn song_control_loop_sort(&mut self, outbox: &mut Outbox) {
        let _ = outbox;
        if self.mode == UiMode::Library {
            self.library.cycle_sort();
            self.status_line = self.library.status_line.clone();
        } else {
            self.song_loop = !self.song_loop;
            self.status_line = if self.song_loop {
                "song LOOP".into()
            } else {
                "song ONESHOT".into()
            };
        }
    }

    fn song_control_delete(&mut self, outbox: &mut Outbox) {
        let _ = outbox;
        if self.mode == UiMode::Library {
            self.library.delete_selected();
            self.status_line = self.library.status_line.clone();
        } else {
            self.delete_selected_song();
        }
    }

    fn song_control_viz_load(&mut self, outbox: &mut Outbox) {
        let _ = outbox;
        if self.mode == UiMode::Library {
            self.library.load_selected_to_ram();
            self.status_line = self.library.status_line.clone();
        } else {
            self.toggle_song_viz();
        }
    }

    fn song_control_bpm_down(&mut self, outbox: &mut Outbox) {
        if self.mode == UiMode::Library {
            self.nudge_song_list_scroll(-1);
        } else {
            self.nudge_kaoss_bpm(-1.0, outbox);
        }
    }

    fn song_control_bpm_up(&mut self, outbox: &mut Outbox) {
        if self.mode == UiMode::Library {
            self.nudge_song_list_scroll(1);
        } else {
            self.nudge_kaoss_bpm(1.0, outbox);
        }
    }

    fn song_control_save_copy(&mut self, outbox: &mut Outbox) {
        let _ = outbox;
        if self.mode == UiMode::Library {
            self.library.copy_selected();
            self.status_line = self.library.status_line.clone();
        } else {
            self.save_seq_as_song();
        }
    }

    fn song_control_out(&mut self, outbox: &mut Outbox) {
        if self.mode == UiMode::Library {
            self.library.toggle_source();
            self.status_line = self.library.status_line.clone();
        } else {
            self.song_out = self.song_out.cycle();
            outbox.emit_mode("clips", self.song_out.wire());
            self.status_line = self.song_out.label().into();
            self.push_log(format!("song {}", self.song_out.label()));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::client::Outbox;
    use crate::mode::UiMode;

    fn note_on(ch: u8, note: u8) -> MidiNotice {
        MidiNotice {
            kind: "note_on".into(),
            channel: ch,
            note: Some(note),
            velocity: Some(100),
            control: None,
            value: None,
            controller: None,
        }
    }

    fn cc(ch: u8, control: u8, value: u8) -> MidiNotice {
        MidiNotice {
            kind: "cc".into(),
            channel: ch,
            note: None,
            velocity: None,
            control: Some(control),
            value: Some(value as u16),
            controller: None,
        }
    }

    #[test]
    fn mpk_scroll_pad_nudges_song_list() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Songs, &mut out);
        model.song_files = (0..12)
            .map(|i| PathBuf::from(format!("s-{i}.mid")))
            .collect();
        assert!(apply(&mut model, &note_on(9, 49), &mut out));
        assert!(model.song_scroll > 0, "scroll-down pad should advance list");
    }

    #[test]
    fn mpk_row_pad_selects_song() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Songs, &mut out);
        model.song_files = vec![PathBuf::from("a.mid"), PathBuf::from("b.mid")];
        assert!(apply(&mut model, &note_on(9, 41), &mut out));
        assert_eq!(model.song_selected, 1, "pad 41 = row 1");
    }

    #[test]
    fn mpk_knob_edge_fires_play_on_songs() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Songs, &mut out);
        let path = std::env::temp_dir().join(format!(
            "pidi-midi-play-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::write(&path, []);
        model.song_files = vec![path.clone()];
        model.song_selected = 0;
        assert!(apply(&mut model, &cc(0, 70, 20), &mut out));
        assert!(apply(&mut model, &cc(0, 70, 110), &mut out));
        let _ = std::fs::remove_file(path);
    }
}