//! Wire [`jambox_protocol::RepeatDivision`] ↔ engine [`crate::repeat::RepeatDivision`].

use crate::repeat::RepeatDivision;

/// Session / hardware repeat slot (`RepeatDivisionChoice::as_slot`). `0` = off.
pub fn repeat_division_from_ui_slot(slot: u8) -> Option<RepeatDivision> {
    match slot {
        0 => None,
        1 => Some(RepeatDivision::Quarter),
        2 => Some(RepeatDivision::Eighth),
        3 => Some(RepeatDivision::EighthTriplet),
        4 => Some(RepeatDivision::Sixteenth),
        5 => Some(RepeatDivision::Eighth), // legacy quarter-triplet (“TRIPLE”) slot
        6 => Some(RepeatDivision::Half),
        7 => Some(RepeatDivision::Whole),
        _ => None,
    }
}

impl From<jambox_protocol::RepeatDivision> for RepeatDivision {
    fn from(division: jambox_protocol::RepeatDivision) -> Self {
        match division {
            jambox_protocol::RepeatDivision::Quarter => Self::Quarter,
            jambox_protocol::RepeatDivision::Eighth => Self::Eighth,
            jambox_protocol::RepeatDivision::EighthTriplet => Self::EighthTriplet,
            jambox_protocol::RepeatDivision::Sixteenth => Self::Sixteenth,
            jambox_protocol::RepeatDivision::QuarterTriplet => Self::QuarterTriplet,
            jambox_protocol::RepeatDivision::Half => Self::Half,
            jambox_protocol::RepeatDivision::Whole => Self::Whole,
        }
    }
}

impl From<RepeatDivision> for jambox_protocol::RepeatDivision {
    fn from(division: RepeatDivision) -> Self {
        match division {
            RepeatDivision::Quarter => Self::Quarter,
            RepeatDivision::Eighth => Self::Eighth,
            RepeatDivision::EighthTriplet => Self::EighthTriplet,
            RepeatDivision::Sixteenth => Self::Sixteenth,
            RepeatDivision::QuarterTriplet => Self::QuarterTriplet,
            RepeatDivision::Half => Self::Half,
            RepeatDivision::Whole => Self::Whole,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jambox_protocol::RepeatDivision as Wire;

    #[test]
    fn wire_round_trip() {
        for wire in [
            Wire::Quarter,
            Wire::Eighth,
            Wire::EighthTriplet,
            Wire::Sixteenth,
            Wire::QuarterTriplet,
            Wire::Half,
            Wire::Whole,
        ] {
            let core: RepeatDivision = wire.into();
            let back: Wire = core.into();
            assert_eq!(wire, back);
            assert_eq!(core.ticks(), RepeatDivision::from(wire).ticks());
        }
    }

    #[test]
    fn ui_slot_matches_legacy_midi_map() {
        assert_eq!(repeat_division_from_ui_slot(0), None);
        assert_eq!(repeat_division_from_ui_slot(5), Some(RepeatDivision::Eighth));
        assert_eq!(repeat_division_from_ui_slot(7), Some(RepeatDivision::Whole));
        assert_eq!(repeat_division_from_ui_slot(99), None);
    }
}
