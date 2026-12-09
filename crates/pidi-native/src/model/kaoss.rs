//! Kaoss pad surface.

use super::*;

impl NativeModel {
    pub(in crate::model) fn leave_kaoss_mode(&mut self, outbox: &mut Outbox) {
        self.kaoss_settings_open = false;
        self.kaoss_color_picker_open = false;
        self.kaoss_bpm_open = false;
        self.kaoss_bpm_numpad = false;
        self.kaoss_bpm_digits.clear();
        self.kaoss_picker = None;
        self.sync_kaoss_prog_favs_layout();
        if self.kaoss_full {
            self.leave_kaoss_full();
        }
        let ids: Vec<i32> = self
            .fingers
            .iter()
            .filter(|f| f.active && f.surface == Surface::Kaoss)
            .map(|f| f.id)
            .collect();
        for id in ids {
            self.finger_up(id, outbox);
        }
        if !self.kaoss_hold && (self.kaoss_gate_on || self.kaoss_touching) {
            self.release_kaoss_gate(outbox);
            self.kaoss_touching = false;
        }
        self.restore_borrowed_vibrato(outbox);
    }
    pub(in crate::model) fn close_kaoss_settings(&mut self) {
        self.kaoss_settings_open = false;
        self.kaoss_settings_scroll = 0;
        self.scroll_coast = None;
        self.kaoss_color_picker_open = false;
        self.status_line.clear();
    }
    pub(in crate::model) fn open_kaoss_settings(&mut self) {
        if self.kaoss_settings_open {
            return;
        }
        if self.kaoss_full {
            self.leave_kaoss_full();
        }
        self.kaoss_picker = None;
        self.sync_kaoss_prog_favs_layout();
        self.kaoss_color_picker_open = false;
        self.kaoss_bpm_open = false;
        self.kaoss_bpm_numpad = false;
        self.kaoss_bpm_digits.clear();
        self.kaoss_settings_open = true;
        self.kaoss_settings_scroll = 0;
        self.scroll_coast = None;
        self.status_line = "KAOSS settings".into();
        self.mark_dirty();
    }
    pub(in crate::model) fn apply_kaoss_settings_control(&mut self, hit: Hit, outbox: &mut Outbox) {
        match hit {
            Hit::KaossWipeFx => self.wipe_kaoss_fx(outbox),
            Hit::KaossFxDest(index) => {
                self.kaoss_fx_target =
                    session::KaossFxTarget::ALL[index as usize % session::KaossFxTarget::ALL.len()];
                self.status_line = format!("kaoss FX → {}", self.kaoss_fx_target.label());
                self.mark_dirty();
            }
            Hit::KaossShowAll => {
                self.kaoss_show_all = !self.kaoss_show_all;
                self.status_line = if self.kaoss_show_all {
                    "SHOW ALL programs".into()
                } else {
                    "starter programs".into()
                };
                self.mark_dirty();
            }
            Hit::KaossAxes => {
                self.kaoss_show_axis_labels = !self.kaoss_show_axis_labels;
                self.status_line = if self.kaoss_show_axis_labels {
                    "axis labels ON".into()
                } else {
                    "axis labels OFF".into()
                };
                self.mark_dirty();
            }
            Hit::KaossGridLines => {
                self.kaoss_show_grid_lines = !self.kaoss_show_grid_lines;
                self.status_line = if self.kaoss_show_grid_lines {
                    "grid lines ON".into()
                } else {
                    "grid lines OFF".into()
                };
                self.mark_dirty();
            }
            Hit::KaossViz | Hit::KaossVizCells => {
                self.kaoss_viz_style = crate::kaoss_viz::KaossVizStyle::Cells;
                self.status_line = format!(
                    "PAD VIZ: CELLS · {}",
                    crate::kaoss_viz::pad_color_label(self.kaoss_mono_color)
                );
                self.mark_dirty();
            }
            Hit::KaossVizGlow => {
                self.kaoss_viz_style = crate::kaoss_viz::KaossVizStyle::Glow;
                self.status_line = format!(
                    "PAD VIZ: GLOW · {}",
                    crate::kaoss_viz::pad_color_label(self.kaoss_mono_color)
                );
                self.mark_dirty();
            }
            Hit::KaossColor => self.open_kaoss_color_picker(),
            Hit::KaossGridWidthUp => {
                self.kaoss_grid_width = (self.kaoss_grid_width + 1).clamp(1, 6);
                self.status_line = format!("grid {} px", self.kaoss_grid_width);
                self.mark_dirty();
            }
            Hit::KaossGridWidthDown => {
                self.kaoss_grid_width = (self.kaoss_grid_width - 1).clamp(1, 6);
                self.status_line = format!("grid {} px", self.kaoss_grid_width);
                self.mark_dirty();
            }
            Hit::KaossOutPick(index) => {
                self.kaoss_out = OutMode::ALL[index % OutMode::ALL.len()];
                outbox.emit_mode("kaoss", self.kaoss_out.wire());
                self.status_line = self.kaoss_out.label().into();
                self.push_log(format!("kaoss {}", self.kaoss_out.label()));
                self.mark_dirty();
            }
            Hit::KaossChannelPick(ch) => {
                self.kaoss_channel = ch.min(15);
                self.status_line = format!("kaoss CH {}", self.kaoss_channel + 1);
                self.mark_dirty();
            }
            _ => {}
        }
    }
    pub(in crate::model) fn open_kaoss_bpm(&mut self) {
        if self.kaoss_full {
            self.leave_kaoss_full();
        }
        self.kaoss_picker = None;
        self.sync_kaoss_prog_favs_layout();
        self.kaoss_settings_open = false;
        self.kaoss_settings_scroll = 0;
        self.kaoss_color_picker_open = false;
        self.kaoss_bpm_open = true;
        self.kaoss_bpm_numpad = false;
        self.kaoss_bpm_digits.clear();
        self.status_line = format!("tempo {:.0}", self.bpm);
        self.mark_dirty();
    }
    pub(in crate::model) fn close_kaoss_bpm(&mut self) {
        self.kaoss_bpm_open = false;
        self.kaoss_bpm_numpad = false;
        self.kaoss_bpm_digits.clear();
        self.status_line.clear();
        self.mark_dirty();
    }
    pub(in crate::model) fn open_kaoss_bpm_numpad(&mut self) {
        self.kaoss_bpm_numpad = true;
        self.kaoss_bpm_digits.clear();
        self.status_line.clear();
        self.mark_dirty();
    }
    pub(in crate::model) fn close_kaoss_bpm_numpad(&mut self) {
        self.kaoss_bpm_numpad = false;
        self.kaoss_bpm_digits.clear();
        self.status_line = format!("tempo {:.0}", self.bpm);
        self.mark_dirty();
    }
    pub(in crate::model) fn open_kaoss_color_picker(&mut self) {
        self.kaoss_bpm_open = false;
        self.kaoss_bpm_numpad = false;
        self.kaoss_bpm_digits.clear();
        self.kaoss_color_picker_open = true;
        self.status_line = "PAD COLOR".into();
        self.mark_dirty();
    }
    pub(in crate::model) fn close_kaoss_color_picker(&mut self) {
        self.kaoss_color_picker_open = false;
        self.status_line = "KAOSS settings".into();
    }
    pub fn kaoss_finger(&self) -> Option<(f32, f32)> {
        self.fingers
            .iter()
            .find(|f| f.active && f.surface == Surface::Kaoss)
            .map(|f| (f.x, f.y))
    }
    pub fn copy_kaoss_fingers(&self, out: &mut [(f32, f32)]) -> usize {
        let mut n = 0;
        for f in &self.fingers {
            if n >= out.len() {
                break;
            }
            if f.active && f.surface == Surface::Kaoss {
                out[n] = (f.x, f.y);
                n += 1;
            }
        }
        n
    }
    pub fn kaoss_glow_amp(&self) -> f32 {
        self.kaoss_glow
            .iter()
            .map(|g| g.amp)
            .fold(0.0_f32, f32::max)
    }
    pub fn kaoss_sounding_x(&self) -> Option<f32> {
        if !kaoss_ui::program(self.kaoss_program).note {
            return None;
        }
        if let Some((x, _)) = self.kaoss_finger() {
            return Some(x);
        }
        if self.kaoss_hold_gesture.is_some() || (self.kaoss_hold && self.kaoss_gate_on) {
            return Some(self.kaoss_latched_xy.0);
        }
        None
    }
    pub fn kaoss_viz_time(&self) -> f32 {
        self.kaoss_viz_time
    }
    pub fn kaoss_trail_points(&self) -> &[(f32, f32, f32)] {
        &self.kaoss_trail
    }
    pub fn kaoss_ripple_points(&self) -> &[(f32, f32, f32)] {
        &self.kaoss_ripples
    }
    pub fn kaoss_gate_flash(&self) -> f32 {
        let prog = kaoss_ui::program(self.kaoss_program);
        if !prog.note {
            return 0.0;
        }
        let gate = kaoss_ui::gate(self.kaoss_gate);
        if gate.beats <= 0.0 || !self.kaoss_touching {
            return 0.0;
        }
        if self.kaoss_gate_on {
            1.0
        } else {
            0.0
        }
    }
    pub(in crate::model) fn push_kaoss_y_range(&self, outbox: &mut Outbox) {
        let (lo, hi) = self.kaoss_y_vel;
        // Unit tests run in parallel in one process; keep the shared globals at
        // their defaults there (jambox-core tests the mapping itself).
        #[cfg(not(test))]
        jambox_core::set_kaoss_y_range(self.kaoss_y_bend, lo, hi);
        outbox.kaoss_y_range(self.kaoss_y_bend, lo, hi);
    }
    pub fn kaoss_y_bend_label(&self) -> String {
        format!("Y BEND ±{}", self.kaoss_y_bend)
    }
    pub fn kaoss_y_vel_label(&self) -> String {
        format!("Y VEL {}-{}", self.kaoss_y_vel.0, self.kaoss_y_vel.1)
    }
    pub(in crate::model) fn cycle_kaoss_punch_link(&mut self) {
        let next = match self.kaoss_punch_link {
            None => Some(0),
            Some(i) if i + 1 < Layout::PUNCH_PAD_COUNT => Some(i + 1),
            Some(_) => None,
        };
        self.kaoss_punch_link = next;
        self.kaoss_punch_strip_momentary = false;
        self.status_line = match next {
            None => "pad=notes · Punch=rack — link OFF".into(),
            Some(i) => format!(
                "pad=notes · Punch=rack — link {} (right strip)",
                jambox_core::PUNCH_LABELS[i]
            ),
        };
        self.mark_dirty();
    }
    pub(in crate::model) fn begin_kaoss_punch_strip(&mut self, index: usize, py: i32, outbox: &mut Outbox) {
        if index >= Layout::PUNCH_PAD_COUNT {
            return;
        }
        // Momentary: arm while the strip is held, then release on lift.
        // If already latched on the FX page, strip only sculpts amount.
        self.kaoss_punch_strip_momentary = !self.punch_armed[index];
        if self.kaoss_punch_strip_momentary {
            self.punch_armed[index] = true;
        }
        let amount = self.layout.kaoss_punch_strip_amount(py);
        self.set_punch_amount_unit(index, amount, outbox);
        self.status_line = format!(
            "pad strip → {} {:.0}%",
            jambox_core::PUNCH_LABELS[index],
            amount * 100.0
        );
    }
    pub(in crate::model) fn move_kaoss_punch_strip(&mut self, index: usize, py: i32, outbox: &mut Outbox) {
        if index >= Layout::PUNCH_PAD_COUNT {
            return;
        }
        let amount = self.layout.kaoss_punch_strip_amount(py);
        self.set_punch_amount_unit(index, amount, outbox);
    }
    pub(in crate::model) fn end_kaoss_punch_strip(&mut self, index: usize, outbox: &mut Outbox) {
        if index >= Layout::PUNCH_PAD_COUNT {
            return;
        }
        if self.kaoss_punch_strip_momentary {
            self.kaoss_punch_strip_momentary = false;
            self.punch_armed[index] = false;
            self.push_kaoss_voice_punch_fx(index as u8, 0.0, outbox);
            self.sync_punch_bank();
            self.status_line = format!(
                "pad strip · {} off (amount kept {:.0}%)",
                jambox_core::PUNCH_LABELS[index],
                self.punch_amount[index] * 100.0
            );
            self.mark_dirty();
        }
    }
    pub(in crate::model) fn apply_kaoss_punch_slot(&mut self, index: usize, amount: f32, outbox: &mut Outbox) {
        if index >= Layout::PUNCH_PAD_COUNT {
            return;
        }
        let amount = amount.clamp(0.0, 1.0);
        let bit = 1u8 << (index as u8);
        if !self.punch_armed[index] {
            self.punch_armed[index] = true;
            self.kaoss_destroy_punch_mask |= bit;
        }
        self.punch_amount[index] = amount;
        self.sync_punch_bank();
        self.push_kaoss_voice_punch_fx(index as u8, amount, outbox);
    }
    pub(in crate::model) fn apply_kaoss_punch_destroy(&mut self, name: &str, value: f32, outbox: &mut Outbox) {
        let Some(index) = Self::punch_destroy_slot(name) else {
            return;
        };
        let amount = kaoss_ui::apply_zero_deadzone(value, kaoss_ui::ZERO_REST_DEADZONE);
        self.apply_kaoss_punch_slot(index, amount, outbox);
        let division = if self.punch_grid_mode == jambox_core::PunchGridMode::Beat
            && jambox_core::punch_slot_has_grid(index)
            && amount > 0.04
        {
            format!(" {}", jambox_core::punch_grid_label(amount))
        } else {
            String::new()
        };
        self.status_line = format!(
            "{}{} {:.0}%",
            jambox_core::PUNCH_LABELS[index],
            division,
            amount * 100.0
        );
    }
    pub(in crate::model) fn apply_kaoss_isolator(&mut self, x: f32, outbox: &mut Outbox) {
        let x = kaoss_ui::apply_center_deadzone(x, kaoss_ui::SWEEP_CENTER_DEADZONE);
        let (lpf, hpf) = if x < 0.5 {
            (((0.5 - x) * 2.0).clamp(0.0, 1.0), 0.0)
        } else {
            (0.0, ((x - 0.5) * 2.0).clamp(0.0, 1.0))
        };
        self.apply_kaoss_punch_slot(jambox_core::PUNCH_LPF as usize, lpf, outbox);
        self.apply_kaoss_punch_slot(jambox_core::PUNCH_HPF as usize, hpf, outbox);
        self.status_line = if lpf > 0.04 {
            format!("ISOL LPF {:.0}%", lpf * 100.0)
        } else if hpf > 0.04 {
            format!("ISOL HPF {:.0}%", hpf * 100.0)
        } else {
            "ISOL open".into()
        };
    }
    pub(in crate::model) fn restore_kaoss_destroy_punch(&mut self, snap: KaossFxSpring, outbox: &mut Outbox) {
        for i in 0..Layout::PUNCH_PAD_COUNT {
            let amount_changed = (self.punch_amount[i] - snap.punch_amount[i]).abs() > 0.001;
            let armed_changed = self.punch_armed[i] != snap.punch_armed[i];
            if !amount_changed && !armed_changed {
                continue;
            }
            self.punch_amount[i] = snap.punch_amount[i];
            self.punch_armed[i] = snap.punch_armed[i];
            let send = if snap.punch_armed[i] {
                snap.punch_amount[i]
            } else {
                0.0
            };
            self.push_kaoss_voice_punch_fx(i as u8, send, outbox);
        }
        self.sync_punch_bank();
        self.kaoss_destroy_punch_mask = 0;
    }
    pub(in crate::model) fn tap_kaoss_fav(&mut self, slot: usize, outbox: &mut Outbox) {
        let slot = slot % kaoss_ui::KAOSS_FAV_SLOTS;
        let cur = self.kaoss_program as u16;
        match self.kaoss_prog_favs[slot] {
            kaoss_ui::KAOSS_FAV_EMPTY => {
                self.kaoss_prog_favs[slot] = cur;
                self.status_line = format!(
                    "F{} ← {}",
                    slot + 1,
                    kaoss_ui::program(self.kaoss_program).display_label()
                );
                self.session_dirty = true;
                self.mark_dirty();
            }
            fav if fav == cur => {
                self.kaoss_prog_favs[slot] = kaoss_ui::KAOSS_FAV_EMPTY;
                self.status_line = format!("F{} cleared", slot + 1);
                self.session_dirty = true;
                self.mark_dirty();
            }
            fav => {
                self.set_kaoss_program(fav as usize % KAOSS_PROGRAMS.len(), outbox);
                self.status_line = format!(
                    "F{} → {}",
                    slot + 1,
                    kaoss_ui::program(self.kaoss_program).display_label()
                );
            }
        }
    }
    pub(in crate::model) fn set_kaoss_program(&mut self, index: usize, outbox: &mut Outbox) {
        let prev = kaoss_ui::program(self.kaoss_program);
        let next_idx = index % KAOSS_PROGRAMS.len();
        let p = kaoss_ui::program(next_idx);
        self.kaoss_program = next_idx;
        if prev.y_param == "pitch_bend" && p.y_param != "pitch_bend" {
            self.reset_kaoss_pitch_bend(outbox);
        }
        if prev.y_param == "tone_lfo" && p.y_param != "tone_lfo" {
            self.reset_kaoss_tone_lfo(outbox);
        }
        if prev.uses_sweep() && !p.uses_sweep() {
            self.reset_kaoss_sweep(outbox);
        }
        if prev.midi_gesture() != p.midi_gesture() {
            self.release_kaoss_midi_gesture(prev, outbox);
        }
        if prev.uses_punch_destroy() && !p.uses_punch_destroy() {
            if let Some(snap) = self.kaoss_fx_spring {
                if !self.kaoss_fx_hold {
                    self.restore_kaoss_destroy_punch(snap, outbox);
                }
            }
        }
        if self.kaoss_hold
            && (self.kaoss_hold_gesture.is_some() || self.kaoss_gate_on || self.kaoss_touching)
        {
            let (x, y) = self.kaoss_latched_xy;
            self.apply_kaoss_xy(p, x, y, outbox);
        }
        self.mark_dirty();
    }
    pub(in crate::model) fn push_kaoss_voice_punch_fx(&self, slot: u8, amount: f32, outbox: &mut Outbox) {
        if self.kaoss_fx_target.includes_voice() {
            self.push_scoped_voice_punch_fx(slot, amount, outbox);
        } else {
            outbox.punch_fx(self.punch_source, slot, amount);
        }
    }
    pub(in crate::model) fn borrow_vibrato_for_kaoss(&mut self) {
        if self.kaoss_vib_borrowed {
            return;
        }
        self.kaoss_vib_saved_depth = self.vibrato_depth;
        self.kaoss_vib_saved_rate = self.vibrato_rate;
        self.kaoss_vib_saved_always = self.vibrato_always;
        self.kaoss_vib_borrowed = true;
    }
    pub(in crate::model) fn sync_kaoss_prog_favs_layout(&mut self) {
        if self.kaoss_full {
            return;
        }
        let show = matches!(self.kaoss_picker, Some(KaossPicker::Program));
        self.layout.apply_kaoss_prog_favs(show);
    }
    pub(in crate::model) fn toggle_kaoss_picker(&mut self, kind: KaossPicker) {
        self.kaoss_picker = match self.kaoss_picker {
            Some(open) if open == kind => None,
            _ => Some(kind),
        };
        self.kaoss_picker_scroll = 0;
        self.sync_kaoss_prog_favs_layout();
        if self.kaoss_picker.is_some() {
            self.status_line = match kind {
                KaossPicker::Program => "pick program".into(),
                KaossPicker::Scale => "pick scale".into(),
                KaossPicker::Key => "pick key".into(),
                KaossPicker::Octave => "pick range".into(),
                KaossPicker::Gate => "pick gate".into(),
            };
        }
    }
    pub(in crate::model) fn apply_kaoss_picker(&mut self, index: usize, outbox: &mut Outbox) {
        let Some(kind) = self.kaoss_picker.take() else {
            return;
        };
        match kind {
            KaossPicker::Program => {
                let p = kaoss_ui::program_at(self.kaoss_show_all, self.kaoss_prog_filter, index);
                let idx = KAOSS_PROGRAMS
                    .iter()
                    .position(|q| q.id == p.id)
                    .unwrap_or(0);
                self.set_kaoss_program(idx, outbox);
                self.status_line = format!("program {}", p.display_label());
            }
            KaossPicker::Scale => {
                let s = kaoss_ui::scale_at(self.kaoss_show_all, index);
                self.kaoss_scale_index = jambox_core::kaoss_scale_index_by_id(s.id);
                self.push_kaoss_scale(outbox);
                self.status_line = s.label.to_string();
                self.mark_dirty();
            }
            KaossPicker::Key => {
                self.kaoss_key = (index % 12) as u8;
                self.push_kaoss_scale(outbox);
                self.status_line =
                    format!("key {}", jambox_core::NOTE_NAMES[self.kaoss_key as usize]);
                self.mark_dirty();
            }
            KaossPicker::Octave => {
                if index < kaoss_ui::ROOT_OCTAVE_MIDI.len() {
                    self.kaoss_root_midi = kaoss_ui::ROOT_OCTAVE_MIDI[index];
                    self.push_kaoss_scale(outbox);
                    self.status_line =
                        format!("start {}", kaoss_ui::midi_note_label(self.kaoss_root_midi));
                } else {
                    self.kaoss_octaves = ((index - kaoss_ui::ROOT_OCTAVE_MIDI.len()) % 4) as u8 + 1;
                    self.push_kaoss_scale(outbox);
                    self.status_line = format!("{} oct wide", self.kaoss_octaves);
                }
                // Keep picker open so you can set start and width together.
                self.kaoss_picker = Some(KaossPicker::Octave);
                self.mark_dirty();
            }
            KaossPicker::Gate => {
                self.kaoss_gate = index % kaoss_ui::GATE_PATTERNS.len();
                self.kaoss_gate_t0 = Some(Instant::now());
                self.kaoss_gate_on = false;
                self.status_line = kaoss_ui::gate(self.kaoss_gate).label.to_string();
                self.mark_dirty();
            }
        }
        self.sync_kaoss_prog_favs_layout();
    }
    pub(in crate::model) fn push_kaoss_scale(&mut self, outbox: &mut Outbox) {
        outbox.kaoss_scale(
            self.kaoss_scale_index,
            self.kaoss_key,
            self.kaoss_root_midi(),
            self.kaoss_octaves,
        );
    }
    pub(crate) fn nudge_kaoss_bpm(&mut self, delta: f32, outbox: &mut Outbox) {
        // Whole-BPM steps so ±1 can land on 120 after coarse song tempos, etc.
        self.commit_kaoss_bpm(self.bpm.round() + delta, outbox);
    }
    pub(in crate::model) fn commit_kaoss_bpm(&mut self, bpm: f32, outbox: &mut Outbox) {
        self.bpm = bpm.clamp(KAOSS_BPM_MIN, KAOSS_BPM_MAX);
        self.seq.bpm = self.bpm;
        outbox.tempo(self.bpm);
        self.status_line = format!("tempo {:.0}", self.bpm);
        self.mark_dirty();
    }
    pub(in crate::model) fn apply_kaoss_bpm_entry(&mut self, outbox: &mut Outbox) {
        let parsed = self.kaoss_bpm_digits.parse::<f32>().ok();
        if let Some(bpm) = parsed {
            if (KAOSS_BPM_MIN..=KAOSS_BPM_MAX).contains(&bpm) {
                self.kaoss_bpm_numpad = false;
                self.kaoss_bpm_digits.clear();
                self.commit_kaoss_bpm(bpm, outbox);
                return;
            }
        }
        self.status_line = format!("BPM {:.0}-{:.0}", KAOSS_BPM_MIN, KAOSS_BPM_MAX);
        self.mark_dirty();
    }
    pub(in crate::model) fn toggle_kaoss_hold(&mut self, outbox: &mut Outbox) {
        self.kaoss_hold = !self.kaoss_hold;
        if !self.kaoss_hold {
            if let Some(gesture) = self.kaoss_hold_gesture.take() {
                self.kaoss_touch_edge(gesture, TouchPhase::Up, 0.0, 0.0, outbox);
            }
            if !self.kaoss_touching {
                self.release_kaoss_gate(outbox);
            }
            self.kaoss_usb_silence(outbox, true);
            if !self.kaoss_touching && !self.kaoss_fx_hold {
                let prog = kaoss_ui::program(self.kaoss_program);
                self.spring_kaoss_fx(prog, outbox);
            }
            self.status_line = "HOLD off".into();
        } else {
            self.status_line = "HOLD on — latch last pad".into();
        }
        self.mark_dirty();
    }
    pub(in crate::model) fn toggle_kaoss_fx_hold(&mut self, outbox: &mut Outbox) {
        self.kaoss_fx_hold = !self.kaoss_fx_hold;
        if !self.kaoss_fx_hold && !self.kaoss_touching && !self.kaoss_hold {
            let prog = kaoss_ui::program(self.kaoss_program);
            self.spring_kaoss_fx(prog, outbox);
        }
        self.status_line = if self.kaoss_fx_hold {
            "HOLD FX on — stays after lift".into()
        } else {
            "HOLD FX off — springs back".into()
        };
        self.mark_dirty();
    }
    pub(in crate::model) fn kaoss_active_count(&self) -> usize {
        self.fingers
            .iter()
            .filter(|f| f.active && f.surface == Surface::Kaoss)
            .count()
    }
    pub(in crate::model) fn reconcile_kaoss_from_fingers(&mut self, outbox: &mut Outbox) {
        let prog = kaoss_ui::program(self.kaoss_program);
        if !prog.note || kaoss_ui::gate(self.kaoss_gate).beats > 0.0 {
            return;
        }
        for slot in 0..MAX_FINGERS {
            let finger = self.fingers[slot];
            if finger.active && finger.surface == Surface::Kaoss {
                if self.kaoss_usb_notes[slot].is_none() {
                    self.kaoss_usb_assign_slot(slot, finger.x, finger.y, outbox);
                }
            } else if self.kaoss_usb_notes[slot].is_some() {
                self.kaoss_usb_release_slot(slot, outbox);
            }
        }
    }
    pub(in crate::model) fn begin_kaoss_touch(&mut self, gesture: u32, x: f32, y: f32, outbox: &mut Outbox) {
        let x = self.kaoss_play_x(gesture, x);
        // Count excludes this contact only if it isn't registered yet — callers
        // always arm the Finger slot before invoking us, so subtract one.
        let others = self.kaoss_active_count().saturating_sub(1);
        let prog = kaoss_ui::program(self.kaoss_program);
        // HOLD + FX program: keep the latched lead drone so FILTER/FLANGE can
        // audition on top of it (Tk `_kaoss_apply_program` keep_hold path).
        let keep_hold_drone = self.kaoss_hold
            && !prog.note
            && (self.kaoss_hold_gesture.is_some() || self.kaoss_gate_on);
        if others == 0 && !keep_hold_drone {
            if let Some(held) = self.kaoss_hold_gesture.take() {
                self.kaoss_touch_edge(held, TouchPhase::Up, 0.0, 0.0, outbox);
            }
            // Fresh pad press: clear prior gate latch + USB note. Extra fingers
            // must not steal/kill voices already sounding under GATE.
            self.release_kaoss_gate(outbox);
            self.kaoss_usb_silence(outbox, true);
            self.kaoss_gate_t0 = Some(Instant::now());
            self.kaoss_gate_on = false;
        }
        self.kaoss_touching = true;
        self.kaoss_latched_xy = (x, y);
        self.push_kaoss_trail(x, y);
        let gated = prog.note && kaoss_ui::gate(self.kaoss_gate).beats > 0.0;
        if prog.note && !gated {
            self.kaoss_touch_edge(gesture, TouchPhase::Down, x, y, outbox);
            self.record_kaoss_note(true, x, y);
            self.record_kaoss_gesture(crate::seq::GesturePhase::Down, gesture, x, y);
            if let Some(slot) = self
                .fingers
                .iter()
                .position(|f| f.active && f.gesture == gesture)
            {
                self.kaoss_usb_assign_slot(slot, x, y, outbox);
            }
        } else if gated {
            // Shared clock; this gesture joins on the next tick. Mark ownership
            // so HOLD can latch the last contact.
            self.kaoss_gate_gesture = Some(gesture);
            if let Some(slot) = self
                .fingers
                .iter()
                .position(|f| f.active && f.gesture == gesture)
            {
                self.fingers[slot].gate_on = false;
            }
        }
        if others == 0 {
            self.kaoss_usb_pad_down(x, y, outbox);
            // Fresh contact wins over any soft-release still decaying.
            self.kaoss_fx_release = None;
            self.kaoss_fx_spring = Some(self.capture_kaoss_fx_spring());
            // SPIKE 1 — FX-class: engage wet mixes XY does not own (DUB/RESO…).
            self.engage_kaoss_wet_fx(prog, outbox);
        } else {
            self.kaoss_usb_xy(x, y, outbox);
        }
        self.apply_kaoss_xy(prog, x, y, outbox);
    }
    pub(in crate::model) fn move_kaoss_touch(&mut self, gesture: u32, x: f32, y: f32, outbox: &mut Outbox) {
        let x = self.kaoss_play_x(gesture, x);
        self.kaoss_latched_xy = (x, y);
        self.push_kaoss_trail(x, y);
        let prog = kaoss_ui::program(self.kaoss_program);
        let gated = prog.note && kaoss_ui::gate(self.kaoss_gate).beats > 0.0;
        if prog.note && !gated {
            self.kaoss_touch_edge(gesture, TouchPhase::Move, x, y, outbox);
            self.record_kaoss_gesture(crate::seq::GesturePhase::Move, gesture, x, y);
            if let Some(slot) = self
                .fingers
                .iter()
                .position(|f| f.active && f.gesture == gesture)
            {
                self.kaoss_usb_assign_slot(slot, x, y, outbox);
            }
        } else if gated {
            // While the shared gate is in the on phase, slide this voice.
            if let Some(slot) = self
                .fingers
                .iter()
                .position(|f| f.active && f.gesture == gesture)
            {
                if self.fingers[slot].gate_on {
                    self.kaoss_touch_edge(gesture, TouchPhase::Move, x, y, outbox);
                    self.record_kaoss_gesture(crate::seq::GesturePhase::Move, gesture, x, y);
                    self.kaoss_usb_assign_slot(slot, x, y, outbox);
                }
            } else if self.kaoss_hold
                && self.kaoss_gate_on
                && self.kaoss_gate_gesture == Some(gesture)
            {
                self.kaoss_touch_edge(gesture, TouchPhase::Move, x, y, outbox);
                self.record_kaoss_gesture(crate::seq::GesturePhase::Move, gesture, x, y);
                self.kaoss_usb_assign_hold(x, y, outbox);
            }
        }
        self.kaoss_usb_xy(x, y, outbox);
        self.apply_kaoss_xy(prog, x, y, outbox);
    }
    pub(in crate::model) fn end_kaoss_touch(
        &mut self,
        slot: usize,
        gesture: u32,
        x: f32,
        y: f32,
        was_gate_on: bool,
        outbox: &mut Outbox,
    ) {
        // Finger slot already cleared by caller — remaining Kaoss contacts only.
        let remaining = self.kaoss_active_count();
        let prog = kaoss_ui::program(self.kaoss_program);
        let gated = prog.note && kaoss_ui::gate(self.kaoss_gate).beats > 0.0;
        if self.kaoss_hold && remaining == 0 {
            if prog.note {
                if !gated {
                    self.kaoss_usb_slot_to_hold(slot, outbox);
                    self.kaoss_hold_gesture = Some(gesture);
                    self.kaoss_latched_xy = (x, y);
                } else {
                    // Preserve on-phase across the latch so HOLD doesn't click off.
                    if was_gate_on {
                        self.kaoss_usb_slot_to_hold(slot, outbox);
                    } else {
                        self.kaoss_usb_release_slot(slot, outbox);
                    }
                    self.kaoss_gate_gesture = Some(gesture);
                    self.kaoss_latched_xy = (x, y);
                    self.kaoss_gate_on = was_gate_on;
                }
                self.kaoss_touching = false;
                self.status_line = "HOLD latched".into();
                return;
            }
            // Switched to FILTER/FLANGE (etc.) while the finger was still down:
            // keep the sounding drone under HOLD and remember ownership.
            if self.kaoss_hold_gesture.is_none() && !gated {
                self.kaoss_hold_gesture = Some(gesture);
            }
            self.kaoss_latched_xy = (x, y);
            self.kaoss_touching = false;
            self.status_line = "HOLD latched".into();
            return;
        }
        if gated {
            if was_gate_on {
                self.kaoss_touch_edge(gesture, TouchPhase::Up, x, y, outbox);
                self.record_kaoss_note(false, x, y);
                self.record_kaoss_gesture(crate::seq::GesturePhase::Up, gesture, x, y);
                self.kaoss_usb_release_slot(slot, outbox);
            }
            if remaining == 0 {
                self.kaoss_usb_release_hold(outbox);
                self.kaoss_gate_on = false;
                if !self.kaoss_hold {
                    self.kaoss_gate_gesture = None;
                }
            } else if self.kaoss_gate_gesture == Some(gesture) {
                // Point ownership at another live contact for HOLD/status.
                self.kaoss_gate_gesture = self
                    .fingers
                    .iter()
                    .find(|f| f.active && f.surface == Surface::Kaoss)
                    .map(|f| f.gesture);
            }
        } else if prog.note {
            self.kaoss_touch_edge(gesture, TouchPhase::Up, x, y, outbox);
            self.record_kaoss_note(false, x, y);
            self.record_kaoss_gesture(crate::seq::GesturePhase::Up, gesture, x, y);
            self.kaoss_usb_release_slot(slot, outbox);
        }
        self.reconcile_kaoss_from_fingers(outbox);
        self.kaoss_touching = remaining > 0;
        if remaining == 0 {
            self.kaoss_usb_pad_up(outbox);
            // Center the wheel for the next note. The engine already copied the
            // bend onto the voice that is decaying, so this does not snap the tail.
            if !self.kaoss_hold && !self.kaoss_fx_hold {
                self.spring_kaoss_fx(prog, outbox);
            }
        }
    }
    pub(in crate::model) fn release_kaoss_gate(&mut self, outbox: &mut Outbox) {
        let (x, y) = self.kaoss_latched_xy;
        for slot in 0..MAX_FINGERS {
            if self.fingers[slot].active
                && self.fingers[slot].surface == Surface::Kaoss
                && self.fingers[slot].gate_on
            {
                let g = self.fingers[slot].gesture;
                let fx = self.fingers[slot].x;
                let fy = self.fingers[slot].y;
                self.kaoss_touch_edge(g, TouchPhase::Up, fx, fy, outbox);
                self.kaoss_usb_release_slot(slot, outbox);
                self.fingers[slot].gate_on = false;
            }
        }
        if self.kaoss_gate_on {
            if let Some(g) = self.kaoss_gate_gesture {
                // Avoid double-Up if that gesture was already cleared above.
                let already = self
                    .fingers
                    .iter()
                    .any(|f| f.active && f.gesture == g && f.surface == Surface::Kaoss);
                if !already {
                    self.kaoss_touch_edge(g, TouchPhase::Up, x, y, outbox);
                }
            }
            self.kaoss_usb_release_hold(outbox);
            self.kaoss_gate_on = false;
        }
        if self.kaoss_active_count() == 0 {
            self.kaoss_gate_gesture = None;
        }
    }
    pub(in crate::model) fn tick_kaoss_gate(&mut self, outbox: &mut Outbox) {
        let prog = kaoss_ui::program(self.kaoss_program);
        let gate = kaoss_ui::gate(self.kaoss_gate);
        if !prog.note || gate.beats <= 0.0 {
            return;
        }
        let live: Vec<(u32, f32, f32, usize)> = self
            .fingers
            .iter()
            .enumerate()
            .filter(|(_, f)| f.active && f.surface == Surface::Kaoss)
            .map(|(i, f)| (f.gesture, f.x, f.y, i))
            .collect();
        let hold_only = live.is_empty() && self.kaoss_hold;
        if live.is_empty() && !hold_only {
            if self.kaoss_gate_on || self.fingers.iter().any(|f| f.gate_on) {
                self.release_kaoss_gate(outbox);
            }
            return;
        }
        let period = kaoss_ui::gate_period_sec(gate, self.bpm);
        if period <= 0.0 {
            return;
        }
        let t0 = match self.kaoss_gate_t0 {
            Some(t) => t,
            None => {
                self.kaoss_gate_t0 = Some(Instant::now());
                return;
            }
        };
        let elapsed = t0.elapsed().as_secs_f64();
        let phase = (elapsed % period) / period;
        let want_on = phase < gate.duty;

        if hold_only {
            let (x, y) = self.kaoss_latched_xy;
            let gesture = match self.kaoss_gate_gesture {
                Some(g) => g,
                None => {
                    let g = self.next_gesture;
                    self.next_gesture = self.next_gesture.wrapping_add(1).max(1);
                    self.kaoss_gate_gesture = Some(g);
                    g
                }
            };
            if want_on && !self.kaoss_gate_on {
                self.kaoss_touch_edge(gesture, TouchPhase::Down, x, y, outbox);
                self.record_kaoss_note(true, x, y);
                self.record_kaoss_gesture(crate::seq::GesturePhase::Down, gesture, x, y);
                self.kaoss_usb_assign_hold(x, y, outbox);
                self.kaoss_gate_on = true;
            } else if !want_on && self.kaoss_gate_on {
                self.kaoss_touch_edge(gesture, TouchPhase::Up, x, y, outbox);
                self.record_kaoss_note(false, x, y);
                self.record_kaoss_gesture(crate::seq::GesturePhase::Up, gesture, x, y);
                self.kaoss_usb_release_hold(outbox);
                self.kaoss_gate_on = false;
            } else if want_on && self.kaoss_gate_on {
                self.kaoss_touch_edge(gesture, TouchPhase::Move, x, y, outbox);
                self.record_kaoss_gesture(crate::seq::GesturePhase::Move, gesture, x, y);
                self.kaoss_usb_assign_hold(x, y, outbox);
            }
            return;
        }

        // Every live Kaoss contact shares the gate clock, including USB notes.
        let mut any_on = false;
        for (gesture, x, y, slot) in live {
            let was = self.fingers[slot].gate_on;
            if want_on && !was {
                self.kaoss_touch_edge(gesture, TouchPhase::Down, x, y, outbox);
                self.record_kaoss_note(true, x, y);
                self.record_kaoss_gesture(crate::seq::GesturePhase::Down, gesture, x, y);
                self.kaoss_usb_assign_slot(slot, x, y, outbox);
                self.fingers[slot].gate_on = true;
            } else if !want_on && was {
                self.kaoss_touch_edge(gesture, TouchPhase::Up, x, y, outbox);
                self.record_kaoss_note(false, x, y);
                self.record_kaoss_gesture(crate::seq::GesturePhase::Up, gesture, x, y);
                self.kaoss_usb_release_slot(slot, outbox);
                self.fingers[slot].gate_on = false;
            } else if want_on && was {
                self.kaoss_touch_edge(gesture, TouchPhase::Move, x, y, outbox);
                self.record_kaoss_gesture(crate::seq::GesturePhase::Move, gesture, x, y);
                self.kaoss_usb_assign_slot(slot, x, y, outbox);
            }
            any_on |= self.fingers[slot].gate_on;
        }
        self.kaoss_gate_on = any_on;
    }
    pub(in crate::model) fn record_kaoss_note(&mut self, on: bool, x: f32, y: f32) {
        if !self.kaoss_out.includes_local() {
            return;
        }
        if !kaoss_ui::program(self.kaoss_program).note {
            return;
        }
        let note = self.kaoss_note_at(x);
        let velocity = if on {
            if kaoss_ui::program(self.kaoss_program).y_param == "pitch_bend" {
                100
            } else {
                velocity_at_y(y)
            }
        } else {
            0
        };
        // SEQ captures the XY gesture instead of flattening to MIDI notes.
        self.push_pad_rec(on, self.kaoss_channel, note, velocity);
    }
    pub(in crate::model) fn kaoss_gesture_mode(&self) -> u8 {
        if kaoss_ui::program(self.kaoss_program).y_param == "pitch_bend" {
            1
        } else {
            0
        }
    }
    pub(in crate::model) fn record_kaoss_gesture(
        &mut self,
        phase: crate::seq::GesturePhase,
        owner: u32,
        x: f32,
        y: f32,
    ) {
        if !self.kaoss_out.includes_local() {
            return;
        }
        if !kaoss_ui::program(self.kaoss_program).note {
            return;
        }
        self.seq
            .push_gesture(phase, (owner % 32) as u8, x, y, self.kaoss_gesture_mode());
    }
    pub(in crate::model) fn kaoss_touch_edge(
        &self,
        gesture: u32,
        phase: TouchPhase,
        x: f32,
        y: f32,
        outbox: &mut Outbox,
    ) {
        if self.kaoss_out.includes_local() {
            // BEND owns Y for pitch bend — send midline Y so engine velocity stays full.
            let touch_y = if kaoss_ui::program(self.kaoss_program).y_param == "pitch_bend" {
                0.5
            } else {
                y
            };
            outbox.touch(gesture, phase, x, touch_y, self.kaoss_channel);
        }
    }
    pub(in crate::model) fn kaoss_root_midi(&self) -> u8 {
        kaoss_ui::clamp_root_midi(self.kaoss_root_midi)
    }
    pub(in crate::model) fn nudge_kaoss_root_octave(&mut self, step: i8, outbox: &mut Outbox) {
        let next = (self.kaoss_root_midi() as i16 + step as i16 * 12).clamp(
            kaoss_ui::ROOT_OCTAVE_MIDI[0] as i16,
            kaoss_ui::ROOT_OCTAVE_MIDI[kaoss_ui::ROOT_OCTAVE_MIDI.len() - 1] as i16,
        ) as u8;
        if next == self.kaoss_root_midi() {
            return;
        }
        self.kaoss_root_midi = next;
        self.push_kaoss_scale(outbox);
        self.status_line = format!(
            "kaoss {} · {} oct",
            kaoss_ui::midi_note_label(self.kaoss_root_midi),
            self.kaoss_octaves
        );
        self.mark_dirty();
    }
    pub(in crate::model) fn kaoss_n_notes(&self) -> usize {
        let scale = kaoss_scale(self.kaoss_scale_index as usize);
        let notes = scale_notes(
            scale.degrees,
            self.kaoss_key,
            self.kaoss_root_midi(),
            self.kaoss_octaves,
        );
        notes
            .iter()
            .rposition(|&n| n != 0)
            .map(|i| i + 1)
            .unwrap_or(1)
    }
    pub(in crate::model) fn kaoss_play_x(&mut self, gesture: u32, x: f32) -> f32 {
        if kaoss_ui::program(self.kaoss_program).y_param != "pitch_bend" {
            return x;
        }
        let n = self.kaoss_n_notes();
        let slot = self
            .fingers
            .iter()
            .position(|f| f.active && f.gesture == gesture);
        let prev = slot.and_then(|s| self.kaoss_bend_note_x[s]).unwrap_or(x);
        let stuck = stick_note_x(prev, x, n);
        if let Some(s) = slot {
            self.kaoss_bend_note_x[s] = Some(stuck);
        }
        stuck
    }
    pub fn kaoss_note_at(&self, x: f32) -> u8 {
        let scale = kaoss_scale(self.kaoss_scale_index as usize);
        let notes = scale_notes(
            scale.degrees,
            self.kaoss_key,
            self.kaoss_root_midi(),
            self.kaoss_octaves,
        );
        let n = notes
            .iter()
            .rposition(|&n| n != 0)
            .map(|i| i + 1)
            .unwrap_or(1);
        note_at_x(x, &notes[..n], n)
    }
    pub(in crate::model) fn kaoss_emit_cc(&mut self, control: u8, value: u8, outbox: &mut Outbox) {
        if !self.kaoss_out.includes_usb() {
            return;
        }
        let changed = match control {
            KAOSS_CC_X => {
                if self.kaoss_cc_x_sent == Some(value) {
                    false
                } else {
                    self.kaoss_cc_x_sent = Some(value);
                    true
                }
            }
            KAOSS_CC_Y => {
                if self.kaoss_cc_y_sent == Some(value) {
                    false
                } else {
                    self.kaoss_cc_y_sent = Some(value);
                    true
                }
            }
            KAOSS_CC_TOUCH => {
                if self.kaoss_cc_touch_sent == Some(value) {
                    false
                } else {
                    self.kaoss_cc_touch_sent = Some(value);
                    true
                }
            }
            _ => true,
        };
        if changed {
            outbox.midi_emit(
                "cc",
                self.kaoss_channel,
                None,
                None,
                Some(control),
                Some(value as u16),
            );
        }
    }
    pub(in crate::model) fn kaoss_usb_pad_down(&mut self, x: f32, y: f32, outbox: &mut Outbox) {
        self.kaoss_emit_cc(KAOSS_CC_TOUCH, 127, outbox);
        self.kaoss_usb_xy(x, y, outbox);
    }
    pub(in crate::model) fn kaoss_usb_pad_up(&mut self, outbox: &mut Outbox) {
        self.kaoss_emit_cc(KAOSS_CC_TOUCH, 0, outbox);
        self.kaoss_cc_x_sent = None;
        self.kaoss_cc_y_sent = None;
    }
    pub(in crate::model) fn kaoss_usb_xy(&mut self, x: f32, y: f32, outbox: &mut Outbox) {
        self.kaoss_emit_cc(KAOSS_CC_X, Self::midi_cc01(x), outbox);
        self.kaoss_emit_cc(KAOSS_CC_Y, Self::midi_cc01(y), outbox);
    }
    pub(in crate::model) fn kaoss_usb_velocity(&self, y: f32) -> u8 {
        if kaoss_ui::program(self.kaoss_program).y_param == "pitch_bend" {
            100
        } else {
            velocity_at_y(y)
        }
    }
    pub(in crate::model) fn kaoss_usb_note_live(&self, except_slot: Option<usize>, except_hold: bool, note: u8) -> bool {
        if !except_hold && self.kaoss_usb_hold == Some(note) {
            return true;
        }
        self.kaoss_usb_notes
            .iter()
            .enumerate()
            .any(|(i, held)| Some(i) != except_slot && *held == Some(note))
    }
    pub(in crate::model) fn kaoss_usb_emit_on(&self, note: u8, velocity: u8, outbox: &mut Outbox) {
        if !self.kaoss_out.includes_usb() {
            return;
        }
        outbox.midi_emit(
            "note_on",
            self.kaoss_channel,
            Some(note),
            Some(velocity),
            None,
            None,
        );
    }
    pub(in crate::model) fn kaoss_usb_emit_off(&self, note: u8, outbox: &mut Outbox) {
        if !self.kaoss_out.includes_usb() {
            return;
        }
        outbox.midi_emit(
            "note_off",
            self.kaoss_channel,
            Some(note),
            Some(0),
            None,
            None,
        );
    }
    pub(in crate::model) fn kaoss_usb_assign_slot(&mut self, slot: usize, x: f32, y: f32, outbox: &mut Outbox) {
        if !self.kaoss_out.includes_usb() {
            return;
        }
        let note = self.kaoss_note_at(x);
        if self.kaoss_usb_notes[slot] == Some(note) {
            return;
        }
        if let Some(old) = self.kaoss_usb_notes[slot].take() {
            if !self.kaoss_usb_note_live(None, false, old) {
                self.kaoss_usb_emit_off(old, outbox);
            }
        }
        let already = self.kaoss_usb_note_live(None, false, note);
        self.kaoss_usb_notes[slot] = Some(note);
        if !already {
            self.kaoss_usb_emit_on(note, self.kaoss_usb_velocity(y), outbox);
        }
    }
    pub(in crate::model) fn kaoss_usb_release_slot(&mut self, slot: usize, outbox: &mut Outbox) {
        if let Some(note) = self.kaoss_usb_notes[slot].take() {
            if !self.kaoss_usb_note_live(None, false, note) {
                self.kaoss_usb_emit_off(note, outbox);
            }
        }
    }
    pub(in crate::model) fn kaoss_usb_assign_hold(&mut self, x: f32, y: f32, outbox: &mut Outbox) {
        if !self.kaoss_out.includes_usb() {
            return;
        }
        let note = self.kaoss_note_at(x);
        if self.kaoss_usb_hold == Some(note) {
            return;
        }
        if let Some(old) = self.kaoss_usb_hold.take() {
            if !self.kaoss_usb_note_live(None, true, old) {
                self.kaoss_usb_emit_off(old, outbox);
            }
        }
        let already = self.kaoss_usb_note_live(None, true, note);
        self.kaoss_usb_hold = Some(note);
        if !already {
            self.kaoss_usb_emit_on(note, self.kaoss_usb_velocity(y), outbox);
        }
    }
    pub(in crate::model) fn kaoss_usb_release_hold(&mut self, outbox: &mut Outbox) {
        if let Some(note) = self.kaoss_usb_hold.take() {
            if !self.kaoss_usb_note_live(None, true, note) {
                self.kaoss_usb_emit_off(note, outbox);
            }
        }
    }
    pub(in crate::model) fn kaoss_usb_slot_to_hold(&mut self, slot: usize, outbox: &mut Outbox) {
        let note = self.kaoss_usb_notes[slot].take();
        if self.kaoss_usb_hold == note {
            return;
        }
        if let Some(old) = self.kaoss_usb_hold.take() {
            if !self.kaoss_usb_note_live(None, true, old) {
                self.kaoss_usb_emit_off(old, outbox);
            }
        }
        self.kaoss_usb_hold = note;
    }
    pub(in crate::model) fn kaoss_usb_silence(&mut self, outbox: &mut Outbox, clear_touch_cc: bool) {
        for slot in 0..MAX_FINGERS {
            self.kaoss_usb_release_slot(slot, outbox);
        }
        self.kaoss_usb_release_hold(outbox);
        if clear_touch_cc {
            self.kaoss_usb_pad_up(outbox);
        }
    }
    pub(in crate::model) fn apply_kaoss_xy(
        &mut self,
        prog: kaoss_ui::KaossProgram,
        x: f32,
        y: f32,
        outbox: &mut Outbox,
    ) {
        // Engine touch path only handles pitch; Y (and FX X) are driven here so
        // LEAD/MORPH/VIB/BEND each own their axis without fighting a hardwired tone map.
        if prog.note {
            if prog.y_param == "sweep" {
                self.apply_kaoss_sweep(y, outbox);
            } else if prog.y_param == "tone" {
                outbox.synth("tone", y);
                self.synth_params[1] = y;
                self.mark_dirty();
            } else if prog.y_param == "vib" {
                // Tk parity: Y raises depth and gates always-on vibrato.
                // Bottom dead zone so a rest finger does not engage VIB.
                // Borrow the panel so this live depth is not the saved wheel.
                let y = kaoss_ui::apply_zero_deadzone(y, kaoss_ui::ZERO_REST_DEADZONE);
                self.borrow_vibrato_for_kaoss();
                self.vibrato_depth = (y * 2.0).clamp(0.0, 2.0);
                self.vibrato_always = if y > 0.0 { 1.0 } else { 0.0 };
                outbox.synth("vibrato_depth", y.clamp(0.0, 1.0));
                outbox.synth("vibrato_always", self.vibrato_always);
                self.mark_dirty();
            } else if prog.y_param == "tone_lfo" {
                // X plays the scale; Y is BPM-synced auto-wah rate (1/4..1/32).
                self.apply_kaoss_tone_lfo(y, prog.label, outbox);
                self.mark_dirty();
            } else if prog.y_param == "pitch_bend" {
                self.apply_kaoss_pitch_bend(y, outbox);
            } else {
                self.apply_named_param(prog.y_param, y, outbox);
                self.mark_dirty();
            }
        } else if prog.midi_gesture().is_some() {
            self.apply_kaoss_midi_gesture(prog, x, y, false, outbox);
            self.mark_dirty();
        } else {
            if let Some(xp) = prog.x_param {
                if xp == "sweep" {
                    self.apply_kaoss_sweep(x, outbox);
                } else if xp == "isolator" {
                    self.apply_kaoss_isolator(x, outbox);
                } else if Self::is_punch_destroy_param(xp) {
                    self.apply_kaoss_punch_destroy(xp, x, outbox);
                } else {
                    self.apply_named_param(xp, x, outbox);
                }
            }
            if prog.y_param == "sweep" {
                // Same param on both axes: pad X is left/right, so skip Y.
                if prog.x_param != Some("sweep") {
                    self.apply_kaoss_sweep(y, outbox);
                }
            } else if prog.y_param == "vib" {
                let y = kaoss_ui::apply_zero_deadzone(y, kaoss_ui::ZERO_REST_DEADZONE);
                self.borrow_vibrato_for_kaoss();
                self.vibrato_depth = (y * 2.0).clamp(0.0, 2.0);
                self.vibrato_always = if y > 0.0 { 1.0 } else { 0.0 };
                outbox.synth("vibrato_depth", y.clamp(0.0, 1.0));
                outbox.synth("vibrato_always", self.vibrato_always);
            } else if prog.y_param == "tone_lfo" {
                self.apply_kaoss_tone_lfo(y, prog.label, outbox);
            } else if prog.y_param == "pitch_bend" {
                self.apply_kaoss_pitch_bend(y, outbox);
            } else if prog.y_param == "isolator" {
                self.apply_kaoss_isolator(y, outbox);
            } else if Self::is_punch_destroy_param(prog.y_param) {
                self.apply_kaoss_punch_destroy(prog.y_param, y, outbox);
            } else {
                self.apply_named_param(prog.y_param, y, outbox);
            }
            self.mark_dirty();
        }
    }
    pub(in crate::model) fn apply_kaoss_midi_gesture(
        &mut self,
        prog: kaoss_ui::KaossProgram,
        x: f32,
        y: f32,
        release: bool,
        outbox: &mut Outbox,
    ) {
        let Some(gesture) = prog.midi_gesture() else {
            return;
        };
        match gesture {
            kaoss_ui::KaossMidiGesture::Expression => {
                let value = if release { 127 } else { Self::midi_cc01(y) };
                self.emit_gesture_cc(11, value, outbox);
            }
            kaoss_ui::KaossMidiGesture::Brightness => {
                if release {
                    self.emit_gesture_cc(74, 127, outbox);
                    self.emit_gesture_cc(71, 0, outbox);
                } else {
                    self.emit_gesture_cc(74, Self::midi_cc01(y), outbox);
                    self.emit_gesture_cc(71, Self::midi_cc01(x), outbox);
                }
            }
            kaoss_ui::KaossMidiGesture::Pressure => {
                let value = if release { 0 } else { Self::midi_cc01(y) };
                self.emit_gesture_pressure(value, outbox);
            }
            kaoss_ui::KaossMidiGesture::Glide => {
                if release {
                    self.emit_gesture_cc(65, 0, outbox);
                } else {
                    self.emit_gesture_cc(65, 127, outbox);
                    self.emit_gesture_cc(5, Self::midi_cc01(y), outbox);
                }
            }
            kaoss_ui::KaossMidiGesture::Pan => {
                let value = if release { 64 } else { Self::midi_cc01(x) };
                self.emit_gesture_cc(10, value, outbox);
            }
            kaoss_ui::KaossMidiGesture::ModWheel => {
                let value = if release { 0 } else { Self::midi_cc01(y) };
                self.emit_gesture_cc(1, value, outbox);
            }
        }
    }
    pub(in crate::model) fn release_kaoss_midi_gesture(&mut self, prog: kaoss_ui::KaossProgram, outbox: &mut Outbox) {
        if prog.midi_gesture().is_none() {
            return;
        }
        self.apply_kaoss_midi_gesture(prog, 0.0, 0.0, true, outbox);
    }
    pub(in crate::model) fn apply_kaoss_tone_lfo(&mut self, y: f32, label: &str, outbox: &mut Outbox) {
        let y = y.clamp(0.0, 1.0);
        let rate = tempo_fx_tone_lfo_unit(y, self.bpm);
        outbox.synth("tone_lfo_rate", rate);
        outbox.synth("tone_lfo_amount", 1.0);
        self.kaoss_tone_lfo_amount = 1.0;
        self.status_line = format!(
            "{} {} @ {:.0}",
            label,
            tempo_fx_grid_label(y),
            self.bpm
        );
    }
    pub(in crate::model) fn push_kaoss_fx(&mut self, name: &str, value: f32, outbox: &mut Outbox) {
        match name {
            "delay_time" => self.kaoss_delay_time = value,
            "delay_fb" => self.kaoss_delay_fb = value,
            "reverb_size" => self.kaoss_reverb_size = value,
            _ => {}
        }
        if self.kaoss_fx_target.includes_voice() {
            if let Some(i) = Self::voice_fx_slider_index(name) {
                if self.fx_voice_scope.includes_live() {
                    self.fx_voice[i] = value;
                }
                if self.fx_voice_scope.includes_seq() {
                    self.fx_seq[i] = value;
                }
            }
            if name == "flanger_rate" {
                self.fx_flanger_rate = value;
                self.fx_detail[FxEditTarget::Voice.index()].flanger_rate = value;
            }
            self.push_scoped_voice_fx(name, value, outbox);
        }
        if self.kaoss_fx_target.includes_drums() {
            if let Some(i) = Self::voice_fx_slider_index(name) {
                self.fx_drum[i] = value;
            }
            outbox.fx_drum_group(name, value);
        }
    }
    pub(in crate::model) fn tick_kaoss_midi_expression(&mut self, dt: f32, outbox: &mut Outbox) {
        let vib_on = self.vibrato_always > 0.01 && self.vibrato_depth > 0.001;
        if !vib_on {
            if self.kaoss_expr_vib {
                self.kaoss_expr_vib = false;
                let wheel = kaoss_ui::semis_to_pitch_bend_midi(self.kaoss_expr_bend);
                self.emit_expr_wheel(wheel, outbox);
            }
            return;
        }
        self.kaoss_expr_vib = true;
        self.kaoss_expr_phase = (self.kaoss_expr_phase
            + std::f32::consts::TAU * self.vibrato_rate.max(0.1) * dt)
            % std::f32::consts::TAU;
        let semis = (self.kaoss_expr_bend
            + self.kaoss_expr_phase.sin()
                * self.vibrato_depth
                * self.vibrato_always.clamp(0.0, 1.0))
        .clamp(-12.0, 12.0);
        let wheel = kaoss_ui::semis_to_pitch_bend_midi(semis);
        self.emit_expr_wheel(wheel, outbox);
    }
    pub(in crate::model) fn tick_kaoss_held_bend(&mut self, outbox: &mut Outbox) {
        if self.mode != UiMode::Kaoss || !self.kaoss_touching {
            return;
        }
        if kaoss_ui::program(self.kaoss_program).y_param != "pitch_bend" {
            return;
        }
        let Some((_, y)) = self.kaoss_finger() else {
            return;
        };
        self.apply_kaoss_pitch_bend(y, outbox);
    }
    pub(in crate::model) fn apply_kaoss_pitch_bend(&mut self, y: f32, outbox: &mut Outbox) {
        let semis = kaoss_ui::y_to_pitch_bend_semis(y);
        let changed = (self.kaoss_expr_bend - semis).abs() > 0.001;
        self.kaoss_expr_bend = semis;
        outbox.synth("pitch_bend", semis);
        if self.kaoss_out.includes_usb() {
            let wheel = kaoss_ui::y_to_pitch_bend_midi(y);
            outbox.midi_emit(
                "pitch_bend",
                self.kaoss_channel,
                None,
                None,
                None,
                Some(wheel),
            );
        }
        if changed {
            self.mark_dirty();
        }
    }
    pub(in crate::model) fn reset_kaoss_pitch_bend(&mut self, outbox: &mut Outbox) {
        self.kaoss_expr_bend = 0.0;
        outbox.synth("pitch_bend", 0.0);
        if self.kaoss_out.includes_usb() {
            outbox.midi_emit(
                "pitch_bend",
                self.kaoss_channel,
                None,
                None,
                None,
                Some(8192),
            );
        }
    }
    pub(in crate::model) fn reset_kaoss_tone_lfo(&mut self, outbox: &mut Outbox) {
        self.kaoss_tone_lfo_amount = 0.0;
        outbox.synth("tone_lfo_amount", 0.0);
    }
    pub(in crate::model) fn apply_kaoss_sweep(&mut self, value: f32, outbox: &mut Outbox) {
        let shaped = kaoss_ui::apply_center_deadzone(value, kaoss_ui::SWEEP_CENTER_DEADZONE);
        self.sweep = shaped;
        outbox.synth("sweep", shaped);
        self.kaoss_emit_cc(KAOSS_CC_PAN, Self::midi_cc01(shaped), outbox);
        self.mark_dirty();
    }
    pub(in crate::model) fn reset_kaoss_sweep(&mut self, outbox: &mut Outbox) {
        self.sweep = 0.5;
        outbox.synth("sweep", 0.5);
        self.kaoss_emit_cc(KAOSS_CC_PAN, 64, outbox);
    }
    pub(in crate::model) fn capture_kaoss_fx_spring(&self) -> KaossFxSpring {
        KaossFxSpring {
            synth_params: self.synth_params,
            vibrato_depth: self.vibrato_depth,
            vibrato_always: self.vibrato_always,
            vibrato_rate: self.vibrato_rate,
            fx_voice: self.fx_voice,
            fx_drum: self.fx_drum,
            fx_flanger_rate: self.fx_flanger_rate,
            delay_time: self.kaoss_delay_time,
            delay_fb: self.kaoss_delay_fb,
            reverb_size: self.kaoss_reverb_size,
            tone_lfo_amount: self.kaoss_tone_lfo_amount,
            bend: self.kaoss_expr_bend,
            sweep: self.sweep,
            punch_amount: self.punch_amount,
            punch_armed: self.punch_armed,
        }
    }
    pub(in crate::model) fn engage_kaoss_wet_fx(&mut self, prog: kaoss_ui::KaossProgram, outbox: &mut Outbox) {
        for name in prog.wet_engage_mixes() {
            let Some(i) = Self::voice_fx_slider_index(name) else {
                continue;
            };
            let current = if self.kaoss_fx_target.includes_voice() {
                self.fx_voice[i]
            } else if self.kaoss_fx_target.includes_drums() {
                self.fx_drum[i]
            } else {
                0.0
            };
            let engaged = current.max(kaoss_ui::KAOSS_WET_ENGAGE);
            if (engaged - current).abs() > 0.001 {
                self.push_kaoss_fx(name, engaged, outbox);
            }
        }
    }
    pub(in crate::model) fn spring_kaoss_fx(&mut self, prog: kaoss_ui::KaossProgram, outbox: &mut Outbox) {
        if let Some(snap) = self.kaoss_fx_spring.take() {
            self.restore_kaoss_fx_spring_hard(snap, outbox);
            self.begin_kaoss_fx_release(snap, outbox);
        } else {
            if prog.y_param == "pitch_bend" {
                self.reset_kaoss_pitch_bend(outbox);
            }
            if prog.y_param == "tone_lfo" {
                self.reset_kaoss_tone_lfo(outbox);
            }
            if prog.uses_sweep() {
                self.reset_kaoss_sweep(outbox);
            }
        }
        self.release_kaoss_midi_gesture(prog, outbox);
    }
    pub(in crate::model) fn begin_kaoss_fx_release(&mut self, snap: KaossFxSpring, outbox: &mut Outbox) {
        let voice_from = self.fx_voice;
        let drum_from = self.fx_drum;
        let voice_to = snap.fx_voice;
        let drum_to = snap.fx_drum;
        let needs_ramp = (0..6).any(|i| {
            (voice_from[i] - voice_to[i]).abs() > 0.001
                || (drum_from[i] - drum_to[i]).abs() > 0.001
        });
        if !needs_ramp {
            self.kaoss_fx_release = None;
            // Already at spring mixes — still push so the engine matches UI.
            self.apply_fx_mix_sextet(voice_to, drum_to, outbox);
            return;
        }
        self.kaoss_fx_release = Some(KaossFxReleaseTail {
            voice_from,
            voice_to,
            drum_from,
            drum_to,
            elapsed: 0.0,
        });
        // First sample of the ramp is the live (from) value — no jump yet.
    }
    pub(in crate::model) fn tick_kaoss_fx_release(&mut self, dt: f32, outbox: &mut Outbox) {
        let Some(mut tail) = self.kaoss_fx_release else {
            return;
        };
        let dur = kaoss_ui::KAOSS_FX_RELEASE_SEC.max(0.001);
        tail.elapsed = (tail.elapsed + dt.max(0.0)).min(dur);
        let t = (tail.elapsed / dur).clamp(0.0, 1.0);
        // Smoothstep — softer than a linear cut at the start of the release.
        let u = t * t * (3.0 - 2.0 * t);
        let mut voice = [0.0f32; 6];
        let mut drum = [0.0f32; 6];
        for i in 0..6 {
            voice[i] = tail.voice_from[i] + (tail.voice_to[i] - tail.voice_from[i]) * u;
            drum[i] = tail.drum_from[i] + (tail.drum_to[i] - tail.drum_from[i]) * u;
        }
        self.apply_fx_mix_sextet(voice, drum, outbox);
        if t >= 1.0 - f32::EPSILON {
            self.kaoss_fx_release = None;
            // Final snap to exact spring targets (kill float drift).
            self.apply_fx_mix_sextet(tail.voice_to, tail.drum_to, outbox);
        } else {
            self.kaoss_fx_release = Some(tail);
        }
        self.mark_dirty();
    }
    pub(in crate::model) fn restore_kaoss_fx_spring_hard(&mut self, snap: KaossFxSpring, outbox: &mut Outbox) {
        const SYNTH: [&str; 5] = ["morph", "tone", "level", "attack", "release"];
        for i in 0..5 {
            if (self.synth_params[i] - snap.synth_params[i]).abs() <= 0.001 {
                continue;
            }
            self.synth_params[i] = snap.synth_params[i];
            outbox.synth(SYNTH[i], snap.synth_params[i]);
            if i == 0 {
                self.sync_wave_bank();
            }
        }
        if (self.vibrato_depth - snap.vibrato_depth).abs() > 0.001
            || (self.vibrato_always - snap.vibrato_always).abs() > 0.001
        {
            self.vibrato_depth = snap.vibrato_depth;
            self.vibrato_always = snap.vibrato_always;
            outbox.synth("vibrato_depth", (snap.vibrato_depth * 0.5).clamp(0.0, 1.0));
            outbox.synth("vibrato_always", snap.vibrato_always);
        }
        if (self.vibrato_rate - snap.vibrato_rate).abs() > 0.001 {
            self.vibrato_rate = snap.vibrato_rate;
            outbox.synth(
                "vibrato_rate",
                ((snap.vibrato_rate - 1.0) / 8.0).clamp(0.0, 1.0),
            );
        }
        // SPIKE 1 — skip drive/delay/reverb/flange mixes here; soft release owns them.
        if (self.fx_flanger_rate - snap.fx_flanger_rate).abs() > 0.001 {
            self.fx_flanger_rate = snap.fx_flanger_rate;
            self.fx_detail[FxEditTarget::Voice.index()].flanger_rate = snap.fx_flanger_rate;
            self.push_voice_fx("flanger_rate", snap.fx_flanger_rate, outbox);
        }
        for (name, current, saved) in [
            ("delay_time", self.kaoss_delay_time, snap.delay_time),
            ("delay_fb", self.kaoss_delay_fb, snap.delay_fb),
            ("reverb_size", self.kaoss_reverb_size, snap.reverb_size),
        ] {
            if (current - saved).abs() > 0.001 {
                self.push_kaoss_fx(name, saved, outbox);
            }
        }
        if (self.kaoss_tone_lfo_amount - snap.tone_lfo_amount).abs() > 0.001 {
            self.kaoss_tone_lfo_amount = snap.tone_lfo_amount;
            outbox.synth("tone_lfo_amount", snap.tone_lfo_amount);
        }
        if (self.kaoss_expr_bend - snap.bend).abs() > 0.01 {
            if snap.bend.abs() < 0.01 {
                self.reset_kaoss_pitch_bend(outbox);
            } else {
                self.kaoss_expr_bend = snap.bend;
                outbox.synth("pitch_bend", snap.bend);
                if self.kaoss_out.includes_usb() {
                    let wheel = kaoss_ui::semis_to_pitch_bend_midi(snap.bend);
                    outbox.midi_emit(
                        "pitch_bend",
                        self.kaoss_channel,
                        None,
                        None,
                        None,
                        Some(wheel),
                    );
                }
            }
        }
        if (self.sweep - snap.sweep).abs() > 0.001 {
            if (snap.sweep - 0.5).abs() < 0.001 {
                self.reset_kaoss_sweep(outbox);
            } else {
                self.apply_kaoss_sweep(snap.sweep, outbox);
            }
        }
        // SPIKE 4 — restore Punch amounts/arms touched by destroy PROG gestures.
        if self.kaoss_destroy_punch_mask != 0
            || snap.punch_amount != self.punch_amount
            || snap.punch_armed != self.punch_armed
        {
            self.restore_kaoss_destroy_punch(snap, outbox);
        }
        // Finger-up put the panel back. Later autosaves must keep that panel,
        // not the pad depth this gesture borrowed.
        self.kaoss_vib_borrowed = false;
    }
    pub(in crate::model) fn in_kaoss_full_exit_zone(py: i32) -> bool {
        py > SCREEN_H - NAV_H - KAOSS_FULL_EXIT_EDGE_PX
    }
    pub(in crate::model) fn watch_kaoss_full_exit(&mut self, py: i32, touching: bool) {
        if !self.kaoss_full {
            self.kaoss_full_exit_since = None;
            return;
        }
        if !touching {
            self.kaoss_full_exit_since = None;
            return;
        }
        if Self::in_kaoss_full_exit_zone(py) {
            if self.kaoss_full_exit_since.is_none() {
                self.kaoss_full_exit_since = Some(Instant::now());
            }
        } else {
            self.kaoss_full_exit_since = None;
        }
    }
    pub(in crate::model) fn tick_kaoss_full_exit(&mut self) {
        if !self.kaoss_full {
            return;
        }
        let Some(t0) = self.kaoss_full_exit_since else {
            return;
        };
        if t0.elapsed().as_millis() as u64 >= KAOSS_PLAY_EXIT_MS {
            self.leave_kaoss_full();
        }
    }
    pub(in crate::model) fn leave_kaoss_full(&mut self) {
        self.kaoss_full = false;
        self.kaoss_full_exit_since = None;
        self.layout.apply_kaoss_full(false);
        self.sync_kaoss_prog_favs_layout();
        self.status_line = "split pad".into();
        self.mark_dirty();
    }
    pub(in crate::model) fn wipe_kaoss_fx(&mut self, outbox: &mut Outbox) {
        // SPIKE 1 — abort any soft FX Release; wipe is an immediate dry cut.
        self.kaoss_fx_release = None;
        self.kaoss_fx_spring = None;
        self.fx_voice = [0.0; 6];
        self.fx_drum = [0.0; 6];
        for name in [
            "drive",
            "delay_mix",
            "delay_time",
            "delay_fb",
            "reverb_mix",
            "reverb_size",
            "flanger_mix",
            "chorus_mix",
            "phaser_mix",
            "flanger_rate",
        ] {
            self.push_voice_fx(name, 0.0, outbox);
            outbox.fx_drum_group(name, 0.0);
        }
        // Also dry the master bus so leftover pad wet from the old mix-bus
        // routing (echo/reverb used to smear drums) is gone in one tap.
        self.fx_bus = [0.0; 6];
        for name in Self::FX_PARAM_NAMES {
            outbox.fx_bus(name, 0.0);
        }
        let defaults = session::SessionState::default();
        self.synth_params[0] = defaults.morph;
        self.synth_params[1] = defaults.tone;
        outbox.synth("morph", defaults.morph);
        outbox.synth("tone", defaults.tone);
        outbox.synth("tone_lfo_amount", 0.0);
        self.sync_wave_bank();
        if self.kaoss_hold {
            self.kaoss_hold = false;
            if let Some(gesture) = self.kaoss_hold_gesture.take() {
                self.kaoss_touch_edge(gesture, TouchPhase::Up, 0.0, 0.0, outbox);
            }
            if !self.kaoss_touching {
                self.release_kaoss_gate(outbox);
            }
            self.kaoss_usb_silence(outbox, true);
        }
        self.wipe_kaoss_midi_gestures(outbox);
        self.status_line = "KAOSS FX wiped".into();
        self.push_log("KAOSS FX wiped");
        self.mark_dirty();
    }
    pub(in crate::model) fn wipe_kaoss_midi_gestures(&mut self, outbox: &mut Outbox) {
        let rests = [
            (11u8, 127u8),
            (74, 127),
            (71, 0),
            (65, 0),
            (5, 0),
            (10, 64),
            (1, 0),
        ];
        for (cc, value) in rests {
            self.kaoss_gesture_cc[cc as usize] = None;
            self.emit_gesture_cc(cc, value, outbox);
        }
        self.kaoss_gesture_pressure = None;
        self.emit_gesture_pressure(0, outbox);
    }
    pub(in crate::model) fn push_kaoss_trail(&mut self, x: f32, y: f32) {
        // Prefer updating the nearest recent spark so two fingers don't thrash
        // a single shared "last" point.
        const NEAR: f32 = 0.0004;
        let mut best: Option<usize> = None;
        let mut best_d2 = NEAR;
        for (i, p) in self.kaoss_trail.iter().enumerate() {
            let dx = p.0 - x;
            let dy = p.1 - y;
            let d2 = dx * dx + dy * dy;
            if d2 < best_d2 {
                best_d2 = d2;
                best = Some(i);
            }
        }
        if let Some(i) = best {
            self.kaoss_trail[i].0 = x;
            self.kaoss_trail[i].1 = y;
            self.kaoss_trail[i].2 = 1.0;
            return;
        }
        self.kaoss_trail.push((x, y, 1.0));
        if self.kaoss_trail.len() > 24 {
            let drop = self.kaoss_trail.len() - 24;
            self.kaoss_trail.drain(0..drop);
        }
    }
    pub(in crate::model) fn age_kaoss_viz(&mut self, dt: f32) {
        self.kaoss_viz_time += dt;
        let trail_life = 0.45_f32;
        for p in &mut self.kaoss_trail {
            p.2 -= dt / trail_life;
        }
        self.kaoss_trail.retain(|p| p.2 > 0.0);
        // Expanding touch rings removed — they punched a black hole into the pad.
        self.kaoss_ripples.clear();
        if self.kaoss_viz_style.is_cells() {
            let mut finger_buf = [(0.0_f32, 0.0_f32); MAX_FINGERS];
            let n = self.copy_kaoss_fingers(&mut finger_buf);
            let fingers = &finger_buf[..n];
            let trail = self.kaoss_trail.clone();
            let mut cell_dt = dt;
            // First frame after a touch can be dt≈0 — still nudge attack forward.
            if n > 0 && cell_dt <= 0.0 {
                cell_dt = 0.02;
            }
            for row in 0..LED_ROWS {
                for col in 0..LED_COLS {
                    let target = crate::kaoss_viz::cell_excit_target(col, row, fingers, &trail);
                    self.cell_amp[row][col] =
                        crate::kaoss_viz::cell_step(self.cell_amp[row][col], target, cell_dt);
                }
            }
        }
        if self.kaoss_viz_style.is_glow() {
            let mut peak = 0.0_f32;
            for slot in 0..MAX_FINGERS {
                let touching =
                    self.fingers[slot].active && self.fingers[slot].surface == Surface::Kaoss;
                let target = if touching { 1.0 } else { 0.0 };
                let glow = &mut self.kaoss_glow[slot];
                let was_idle = glow.amp < 0.05;
                let mut glow_dt = dt;
                if target > glow.amp && glow_dt <= 0.0 {
                    glow_dt = 0.02;
                }
                glow.amp = crate::kaoss_viz::glow_step(glow.amp, target, glow_dt);
                if touching {
                    let x = self.fingers[slot].x;
                    let y = self.fingers[slot].y;
                    glow.xy = (x, y);
                    // Fresh contact: park shells under the fingertip (no leftover smear).
                    if was_idle {
                        glow.shells = [(x, y); crate::kaoss_viz::GLOW_LAG_COUNT];
                    } else {
                        for (i, shell) in glow.shells.iter_mut().enumerate() {
                            *shell = crate::kaoss_viz::glow_lag_step(
                                *shell,
                                (x, y),
                                glow_dt.max(dt),
                                crate::kaoss_viz::glow_lag_tau(i),
                            );
                        }
                    }
                } else if glow.amp > 0.01 {
                    // Release: shells ease toward last XY while amp fades.
                    let target_xy = glow.xy;
                    for (i, shell) in glow.shells.iter_mut().enumerate() {
                        *shell = crate::kaoss_viz::glow_lag_step(
                            *shell,
                            target_xy,
                            glow_dt.max(dt),
                            crate::kaoss_viz::glow_lag_tau(i),
                        );
                    }
                }
                peak = peak.max(glow.amp);
            }
            self.kaoss_glow_amp = peak;
        }
    }
}
