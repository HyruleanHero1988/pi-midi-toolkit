//! MPK mini — **LIBRARY** mode only (SONGS unchanged from touch-only).
//!
//! Knob 1 (absolute): CC 0→song 1, 2→song 2, 4→song 3… on the current page
//! (two CC steps per song for precision). Relative knobs still nudge by one.

use crate::client::Outbox;
use crate::mode::UiMode;
use crate::model::NativeModel;
use jambox_protocol::MidiNotice;
use midi_core::{is_wire_pad_channel, relative_cc_delta, KnobEncoding};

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
    let vis = model.layout.library_visible_rows();
    match profile.knob_encoding {
        KnobEncoding::Absolute => {
            model.library_knob_unit = raw as f32 / 127.0;
            model.library.select_from_knob_cc(raw, vis);
        }
        KnobEncoding::RelativeSigned => {
            let delta = relative_cc_delta(raw) as f32 / 4.0;
            if delta.abs() < 0.08 {
                return true;
            }
            let steps = if delta > 0.0 {
                delta.ceil() as isize
            } else {
                delta.floor() as isize
            };
            model.library.nudge_selection(steps, vis);
        }
    }
    model.status_line = model.library.status_line.clone();
    model.mark_dirty();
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
