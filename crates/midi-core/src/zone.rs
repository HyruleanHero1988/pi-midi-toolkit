//! Keyboard note-range zones (first match wins).

use serde::{Deserialize, Serialize};

use crate::event::MidiEvent;
use crate::transpose::transpose_clamp;

/// Soft cap for kiosk zone rows.
pub const MAX_ZONES: usize = 4;

/// One inclusive note-range zone with dest channel and optional transpose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZoneConfig {
    pub low: u8,
    pub high: u8,
    /// Destination MIDI channel 0–15.
    pub dest_channel: u8,
    #[serde(default)]
    pub transpose: i8,
}

impl ZoneConfig {
    pub fn full_range(dest_channel: u8) -> Self {
        Self {
            low: 0,
            high: 127,
            dest_channel: dest_channel & 0x0f,
            transpose: 0,
        }
    }

    #[inline]
    pub fn contains(&self, note: u8) -> bool {
        let note = note.min(127);
        let lo = self.low.min(self.high).min(127);
        let hi = self.low.max(self.high).min(127);
        note >= lo && note <= hi
    }
}

/// Sticky zone map so note-offs release the sounding channel/note.
#[derive(Debug, Clone)]
pub struct ZoneState {
    /// Packed: high bit set = active; low 7 = sounding note; separate channel array.
    held_note: [u8; 16 * 128],
    held_ch: [u8; 16 * 128],
}

impl Default for ZoneState {
    fn default() -> Self {
        Self::new()
    }
}

impl ZoneState {
    pub fn new() -> Self {
        Self {
            held_note: [0xff; 16 * 128],
            held_ch: [0; 16 * 128],
        }
    }

    #[inline]
    fn idx(channel: u8, note: u8) -> usize {
        (channel as usize & 0x0f) * 128 + (note as usize & 0x7f)
    }

    pub fn clear(&mut self) {
        self.held_note.fill(0xff);
    }

    /// Apply zones. Empty `zones` = pass-through for new notes, but held note-offs
    /// still release the sounding pitch/channel. Notes outside all zones are dropped
    /// (`None`). First matching zone wins.
    pub fn map_event(
        &mut self,
        zones: &[ZoneConfig],
        event: MidiEvent,
    ) -> Option<MidiEvent> {
        match event {
            MidiEvent::NoteOn {
                channel,
                note,
                velocity,
            } => {
                if zones.is_empty() {
                    return Some(event);
                }
                let zone = zones.iter().find(|z| z.contains(note))?;
                let out_note = transpose_clamp(note, zone.transpose.clamp(-24, 24));
                let out_ch = zone.dest_channel & 0x0f;
                let slot = Self::idx(channel, note);
                self.held_note[slot] = out_note;
                self.held_ch[slot] = out_ch;
                Some(MidiEvent::NoteOn {
                    channel: out_ch,
                    note: out_note,
                    velocity,
                })
            }
            MidiEvent::NoteOff {
                channel,
                note,
                velocity,
            } => {
                let slot = Self::idx(channel, note);
                if self.held_note[slot] != 0xff {
                    let out_note = self.held_note[slot];
                    let out_ch = self.held_ch[slot];
                    self.held_note[slot] = 0xff;
                    return Some(MidiEvent::NoteOff {
                        channel: out_ch,
                        note: out_note,
                        velocity,
                    });
                }
                if zones.is_empty() {
                    return Some(event);
                }
                let zone = zones.iter().find(|z| z.contains(note))?;
                Some(MidiEvent::NoteOff {
                    channel: zone.dest_channel & 0x0f,
                    note: transpose_clamp(note, zone.transpose.clamp(-24, 24)),
                    velocity,
                })
            }
            MidiEvent::PolyPressure {
                channel,
                note,
                pressure,
            } => {
                let slot = Self::idx(channel, note);
                if self.held_note[slot] != 0xff {
                    return Some(MidiEvent::PolyPressure {
                        channel: self.held_ch[slot],
                        note: self.held_note[slot],
                        pressure,
                    });
                }
                if zones.is_empty() {
                    return Some(event);
                }
                let zone = zones.iter().find(|z| z.contains(note))?;
                Some(MidiEvent::PolyPressure {
                    channel: zone.dest_channel & 0x0f,
                    note: transpose_clamp(note, zone.transpose.clamp(-24, 24)),
                    pressure,
                })
            }
            other => Some(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_hands() {
        let zones = vec![
            ZoneConfig {
                low: 0,
                high: 59,
                dest_channel: 0,
                transpose: 0,
            },
            ZoneConfig {
                low: 60,
                high: 127,
                dest_channel: 1,
                transpose: 0,
            },
        ];
        let mut st = ZoneState::new();
        let left = st
            .map_event(
                &zones,
                MidiEvent::NoteOn {
                    channel: 0,
                    note: 48,
                    velocity: 80,
                },
            )
            .unwrap();
        assert_eq!(left.channel(), 0);
        let right = st
            .map_event(
                &zones,
                MidiEvent::NoteOn {
                    channel: 0,
                    note: 72,
                    velocity: 80,
                },
            )
            .unwrap();
        assert_eq!(right.channel(), 1);
    }

    #[test]
    fn outside_dropped() {
        let zones = vec![ZoneConfig {
            low: 60,
            high: 72,
            dest_channel: 0,
            transpose: 0,
        }];
        let mut st = ZoneState::new();
        assert!(st
            .map_event(
                &zones,
                MidiEvent::NoteOn {
                    channel: 0,
                    note: 40,
                    velocity: 80,
                },
            )
            .is_none());
    }

    #[test]
    fn note_off_pairing_after_edit() {
        let zones = vec![ZoneConfig {
            low: 0,
            high: 127,
            dest_channel: 2,
            transpose: 12,
        }];
        let mut st = ZoneState::new();
        st.map_event(
            &zones,
            MidiEvent::NoteOn {
                channel: 0,
                note: 60,
                velocity: 80,
            },
        )
        .unwrap();
        // Empty zones would pass through — keep held map.
        let off = st
            .map_event(
                &[],
                MidiEvent::NoteOff {
                    channel: 0,
                    note: 60,
                    velocity: 0,
                },
            )
            .unwrap();
        // Empty zones = pass-through of the raw off (no held apply on empty).
        // Use zones still for off after edit:
        let mut st2 = ZoneState::new();
        st2.map_event(
            &zones,
            MidiEvent::NoteOn {
                channel: 0,
                note: 60,
                velocity: 80,
            },
        )
        .unwrap();
        let edited = vec![ZoneConfig {
            low: 0,
            high: 127,
            dest_channel: 5,
            transpose: 0,
        }];
        let off = st2
            .map_event(
                &edited,
                MidiEvent::NoteOff {
                    channel: 0,
                    note: 60,
                    velocity: 0,
                },
            )
            .unwrap();
        assert_eq!(
            off,
            MidiEvent::NoteOff {
                channel: 2,
                note: 72,
                velocity: 0,
            }
        );
    }
}
