//! Synth, FM, engines, drums/kit, and wave editors.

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
    fn sync_wave_bank(&mut self) {
        let Some(bank) = self.wave_bank.as_mut() else {
            return;
        };
        let max = bank.len().saturating_sub(1);
        bank.set_morph_pair(
            (self.morph_a as usize).min(max),
            (self.morph_b as usize).min(max),
        );
        bank.set_morph(self.synth_params[0]);
        bank.rebuild_morph();
    }
    pub fn wave_label(&self, index: u16) -> &str {
        self.wave_names
            .get(index as usize)
            .map(|s| s.as_str())
            .unwrap_or("—")
    }
    fn apply_wave_slider(&mut self, signal: usize, param: u8, px: i32) {
        let chrome = crate::wave_viz::chrome(self.layout.content);
        if signal == 3 {
            let unit = crate::wave_viz::unit_at(chrome.cutoff, px);
            self.wave_sub_hz = crate::wave_viz::cutoff_from_unit(unit);
            self.mark_dirty();
            return;
        }
        let Some(row) = chrome
            .cols
            .get(signal)
            .and_then(|col| col.rows.get(param as usize))
        else {
            return;
        };
        let unit = crate::wave_viz::unit_at(*row, px);
        let Some(sig) = self.wave_signals.get_mut(signal) else {
            return;
        };
        match param {
            0 => sig.offset = unit,
            1 => sig.thickness = crate::wave_viz::thick_from_unit(unit),
            2 => sig.amplitude = crate::wave_viz::amp_from_unit(unit),
            3 => sig.rgb[0] = (unit * 255.0).round() as u8,
            4 => sig.rgb[1] = (unit * 255.0).round() as u8,
            5 => sig.rgb[2] = (unit * 255.0).round() as u8,
            _ => return,
        }
        self.mark_dirty();
    }
    fn reset_wave_slider(&mut self, signal: usize, param: u8) {
        if signal == 3 {
            self.wave_sub_hz = crate::wave_viz::default_sub_hz();
            self.status_line = format!("sub {:.0} Hz", self.wave_sub_hz);
            self.mark_dirty();
            return;
        }
        let defaults = crate::wave_viz::default_signals();
        let Some(def) = defaults.get(signal).copied() else {
            return;
        };
        let Some(sig) = self.wave_signals.get_mut(signal) else {
            return;
        };
        match param {
            0 => {
                sig.offset = def.offset;
                self.status_line = format!("base {:.2}", def.offset);
            }
            1 => {
                sig.thickness = def.thickness;
                self.status_line = format!("thick {:.1}", def.thickness);
            }
            2 => {
                sig.amplitude = def.amplitude;
                self.status_line = format!("amp {:.2}", def.amplitude);
            }
            3 => {
                sig.rgb[0] = def.rgb[0];
                self.status_line = format!("R {}", def.rgb[0]);
            }
            4 => {
                sig.rgb[1] = def.rgb[1];
                self.status_line = format!("G {}", def.rgb[1]);
            }
            5 => {
                sig.rgb[2] = def.rgb[2];
                self.status_line = format!("B {}", def.rgb[2]);
            }
            _ => return,
        }
        self.mark_dirty();
    }
    fn toggle_phrase(&mut self, index: usize, outbox: &mut Outbox) {
        if index >= 16 {
            return;
        }
        if self.phrases[index].empty {
            self.status_line = format!("{} empty", phrases::pad_label(index));
            return;
        }
        if self.phrase_playing[index] {
            outbox.clip_stop(index as u8, self.clip_quantize.wire());
            self.phrase_playing[index] = false;
            self.status_line = format!("{} stop", phrases::pad_label(index));
        } else {
            outbox.clip_launch(index as u8, self.clip_quantize.wire());
            self.phrase_playing[index] = true;
            self.status_line = match self.clip_quantize {
                crate::session::ClipQuantize::Off => {
                    format!("{} launch", phrases::pad_label(index))
                }
                crate::session::ClipQuantize::Beat => {
                    format!("{} queued · next beat", phrases::pad_label(index))
                }
                crate::session::ClipQuantize::Bar => {
                    format!("{} queued · next bar", phrases::pad_label(index))
                }
            };
        }
    }
    fn clear_phrase(&mut self, index: usize, outbox: &mut Outbox) {
        if index >= 16 {
            return;
        }
        self.pads_clear_armed = false;
        self.phrases[index] = PhrasePad::default();
        self.phrase_playing[index] = false;
        outbox.clip_clear(index as u8);
        outbox.clip_stop(index as u8, "off");
        let dir = phrases::phrases_dir_from_env();
        let _ = phrases::delete_pad(&dir, index);
        self.pads_selected = index;
        self.status_line = format!("{} cleared", phrases::pad_label(index));
    }
    fn toggle_phrase_trig(&mut self, outbox: &mut Outbox) {
        if !self.pads_edit {
            self.status_line = "switch to EDIT first".into();
            return;
        }
        let index = self.pads_selected.min(15);
        if self.phrases[index].empty {
            self.status_line = format!("{} empty — nothing to TRIG", phrases::pad_label(index));
            return;
        }
        self.phrases[index].loop_mode = !self.phrases[index].loop_mode;
        self.send_phrase_clip(index, outbox);
        let dir = phrases::phrases_dir_from_env();
        let _ = phrases::save_pad(&dir, index, &self.phrases[index], self.bpm);
        let mode = if self.phrases[index].loop_mode {
            "loop"
        } else {
            "oneshot"
        };
        self.status_line = format!(
            "{} → {}",
            phrases::pad_label(index),
            mode.to_ascii_uppercase()
        );
    }
    fn toggle_pad_record(&mut self, outbox: &mut Outbox) {
        if !self.pads_edit {
            self.status_line = "switch to EDIT first".into();
            return;
        }
        if let Some(slot) = self.pads_recording.take() {
            self.finish_pad_record(slot, outbox);
            return;
        }
        let index = self.pads_selected.min(15);
        self.pads_recording = Some(index);
        self.pad_rec_events.clear();
        self.pad_rec_started = Some(Instant::now());
        self.status_line = format!(
            "REC {} — play notes, STOP REC to keep",
            phrases::pad_label(index)
        );
    }
    fn finish_pad_record(&mut self, index: usize, outbox: &mut Outbox) {
        let wall = self
            .pad_rec_started
            .take()
            .map(|t| t.elapsed().as_secs_f64())
            .unwrap_or(0.0);
        let events = std::mem::take(&mut self.pad_rec_events);
        if events.is_empty() {
            self.status_line = format!("{} REC empty — dropped", phrases::pad_label(index));
            return;
        }
        let take: Vec<crate::seq::RecEvent> = events
            .iter()
            .map(|e| crate::seq::RecEvent {
                t: e.t,
                on: e.on,
                channel: e.ch,
                note: e.note,
                velocity: e.vel,
            })
            .collect();
        let last = take.iter().map(|e| e.t).fold(0.0_f64, f64::max);
        let (trimmed, length_secs) =
            crate::seq::trim_loop_take_ended(&take, 0.35, 0.05, 2.0, Some(wall.max(last)));
        if trimmed.is_empty() || length_secs <= 0.0 {
            self.status_line = format!("{} REC empty — dropped", phrases::pad_label(index));
            return;
        }
        let trimmed = crate::seq::close_open_notes(trimmed, length_secs);
        let length_ticks = phrases::seconds_to_ticks(length_secs, self.bpm);
        let wire: Vec<WireClipEvent> = trimmed
            .iter()
            .map(|e| {
                WireClipEvent::midi(
                    phrases::seconds_to_ticks(e.t, self.bpm),
                    e.on,
                    e.channel,
                    e.note,
                    e.velocity,
                )
            })
            .collect();
        let kept_name = self.phrases[index].name.clone();
        let mut pad = phrases::from_wire(wire, length_ticks.max(1), self.bpm, false);
        pad.tone = self.synth_params[1].clamp(0.0, 1.0);
        self.apply_live_voice_snapshot(&mut pad);
        pad.name = kept_name;
        self.phrases[index] = pad;
        let dir = phrases::phrases_dir_from_env();
        let _ = phrases::save_pad(&dir, index, &self.phrases[index], self.bpm);
        self.send_phrase_clip(index, outbox);
        self.pads_selected = index;
        self.status_line = format!("{} recorded", phrases::pad_title(index, &self.phrases[index]));
        self.push_log(format!("pad rec {}", phrases::pad_label(index)));
    }
    fn nudge_pad_gain(&mut self, delta: f32, outbox: &mut Outbox) {
        if !self.pads_edit {
            self.status_line = "switch to EDIT first".into();
            return;
        }
        let index = self.pads_selected.min(15);
        if self.phrases[index].empty {
            self.status_line = format!("{} empty", phrases::pad_label(index));
            return;
        }
        let old = self.phrases[index].gain;
        let new_gain = (old + delta).clamp(0.1, 2.0);
        if (new_gain - old).abs() < 0.001 {
            return;
        }
        self.phrases[index].gain = new_gain;
        outbox.clip_gain(index as u8, new_gain);
        let dir = phrases::phrases_dir_from_env();
        let _ = phrases::save_pad(&dir, index, &self.phrases[index], self.bpm);
        self.status_line = format!("{} gain {:.1}", phrases::pad_label(index), new_gain);
        self.mark_dirty();
    }
    fn send_phrase_clip(&self, index: usize, outbox: &mut Outbox) {
        if index >= 16 {
            return;
        }
        let pad = &self.phrases[index];
        if pad.empty {
            outbox.clip_clear(index as u8);
            return;
        }
        outbox.clip_load_voice(
            index as u8,
            pad.length_ticks,
            if pad.loop_mode { "loop" } else { "oneshot" },
            pad.events.clone(),
            pad.tone,
            Some(Self::phrase_clip_voice(pad)),
        );
        outbox.clip_gain(index as u8, pad.gain);
    }
    fn apply_live_voice_snapshot(&self, pad: &mut PhrasePad) {
        pad.voice_locked = true;
        pad.fm = self.melody_fm;
        pad.morph_a = self.morph_a;
        pad.morph_b = self.morph_b;
        pad.morph = self.synth_params[0].clamp(0.0, 1.0);
        pad.fx_drive = self.fx_voice[0].clamp(0.0, 1.0);
        pad.fx_delay_mix = self.fx_voice[1].clamp(0.0, 1.0);
        pad.fx_reverb_mix = self.fx_voice[2].clamp(0.0, 1.0);
        pad.fx_flanger_mix = self.fx_voice[3].clamp(0.0, 1.0);
        pad.fx_chorus_mix = self.fx_voice[4].clamp(0.0, 1.0);
        pad.fx_phaser_mix = self.fx_voice[5].clamp(0.0, 1.0);
        pad.release_drift = Some(self.release_drift.clamp(0.0, 1.0));
    }
    fn apply_live_voice_snapshot_at(&mut self, index: usize) {
        let morph_a = self.morph_a;
        let morph_b = self.morph_b;
        let morph = self.synth_params[0].clamp(0.0, 1.0);
        let fm = self.melody_fm;
        let fx = [
            self.fx_voice[0].clamp(0.0, 1.0),
            self.fx_voice[1].clamp(0.0, 1.0),
            self.fx_voice[2].clamp(0.0, 1.0),
            self.fx_voice[3].clamp(0.0, 1.0),
            self.fx_voice[4].clamp(0.0, 1.0),
            self.fx_voice[5].clamp(0.0, 1.0),
        ];
        let pad = &mut self.phrases[index];
        pad.voice_locked = true;
        pad.fm = fm;
        pad.morph_a = morph_a;
        pad.morph_b = morph_b;
        pad.morph = morph;
        pad.fx_drive = fx[0];
        pad.fx_delay_mix = fx[1];
        pad.fx_reverb_mix = fx[2];
        pad.fx_flanger_mix = fx[3];
        pad.fx_chorus_mix = fx[4];
        pad.fx_phaser_mix = fx[5];
        pad.release_drift = Some(self.release_drift.clamp(0.0, 1.0));
    }
    fn phrase_clip_voice(pad: &PhrasePad) -> WireClipVoice {
        WireClipVoice {
            fm: pad.fm,
            locked: pad.voice_locked,
            morph_a: pad.morph_a,
            morph_b: pad.morph_b,
            morph: pad.morph,
            drive: pad.fx_drive,
            delay_mix: pad.fx_delay_mix,
            reverb_mix: pad.fx_reverb_mix,
            flanger_mix: pad.fx_flanger_mix,
            chorus_mix: pad.fx_chorus_mix,
            phaser_mix: pad.fx_phaser_mix,
            release_drift: pad.release_drift,
        }
    }
    fn vertical_slider_t(track: Rect, py: i32) -> Option<f32> {
        if py < track.y || py >= track.y + track.h {
            return None;
        }
        let y = 1.0 - ((py - track.y) as f32 / track.h.max(1) as f32);
        Some(y.clamp(0.0, 1.0))
    }
    fn accept_slider_value(prev: f32, next: f32, moving: bool) -> bool {
        !moving || (next - prev).abs() <= Self::SLIDER_JUMP
    }
    pub fn synth_slider_value(&self, index: usize) -> f32 {
        match index {
            0 => self.synth_params[0],
            1 => self.synth_params[1],
            2 => self.synth_params[2],
            3 => self.release_drift,
            4 => self.synth_width,
            _ => 0.0,
        }
    }
    fn synth_slider_neutral(index: usize) -> f32 {
        if index == 3 { 0.5 } else { 0.0 }
    }
    fn fm_slider_value(&self, index: usize) -> f32 {
        match index {
            4 => self.fm_width,
            5 => self.fm_glide,
            i if i < Layout::FM_SLIDER_COUNT => self.fm_params[i],
            _ => 0.0,
        }
    }
    fn env_slider_value(&self, index: usize) -> f32 {
        match index % Layout::ENV_SLIDER_COUNT {
            0 => self.synth_params[3],
            1 => self.env_decay,
            2 => self.env_sustain,
            _ => self.synth_params[4],
        }
    }
    fn env_slider_neutral(index: usize) -> f32 {
        match index % Layout::ENV_SLIDER_COUNT {
            0 => 0.05,
            1 => 0.0,
            2 => 1.0,
            _ => 0.3,
        }
    }
    fn apply_page_slider_knobs(&mut self, notice: &MidiNotice, outbox: &mut Outbox) -> bool {
        if self.mode == UiMode::Fx && !self.fx_settings_open {
            return false;
        }
        let profile = self.profile_for_notice(notice);
        if !profile.knobs_on_channel(notice.channel) {
            return false;
        }
        let cc = notice.control.unwrap_or(255);
        let Some(knob) = profile.knob_index(cc) else {
            return false;
        };
        let raw = notice.value.unwrap_or(0).min(127) as u8;
        match self.mode {
            UiMode::Synth => {
                if knob >= Layout::SYNTH_SLIDER_COUNT {
                    return false;
                }
                let cur = self.synth_slider_value(knob);
                let unit = midi_core::apply_knob_cc(profile.knob_encoding, cur, raw);
                self.set_synth_slider_unit(knob, unit, false, outbox);
                true
            }
            UiMode::Fm if !self.fm_patches_open && !self.fm_name_open => {
                if knob >= Layout::FM_SLIDER_COUNT {
                    return false;
                }
                let cur = self.fm_slider_value(knob);
                let unit = midi_core::apply_knob_cc(profile.knob_encoding, cur, raw);
                self.set_fm_slider_unit(knob, unit, outbox);
                true
            }
            UiMode::Br => {
                if knob >= Layout::BR_SLIDER_COUNT {
                    return false;
                }
                if self.br_slider_param_index(knob).is_none() {
                    return false;
                }
                let cur = self.br_slider_value(knob);
                let unit = midi_core::apply_knob_cc(profile.knob_encoding, cur, raw);
                self.set_br_slider_unit(knob, unit, outbox);
                true
            }
            UiMode::Eng => {
                if knob >= Layout::ENG_SLIDER_COUNT {
                    return false;
                }
                let cur = self.eng_slider_value(knob);
                let unit = midi_core::apply_knob_cc(profile.knob_encoding, cur, raw);
                self.set_eng_slider_unit(knob, unit, outbox);
                true
            }
            UiMode::Space => {
                if knob >= Layout::SPACE_SLIDER_COUNT {
                    return false;
                }
                let cur = self.space_slider_value(knob);
                let unit = midi_core::apply_knob_cc(profile.knob_encoding, cur, raw);
                self.set_space_slider_unit(knob, unit, outbox);
                true
            }
            UiMode::Env => {
                if knob >= Layout::ENV_SLIDER_COUNT {
                    return false;
                }
                let cur = self.env_slider_value(knob);
                let unit = midi_core::apply_knob_cc(profile.knob_encoding, cur, raw);
                self.set_env_slider_unit(knob, unit, outbox);
                true
            }
            UiMode::Drums if self.kit_edit_open => {
                if knob >= Self::DRUM_MACRO_NAMES.len() {
                    return false;
                }
                let cur = self.edit_drum_macros()[knob];
                let unit = midi_core::apply_knob_cc(profile.knob_encoding, cur, raw);
                self.apply_kit_slider_value(knob, unit, None, outbox);
                true
            }
            UiMode::Fx if self.fx_settings_open => false,
            _ => false,
        }
    }
    fn horizontal_slider_t(track: Rect, px: i32, py: i32) -> Option<f32> {
        if !track.contains(px, py) {
            return None;
        }
        let x = (px - track.x) as f32 / track.w.max(1) as f32;
        Some(x.clamp(0.0, 1.0))
    }
    fn apply_synth_slider(
        &mut self,
        index: usize,
        px: i32,
        py: i32,
        moving: bool,
        outbox: &mut Outbox,
    ) {
        let track = self.layout.synth_slider(index);
        let Some(value) = Self::horizontal_slider_t(track, px, py) else {
            return;
        };
        self.set_synth_slider_unit(index, value, moving, outbox);
    }
    fn set_synth_slider_unit(
        &mut self,
        index: usize,
        value: f32,
        moving: bool,
        outbox: &mut Outbox,
    ) {
        if index >= Layout::SYNTH_SLIDER_COUNT {
            return;
        }
        match index {
            0..=2 => {
                if !Self::accept_slider_value(self.synth_params[index], value, moving) {
                    return;
                }
                self.synth_params[index] = value;
                outbox.synth(Self::SYNTH_PARAM_NAMES[index], value);
                if index == 0 {
                    self.sync_wave_bank();
                }
                self.status_line = format!("{} {:.2}", Self::SYNTH_PARAM_NAMES[index], value);
            }
            3 => {
                if !Self::accept_slider_value(self.release_drift, value, moving) {
                    return;
                }
                self.release_drift = value;
                outbox.synth("release_drift", value);
                let semis = jambox_core::release_drift_semis(value);
                self.status_line = format!("release drift {semis:+.1} st");
            }
            4 => {
                if !Self::accept_slider_value(self.synth_width, value, moving) {
                    return;
                }
                self.synth_width = value;
                outbox.synth("width", value);
                self.status_line = format!("width {:.2}", value);
            }
            _ => return,
        }
        self.mark_dirty();
    }
    pub fn fm_patch(&self) -> jambox_core::FmPatch {
        jambox_core::FmPatch {
            ops: self.fm_ops,
            matrix: self.fm_matrix,
        }
    }
    pub fn fm_drag(&self) -> Option<(usize, i32, i32)> {
        self.fingers.iter().find_map(|f| {
            if !f.active {
                return None;
            }
            match f.surface {
                Surface::FmGraph { from } => Some((from, f.px, f.py)),
                _ => None,
            }
        })
    }
    fn sync_fm_sliders_from_op(&mut self) {
        let op = self.fm_ops[self.fm_selected];
        self.fm_params = [op.ratio, op.audio, op.fold, op.env];
    }
    fn apply_fm_patch(&mut self, index: usize) {
        let patch = jambox_core::fm_recipe_patch(index);
        self.fm_recipe = index % jambox_core::FM_RECIPE_COUNT;
        self.fm_user_live = false;
        self.fm_user_index = None;
        self.fm_patch_name = jambox_core::fm_recipe(self.fm_recipe).label.into();
        self.fm_ops = patch.ops;
        self.fm_matrix = patch.matrix;
        self.fm_selected = 3;
        self.sync_fm_sliders_from_op();
    }
    fn fm_snapshot(&self) -> session::FmUserPatch {
        session::FmUserPatch::from_six(
            self.fm_ops
                .map(|op| [op.ratio, op.audio, op.fold, op.env, op.sustain]),
            self.fm_matrix,
        )
    }
    fn apply_fm_snapshot(&mut self, patch: session::FmUserPatch) {
        let (ops, matrix) = patch.to_six();
        for (i, [ratio, audio, fold, env, sustain]) in ops.into_iter().enumerate() {
            self.fm_ops[i].ratio = ratio;
            self.fm_ops[i].audio = audio;
            self.fm_ops[i].fold = fold;
            self.fm_ops[i].env = env;
            self.fm_ops[i].sustain = sustain;
        }
        self.fm_matrix = matrix;
        self.sync_fm_sliders_from_op();
    }
    fn remember_fm(&mut self) {
        self.fm_undo.push(FmUndo {
            recipe: self.fm_recipe,
            user_live: self.fm_user_live,
            user_index: self.fm_user_index,
            name: self.fm_patch_name.clone(),
            patch: self.fm_snapshot(),
        });
        if self.fm_undo.len() > 24 {
            self.fm_undo.remove(0);
        }
    }
    fn br_params_from_preset(index: usize) -> [f32; jambox_core::BR_PARAM_COUNT] {
        let patch = jambox_core::BrPatch::from_preset(index);
        let mut out = [0.0f32; jambox_core::BR_PARAM_COUNT];
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = patch.param(i);
        }
        out
    }
    fn push_br_params(&self, outbox: &mut Outbox) {
        outbox.synth("br_preset", self.br_preset as f32);
        for (i, &unit) in self.br_params.iter().enumerate() {
            outbox.synth(
                "br_param",
                jambox_core::pack_br_param(i, unit),
            );
        }
    }
    fn push_eng_params(&self, outbox: &mut Outbox) {
        outbox.synth("clipper_engine", self.eng_engine as f32);
        for (i, &unit) in self.eng_params.iter().enumerate() {
            outbox.synth(
                "clipper_param",
                jambox_core::pack_clipper_param(i, unit),
            );
        }
        // FM-style mono flag for ACID (default on). Harmless for other ENGs.
        outbox.synth("acid_mono", if self.acid_mono { 1.0 } else { 0.0 });
    }
    pub fn eng_slider_value(&self, index: usize) -> f32 {
        self.eng_params
            .get(index % jambox_core::CLIPPER_PARAM_COUNT)
            .copied()
            .unwrap_or(0.5)
    }
    fn eng_step_engine(&mut self, delta: i32, outbox: &mut Outbox) {
        let n = jambox_core::CLIPPER_ENGINE_COUNT as i32;
        let cur = self.eng_engine as i32;
        let next = (cur + delta).rem_euclid(n) as usize;
        self.eng_engine = next;
        let id = jambox_core::ClipperEngineId::from_index(next);
        let defaults = id.default_params();
        for (i, v) in defaults.iter().enumerate() {
            self.eng_params[i] = *v as f32 / 127.0;
        }
        self.push_eng_params(outbox);
        outbox.synth("clipper_engine", next as f32);
    }
    fn push_space_params(&self, outbox: &mut Outbox) {
        outbox.synth("level", self.synth_params[2]);
        for index in 0..jambox_core::SPACE_PARAM_COUNT {
            outbox.synth(
                "space_param",
                jambox_core::pack_space_param(index, self.space.get(index)),
            );
        }
    }
    pub fn space_slider_value(&self, index: usize) -> f32 {
        if index == jambox_core::SPACE_UI_LEVEL {
            self.synth_params[2]
        } else {
            self.space.get(index)
        }
    }
    pub fn space_slider_text(&self, index: usize) -> String {
        if index == jambox_core::SPACE_UI_LEVEL {
            format!("{:.0}%", self.synth_params[2] * 100.0)
        } else {
            self.space.value_text(index)
        }
    }
    fn space_slider_default(index: usize) -> f32 {
        if index == jambox_core::SPACE_UI_LEVEL {
            0.8
        } else {
            jambox_core::SpaceParams::default().get(index)
        }
    }
    fn select_br_preset(&mut self, index: usize, outbox: &mut Outbox) {
        self.br_preset = index % jambox_core::BR_PRESET_COUNT;
        self.br_params = Self::br_params_from_preset(self.br_preset);
        self.push_br_params(outbox);
        let preset = jambox_core::BR_PRESETS[self.br_preset];
        self.status_line = format!("{} — {}", preset.label, preset.hint);
        self.mark_dirty();
    }
    fn br_slider_param_index(&self, slider: usize) -> Option<usize> {
        let page = self.br_page % jambox_core::BR_PAGE_LABELS.len();
        jambox_core::br_ui_param_index(page, slider)
    }
    pub fn br_slider_value(&self, slider: usize) -> f32 {
        let Some(param) = self.br_slider_param_index(slider) else {
            return 0.0;
        };
        self.br_params[param]
    }
    fn br_slider_default(&self, slider: usize) -> f32 {
        let Some(param) = self.br_slider_param_index(slider) else {
            return 0.0;
        };
        if param == 8 {
            return jambox_core::BR_FILTER_CENTER_UNIT;
        }
        if param == 10 || param == 15 {
            return jambox_core::BR_PITCH_CENTER_UNIT;
        }
        jambox_core::BrPatch::from_preset(self.br_preset).param(param)
    }
    fn push_fm_params(&self, outbox: &mut Outbox) {
        // Named user patches must not re-apply `fm_recipe`: that resets the
        // engine to the *previous* recipe (including per-op sustain) before the
        // overlay runs. Recipes still start from their baked graph.
        if !self.fm_user_live {
            outbox.synth("fm_recipe", self.fm_recipe as f32);
        }
        outbox.synth("fm_clear", 1.0);
        for src in 0..jambox_core::FM_OP_COUNT {
            for dst in 0..jambox_core::FM_OP_COUNT {
                let amount = self.fm_matrix[src][dst];
                if amount > 0.02 {
                    outbox.synth("fm_connect", jambox_core::pack_fm_link(src, dst, amount));
                }
            }
        }
        for i in 0..jambox_core::FM_OP_COUNT {
            outbox.synth("fm_op", i as f32);
            let op = self.fm_ops[i];
            outbox.synth("fm_clang", op.ratio);
            outbox.synth("fm_tail", op.audio);
            outbox.synth("fm_bright", op.fold);
            outbox.synth("fm_hit", op.env);
            // Sustain used to be recipe-only on the wire; without this, the first
            // select of a user patch kept the prior recipe's held levels.
            outbox.synth("fm_sustain", op.sustain);
        }
        outbox.synth("fm_op", self.fm_selected as f32);
        outbox.synth("fm_width", self.fm_width);
        outbox.synth("fm_mono", if self.fm_mono { 1.0 } else { 0.0 });
        outbox.synth("fm_glide", self.fm_glide);
    }
    fn select_fm_recipe(&mut self, index: usize, outbox: &mut Outbox) {
        self.remember_fm();
        self.apply_fm_patch(index);
        self.push_fm_params(outbox);
        let rec = jambox_core::fm_recipe(self.fm_recipe);
        self.status_line = rec.hint.into();
        self.mark_dirty();
    }
    fn select_fm_op(&mut self, index: usize, outbox: &mut Outbox) {
        self.fm_selected = index % jambox_core::FM_OP_COUNT;
        self.sync_fm_sliders_from_op();
        outbox.synth("fm_op", self.fm_selected as f32);
        self.status_line = format!("op {}", jambox_core::OP_NAMES[self.fm_selected]);
        self.mark_dirty();
    }
    fn apply_fm_slider(&mut self, index: usize, py: i32, outbox: &mut Outbox) {
        if index >= Layout::FM_SLIDER_COUNT {
            return;
        }
        let track = self.layout.fm_slider(index);
        let Some(value) = Self::vertical_slider_t(track, py) else {
            return;
        };
        self.set_fm_slider_unit(index, value, outbox);
    }
    pub fn drum_repeat_for_note(&self, note: u8) -> RepeatDivisionChoice {
        self.drum_repeat[drum_model_for_note(note).index()]
    }
    fn drum_repeat_slots(&self) -> [u8; 16] {
        let mut slots = [0u8; 16];
        for (i, choice) in self.drum_repeat.iter().enumerate() {
            slots[i] = choice.as_slot();
        }
        slots
    }
    fn drum_repeat_save_slots(&self) -> Vec<u8> {
        self.drum_repeat.iter().map(|c| c.as_slot()).collect()
    }
    fn handle_hardware_drum_repeat(&mut self, note: u8, on: bool, outbox: &mut Outbox) -> bool {
        if !self.drum_repeat_for_note(note).is_on() {
            return false;
        }
        let index = drum_model_for_note(note).index();
        if on {
            if self.drum_repeat_lock && self.repeat_latched[index] {
                self.stop_repeat_voice(index, outbox);
                self.push_log(format!("midi lock off n{note}"));
                return true;
            }
            let now = Instant::now();
            if self.drum_repeat_lock {
                self.repeat_latched[index] = true;
                self.arm_repeat_voice(note, now);
            } else {
                self.hold_repeat_voice(note, now);
            }
            if self.mode != UiMode::Arp {
                self.record_repeat_note_on_at(note, 110, now);
            }
            self.push_log(format!("midi repeat on n{note}"));
            true
        } else if !self.drum_repeat_lock {
            self.release_repeat_voice(index);
            false
        } else {
            false
        }
    }
    fn apply_fm_midi(&mut self, notice: &MidiNotice, outbox: &mut Outbox) -> bool {
        if self.mode != UiMode::Fm || self.fm_patches_open || self.fm_name_open {
            return false;
        }
        let kind = notice.kind.to_ascii_lowercase();
        if kind != "control_change" && kind != "cc" {
            return false;
        }
        let cc = notice.control.unwrap_or(255);
        if cc == 1 {
            return false;
        }
        let profile = self.profile_for_notice(notice);
        if !profile.knobs_on_channel(notice.channel) {
            return false;
        }
        let Some(index) = profile.knob_index(cc) else {
            return false;
        };
        if index >= Layout::FM_SLIDER_COUNT {
            return false;
        }
        let raw = notice.value.unwrap_or(0).min(127) as u8;
        let prev = match index {
            4 => self.fm_width,
            5 => self.fm_glide,
            i => self.fm_params[i],
        };
        let unit = midi_core::apply_knob_cc(profile.knob_encoding, prev, raw);
        self.set_fm_slider_unit(index, unit, outbox);
        true
    }
    fn synth_param_index(name: &str) -> Option<usize> {
        match name {
            "morph" => Some(0),
            "tone" => Some(1),
            "level" => Some(2),
            "attack" => Some(3),
            "release" => Some(4),
            _ => None,
        }
    }
    fn synth_key_base(&self) -> u8 {
        (60i16 + self.synth_octave as i16 * 12).clamp(24, 108) as u8
    }
    fn synth_note_held_elsewhere(&self, except_slot: usize, note: u8) -> bool {
        self.fingers.iter().enumerate().any(|(i, f)| {
            i != except_slot
                && f.active
                && matches!(f.surface, Surface::SynthKey { note: n } if n == note)
        })
    }
    fn toggle_pads_voice(&mut self, outbox: &mut Outbox) {
        if !self.pads_edit {
            self.status_line = "switch to EDIT first".into();
            return;
        }
        let index = self.pads_selected.min(15);
        if self.phrases[index].empty {
            self.status_line = format!("{} empty", phrases::pad_label(index));
            return;
        }
        self.phrases[index].voice_locked = !self.phrases[index].voice_locked;
        if self.phrases[index].voice_locked {
            self.apply_live_voice_snapshot_at(index);
        }
        let dir = phrases::phrases_dir_from_env();
        let _ = phrases::save_pad(&dir, index, &self.phrases[index], self.bpm);
        self.send_phrase_clip(index, outbox);
        if self.phrase_playing[index] && !self.phrases[index].empty {
            // Reloading the clip stops it in the engine. Keep a playing pad playing
            // so the switch is audible and the pad button stays truthful.
            outbox.clip_launch(index as u8, self.clip_quantize.wire());
        }
        self.status_line = if self.phrases[index].voice_locked {
            format!("{} VOICE LOCK", phrases::pad_label(index))
        } else {
            format!("{} VOICE FOLLOW", phrases::pad_label(index))
        };
    }
    fn toggle_pads_local_synth(&mut self) {
        if !self.pads_edit {
            self.status_line = "switch to EDIT first".into();
            return;
        }
        let index = self.pads_selected.min(15);
        self.phrases[index].local_synth = !self.phrases[index].local_synth;
        let dir = phrases::phrases_dir_from_env();
        let _ = phrases::save_pad(&dir, index, &self.phrases[index], self.bpm);
        self.status_line = if self.phrases[index].local_synth {
            format!("{} SYNTH", phrases::pad_label(index))
        } else {
            format!("{} MIDI", phrases::pad_label(index))
        };
    }
}
