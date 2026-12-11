//! Semitone transpose with sticky note-off pairing.
//!
//! When the offset changes while a key is held, note-off still releases the
//! pitch that note-on sounded (same idea as scale lock's held map).

use crate::event::MidiEvent;

/// Default: leave GM drum channel (wire ch 10 / index 9) untransposed.
pub const DRUM_CHANNEL: u8 = 9;

/// Hot-path transpose tracker (16×128 held map).
#[derive(Debug, Clone)]
pub struct TransposeState {
    /// Sounding note per (channel, input note). `0xff` = nothing held.
    held: [u8; 16 * 128],
}

impl Default for TransposeState {
    fn default() -> Self {
        Self::new()
    }
}

impl TransposeState {
    pub fn new() -> Self {
        Self {
            held: [0xff; 16 * 128],
        }
    }

    #[inline]
    fn idx(channel: u8, note: u8) -> usize {
        (channel as usize & 0x0f) * 128 + (note as usize & 0x7f)
    }

    /// Apply transpose to one event. Returns `None` only if the event should be dropped
    /// (currently never — out-of-range pitches are clamped to 0–127).
    pub fn map_event(
        &mut self,
        semitones: i8,
        skip_drum_channel: bool,
        event: MidiEvent,
    ) -> MidiEvent {
        if semitones == 0 {
            // Still track identity so a later offset change can pair offs.
            return self.map_with_offset(0, skip_drum_channel, event);
        }
        self.map_with_offset(semitones, skip_drum_channel, event)
    }

    fn map_with_offset(
        &mut self,
        semitones: i8,
        skip_drum_channel: bool,
        event: MidiEvent,
    ) -> MidiEvent {
        match event {
            MidiEvent::NoteOn {
                channel,
                note,
                velocity,
            } => {
                if skip_drum_channel && channel == DRUM_CHANNEL {
                    return event;
                }
                let out = transpose_clamp(note, semitones);
                self.held[Self::idx(channel, note)] = out;
                MidiEvent::NoteOn {
                    channel,
                    note: out,
                    velocity,
                }
            }
            MidiEvent::NoteOff {
                channel,
                note,
                velocity,
            } => {
                if skip_drum_channel && channel == DRUM_CHANNEL {
                    return event;
                }
                let slot = Self::idx(channel, note);
                let out = if self.held[slot] != 0xff {
                    let n = self.held[slot];
                    self.held[slot] = 0xff;
                    n
                } else {
                    transpose_clamp(note, semitones)
                };
                MidiEvent::NoteOff {
                    channel,
                    note: out,
                    velocity,
                }
            }
            MidiEvent::PolyPressure {
                channel,
                note,
                pressure,
            } => {
                if skip_drum_channel && channel == DRUM_CHANNEL {
                    return event;
                }
                let slot = Self::idx(channel, note);
                let out = if self.held[slot] != 0xff {
                    self.held[slot]
                } else {
                    transpose_clamp(note, semitones)
                };
                MidiEvent::PolyPressure {
                    channel,
                    note: out,
                    pressure,
                }
            }
            other => other,
        }
    }

    pub fn clear(&mut self) {
        self.held.fill(0xff);
    }
}

#[inline]
pub fn transpose_clamp(note: u8, semitones: i8) -> u8 {
    let n = note as i16 + semitones as i16;
    n.clamp(0, 127) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn octave_up_and_off_pairing() {
        let mut st = TransposeState::new();
        let on = st.map_event(
            12,
            true,
            MidiEvent::NoteOn {
                channel: 0,
                note: 60,
                velocity: 80,
            },
        );
        assert_eq!(
            on,
            MidiEvent::NoteOn {
                channel: 0,
                note: 72,
                velocity: 80,
            }
        );
        // Change offset mid-hold: off must still release 72.
        let off = st.map_event(
            0,
            true,
            MidiEvent::NoteOff {
                channel: 0,
                note: 60,
                velocity: 0,
            },
        );
        assert_eq!(
            off,
            MidiEvent::NoteOff {
                channel: 0,
                note: 72,
                velocity: 0,
            }
        );
    }

    #[test]
    fn clamp_high() {
        assert_eq!(transpose_clamp(120, 12), 127);
        assert_eq!(transpose_clamp(5, -12), 0);
    }

    #[test]
    fn drums_skipped() {
        let mut st = TransposeState::new();
        let on = st.map_event(
            12,
            true,
            MidiEvent::NoteOn {
                channel: DRUM_CHANNEL,
                note: 36,
                velocity: 100,
            },
        );
        assert_eq!(
            on,
            MidiEvent::NoteOn {
                channel: DRUM_CHANNEL,
                note: 36,
                velocity: 100,
            }
        );
    }
}
