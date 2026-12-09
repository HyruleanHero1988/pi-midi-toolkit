//! Sequencer surface.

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
    fn leave_seq_grid_if_disallowed(&mut self, outbox: &mut Outbox) {
        if self.mode != UiMode::SeqGrid || self.seq.backbone_grid_allowed() {
            return;
        }
        if self.nav_stack.last() == Some(&UiMode::Seq) {
            self.nav_back(outbox);
        } else {
            self.switch_mode(UiMode::Seq, outbox);
        }
        self.status_line = self.seq.status.clone();
        self.mark_dirty();
    }
    fn dump_seq_take(&mut self) {
        let path = crate::paths::data_root().join("takes").join("seq_dump.json");
        let state = format!("{:?}", self.seq.state);
        let recording = self.seq.is_recording();
        let bpm = self.seq.bpm;
        let (events, length_ticks, total_len) = match self.seq.snapshot() {
            Some((events, length_ticks, total_len)) => (events, length_ticks, total_len),
            None => (Vec::new(), 0, 0.0),
        };
        let payload = serde_json::json!({
            "state": state,
            "recording": recording,
            "bpm": bpm,
            "length_ticks": length_ticks,
            "total_len": total_len,
            "layer_count": self.seq.layer_count(),
            "events": events,
        });
        match std::fs::write(&path, serde_json::to_vec_pretty(&payload).unwrap_or_default()) {
            Ok(()) => {
                self.status_line = format!("SEQ dump → {}", path.display());
                self.push_log(format!("seq dump {} events → {}", events.len(), path.display()));
            }
            Err(err) => {
                self.status_line = format!("SEQ dump failed: {err}");
                self.push_log(format!("seq dump failed: {err}"));
            }
        }
        self.mark_dirty();
    }
    fn arm_seq_to_pad(&mut self, outbox: &mut Outbox) {
        if self.seq.snapshot().is_none() {
            self.status_line = "SEQ empty — nothing to assign".into();
            self.seq_to_pad_armed = false;
            return;
        }
        self.seq_to_pad_armed = true;
        self.pads_edit = true;
        self.push_nav_history(UiMode::Pads);
        self.switch_mode(UiMode::Pads, outbox);
        self.show_pads_edit_chrome();
        self.status_line = "→PAD armed — tap a pad slot".into();
    }
    fn finish_seq_to_pad(&mut self, index: usize, outbox: &mut Outbox) {
        self.seq_to_pad_armed = false;
        let Some((events, length_ticks, _)) = self.seq.snapshot() else {
            self.status_line = "SEQ empty".into();
            return;
        };
        let kept_name = self.phrases[index].name.clone();
        let mut pad = phrases::from_wire(events, length_ticks, self.seq.bpm, true);
        pad.tone = self
            .seq
            .baked_tone
            .unwrap_or(self.synth_params[1].clamp(0.0, 1.0));
        self.apply_live_voice_snapshot(&mut pad);
        // Prefer the SEQ take's baked engine when present (FM basslines, etc.).
        pad.fm = self.seq.baked_fm.unwrap_or(self.melody_fm);
        pad.name = kept_name;
        self.phrases[index] = pad;
        let dir = phrases::phrases_dir_from_env();
        let _ = phrases::save_pad(&dir, index, &self.phrases[index], self.bpm);
        self.send_phrase_clip(index, outbox);
        self.pads_selected = index;
        self.pads_edit = false;
        self.hide_pads_edit_chrome();
        self.status_line = format!("{} ← SEQ", phrases::pad_title(index, &self.phrases[index]));
        self.push_log(format!("seq→pad {}", phrases::pad_label(index)));
    }
    fn sync_seq_clip_fx(&self, outbox: &mut Outbox) {
        for (i, name) in Self::FX_PARAM_NAMES.iter().enumerate() {
            outbox.fx_clip(SEQ_CLIP_SLOT, name, self.fx_seq[i]);
        }
        if self.fx_flanger_rate > 0.001 {
            outbox.fx_clip(SEQ_CLIP_SLOT, "flanger_rate", self.fx_flanger_rate);
        }
    }
    fn apply_seq_action(&mut self, action: SeqAction, outbox: &mut Outbox) {
        match action {
            SeqAction::None => {}
            SeqAction::CueBeep(enabled) => {
                outbox.seq_cue_beep(enabled);
            }
            SeqAction::Stop => {
                outbox.clip_stop(SEQ_CLIP_SLOT, "off");
                if !self.seq.is_recording() {
                    self.clear_drum_repeats(outbox);
                }
            }
            SeqAction::Clear => {
                outbox.clip_clear(SEQ_CLIP_SLOT);
                outbox.clip_stop(SEQ_CLIP_SLOT, "off");
            }
            SeqAction::Upload {
                events,
                length_ticks,
                launch,
                immediate,
                voice_commit,
            } => {
                outbox.seq_cue_beep(self.seq.cue_beep);
                if launch && !self.seq.is_recording() {
                    self.clear_drum_repeats(outbox);
                }
                outbox.tempo(self.seq.bpm);
                self.bpm = self.seq.bpm;
                let melody = crate::seq::SeqModel::wire_has_melody_keys(&events);
                if voice_commit && melody {
                    if self.seq.state == crate::seq::SeqState::Review {
                        self.seq.stage_voice_fm(self.melody_fm);
                    } else if self.seq.baked_tone.is_none() && self.seq.layer_count() >= 1 {
                        self.seq.baked_tone = Some(self.synth_params[1].clamp(0.0, 1.0));
                        self.seq.baked_fm = Some(self.melody_fm);
                    }
                } else if self.seq.baked_tone.is_none() && self.seq.layer_count() >= 1 {
                    self.seq.baked_tone = Some(self.synth_params[1].clamp(0.0, 1.0));
                }
                outbox.clip_load_voice(
                    SEQ_CLIP_SLOT,
                    length_ticks,
                    "loop",
                    events,
                    self.seq.baked_tone.unwrap_or(1.0),
                    Some(jambox_protocol::WireClipVoice {
                        fm: melody && self.seq.clip_melody_fm(),
                        ..Default::default()
                    }),
                );
                outbox.clip_gain(SEQ_CLIP_SLOT, self.seq_level);
                outbox.clip_gain(SEQ_DRUM_MIX_SLOT, self.seq_drum_level);
                outbox.clip_gain(SEQ_KAOSS_MIX_SLOT, self.seq_kaoss_level);
                self.sync_seq_clip_fx(outbox);
                if launch {
                    let grid = if immediate {
                        "off"
                    } else {
                        self.clip_quantize.wire()
                    };
                    outbox.clip_launch(SEQ_CLIP_SLOT, grid);
                }
            }
        }
        self.status_line = self.seq.status.clone();
        self.leave_seq_grid_if_disallowed(outbox);
    }
    pub(crate) fn save_seq_as_song(&mut self) {
        let Some((events, length_ticks, _)) = self.seq.snapshot() else {
            self.status_line = "SEQ empty — record first".into();
            return;
        };
        let dir = songs::songs_dir_from_env();
        let path = songs::next_seq_export_path(&dir);
        if songs::write_smf_type0(&path, &events, length_ticks, self.bpm) {
            self.refresh_song_list();
            if let Some(pos) = self.song_files.iter().position(|p| p == &path) {
                self.song_selected = pos;
            }
            self.status_line = format!(
                "saved {}",
                path.file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("seq.mid")
            );
            self.push_log(self.status_line.clone());
        } else {
            self.status_line = "SAVE SEQ failed".into();
        }
    }
}
