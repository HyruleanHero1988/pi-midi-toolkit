//! MPK mini — **LIBRARY** mode only.
//!
//! K1 steps the browser selection one row per detent (relative) or per two CC
//! values (absolute), flipping pages at the edges. The engine runs the
//! `browse` knob map here so K1 does not also move MORPH. Pads fire the
//! eight LIBRARY buttons.

use crate::client::Outbox;
use crate::mode::UiMode;
use crate::model::NativeModel;
use jambox_protocol::MidiNotice;
use midi_core::is_wire_pad_channel;

pub fn apply(model: &mut NativeModel, notice: &MidiNotice, outbox: &mut Outbox) -> bool {
    if model.mode != UiMode::Library {
        return false;
    }
    let kind = notice.kind.to_ascii_lowercase();
    if kind == "control_change" || kind == "cc" {
        return apply_knob_scroll(model, notice, outbox);
    }
    if kind == "note_on" || kind == "noteon" {
        if notice.velocity.unwrap_or(0) == 0 {
            return is_library_pad(model, notice);
        }
        return apply_pad(model, notice, outbox);
    }
    if kind == "note_off" || kind == "noteoff" {
        return is_library_pad(model, notice);
    }
    false
}

fn apply_knob_scroll(model: &mut NativeModel, notice: &MidiNotice, outbox: &mut Outbox) -> bool {
    let _ = outbox;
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
    if index != 0 {
        return true;
    }
    let raw = notice.value.unwrap_or(0).min(127) as u8;
    let steps = model.browser_knob.steps(profile.knob_encoding, raw);
    if steps == 0 {
        return true;
    }
    model.library.nudge_selection(steps);
    model.status_line = model.library.status_line.clone();
    true
}

fn apply_pad(model: &mut NativeModel, notice: &MidiNotice, outbox: &mut Outbox) -> bool {
    if !is_wire_pad_channel(notice.channel) {
        return false;
    }
    let note = notice.note.unwrap_or(255);
    let profile = model.profile_for_notice(notice);
    let Some(index) = profile.punch_index_for_pad(note) else {
        return false;
    };
    model.fire_library_button(index, outbox);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use midi_core::ControllerProfile;

    #[test]
    fn mpk_bank_a_maps_to_grid_indices() {
        let p = ControllerProfile::mpk_mini();
        assert_eq!(p.punch_index_for_pad(40), Some(0));
        assert_eq!(p.punch_index_for_pad(43), Some(3));
        assert_eq!(p.punch_index_for_pad(36), Some(4));
        assert_eq!(p.punch_index_for_pad(39), Some(7));
    }
}

fn is_library_pad(model: &mut NativeModel, notice: &MidiNotice) -> bool {
    if !is_wire_pad_channel(notice.channel) {
        return false;
    }
    let note = notice.note.unwrap_or(255);
    model
        .profile_for_notice(notice)
        .punch_index_for_pad(note)
        .is_some()
}
