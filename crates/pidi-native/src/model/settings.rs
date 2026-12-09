//! Settings, MAP/PORTS, WIFI, and OTA panels.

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
    fn open_settings_picker(&mut self, kind: SettingsPicker) {
        if kind == SettingsPicker::PadsChannel && !self.pads_edit {
            self.status_line = "switch to EDIT first".into();
            self.mark_dirty();
            return;
        }
        self.midi_panel_open = false;
        self.settings_picker = Some(kind);
        self.settings_picker_scroll = 0;
        self.status_line = match kind {
            SettingsPicker::Scale => "pick scale".into(),
            SettingsPicker::KaossYBend => "pick Y bend".into(),
            SettingsPicker::KaossYVel => "pick Y vel".into(),
            SettingsPicker::PunchPrio => "pick buffer prio".into(),
            SettingsPicker::PadsChannel => "pick pad channel".into(),
            SettingsPicker::ArpDivision => "pick ARP division".into(),
            SettingsPicker::ArpGate => "pick ARP gate".into(),
            SettingsPicker::MapIn => "pick MIDI in".into(),
            SettingsPicker::MapOut => "pick MIDI out".into(),
            SettingsPicker::AudioOut => "pick audio out".into(),
            SettingsPicker::AudioIn => "pick audio in".into(),
        };
        self.mark_dirty();
    }
    fn close_settings_picker(&mut self) {
        self.settings_picker = None;
        self.settings_picker_scroll = 0;
        self.status_line.clear();
        self.mark_dirty();
    }
    fn audio_picker_outputs(names: &[String]) -> Vec<&String> {
        let skip = |lower: &str| -> bool {
            lower == "null"
                || lower.starts_with("dmix:")
                || lower.starts_with("dsnoop:")
                || lower.contains("pulse")
                || lower.contains("jack")
                || lower.contains("pipewire")
                || lower.contains("hdmi")
                || lower.contains("monitor")
        };
        let card_token = |lower: &str| -> Option<String> {
            lower.split("card=").nth(1).map(|c| {
                c.split([',', ':'])
                    .next()
                    .unwrap_or(c)
                    .to_string()
            })
        };
        let mut seen_hw_cards: Vec<String> = Vec::new();
        for name in names {
            let lower = name.to_ascii_lowercase();
            if skip(&lower) {
                continue;
            }
            if lower.starts_with("hw:card=") {
                if let Some(card) = card_token(&lower) {
                    seen_hw_cards.push(card);
                }
            }
        }
        let mut out: Vec<&String> = Vec::new();
        for name in names {
            let lower = name.to_ascii_lowercase();
            if skip(&lower) {
                continue;
            }
            // Prefer direct hw: over default/sysdefault/plughw for the same card.
            if lower.starts_with("default")
                || lower.starts_with("sysdefault")
                || lower.starts_with("plughw:")
            {
                if let Some(card) = card_token(&lower) {
                    if seen_hw_cards.iter().any(|c| c == &card) {
                        continue;
                    }
                }
            }
            out.push(name);
        }
        out
    }
    pub fn short_audio_label(name: &str) -> String {
        let lower = name.to_ascii_lowercase();
        if lower.contains("hifiberry")
            || lower.contains("dacplus")
            || lower.contains("sndrpihifiberry")
        {
            return "HIFIBERRY".into();
        }
        if lower.contains("headphone") || lower.contains("bcm2835") {
            return "HEADPHONE".into();
        }
        if lower == "usb" || lower.contains("usb") || lower.contains("pnp") {
            if let Some(rest) = lower.split("card=").nth(1) {
                let card = rest.split([',', ':']).next().unwrap_or(rest);
                if !card.is_empty() && card != "usb" {
                    return card.to_ascii_uppercase();
                }
            }
            return "USB".into();
        }
        if let Some(rest) = lower.split("card=").nth(1) {
            let card = rest.split([',', ':']).next().unwrap_or(rest);
            if !card.is_empty() {
                return card.to_ascii_uppercase();
            }
        }
        let trimmed = name.trim();
        if trimmed.len() > 18 {
            format!("{}…", &trimmed[..17])
        } else if trimmed.is_empty() {
            "AUTO".into()
        } else {
            trimmed.to_ascii_uppercase()
        }
    }
    pub fn audio_out_button_label(&self) -> String {
        let name = if !self.audio_out_connected.trim().is_empty() {
            Self::short_audio_label(&self.audio_out_connected)
        } else if self.audio_out_filter.trim().is_empty() {
            "AUTO".into()
        } else {
            Self::short_audio_label(&self.audio_out_filter)
        };
        format!("OUT {name}")
    }
    pub fn audio_in_button_label(&self) -> String {
        let name = if !self.audio_in_connected.trim().is_empty() {
            Self::short_audio_label(&self.audio_in_connected)
        } else if self.audio_in_filter.trim().is_empty() {
            "AUTO".into()
        } else {
            Self::short_audio_label(&self.audio_in_filter)
        };
        format!("IN {name}")
    }
    fn map_picker_ports(names: &[String]) -> Vec<&String> {
        let hardware: Vec<&String> = names
            .iter()
            .filter(|n| !midi_core::is_virtual_port_name(n))
            .collect();
        if hardware.is_empty() {
            names.iter().collect()
        } else {
            hardware
        }
    }
    pub fn settings_picker_count(&self, kind: SettingsPicker) -> usize {
        match kind {
            SettingsPicker::Scale => jambox_core::KAOSS_SCALES.len(),
            SettingsPicker::KaossYBend => KAOSS_Y_BEND_STEPS.len(),
            SettingsPicker::KaossYVel => KAOSS_Y_VEL_SPANS.len(),
            SettingsPicker::PunchPrio => jambox_core::PunchBufferPrio::ALL.len(),
            SettingsPicker::PadsChannel => 17, // rec + CH1..CH16
            SettingsPicker::ArpDivision => jambox_core::ArpDivision::ALL.len(),
            SettingsPicker::ArpGate => crate::arp::GATE_PRESETS.len(),
            SettingsPicker::MapIn => 1 + Self::map_picker_ports(&self.midi_inputs).len(),
            SettingsPicker::MapOut => 1 + Self::map_picker_ports(&self.midi_outputs).len(),
            SettingsPicker::AudioOut => 1 + Self::audio_picker_outputs(&self.audio_outputs).len(),
            SettingsPicker::AudioIn => 1 + Self::audio_picker_outputs(&self.audio_inputs).len(),
        }
    }
    pub fn settings_picker_title(kind: SettingsPicker) -> &'static str {
        match kind {
            SettingsPicker::Scale => "SCALE",
            SettingsPicker::KaossYBend => "Y BEND",
            SettingsPicker::KaossYVel => "Y VEL",
            SettingsPicker::PunchPrio => "PRIO",
            SettingsPicker::PadsChannel => "PAD CH",
            SettingsPicker::ArpDivision => "ARP DIV",
            SettingsPicker::ArpGate => "ARP GATE",
            SettingsPicker::MapIn => "MIDI IN",
            SettingsPicker::MapOut => "MIDI OUT",
            SettingsPicker::AudioOut => "AUDIO OUT",
            SettingsPicker::AudioIn => "AUDIO IN",
        }
    }
    pub fn settings_picker_hint(kind: SettingsPicker) -> &'static str {
        match kind {
            SettingsPicker::Scale => "keybed maps each key to the next scale degree",
            SettingsPicker::KaossYBend => "pad Y pitch bend range",
            SettingsPicker::KaossYVel => "pad Y velocity span",
            SettingsPicker::PunchPrio => "who wins when buffer FX overlap",
            SettingsPicker::PadsChannel => "MIDI out channel for this pad",
            SettingsPicker::ArpDivision => "step rate",
            SettingsPicker::ArpGate => "note length as % of the step",
            SettingsPicker::MapIn => "ALL = every hardware USB MIDI in",
            SettingsPicker::MapOut => "AUTO = first non-keybed out",
            SettingsPicker::AudioOut => "AUTO = HiFiBerry / headphone / first card",
            SettingsPicker::AudioIn => "AUTO = USB mic if present, else HiFiBerry line-in",
        }
    }
    pub fn settings_picker_label(&self, kind: SettingsPicker, index: usize) -> String {
        match kind {
            SettingsPicker::Scale => jambox_core::kaoss_scale(index).label.to_string(),
            SettingsPicker::KaossYBend => {
                format!("±{}", KAOSS_Y_BEND_STEPS[index % KAOSS_Y_BEND_STEPS.len()])
            }
            SettingsPicker::KaossYVel => {
                let (lo, hi) = KAOSS_Y_VEL_SPANS[index % KAOSS_Y_VEL_SPANS.len()];
                format!("{lo}-{hi}")
            }
            SettingsPicker::PunchPrio => jambox_core::PunchBufferPrio::ALL
                [index % jambox_core::PunchBufferPrio::ALL.len()]
            .label()
            .to_string(),
            SettingsPicker::PadsChannel => {
                if index == 0 {
                    "REC".into()
                } else {
                    format!("CH{}", (index - 1) % 16 + 1)
                }
            }
            SettingsPicker::ArpDivision => jambox_core::ArpDivision::ALL
                [index % jambox_core::ArpDivision::ALL.len()]
            .label()
            .to_string(),
            SettingsPicker::ArpGate => {
                let g = crate::arp::GATE_PRESETS[index % crate::arp::GATE_PRESETS.len()];
                format!("{}%", (u16::from(g) * 100 / 127).max(1))
            }
            SettingsPicker::MapIn => {
                if index == 0 {
                    "ALL".into()
                } else {
                    let ports = Self::map_picker_ports(&self.midi_inputs);
                    ports
                        .get(index - 1)
                        .map(|n| midi_core::short_port_label(n).to_string())
                        .unwrap_or_else(|| "—".into())
                }
            }
            SettingsPicker::MapOut => {
                if index == 0 {
                    "AUTO".into()
                } else {
                    let ports = Self::map_picker_ports(&self.midi_outputs);
                    ports
                        .get(index - 1)
                        .map(|n| midi_core::short_port_label(n).to_string())
                        .unwrap_or_else(|| "—".into())
                }
            }
            SettingsPicker::AudioOut => {
                if index == 0 {
                    "AUTO".into()
                } else {
                    let ports = Self::audio_picker_outputs(&self.audio_outputs);
                    ports
                        .get(index - 1)
                        .map(|n| Self::short_audio_label(n))
                        .unwrap_or_else(|| "—".into())
                }
            }
            SettingsPicker::AudioIn => {
                if index == 0 {
                    "AUTO".into()
                } else {
                    let ports = Self::audio_picker_outputs(&self.audio_inputs);
                    ports
                        .get(index - 1)
                        .map(|n| Self::short_audio_label(n))
                        .unwrap_or_else(|| "—".into())
                }
            }
        }
    }
    pub fn settings_picker_selected(&self, kind: SettingsPicker) -> usize {
        match kind {
            SettingsPicker::Scale => {
                (self.scale_lock as usize) % jambox_core::KAOSS_SCALES.len()
            }
            SettingsPicker::KaossYBend => KAOSS_Y_BEND_STEPS
                .iter()
                .position(|&s| s == self.kaoss_y_bend)
                .unwrap_or(0),
            SettingsPicker::KaossYVel => KAOSS_Y_VEL_SPANS
                .iter()
                .position(|&s| s == self.kaoss_y_vel)
                .unwrap_or(0),
            SettingsPicker::PunchPrio => jambox_core::PunchBufferPrio::ALL
                .iter()
                .position(|&p| p == self.punch_buffer_prio)
                .unwrap_or(0),
            SettingsPicker::PadsChannel => {
                let ch = self.phrases[self.pads_selected.min(15)].out_channel;
                if ch < 0 {
                    0
                } else {
                    (ch as usize).min(15) + 1
                }
            }
            SettingsPicker::ArpDivision => jambox_core::ArpDivision::ALL
                .iter()
                .position(|&d| d == self.arp.division)
                .unwrap_or(0),
            SettingsPicker::ArpGate => crate::arp::GATE_PRESETS
                .iter()
                .position(|&g| g == self.arp.gate)
                .unwrap_or(0),
            SettingsPicker::MapIn => {
                if self.midi_in_filter.trim().is_empty() {
                    0
                } else {
                    let ports = Self::map_picker_ports(&self.midi_inputs);
                    let cur = self.midi_in_filter.trim().to_ascii_lowercase();
                    ports
                        .iter()
                        .position(|n| n.to_ascii_lowercase().contains(&cur))
                        .map(|i| i + 1)
                        .unwrap_or(0)
                }
            }
            SettingsPicker::MapOut => {
                if self.midi_out_filter.trim().is_empty() {
                    0
                } else {
                    let ports = Self::map_picker_ports(&self.midi_outputs);
                    let cur = self.midi_out_filter.trim().to_ascii_lowercase();
                    ports
                        .iter()
                        .position(|n| n.to_ascii_lowercase().contains(&cur))
                        .map(|i| i + 1)
                        .unwrap_or(0)
                }
            }
            SettingsPicker::AudioOut => {
                if self.audio_out_filter.trim().is_empty() {
                    0
                } else {
                    let ports = Self::audio_picker_outputs(&self.audio_outputs);
                    let cur = self.audio_out_filter.trim().to_ascii_lowercase();
                    ports
                        .iter()
                        .position(|n| {
                            let n = n.to_ascii_lowercase();
                            n.contains(&cur) || cur.contains(&n)
                        })
                        .map(|i| i + 1)
                        .unwrap_or(0)
                }
            }
            SettingsPicker::AudioIn => {
                if self.audio_in_filter.trim().is_empty() {
                    0
                } else {
                    let ports = Self::audio_picker_outputs(&self.audio_inputs);
                    let cur = self.audio_in_filter.trim().to_ascii_lowercase();
                    ports
                        .iter()
                        .position(|n| {
                            let n = n.to_ascii_lowercase();
                            n.contains(&cur) || cur.contains(&n)
                        })
                        .map(|i| i + 1)
                        .unwrap_or(0)
                }
            }
        }
    }
    fn apply_settings_picker(&mut self, index: usize, outbox: &mut Outbox) {
        let Some(kind) = self.settings_picker else {
            return;
        };
        match kind {
            SettingsPicker::Scale => {
                self.scale_lock = (index % jambox_core::KAOSS_SCALES.len()) as u8;
                self.push_scale_lock(outbox);
                self.status_line = self.scale_lock_label();
            }
            SettingsPicker::KaossYBend => {
                self.kaoss_y_bend = KAOSS_Y_BEND_STEPS[index % KAOSS_Y_BEND_STEPS.len()];
                self.push_kaoss_y_range(outbox);
                self.status_line = self.kaoss_y_bend_label();
            }
            SettingsPicker::KaossYVel => {
                self.kaoss_y_vel = KAOSS_Y_VEL_SPANS[index % KAOSS_Y_VEL_SPANS.len()];
                self.push_kaoss_y_range(outbox);
                self.status_line = self.kaoss_y_vel_label();
            }
            SettingsPicker::PunchPrio => {
                self.punch_buffer_prio =
                    jambox_core::PunchBufferPrio::ALL[index % jambox_core::PunchBufferPrio::ALL.len()];
                outbox.punch_buffer_prio(self.punch_buffer_prio.as_u8());
                self.status_line = format!(
                    "buffer prio {} — {}",
                    self.punch_buffer_prio.label(),
                    match self.punch_buffer_prio {
                        jambox_core::PunchBufferPrio::TapeRptDrop => "TAPE wins (bounce)",
                        jambox_core::PunchBufferPrio::RptTapeDrop => "RPT wins, keeps the drop pitch",
                        jambox_core::PunchBufferPrio::DropTapeRpt => "DROP wins",
                        jambox_core::PunchBufferPrio::RptOnTape => "repeat on tape",
                        jambox_core::PunchBufferPrio::Engage => "first effect keeps its pitch",
                    }
                );
            }
            SettingsPicker::PadsChannel => {
                if !self.pads_edit {
                    self.status_line = "switch to EDIT first".into();
                    return;
                }
                let pad = self.pads_selected.min(15);
                let next = if index == 0 {
                    -1
                } else {
                    ((index - 1) % 16) as i8
                };
                self.phrases[pad].out_channel = next;
                let dir = phrases::phrases_dir_from_env();
                let _ = phrases::save_pad(&dir, pad, &self.phrases[pad], self.bpm);
                self.status_line = if next < 0 {
                    format!("{} OUT:rec", phrases::pad_label(pad))
                } else {
                    format!("{} OUT:CH{}", phrases::pad_label(pad), next + 1)
                };
            }
            SettingsPicker::ArpDivision => {
                self.arp.division =
                    jambox_core::ArpDivision::ALL[index % jambox_core::ArpDivision::ALL.len()];
                self.push_arp_config(outbox);
                self.status_line = format!("ARP {}", self.arp.division.label());
            }
            SettingsPicker::ArpGate => {
                self.arp.gate = crate::arp::GATE_PRESETS[index % crate::arp::GATE_PRESETS.len()];
                self.push_arp_config(outbox);
                self.status_line = format!("ARP gate {}", self.arp.gate_label());
            }
            SettingsPicker::MapIn => {
                if index == 0 {
                    self.midi_in_filter.clear();
                } else {
                    let ports = Self::map_picker_ports(&self.midi_inputs);
                    if let Some(name) = ports.get(index - 1) {
                        self.midi_in_filter = (*name).clone();
                    }
                }
                self.apply_midi_select(outbox);
            }
            SettingsPicker::MapOut => {
                if index == 0 {
                    self.midi_out_filter.clear();
                } else {
                    let ports = Self::map_picker_ports(&self.midi_outputs);
                    if let Some(name) = ports.get(index - 1) {
                        self.midi_out_filter = (*name).clone();
                    }
                }
                self.apply_midi_select(outbox);
            }
            SettingsPicker::AudioOut => {
                if index == 0 {
                    self.audio_out_filter.clear();
                } else {
                    let ports = Self::audio_picker_outputs(&self.audio_outputs);
                    if let Some(name) = ports.get(index - 1) {
                        self.audio_out_filter = Self::audio_filter_for_device(name);
                    }
                }
                self.apply_audio_out_select(outbox);
            }
            SettingsPicker::AudioIn => {
                if index == 0 {
                    self.audio_in_filter.clear();
                } else {
                    let ports = Self::audio_picker_outputs(&self.audio_inputs);
                    if let Some(name) = ports.get(index - 1) {
                        self.audio_in_filter = Self::audio_filter_for_device(name);
                    }
                }
                self.apply_audio_in_select(outbox);
            }
        }
        self.mark_dirty();
    }
    fn audio_filter_for_device(name: &str) -> String {
        let lower = name.to_ascii_lowercase();
        if lower.contains("hifiberry")
            || lower.contains("sndrpihifiberry")
            || lower.contains("dacplus")
        {
            return "hifiberry".into();
        }
        if lower.contains("headphone") || lower.contains("bcm2835") {
            return "headphone".into();
        }
        if lower.contains("usb") || lower.contains("pnp") {
            if let Some(rest) = name
                .split("CARD=")
                .nth(1)
                .or_else(|| name.split("card=").nth(1))
            {
                let card = rest.split([',', ':']).next().unwrap_or(rest).trim();
                if !card.is_empty() {
                    return card.to_string();
                }
            }
            return "usb".into();
        }
        if let Some(rest) = name
            .split("CARD=")
            .nth(1)
            .or_else(|| name.split("card=").nth(1))
        {
            let card = rest.split([',', ':']).next().unwrap_or(rest).trim();
            if !card.is_empty() {
                return card.to_string();
            }
        }
        name.to_string()
    }
    fn open_power_menu(&mut self) {
        if self.power_menu_open {
            return;
        }
        self.mode_before_power = self.mode;
        self.kaoss_picker = None;
        self.sync_kaoss_prog_favs_layout();
        self.kaoss_settings_open = false;
        self.kaoss_color_picker_open = false;
        self.kaoss_bpm_open = false;
        self.kaoss_bpm_numpad = false;
        self.kaoss_bpm_digits.clear();
        self.synth_vib_open = false;
        self.synth_pick_a = None;
        self.update_panel_open = false;
        self.update_job = None;
        self.midi_panel_open = false;
        self.settings_picker = None;
        self.settings_picker_scroll = 0;
        self.wifi_panel_open = false;
        self.wifi_kb_open = false;
        self.wifi_job = None;
        self.power_menu_open = true;
        self.status_line = "power menu".into();
        self.mark_dirty();
    }
    fn close_power_menu(&mut self, restore_mode: bool) {
        if !self.power_menu_open {
            return;
        }
        self.power_menu_open = false;
        if restore_mode {
            self.mode = self.mode_before_power;
        }
        self.mark_dirty();
    }
    fn open_update_panel(&mut self) {
        self.power_menu_open = false;
        self.midi_panel_open = false;
        self.wifi_panel_open = false;
        self.wifi_kb_open = false;
        self.wifi_job = None;
        self.update_panel_open = true;
        self.update_busy = false;
        self.update_available = false;
        self.update_confirming = false;
        self.update_job = None;
        self.update_job_kind = None;
        // Local stamp only — never blocks on network.
        self.update_status = format!(
            "{}\n\nRemote: —\nTap CHECK to look at GitHub master.",
            host::update_local_status()
        );
        if !self.wifi_usb_on {
            self.update_status.push_str("\nPowering Wi-Fi…");
        }
        self.status_line = "Update".into();
        self.mark_dirty();
    }
    fn open_midi_panel(&mut self) {
        self.power_menu_open = false;
        self.update_panel_open = false;
        self.wifi_panel_open = false;
        self.wifi_kb_open = false;
        self.settings_picker = None;
        self.settings_picker_scroll = 0;
        self.midi_panel_open = true;
        self.status_line = format!(
            "{} → {}",
            midi_core::MidiSource::from_index(self.midi_assign_pick).title(),
            self.midi_dest_for(self.midi_assign_pick).title()
        );
        self.mark_dirty();
    }
    fn close_midi_panel(&mut self) {
        if !self.midi_panel_open {
            return;
        }
        self.midi_panel_open = false;
        self.status_line.clear();
        self.mark_dirty();
    }
    fn send_midi_assign(&self, outbox: &mut Outbox) {
        outbox.midi_assign(
            self.midi_stick_x,
            self.midi_stick_y,
            self.midi_aftertouch,
            self.midi_stick_x_range,
            self.midi_stick_y_range,
        );
    }
    pub fn midi_range_for(&self, source: usize) -> midi_core::StickRange {
        match source % midi_core::MidiSource::ALL.len() {
            0 => self.midi_stick_x_range,
            1 => self.midi_stick_y_range,
            _ => midi_core::StickRange::Distance,
        }
    }
    fn toggle_midi_range(&mut self, source: usize, outbox: &mut Outbox) {
        let source = source % midi_core::MidiSource::ALL.len();
        match source {
            0 => self.midi_stick_x_range = self.midi_stick_x_range.toggled(),
            1 => self.midi_stick_y_range = self.midi_stick_y_range.toggled(),
            _ => return,
        }
        self.midi_assign_pick = source;
        self.send_midi_assign(outbox);
        self.status_line = format!(
            "{} range: {}",
            midi_core::MidiSource::from_index(source).title(),
            self.midi_range_for(source).title()
        );
        self.session_dirty = true;
        self.mark_dirty();
    }
    pub fn midi_dest_for(&self, source: usize) -> midi_core::MidiDest {
        match source % midi_core::MidiSource::ALL.len() {
            0 => self.midi_stick_x,
            1 => self.midi_stick_y,
            _ => self.midi_aftertouch,
        }
    }
    fn set_midi_dest(&mut self, source: usize, dest: midi_core::MidiDest, outbox: &mut Outbox) {
        match source % midi_core::MidiSource::ALL.len() {
            0 => self.midi_stick_x = dest,
            1 => self.midi_stick_y = dest,
            _ => self.midi_aftertouch = dest,
        }
        self.midi_assign_pick = source % midi_core::MidiSource::ALL.len();
        self.send_midi_assign(outbox);
        self.status_line = format!(
            "{} → {}",
            midi_core::MidiSource::from_index(self.midi_assign_pick).title(),
            dest.title()
        );
        self.session_dirty = true;
        self.mark_dirty();
    }
    fn close_update_panel(&mut self) {
        if !self.update_panel_open {
            return;
        }
        self.update_panel_open = false;
        self.update_busy = false;
        self.update_confirming = false;
        self.update_job = None;
        self.update_job_kind = None;
        self.status_line.clear();
        self.mark_dirty();
    }
    fn open_wifi_panel(&mut self) {
        self.power_menu_open = false;
        self.update_panel_open = false;
        self.midi_panel_open = false;
        self.wifi_kb_open = false;
        self.wifi_panel_open = true;
        self.wifi_busy = false;
        self.wifi_job = None;
        self.wifi_scroll = 0;
        self.status_line = "Wi-Fi".into();
        self.mark_dirty();
        if self.wifi_usb_on {
            self.wifi_status = "Tap SCAN to list networks, or REJOIN saved credentials.".into();
            if self.wifi_networks.is_empty() {
                self.start_wifi_scan();
            }
        } else {
            self.pending_scan_after_power = self.wifi_networks.is_empty();
            self.wifi_status = "Powering Wi-Fi…".into();
        }
    }
    fn close_wifi_panel(&mut self) {
        self.close_wifi_keyboard();
        if !self.wifi_panel_open {
            return;
        }
        self.wifi_panel_open = false;
        self.wifi_busy = false;
        self.wifi_job = None;
        self.status_line.clear();
        self.mark_dirty();
    }
    fn start_wifi_scan(&mut self) {
        if self.wifi_busy {
            return;
        }
        self.wifi_busy = true;
        self.wifi_status = "Scanning…".into();
        self.wifi_job = Some(host::spawn_wifi_job(host::WifiJobKind::Scan));
        self.status_line = "SCAN…".into();
        self.mark_dirty();
    }
    fn start_wifi_rejoin(&mut self) {
        if self.wifi_busy {
            return;
        }
        self.wifi_busy = true;
        self.wifi_status = "Rejoining…".into();
        self.wifi_job = Some(host::spawn_wifi_job(host::WifiJobKind::Rejoin));
        self.status_line = "REJOIN…".into();
        self.mark_dirty();
    }
    fn start_wifi_join(&mut self, ssid: String, password: String) {
        if self.wifi_busy {
            return;
        }
        self.wifi_busy = true;
        self.wifi_status = format!("Joining {ssid}…");
        self.wifi_job = Some(host::spawn_wifi_job(host::WifiJobKind::Join {
            ssid,
            password,
        }));
        self.status_line = "JOIN…".into();
        self.mark_dirty();
    }
    fn open_wifi_keyboard(&mut self, ssid: String) {
        self.wifi_kb_open = true;
        self.wifi_kb_ssid = ssid;
        self.wifi_kb_text.clear();
        self.wifi_kb_shift = false;
        self.wifi_kb_sym = false;
        self.wifi_kb_show = false;
        self.wifi_status = format!("Enter password for {}", self.wifi_kb_ssid);
        self.mark_dirty();
    }
    fn close_wifi_keyboard(&mut self) {
        if !self.wifi_kb_open {
            return;
        }
        self.wifi_kb_open = false;
        self.wifi_kb_ssid.clear();
        self.wifi_kb_text.clear();
        self.wifi_kb_shift = false;
        self.wifi_kb_sym = false;
        self.wifi_kb_show = false;
        self.mark_dirty();
    }
    fn wifi_scroll_by(&mut self, delta: i32) {
        let max_scroll = self
            .wifi_networks
            .len()
            .saturating_sub(crate::wifi::LIST_VISIBLE);
        let next = (self.wifi_scroll as i32 + delta).clamp(0, max_scroll as i32);
        self.wifi_scroll = next as usize;
        self.mark_dirty();
    }
    fn wifi_select_row(&mut self, row: usize) {
        if self.wifi_busy {
            return;
        }
        let idx = self.wifi_scroll + row;
        let Some(net) = self.wifi_networks.get(idx).cloned() else {
            return;
        };
        if net.is_open() {
            self.start_wifi_join(net.ssid, String::new());
        } else {
            self.open_wifi_keyboard(net.ssid);
        }
    }
    fn handle_wifi_kb_key(&mut self, row: usize, col: usize) {
        let rows = if self.wifi_kb_sym {
            crate::wifi::keyboard_sym_rows()
        } else {
            crate::wifi::keyboard_abc_rows(self.wifi_kb_shift)
        };
        let Some(r) = rows.get(row) else {
            return;
        };
        let Some((_label, action, _span)) = r.get(col) else {
            return;
        };
        match *action {
            "pad" => {}
            "shift" => {
                self.wifi_kb_shift = !self.wifi_kb_shift;
            }
            "sym" => {
                self.wifi_kb_sym = true;
                self.wifi_kb_shift = false;
            }
            "abc" => {
                self.wifi_kb_sym = false;
            }
            "back" => {
                self.wifi_kb_text.pop();
            }
            "space" => {
                self.wifi_kb_text.push(' ');
            }
            "ok" => {
                let ssid = self.wifi_kb_ssid.clone();
                let pass = self.wifi_kb_text.clone();
                self.close_wifi_keyboard();
                self.start_wifi_join(ssid, pass);
                return;
            }
            ch => {
                self.wifi_kb_text.push_str(ch);
                if self.wifi_kb_shift && !self.wifi_kb_sym {
                    self.wifi_kb_shift = false;
                }
            }
        }
        self.mark_dirty();
    }
    fn wifi_usb_wanted(&self) -> bool {
        crate::wifi_power::usb_wanted(
            self.wifi_panel_open,
            self.wifi_kb_open,
            self.update_panel_open,
            self.wifi_busy,
            self.update_busy,
            self.wifi_usb_hold,
        ) || self.reload_ui_in.is_some()
    }
    fn sync_wifi_usb(&mut self) {
        if self.wifi_usb_job.is_some() {
            return;
        }
        let want = self.wifi_usb_wanted();
        if want == self.wifi_usb_on {
            return;
        }
        self.wifi_usb_job = Some(crate::wifi_power::spawn(want));
        if want {
            if self.wifi_panel_open && self.wifi_status == "Powering Wi-Fi…" {
                // already set
            } else if self.update_panel_open && !self.update_busy {
                if !self.update_status.contains("Powering Wi-Fi") {
                    self.update_status.push_str("\nPowering Wi-Fi…");
                }
            }
        }
        self.mark_dirty();
    }
    fn poll_wifi_usb(&mut self) {
        let Some(rx) = self.wifi_usb_job.as_ref() else {
            return;
        };
        let Ok((ok, on, detail)) = rx.try_recv() else {
            return;
        };
        self.wifi_usb_job = None;
        if ok {
            self.wifi_usb_on = on;
        } else if on {
            // Power-on failed; still treat as available so SCAN/CHECK can try Ethernet.
            self.wifi_usb_on = true;
        }
        if !detail.is_empty() && !detail.contains("dry-run") && !detail.contains("appliance only") {
            self.push_log(detail.clone());
        }
        if on {
            if self.wifi_panel_open {
                if self.pending_scan_after_power {
                    self.pending_scan_after_power = false;
                    self.start_wifi_scan();
                } else if self.wifi_status == "Powering Wi-Fi…" {
                    self.wifi_status =
                        "Tap SCAN to list networks, or REJOIN saved credentials.".into();
                }
            }
            if self.update_panel_open && !self.update_busy {
                self.update_status = format!(
                    "{}\n\nRemote: —\nTap CHECK to look at GitHub master.",
                    host::update_local_status()
                );
            }
        }
        if !ok {
            if self.wifi_panel_open {
                self.wifi_status = detail;
            }
        }
        self.mark_dirty();
    }
    fn poll_wifi_job(&mut self) {
        let Some(rx) = self.wifi_job.as_ref() else {
            return;
        };
        let Ok(result) = rx.try_recv() else {
            return;
        };
        self.wifi_job = None;
        self.wifi_busy = false;
        match result {
            host::WifiJobResult::Scan { networks, error } => {
                self.wifi_networks = networks;
                self.wifi_scroll = 0;
                if error.is_empty() {
                    self.wifi_status = format!("{} networks", self.wifi_networks.len());
                    self.status_line = "scan ok".into();
                } else {
                    self.wifi_status = error.clone();
                    self.status_line = "scan fail".into();
                    self.push_log(error);
                }
            }
            host::WifiJobResult::Rejoin { ok, detail, lines } => {
                for line in lines {
                    self.push_log(line);
                }
                self.wifi_status = detail.clone();
                self.status_line = if ok {
                    format!("WIFI OK {detail}")
                } else {
                    format!("WIFI {detail}")
                };
            }
            host::WifiJobResult::Join { ok, detail, ssid } => {
                self.push_log(detail.clone());
                self.wifi_status = detail.clone();
                self.status_line = if ok {
                    format!("joined {ssid}")
                } else {
                    format!("join fail")
                };
                if ok {
                    self.close_wifi_keyboard();
                }
            }
        }
        self.mark_dirty();
    }
    fn start_update_check(&mut self) {
        if self.update_busy {
            return;
        }
        if self.update_confirming {
            self.update_confirming = false;
            self.update_status = format!("{}\n\nConfirm cancelled.", host::update_local_status());
            self.mark_dirty();
            return;
        }
        self.update_busy = true;
        self.update_confirming = false;
        self.update_status = format!(
            "{}\n\nChecking GitHub for the latest master…",
            host::update_local_status()
        );
        self.update_job_kind = Some(host::UpdateJobKind::Check);
        self.update_job = Some(host::spawn_update_job(host::UpdateJobKind::Check));
        self.status_line = "CHECK…".into();
        self.mark_dirty();
    }
    fn start_update_apply(&mut self) {
        if self.update_busy {
            return;
        }
        if !self.update_confirming {
            if !self.update_available {
                // No prior CHECK, or already up to date — run CHECK first.
                self.update_busy = true;
                self.update_status = format!(
                    "{}\n\nChecking before install…",
                    host::update_local_status()
                );
                self.update_job_kind = Some(host::UpdateJobKind::Check);
                self.update_job = Some(host::spawn_update_job(host::UpdateJobKind::Check));
                // When check returns available, arm confirm (see poll_update_job).
                self.status_line = "CHECK…".into();
                self.mark_dirty();
                return;
            }
            self.update_confirming = true;
            self.update_status = format!(
                "{}\n\nThis deploys new code from GitHub.\n\
                 The screen stays on; the kiosk reloads itself when ready.\n\
                 Phrases, songs, presets, and settings.json are kept.\n\
                 Tap INSTALL NOW to continue, or CANCEL (CHECK).",
                host::update_local_status()
            );
            self.status_line = "confirm install".into();
            self.mark_dirty();
            return;
        }
        self.update_confirming = false;
        self.update_busy = true;
        self.update_status =
            "Starting install…\n(Screen stays on — do not unplug. Engines restart when done.)"
                .into();
        self.update_job_kind = Some(host::UpdateJobKind::Apply);
        self.update_job = Some(host::spawn_update_job(host::UpdateJobKind::Apply));
        self.status_line = "INSTALL…".into();
        self.mark_dirty();
    }
    fn poll_update_job(&mut self) {
        let Some(rx) = self.update_job.as_ref() else {
            return;
        };
        let Ok(result) = rx.try_recv() else {
            return;
        };
        let kind = self.update_job_kind.take();
        self.update_job = None;
        self.update_busy = false;
        for line in &result.lines {
            self.push_log(line.clone());
        }
        match kind {
            Some(host::UpdateJobKind::Check) => {
                self.update_available = result.available;
                let local = host::update_local_status();
                if result.available && self.update_status.contains("Checking before install") {
                    self.update_confirming = true;
                    self.update_status = format!(
                        "{}\n\n{}\n\nTap INSTALL NOW to continue, or CANCEL (CHECK).",
                        local, result.status
                    );
                    self.status_line = "confirm install".into();
                } else {
                    self.update_confirming = false;
                    let remote = if result.available {
                        format!("{}\nUPDATE available.", result.status)
                    } else {
                        result.status.clone()
                    };
                    self.update_status = format!("{local}\n\n{remote}");
                    self.status_line = if result.available {
                        "UPDATE ready".into()
                    } else if result.ok {
                        "up to date".into()
                    } else {
                        "CHECK failed".into()
                    };
                }
            }
            Some(host::UpdateJobKind::Apply) => {
                self.update_available = false;
                self.update_confirming = false;
                self.update_status = result.status.clone();
                self.status_line = if result.ok {
                    "installed".into()
                } else {
                    "INSTALL failed".into()
                };
                if result.ok && result.reload_kiosk {
                    self.reload_ui_in = Some(1.6);
                }
            }
            None => {}
        }
        self.mark_dirty();
    }
    fn tick_ota_reload(&mut self, dt: f32) {
        let Some(left) = self.reload_ui_in.as_mut() else {
            return;
        };
        *left -= dt;
        if *left > 0.0 {
            return;
        }
        self.reload_ui_in = None;
        self.request_reexec = true;
    }
    pub fn take_reexec(&mut self) -> bool {
        std::mem::take(&mut self.request_reexec)
    }
    fn on_midi_screensaver(&mut self, notice: &MidiNotice) {
        if !screensaver::midi_notice_is_user_activity(&notice.kind) {
            return;
        }
        if self
            .screensaver
            .poke_midi_activity(screensaver::MIDI_ACTIVITY_POKE_INTERVAL)
        {
            self.panel_backlight.restore();
            self.mark_dirty();
        }
    }
    fn run_pi_power(&mut self, action: &str, outbox: &mut Outbox) {
        outbox.panic();
        self.panic_ui_state(outbox);
        let path = session::session_path_from_env();
        let _ = session::save(&path, &self.capture_session());
        let (status, lines) = host::pi_power(action);
        self.status_line = status;
        for line in lines {
            self.push_log(line);
        }
        self.mark_dirty();
    }
    pub fn on_midi_notice(&mut self, notice: &MidiNotice, outbox: &mut Outbox) {
        self.on_midi_screensaver(notice);
        let kind = notice.kind.to_ascii_lowercase();
        let note = notice.note.unwrap_or(0);
        if self.profile_for_notice(notice).is_transport_note(note)
            && (kind.contains("note") || kind.contains("pressure"))
        {
            return;
        }
        if self.apply_dj_midi(notice, outbox) {
            return;
        }
        let vel = self.maybe_full_vel(notice.channel, notice.velocity.unwrap_or(0) as u8);
        if self.apply_punch_midi(notice, outbox) {
            return;
        }
        if self.apply_fm_midi(notice, outbox) {
            return;
        }
        if crate::library_midi::apply(self, notice, outbox) {
            return;
        }
        if self.apply_phrase_pad_midi(notice, outbox) {
            return;
        }
        if kind == "note_on" || kind == "noteon" {
            if vel > 0 {
                self.note_midi_held(notice.channel, true);
                if notice.channel == DRUM_CHANNEL {
                    // Focus the played pad on the KIT page only. Never copy
                    // that pad's macros onto another voice — selection is
                    // display/edit target, not a broadcast.
                    self.focus_kit_pad_for_note(notice.channel, note);
                    if self.handle_hardware_drum_repeat(note, true, outbox) {
                        self.last_midi_activity =
                            format!("IN  ch{} n{} v{}", notice.channel + 1, note, vel);
                        return;
                    }
                }
                if self.mode != UiMode::Arp {
                    self.seq.push_note(true, notice.channel, note, vel);
                    self.push_pad_rec(true, notice.channel, note, vel);
                }
                self.chords_fingered_edge(notice.channel, note, true, outbox);
                self.last_midi_activity =
                    format!("IN  ch{} n{} v{}", notice.channel + 1, note, vel);
                self.push_log(format!("midi on ch{} n{} v{}", notice.channel, note, vel));
            } else if self.mode != UiMode::Arp {
                self.chords_fingered_edge(notice.channel, note, false, outbox);
                self.note_midi_held(notice.channel, false);
                if notice.channel == DRUM_CHANNEL {
                    self.handle_hardware_drum_repeat(note, false, outbox);
                }
                self.seq.push_note(false, notice.channel, note, 0);
                self.push_pad_rec(false, notice.channel, note, 0);
                self.push_log(format!("midi off ch{} n{}", notice.channel, note));
            }
        } else if kind == "note_off" || kind == "noteoff" {
            self.chords_fingered_edge(notice.channel, note, false, outbox);
            self.note_midi_held(notice.channel, false);
            if notice.channel == DRUM_CHANNEL {
                self.handle_hardware_drum_repeat(note, false, outbox);
            }
            if self.mode != UiMode::Arp {
                self.seq.push_note(false, notice.channel, note, 0);
                self.push_pad_rec(false, notice.channel, note, 0);
            }
            self.push_log(format!("midi off ch{} n{}", notice.channel, note));
        } else if kind == "control_change" || kind == "cc" {
            if self.apply_mix_cc(notice) {
                return;
            }
            let cc = notice.control.unwrap_or(0);
            let raw = notice.value.unwrap_or(0);
            self.last_midi_activity = format!("IN  ch{} cc{} v{}", notice.channel + 1, cc, raw);
            if cc != 1 && self.apply_page_slider_knobs(notice, outbox) {
                return;
            }
        }
    }
    pub fn apply_midi_ports(&mut self, ports: &MidiPortsReply) {
        self.apply_midi_ports_with(ports, None);
    }
    pub fn apply_midi_ports_with(&mut self, ports: &MidiPortsReply, outbox: Option<&mut Outbox>) {
        self.midi_inputs = ports.inputs.clone();
        self.midi_outputs = ports.outputs.clone();
        self.midi_in_connected = ports.input_connected.clone();
        self.midi_out_connected = ports.output_connected.clone();
        let next = self.live_controller_profile();
        if next.id != self.controller_profile.id {
            if self.full_vel == self.full_vel_profile_default {
                self.full_vel = next.full_vel_default;
                if let Some(out) = outbox {
                    out.full_vel(self.full_vel);
                }
            }
            self.full_vel_profile_default = next.full_vel_default;
        }
        self.controller_profile = next;
        self.layout.pad_notes = self.controller_profile.phrase_notes;
        self.sync_on_screen_keys_from_ports();
    }
    fn sync_on_screen_keys_from_ports(&mut self) {
        self.layout.show_on_screen_keys =
            midi_core::on_screen_keys_visible(&self.midi_in_connected, &self.midi_inputs);
    }
    fn live_controller_profile(&self) -> midi_core::ControllerProfile {
        let from_connected = midi_core::profile_for_port_name(&self.midi_in_connected);
        if from_connected.id != "generic" {
            return from_connected;
        }
        self.midi_inputs
            .iter()
            .map(|name| midi_core::profile_for_port_name(name))
            .find(|p| p.id != "generic")
            .unwrap_or(from_connected)
    }
    pub fn hardware_keybed_connected(&self) -> bool {
        midi_core::hardware_keybed_present(&self.midi_in_connected, &self.midi_inputs)
    }
    fn write_midi_ports_file(&self) {
        let path = crate::paths::midi_ports_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let body = serde_json::json!({
            "input": self.midi_in_filter,
            "output": self.midi_out_filter,
            "channel_map": self.channel_map_bits,
            "full_velocity": self.full_vel,
        });
        let _ = std::fs::write(path, body.to_string() + "\n");
    }
    fn persist_midi_filters(&mut self) {
        self.mark_dirty();
        self.write_midi_ports_file();
    }
    fn apply_midi_select(&mut self, outbox: &mut Outbox) {
        outbox.midi_select(
            Some(self.midi_in_filter.clone()),
            Some(self.midi_out_filter.clone()),
        );
        self.persist_midi_filters();
        let inn = if self.midi_in_filter.is_empty() {
            "ALL".into()
        } else {
            midi_core::short_port_label(&self.midi_in_filter).to_string()
        };
        let out = if self.midi_out_filter.is_empty() {
            "AUTO".into()
        } else {
            midi_core::short_port_label(&self.midi_out_filter).to_string()
        };
        self.status_line = format!("MIDI in={inn}  out={out}");
        self.push_log(self.status_line.clone());
    }
    pub fn apply_audio_devices(&mut self, reply: &AudioDevicesReply) {
        if !reply.outputs.is_empty() {
            self.audio_outputs = reply.outputs.clone();
        }
        if !reply.inputs.is_empty() {
            self.audio_inputs = reply.inputs.clone();
        }
        if !reply.output_connected.trim().is_empty() {
            self.audio_out_connected = reply.output_connected.clone();
        } else {
            self.audio_out_connected.clear();
        }
        if !reply.input_connected.trim().is_empty() {
            self.audio_in_connected = reply.input_connected.clone();
        } else {
            self.audio_in_connected.clear();
        }
        self.mark_dirty();
    }
    fn apply_audio_out_select(&mut self, outbox: &mut Outbox) {
        outbox.all_notes_off();
        outbox.audio_select(Some(self.audio_out_filter.clone()), None);
        self.mark_dirty();
        let label = if self.audio_out_filter.trim().is_empty() {
            "AUTO".into()
        } else {
            Self::short_audio_label(&self.audio_out_filter)
        };
        self.status_line = format!("audio out={label}");
        self.push_log(self.status_line.clone());
    }
    fn apply_audio_in_select(&mut self, outbox: &mut Outbox) {
        outbox.audio_select(None, Some(self.audio_in_filter.clone()));
        self.mark_dirty();
        let label = if self.audio_in_filter.trim().is_empty() {
            "AUTO".into()
        } else {
            Self::short_audio_label(&self.audio_in_filter)
        };
        self.status_line = format!("audio in={label}");
        self.push_log(self.status_line.clone());
    }
    fn pick_midi_in_row(&mut self, index: usize, outbox: &mut Outbox) {
        let Some(name) = self.midi_inputs.get(index).cloned() else {
            return;
        };
        if midi_core::is_virtual_port_name(&name)
            && self
                .midi_inputs
                .iter()
                .any(|n| !midi_core::is_virtual_port_name(n))
        {
            // Allow picking Through only when the user taps it explicitly.
        }
        self.midi_in_filter = name;
        self.apply_midi_select(outbox);
    }
    fn pick_midi_out_row(&mut self, index: usize, outbox: &mut Outbox) {
        let Some(name) = self.midi_outputs.get(index).cloned() else {
            return;
        };
        self.midi_out_filter = name;
        self.apply_midi_select(outbox);
    }
    fn tap_map_channel(&mut self, channel: u8, outbox: &mut Outbox) {
        let channel = channel.min(15);
        if let Some(input) = self.map_out_edit {
            self.channel_map_bits[input as usize] =
                midi_core::toggle_fanout_bit(self.channel_map_bits[input as usize], input, channel);
            self.apply_channel_map(outbox);
            if let Some(targets) =
                midi_core::format_fanout_targets(self.channel_map_bits[input as usize], input)
            {
                self.status_line = format!("CH {} → {targets}", input + 1);
            } else {
                self.status_line = format!("CH {} pass through", input + 1);
            }
            return;
        }
        self.map_out_edit = Some(channel);
        self.status_line = format!("CH {} → tap outputs", channel + 1);
        self.mark_dirty();
    }
    fn apply_channel_map(&mut self, outbox: &mut Outbox) {
        outbox.channel_map(self.channel_map_bits);
        self.mark_dirty();
        self.write_midi_ports_file();
        crate::host::write_live_thru_preset(
            &self.midi_in_filter,
            &self.midi_out_filter,
            self.channel_map_bits,
            self.full_vel,
        );
    }
    fn maybe_full_vel(&self, _channel: u8, velocity: u8) -> u8 {
        if self.full_vel && velocity > 0 {
            127
        } else {
            velocity
        }
    }
    pub fn scale_lock_mask(index: u8) -> u16 {
        jambox_core::kaoss_scale(index as usize)
            .degrees
            .iter()
            .fold(0u16, |m, d| m | 1 << (d % 12))
    }
    fn push_scale_lock(&self, outbox: &mut Outbox) {
        outbox.scale_lock(
            self.scale_lock != 0,
            self.chords_key,
            Self::scale_lock_mask(self.scale_lock),
        );
    }
    pub fn scale_lock_label(&self) -> String {
        if self.scale_lock == 0 {
            "SCALE: OFF".into()
        } else {
            format!(
                "SCALE: {} {}",
                chords::KEY_NAMES[self.chords_key as usize % 12],
                jambox_core::kaoss_scale(self.scale_lock as usize).label
            )
        }
    }
    fn toggle_full_vel(&mut self, outbox: &mut Outbox) {
        self.full_vel = !self.full_vel;
        outbox.full_vel(self.full_vel);
        self.write_midi_ports_file();
        crate::host::write_live_thru_preset(
            &self.midi_in_filter,
            &self.midi_out_filter,
            self.channel_map_bits,
            self.full_vel,
        );
        self.status_line = if self.full_vel {
            "FULL VEL ON — all MPK notes at 127".into()
        } else {
            "FULL VEL OFF — MPK velocity".into()
        };
        self.push_log(format!(
            "Full velocity → {}",
            if self.full_vel { "ON" } else { "OFF" }
        ));
        self.mark_dirty();
    }
    fn test_midi_out(&mut self, outbox: &mut Outbox) {
        outbox.midi_emit("note_on", 0, Some(60), Some(100), None, None);
        outbox.midi_emit("note_off", 0, Some(60), Some(0), None, None);
        self.last_midi_activity = "OUT  test C4".into();
        self.status_line = "sent test note C4 on USB out".into();
        self.push_log(self.status_line.clone());
    }
    fn panic_midi_notes(&mut self, outbox: &mut Outbox) {
        for channel in 0..16u8 {
            outbox.midi_emit("cc", channel, None, None, Some(120), Some(0));
            outbox.midi_emit("cc", channel, None, None, Some(123), Some(0));
            outbox.midi_emit("cc", channel, None, None, Some(64), Some(0));
        }
    }
    fn midi_cc01(value: f32) -> u8 {
        (value.clamp(0.0, 1.0) * 127.0).round() as u8
    }
    fn note_midi_held(&mut self, channel: u8, on: bool) {
        if channel == DRUM_CHANNEL {
            return;
        }
        let slot = &mut self.midi_held[(channel & 0x0f) as usize];
        if on {
            *slot = slot.saturating_add(1);
        } else {
            *slot = slot.saturating_sub(1);
        }
    }
    fn audio_sample_rate(&self) -> f64 {
        44_100.0
    }
}
